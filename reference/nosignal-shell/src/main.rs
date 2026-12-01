//! NoSignal: an old analog TV set as a screensaver.
//!
//! The main thread owns the windows and presents frames; everything else
//! happens on the engine's threads (see `nosignal_core::engine`).

#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod cli;
mod present;
mod ui;

use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use clap::Parser;
use nosignal_core::engine::{Schedule, ScheduleConfig};
use nosignal_core::{Command, Config, Engine, Frame, Set, Settings};
use tracing::{error, info};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, NamedKey};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window, WindowAttributes, WindowId, WindowLevel};

use cli::{Cli, Mode};

/// Log to stderr; `NOSIGNAL_LOG` (e.g. `debug`, `nosignal_core=trace`)
/// picks the level, `info` by default.
fn init_logging() {
    use tracing_subscriber::EnvFilter;
    let filter = EnvFilter::try_from_env("NOSIGNAL_LOG").unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .compact()
        .init();
}

/// Whether the pointer has moved more than a few pixels: a real movement,
/// not the jitter of a mouse on a desk.
fn moved_far(origin: (f64, f64), pos: (f64, f64)) -> bool {
    let (dx, dy) = (pos.0 - origin.0, pos.1 - origin.1);
    dx * dx + dy * dy > 10.0 * 10.0
}

/// Sent from a worker thread when a frame is ready for monitor `i`.
#[derive(Debug, Clone, Copy)]
struct FrameReady(usize);

fn main() -> Result<()> {
    init_logging();
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let (mode, cli) = match cli::windows_saver_args(&raw) {
        Some(mode) => {
            // The screensaver host passes only /s or /p; the user's options
            // come from the registry.
            let saved = present::saved_args();
            let args = std::iter::once("nosignal".to_string()).chain(saved);
            (mode, Cli::parse_from(args))
        }
        None => {
            let cli = Cli::parse();
            (cli.mode(), cli)
        }
    };
    let settings = cli.settings(Settings::load()).normalized();
    if cli.save {
        settings.save().context("saving settings")?;
        if let Some(path) = Settings::path() {
            info!(path = %path.display(), "settings saved; not starting the saver");
        }
        return Ok(());
    }
    let mut config = cli.config();
    config.apply_settings(&settings);
    info!(
        shuffle = ?settings.shuffle,
        walk = ?settings.walk,
        effects = ?settings.effects,
        monitors = ?settings.monitors,
        "settings"
    );
    let snapshot_after = cli.snapshot_after.map(Duration::from_secs_f64);
    let exit_after = cli.exit_after.map(Duration::from_secs_f64);

    match mode {
        Mode::Dump {
            path,
            frames,
            width,
            height,
        } => {
            let effect = match cli.effect.as_deref() {
                Some(name) => Some(nosignal_core::Effect::parse(name).with_context(|| {
                    format!(
                        "unknown effect {name:?}; use clean, snowy, weak, ghost, echo or scrambled"
                    )
                })?),
                None => None,
            };
            dump(
                &config,
                &path,
                frames,
                width,
                height,
                cli.retune_at,
                cli.channel,
                effect,
                cli.with_news,
            )
        }
        Mode::Record {
            path,
            seconds,
            width,
            height,
        } => record(&config, &path, seconds, width, height),
        Mode::Configure => ui::run(settings, exit_after, snapshot_after).map(|_| ()),
        mode => run(mode, config, snapshot_after, exit_after),
    }
}

/// Headless render: useful for checking the simulation on a machine with
/// no display, and for screenshots.
#[allow(clippy::too_many_arguments)]
fn dump(
    config: &Config,
    path: &std::path::Path,
    frames: usize,
    width: u32,
    height: u32,
    retune_at: Option<f64>,
    channel: usize,
    effect: Option<nosignal_core::Effect>,
    with_news: bool,
) -> Result<()> {
    let (stations, lineup) = config.prepare().context("loading pictures")?;
    for (i, ch) in lineup.channels.iter().enumerate() {
        info!(channel = i, name = %ch.name, "on the dial");
    }
    let mut set = Set::new(stations, lineup, &config.engine.set, config.engine.seed);
    set.set_channel_now(channel);
    if let Some(effect) = effect {
        set.set_effect(effect);
    }
    if with_news {
        set.set_news(true);
    }
    set.resize(width as usize, height as usize);
    let t0 = Instant::now();
    let step = Duration::from_secs_f64(1.0 / config.engine.fps);
    let mut out = vec![0u32; width as usize * height as usize];
    let start = Instant::now();
    let retune_frame = retune_at.map(|s| (s * config.engine.fps) as usize);
    for i in 0..frames.max(1) {
        if retune_frame == Some(i) {
            set.step_channel(1);
        }
        set.render(t0 + step * i as u32, &mut out);
    }
    let per = start.elapsed().as_secs_f64() * 1000.0 / frames.max(1) as f64;
    let rgb: Vec<u8> = out
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    image::save_buffer(path, &rgb, width, height, image::ColorType::Rgb8)
        .with_context(|| format!("writing {}", path.display()))?;
    info!(
        path = %path.display(),
        width,
        height,
        channel = set.channel(),
        name = set.channel_name(),
        effect = set.effect().map_or("none", nosignal_core::Effect::name),
        news = set.has_news(),
        ms_per_frame = format_args!("{per:.2}"),
        "wrote dump"
    );
    Ok(())
}

/// Headless recording of a real run: switch-on, the static channel, then
/// round the dial with the retune transitions, driven by the same
/// [`Schedule`] as the director thread.  Frames are written as raw BGRA.
fn record(
    config: &Config,
    path: &std::path::Path,
    seconds: f64,
    width: u32,
    height: u32,
) -> Result<()> {
    use std::io::Write;
    let (stations, lineup) = config.prepare().context("loading pictures")?;
    let mut set = Set::new(
        stations,
        Arc::clone(&lineup),
        &config.engine.set,
        config.engine.seed,
    );
    set.resize(width as usize, height as usize);
    let fps = config.engine.fps;
    let frames = (seconds * fps).round() as usize;
    let step = Duration::from_secs_f64(1.0 / fps);
    let t0 = Instant::now();

    // One monitor, always on, whatever the saved monitor switches say.
    let mut schedule_cfg = ScheduleConfig::from_engine(&config.engine);
    schedule_cfg.enabled.clear();
    let mut schedule = Schedule::new(
        schedule_cfg,
        lineup,
        1,
        t0,
        fastrand::Rng::with_seed(config.engine.seed ^ 0xD1EC),
    );

    let mut out: Box<dyn Write> = if path.as_os_str() == "-" {
        Box::new(std::io::BufWriter::with_capacity(
            1 << 22,
            std::io::stdout().lock(),
        ))
    } else {
        Box::new(std::io::BufWriter::with_capacity(
            1 << 22,
            std::fs::File::create(path).with_context(|| format!("creating {}", path.display()))?,
        ))
    };

    let mut shown = usize::MAX;
    let mut buf = vec![0u32; width as usize * height as usize];
    let mut bytes = vec![0u8; buf.len() * 4];
    for i in 0..frames {
        let now = t0 + step * i as u32;
        for (_, command) in schedule.tick(now) {
            match command {
                Command::PowerOn(at) => set.power_on(at),
                Command::Tune { channel, effect } => set.set_channel(channel, effect),
                Command::Lineup(lineup) => set.set_lineup(lineup),
                _ => {}
            }
        }
        set.render(now, &mut buf);
        if set.channel() != shown {
            shown = set.channel();
            info!(
                t = format_args!("{:.1}s", now.duration_since(t0).as_secs_f64()),
                channel = shown,
                name = set.channel_name(),
                effect = set.effect().map_or("static", nosignal_core::Effect::name),
                news = set.has_news(),
                "tuned"
            );
        }
        for (dst, px) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(&buf) {
            *dst = px.to_le_bytes();
        }
        out.write_all(&bytes).context("writing frames")?;
    }
    out.flush().context("flushing frames")?;
    info!(frames, seconds, fps, width, height, "recorded");
    Ok(())
}

fn run(
    mode: Mode,
    config: Config,
    snapshot_after: Option<Duration>,
    exit_after: Option<Duration>,
) -> Result<()> {
    nosignal_core::priority::lower_process_priority();
    let (stations, lineup) = config.prepare().context("loading pictures")?;
    let event_loop = EventLoop::<FrameReady>::with_user_event()
        .build()
        .context("creating event loop")?;
    event_loop.set_control_flow(ControlFlow::Wait);
    let proxy = event_loop.create_proxy();
    let mut app = App {
        mode,
        config,
        stations: Some(stations),
        lineup: Some(lineup),
        proxy,
        engine: None,
        windows: Vec::new(),
        started: Instant::now(),
        cursor_origin: None,
        snapshot_after,
        snapshots_taken: false,
        exit_after,
        global_origin: None,
    };
    event_loop.run_app(&mut app).context("running event loop")?;
    Ok(())
}

struct WindowState {
    window: Arc<Window>,
    surface: softbuffer::Surface<Arc<Window>, Arc<Window>>,
    /// The last frame shown, kept so the window can repaint on expose.
    last: Option<Frame>,
}

struct App {
    mode: Mode,
    config: Config,
    stations: Option<Arc<nosignal_core::Stations>>,
    lineup: Option<Arc<nosignal_core::Lineup>>,
    proxy: EventLoopProxy<FrameReady>,
    engine: Option<Engine>,
    windows: Vec<WindowState>,
    started: Instant,
    cursor_origin: Option<PhysicalPosition<f64>>,
    snapshot_after: Option<Duration>,
    snapshots_taken: bool,
    exit_after: Option<Duration>,
    global_origin: Option<(f64, f64)>,
}

impl App {
    fn exits_on_input(&self) -> bool {
        matches!(self.mode, Mode::Saver)
    }

    /// Whether monitor `i` runs the saver (the others stay black).
    fn monitor_enabled(&self, i: usize) -> bool {
        self.config.engine.enabled.get(i).copied().unwrap_or(true)
    }

    fn index_of(&self, id: WindowId) -> Option<usize> {
        self.windows.iter().position(|w| w.window.id() == id)
    }

    fn create_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let attrs: Vec<WindowAttributes> = match &self.mode {
            Mode::Saver => {
                let mut monitors: Vec<MonitorHandle> = event_loop.available_monitors().collect();
                monitors.sort_by_key(|m| (m.position().x, m.position().y));
                if monitors.is_empty() {
                    monitors.extend(event_loop.primary_monitor());
                }
                monitors
                    .iter()
                    .map(|m| {
                        let attrs = Window::default_attributes()
                            .with_title("NoSignal")
                            .with_decorations(false)
                            .with_position(m.position())
                            .with_inner_size(m.size())
                            .with_window_level(WindowLevel::AlwaysOnTop);
                        // On macOS the window is put into "simple" fullscreen
                        // after creation instead (no Spaces animation); winit
                        // ignores that when native fullscreen is already set.
                        if cfg!(target_os = "macos") {
                            attrs
                        } else {
                            attrs.with_fullscreen(Some(Fullscreen::Borderless(Some(m.clone()))))
                        }
                    })
                    .collect()
            }
            Mode::Test(n) => {
                let (w, h) = (480u32, 360u32);
                (0..*n)
                    .map(|i| {
                        Window::default_attributes()
                            .with_title(format!("NoSignal monitor {}", i + 1))
                            .with_inner_size(PhysicalSize::new(w, h))
                            .with_position(PhysicalPosition::new(
                                40 + (i as i32 % 3) * (w as i32 + 20),
                                60 + (i as i32 / 3) * (h as i32 + 60),
                            ))
                    })
                    .collect()
            }
            Mode::Window { width, height } => vec![
                Window::default_attributes()
                    .with_title("NoSignal")
                    .with_inner_size(PhysicalSize::new(*width, *height)),
            ],
            Mode::Preview(_) => vec![
                Window::default_attributes()
                    .with_title("NoSignal preview")
                    .with_decorations(false)
                    .with_visible(false),
            ],
            Mode::Dump { .. } | Mode::Record { .. } | Mode::Configure => Vec::new(),
        };

        for attrs in attrs {
            let window = Arc::new(event_loop.create_window(attrs).context("creating window")?);
            if let Mode::Preview(parent) = self.mode {
                present::embed_in_parent(&window, parent);
            }
            if self.exits_on_input() {
                window.set_cursor_visible(false);
                present::simple_fullscreen(&window);
            }
            if !matches!(self.mode, Mode::Preview(_)) {
                window.focus_window();
            }
            let context = softbuffer::Context::new(Arc::clone(&window))
                .map_err(|e| anyhow::anyhow!("softbuffer context: {e}"))?;
            let surface = softbuffer::Surface::new(&context, Arc::clone(&window))
                .map_err(|e| anyhow::anyhow!("softbuffer surface: {e}"))?;
            self.windows.push(WindowState {
                window,
                surface,
                last: None,
            });
        }
        Ok(())
    }

    fn start_engine(&mut self) {
        let (Some(stations), Some(lineup)) = (self.stations.take(), self.lineup.take()) else {
            return;
        };
        let proxy = self.proxy.clone();
        let engine = Engine::start(
            &self.config.engine,
            stations,
            lineup,
            self.windows.len(),
            move |i| {
                let _ = proxy.send_event(FrameReady(i));
            },
        );
        for (i, w) in self.windows.iter().enumerate() {
            if !self.monitor_enabled(i) {
                continue;
            }
            let size = w.window.inner_size();
            engine.send(
                i,
                Command::Resize {
                    width: size.width,
                    height: size.height,
                },
            );
        }
        self.engine = Some(engine);
    }

    fn present(&mut self, i: usize) {
        let Some(engine) = &self.engine else { return };
        let Some(win) = self.windows.get_mut(i) else {
            return;
        };
        if let Some(frame) = engine.take_frame(i)
            && let Some(old) = win.last.replace(frame)
        {
            engine.recycle(i, old.buf);
        }
        let size = win.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if let Err(e) = win.surface.resize(w, h) {
            error!(error = %e, "surface resize failed");
            return;
        }
        let mut buffer = match win.surface.buffer_mut() {
            Ok(b) => b,
            Err(e) => {
                error!(error = %e, "could not get the window buffer");
                return;
            }
        };
        let Some(frame) = &win.last else {
            // Nothing rendered (a monitor switched off in the settings, or
            // the first frame is still coming): plain black.
            buffer.fill(0);
            win.window.pre_present_notify();
            let _ = buffer.present();
            return;
        };
        if frame.width == size.width
            && frame.height == size.height
            && frame.buf.len() == buffer.len()
        {
            buffer.copy_from_slice(&frame.buf);
        } else {
            // Window size changed since this frame was rendered; show black
            // until the next frame at the new size arrives.
            buffer.fill(0);
        }
        win.window.pre_present_notify();
        if let Err(e) = buffer.present() {
            error!(error = %e, "present failed");
        }

        if let Some(after) = self.snapshot_after
            && !self.snapshots_taken
            && self.started.elapsed() >= after
        {
            self.snapshots_taken = true;
            self.snapshot();
        }
    }

    /// Save what every window currently shows to `nosignal-<n>.png`.
    fn snapshot(&self) {
        for (i, w) in self.windows.iter().enumerate() {
            let Some(frame) = &w.last else { continue };
            let path = format!("nosignal-{}.png", i + 1);
            let rgb: Vec<u8> = frame
                .buf
                .iter()
                .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
                .collect();
            match image::save_buffer(
                &path,
                &rgb,
                frame.width,
                frame.height,
                image::ColorType::Rgb8,
            ) {
                Ok(()) => info!(path, channel = frame.channel, "saved snapshot"),
                Err(e) => error!(path, error = %e, "could not save snapshot"),
            }
        }
    }

    fn step(&self, delta: i64) {
        if let Some(engine) = &self.engine {
            engine.step(delta);
        }
    }

    /// Poll the desktop-wide pointer position (every frame notification):
    /// true once it has moved a few pixels from where it was after start-up.
    fn mouse_moved_globally(&mut self) -> bool {
        let Some(pos) = present::global_mouse_position() else {
            return false;
        };
        if self.started.elapsed() < Duration::from_millis(500) {
            self.global_origin = Some(pos);
            return false;
        }
        match self.global_origin {
            None => {
                self.global_origin = Some(pos);
                false
            }
            Some(origin) => moved_far(origin, pos),
        }
    }

    fn input_seen(&self, event_loop: &ActiveEventLoop) {
        if self.exits_on_input() {
            event_loop.exit();
        }
    }
}

impl ApplicationHandler<FrameReady> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.windows.is_empty() {
            if let Err(e) = self.create_windows(event_loop) {
                error!(error = format_args!("{e:#}"), "could not create windows");
                event_loop.exit();
                return;
            }
            self.started = Instant::now();
            self.start_engine();
            if !self.exits_on_input() {
                let sizes: Vec<String> = self
                    .windows
                    .iter()
                    .map(|w| {
                        let s = w.window.inner_size();
                        format!("{}x{}", s.width, s.height)
                    })
                    .collect();
                info!(
                    windows = self.windows.len(),
                    sizes = sizes.join(", "),
                    "windows open; Space/arrows change channel, s saves a snapshot, Esc quits"
                );
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: FrameReady) {
        if let Some(after) = self.exit_after
            && self.started.elapsed() >= after
        {
            event_loop.exit();
            return;
        }
        if self.exits_on_input() && self.mouse_moved_globally() {
            event_loop.exit();
            return;
        }
        if let Some(w) = self.windows.get(event.0) {
            w.window.request_redraw();
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(i) = self.index_of(id) else { return };
        match event {
            WindowEvent::RedrawRequested => self.present(i),
            WindowEvent::Resized(size) => {
                if let Some(engine) = &self.engine
                    && self.monitor_enabled(i)
                {
                    engine.send(
                        i,
                        Command::Resize {
                            width: size.width,
                            height: size.height,
                        },
                    );
                }
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => event_loop.exit(),
            WindowEvent::Occluded(hidden) if !self.exits_on_input() => {
                info!(window = i + 1, hidden, "window occlusion changed");
            }
            WindowEvent::Focused(focused) if !self.exits_on_input() => {
                info!(window = i + 1, focused, "window focus changed");
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => {
                if self.exits_on_input() {
                    event_loop.exit();
                    return;
                }
                match logical_key {
                    Key::Named(NamedKey::Escape) => event_loop.exit(),
                    Key::Character(c) if c == "q" => event_loop.exit(),
                    Key::Character(c) if c == "s" => self.snapshot(),
                    Key::Named(
                        NamedKey::Space
                        | NamedKey::ArrowRight
                        | NamedKey::ArrowUp
                        | NamedKey::PageUp
                        | NamedKey::Enter
                        | NamedKey::Tab,
                    ) => self.step(1),
                    Key::Named(
                        NamedKey::Backspace
                        | NamedKey::ArrowLeft
                        | NamedKey::ArrowDown
                        | NamedKey::PageDown,
                    ) => self.step(-1),
                    _ => {}
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                ..
            } => {
                if self.exits_on_input() {
                    event_loop.exit();
                } else {
                    self.step(if button == MouseButton::Left { 1 } else { -1 });
                }
            }
            WindowEvent::MouseWheel { .. } | WindowEvent::Touch(_) => self.input_seen(event_loop),
            WindowEvent::CursorMoved { position, .. } => {
                if !self.exits_on_input() {
                    return;
                }
                // The first events after the windows appear are synthetic;
                // only a real movement of a few pixels counts.
                if self.started.elapsed() < Duration::from_millis(500) {
                    self.cursor_origin = Some(position);
                    return;
                }
                match self.cursor_origin {
                    None => self.cursor_origin = Some(position),
                    Some(origin) => {
                        if moved_far((origin.x, origin.y), (position.x, position.y)) {
                            event_loop.exit();
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _el: &ActiveEventLoop) {
        // Stop the threads before the windows go away.
        self.engine = None;
    }
}

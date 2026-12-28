//! The windowed modes on winit 0.30: full screen on every monitor (the
//! saver), `--test N` small windows, one window, or the Windows preview.
//! One GPU device and one drive serve every window: the primary display
//! is the middle screen with the chosen camera, its neighbours continue
//! the view to the left and right as a seamless panorama, any other
//! screen stays black.  Adapted from NoSignal's
//! `App` (MIT).

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use drivey_core::Schedule;
use drivey_core::camera::{Mount, Panorama, ScreenRole};
use winit::application::ApplicationHandler;
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window, WindowAttributes, WindowId, WindowLevel};

use crate::cli::Mode;
use crate::{present, priority};
use drivey_gpu::{DUMP_FORMAT, Frame, Gpu, Loaded, Loader, Renderer, Scene, render_to_rgba};

/// How long to wait before trying a hidden window again when nothing else
/// paces the drawing.
const HIDDEN_WAIT: Duration = Duration::from_millis(50);

/// What to run and how.
#[derive(Debug, Clone)]
pub struct Options {
    /// Saver, test windows, one window or the Windows preview.
    pub mode: Mode,
    /// Levels to rotate through (one = fixed).
    pub levels: Vec<String>,
    /// Minutes per level; `None` = never switch.
    pub period: Option<Duration>,
    /// Camera mount on the middle screen.
    pub mount: Mount,
    /// Quit after this long.
    pub exit_after: Option<Duration>,
    /// Save PNGs of every window after this long.
    pub snapshot_after: Option<Duration>,
    /// Seed for roads, cityscapes, clouds and the level order.
    pub seed: u64,
    /// Size of the single window.
    pub size: (u32, u32),
    /// Frames per second to aim for; 0 = every vsync.
    pub fps: u32,
    /// Which screens run it, left to right (see `Settings::monitors`).
    pub monitors: Vec<bool>,
}

impl Options {
    /// Which of `count` screens run it (`settings::screens_on`: the
    /// switches, the first when none of these is on); the roles and the
    /// windows both come from this one list, or a screen could get the
    /// middle role and no window ("2 and 3" ticked on one screen).
    fn screens_on(&self, count: usize) -> Vec<bool> {
        drivey_core::settings::screens_on(&self.monitors, count)
    }

    /// Roles for screens switched on as `on`, the primary being `primary`.
    fn roles(on: &[bool], primary: usize) -> Vec<ScreenRole> {
        ScreenRole::assign(on, primary)
    }
}

/// The level being driven, shared by every window.
struct Show {
    loaded: Loaded,
    scene: Scene,
    fade: f32,
}

/// The one drive all windows look at.
struct Drive {
    schedule: Schedule,
    show: Option<Show>,
    last_step: Instant,
    loads: u64,
    /// The next level, modelled on a thread while this one runs: Star
    /// Gate takes half a second, too long a freeze at the switch.
    preload: Option<Preload>,
}

/// A level being modelled in the background.
struct Preload {
    name: String,
    result: std::sync::mpsc::Receiver<Result<Loaded>>,
}

/// One window with its surface and its role.
struct Screen {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    renderer: Renderer,
    role: ScreenRole,
    /// Whether the last configure succeeded; an unconfigured surface
    /// is configured again before drawing, never drawn (wgpu panics).
    configured: bool,
}

/// A graphics API refused a window's surface: try the next one.
#[derive(Debug)]
struct SurfaceRefused(wgpu::Backend);

impl std::fmt::Display for SurfaceRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the {:?} backend refused the window's surface", self.0)
    }
}

impl std::error::Error for SurfaceRefused {}

/// The winit application.
pub struct App {
    options: Options,
    loader: Loader,
    instance: wgpu::Instance,
    gpu: Option<Gpu>,
    screens: Vec<Screen>,
    drive: Option<Drive>,
    started: Instant,
    frames: u64,
    /// Seconds spent per stage since the last report, for the debug log.
    timing: [f64; 4],
    cursor_origin: Option<(f64, f64)>,
    global_origin: Option<(f64, f64)>,
    /// The monitors the saver covers, as (x, y, width, height) in desktop
    /// pixels: the global mouse poll only counts movement on these, so
    /// a screen switched off in the settings stays usable (Windows).
    covered: Vec<(f64, f64, f64, f64)>,
    /// Times the GPU state was rebuilt after a lost device.
    recoveries: u32,
    /// Frames skipped for a surface validation error (logged sparingly).
    surface_errors: u64,
    /// Graphics APIs that refused a surface; not tried again.
    excluded: wgpu::Backends,
    /// Whether an ignored modifier key has been logged yet.
    modifier_logged: bool,
    /// Test hook: destroy the device at this time (`DRIVEY_LOSE_DEVICE_AFTER`).
    lose_device_after: Option<Duration>,
    snapshots_taken: bool,
    error: Option<anyhow::Error>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App")
            .field("options", &self.options)
            .field("screens", &self.screens.len())
            .finish()
    }
}

/// Whether `key` is a modifier on its own (Alt, AltGr, Ctrl, Shift, the
/// Windows or Command key, Fn): those do not end the saver.  Utilities
/// that hook a modifier (layout switchers on Right Alt, overlays on Alt)
/// report it as pressed, again and again, with nobody at the keyboard,
/// which would end the saver right after it starts.  Any other key, a
/// click or a movement still ends it.
fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Control
                | NamedKey::Shift
                | NamedKey::Super
                | NamedKey::Meta
                | NamedKey::Hyper
                | NamedKey::Fn
                | NamedKey::FnLock
                | NamedKey::Symbol
        )
    )
}

/// How far the pointer must move to end the saver, in logical pixels
/// (times the display scale for physical ones).  Windows' own classic
/// threshold was 50; 10 physical pixels proved too eager on touchpads,
/// where a tap or a resting finger moves the cursor.
const MOVE_THRESHOLD: f64 = 30.0;

/// Whether the pointer has moved more than `threshold` physical pixels: a
/// real movement, not the jitter of a mouse on a desk.
fn moved_far(origin: (f64, f64), pos: (f64, f64), threshold: f64) -> bool {
    let (dx, dy) = (pos.0 - origin.0, pos.1 - origin.1);
    dx * dx + dy * dy > threshold * threshold
}

/// The sim steps at most this often, whichever window asks first.
const MIN_STEP: Duration = Duration::from_millis(4);

/// Input in the first moments after the windows appear is the host's
/// (synthetic key states, a stray Alt from the control panel's Preview
/// button, the click that launched us), not the user's.
const INPUT_GRACE: Duration = Duration::from_millis(1000);

impl App {
    fn exits_on_input(&self) -> bool {
        self.options.mode == Mode::Saver
    }

    /// How the screens share the view when more than one shows the drive
    /// (then the views are level and turned to meet at the edges), from
    /// the shapes of the middle screen and its neighbours.
    fn panorama(&self) -> Option<Panorama> {
        let showing = self
            .screens
            .iter()
            .filter(|s| s.role != ScreenRole::Blank)
            .count();
        let aspect = |role: ScreenRole| {
            self.screens
                .iter()
                .find(|s| s.role == role)
                .map(|s| f64::from(s.config.width) / f64::from(s.config.height.max(1)))
        };
        (showing > 1).then(|| {
            Panorama::new(
                aspect(ScreenRole::Left),
                aspect(ScreenRole::Middle).unwrap_or(16.0 / 9.0),
                aspect(ScreenRole::Right),
            )
        })
    }

    fn index_of(&self, id: WindowId) -> Option<usize> {
        self.screens.iter().position(|s| s.window.id() == id)
    }

    /// Window attributes and screen roles for the mode.
    fn window_plan(&self, event_loop: &ActiveEventLoop) -> Vec<(WindowAttributes, ScreenRole)> {
        match &self.options.mode {
            Mode::Saver => {
                let mut monitors: Vec<MonitorHandle> = event_loop.available_monitors().collect();
                monitors.sort_by_key(|m| (m.position().x, m.position().y));
                if monitors.is_empty() {
                    monitors.extend(event_loop.primary_monitor());
                }
                let primary = event_loop
                    .primary_monitor()
                    .and_then(|p| monitors.iter().position(|m| m.position() == p.position()))
                    .unwrap_or(0);
                let on = self.options.screens_on(monitors.len());
                let roles = Options::roles(&on, primary);
                tracing::info!(screens = monitors.len(), primary, ?roles, "screens");
                // A screen switched off gets no window at all: the desktop
                // stays visible and usable there.  Screens that are on but
                // have no view in
                // the panorama are still covered, in black.
                monitors
                    .iter()
                    .zip(roles)
                    .enumerate()
                    .filter(|(i, _)| on[*i])
                    .map(|(_, (m, role))| {
                        let attrs = Window::default_attributes()
                            .with_title("Drivey")
                            .with_decorations(false)
                            .with_visible(false)
                            .with_position(m.position())
                            .with_inner_size(m.size())
                            .with_window_level(WindowLevel::AlwaysOnTop);
                        // On macOS the window goes into "simple" fullscreen
                        // after creation instead (no Spaces animation).
                        let attrs = if cfg!(target_os = "macos") {
                            attrs
                        } else {
                            attrs.with_fullscreen(Some(Fullscreen::Borderless(Some(m.clone()))))
                        };
                        (attrs, role)
                    })
                    .collect()
            }
            Mode::Test(n) => {
                let (w, h) = (480u32, 300u32);
                let on = self.options.screens_on(*n);
                let roles = Options::roles(&on, *n / 2);
                (0..*n)
                    .zip(roles)
                    .filter(|(i, _)| on[*i])
                    .map(|(i, role)| {
                        let attrs = Window::default_attributes()
                            .with_visible(false)
                            .with_title(format!("Drivey monitor {}", i + 1))
                            .with_inner_size(PhysicalSize::new(w, h))
                            .with_position(PhysicalPosition::new(
                                40 + (i as i32 % 3) * (w as i32 + 20),
                                60 + (i as i32 / 3) * (h as i32 + 60),
                            ));
                        (attrs, role)
                    })
                    .collect()
            }
            Mode::Window => vec![(
                Window::default_attributes()
                    .with_visible(false)
                    .with_title("Drivey")
                    .with_inner_size(PhysicalSize::new(self.options.size.0, self.options.size.1)),
                ScreenRole::Middle,
            )],
            Mode::Preview(_) => vec![(
                Window::default_attributes()
                    .with_title("Drivey preview")
                    .with_decorations(false)
                    .with_visible(false),
                ScreenRole::Middle,
            )],
            Mode::Dump { .. } | Mode::Configure { .. } => Vec::new(),
        }
    }

    fn create_windows(&mut self, event_loop: &ActiveEventLoop) -> Result<()> {
        let plan = self.window_plan(event_loop);
        let mut windows = Vec::with_capacity(plan.len());
        for (attrs, role) in plan {
            if self.exits_on_input()
                && let (Some(pos), Some(size)) = (attrs.position, attrs.inner_size)
            {
                let pos = pos.to_physical::<f64>(1.0);
                let size = size.to_physical::<f64>(1.0);
                self.covered.push((pos.x, pos.y, size.width, size.height));
            }
            let window = Arc::new(event_loop.create_window(attrs).context("creating window")?);
            present::black_background(&window);
            if let Mode::Preview(parent) = self.options.mode {
                present::embed_in_parent(&window, parent);
            }
            if self.exits_on_input() {
                window.set_cursor_visible(false);
            }
            windows.push((window, role));
        }
        self.attach_all(windows)?;
        let schedule = Schedule::new(
            self.options.levels.clone(),
            self.options.period,
            self.started.elapsed(),
            self.options.seed,
        );
        let first = schedule.level().to_string();
        self.drive = Some(Drive {
            schedule,
            show: None,
            last_step: Instant::now(),
            loads: 0,
            preload: None,
        });
        self.load_show(&first)?;
        self.reveal(event_loop);
        Ok(())
    }

    /// Show the windows, which stayed hidden while the GPU opened and the
    /// level loaded (half a second on Windows, during which the screen
    /// showed an unpainted window, black with a white patch), and draw
    /// the first frame straight away, before the event loop runs again.
    /// Drawing into a hidden window is avoided: some Vulkan drivers stall
    /// on it.
    fn reveal(&mut self, event_loop: &ActiveEventLoop) {
        let preview = matches!(self.options.mode, Mode::Preview(_));
        for screen in &self.screens {
            if !preview {
                screen.window.set_visible(true);
            }
            if self.exits_on_input() {
                present::simple_fullscreen(&screen.window);
            }
            if !preview {
                screen.window.focus_window();
            }
        }
        for i in 0..self.screens.len() {
            self.redraw(event_loop, i);
        }
        for screen in &self.screens {
            screen.window.request_redraw();
        }
    }

    /// Open the GPU and give every window a surface and a renderer.  When
    /// a graphics API refuses a window's surface (DirectX 12 did, on a
    /// full-screen window), start over without that API.
    fn attach_all(&mut self, windows: Vec<(Arc<Window>, ScreenRole)>) -> Result<()> {
        loop {
            self.screens.clear();
            self.gpu = None;
            let attached = windows
                .iter()
                .enumerate()
                .try_for_each(|(i, (window, role))| self.add_screen(Arc::clone(window), *role, i));
            match attached {
                Ok(()) => return Ok(()),
                Err(e) => match e.downcast_ref::<SurfaceRefused>() {
                    Some(SurfaceRefused(backend)) => {
                        tracing::warn!(?backend, "trying the next graphics API");
                        self.excluded |= wgpu::Backends::from(*backend);
                    }
                    None => return Err(e),
                },
            }
        }
    }

    /// Give `window` a surface and a renderer on the GPU (opening the GPU
    /// with the first window) and add it to the screens.
    fn add_screen(&mut self, window: Arc<Window>, role: ScreenRole, i: usize) -> Result<()> {
        let surface = self
            .instance
            .create_surface(Arc::clone(&window))
            .context("creating the surface")?;
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new(&self.instance, Some(&surface), self.excluded)?);
        }
        let gpu = self.gpu.as_ref().context("no GPU")?;
        let size = window.inner_size();
        let caps = surface.get_capabilities(&gpu.adapter);
        // Like WebGL: shader values go to the screen unchanged, so prefer
        // a format without the sRGB tag.
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .context("surface has no formats")?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .context("surface is not supported by the adapter")?;
        config.format = format;
        config.view_formats = vec![];
        // Vsync, as on every backend: DirectX 12 offered Mailbox first.
        config.present_mode = wgpu::PresentMode::AutoVsync;
        if let Err(e) = gpu.configure_surface(&surface, &config) {
            tracing::error!(window = i + 1, backend = ?gpu.backend(), error = format_args!("{e:#}"), "surface refused");
            return Err(SurfaceRefused(gpu.backend()).into());
        }
        tracing::info!(
            window = i + 1,
            ?role,
            ?format,
            present = ?config.present_mode,
            width = config.width,
            height = config.height,
            "surface"
        );
        let renderer = Renderer::new(gpu, format, config.width, config.height);
        self.screens.push(Screen {
            window,
            surface,
            config,
            renderer,
            role,
            configured: true,
        });
        Ok(())
    }

    /// After the driver lost the device (a driver reset, a GPU switch on
    /// a hybrid laptop): open the GPU again, give every window a new
    /// surface and renderer, and upload the level again.  The windows,
    /// the drive and the car carry on.
    fn recover_gpu(&mut self) -> Result<()> {
        tracing::warn!(recoveries = self.recoveries, "rebuilding the GPU state");
        let windows: Vec<(Arc<Window>, ScreenRole)> =
            self.screens.drain(..).map(|s| (s.window, s.role)).collect();
        self.attach_all(windows)?;
        let gpu = self.gpu.as_ref().context("no GPU")?;
        if let Some(show) = self.drive.as_mut().and_then(|d| d.show.as_mut()) {
            show.scene = Scene::new(
                gpu,
                &show.loaded.level,
                &show.loaded.models,
                &show.loaded.car_models,
            );
        }
        tracing::info!("GPU state rebuilt");
        Ok(())
    }

    /// Load `name`, replacing what every window shows.
    fn load_show(&mut self, name: &str) -> Result<()> {
        let gpu = self.gpu.as_ref().context("no GPU")?;
        let drive = self.drive.as_mut().context("no drive")?;
        let loaded = match drive.preload.take() {
            Some(preload) if preload.name == name => {
                let started = Instant::now();
                let loaded = preload
                    .result
                    .recv()
                    .context("the preloading thread died")??;
                tracing::debug!(
                    level = name,
                    waited_ms = started.elapsed().as_millis(),
                    "took the preloaded level"
                );
                loaded
            }
            _ => {
                let seed = self.options.seed.wrapping_add(drive.loads);
                drive.loads += 1;
                self.loader.load(name, seed)?
            }
        };
        let scene = Scene::new(gpu, &loaded.level, &loaded.models, &loaded.car_models);
        drive.show = Some(Show {
            loaded,
            scene,
            fade: 1.0,
        });
        self.preload();
        Ok(())
    }

    /// Start modelling the level after this one on a thread.
    fn preload(&mut self) {
        let Some(drive) = self.drive.as_mut() else {
            return;
        };
        let Some(name) = drive.schedule.upcoming() else {
            return;
        };
        let name = name.to_string();
        let seed = self.options.seed.wrapping_add(drive.loads);
        drive.loads += 1;
        let loader = self.loader.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let spawned = std::thread::Builder::new()
            .name("drivey-preload".into())
            .spawn({
                let name = name.clone();
                move || {
                    let _ = tx.send(loader.load(&name, seed));
                }
            });
        match spawned {
            Ok(_) => drive.preload = Some(Preload { name, result: rx }),
            Err(e) => tracing::warn!(error = %e, "no preloading thread; levels load at the switch"),
        }
    }

    /// Advance the rotation and the car (once per frame set, whichever
    /// window redraws first).
    fn advance(&mut self) {
        let now = self.started.elapsed();
        let Some(drive) = self.drive.as_mut() else {
            return;
        };
        let (showing, changed) = drive.schedule.tick(now);
        let retry = drive.show.is_none() && self.frames.is_multiple_of(600);
        if (changed || retry)
            && let Err(e) = self.load_show(&showing.level)
        {
            tracing::error!(level = %showing.level, error = format_args!("{e:#}"), "could not load level");
        }
        let Some(drive) = self.drive.as_mut() else {
            return;
        };
        let Some(show) = drive.show.as_mut() else {
            return;
        };
        show.fade = showing.fade;
        let elapsed = drive.last_step.elapsed();
        if elapsed >= MIN_STEP {
            drive.last_step = Instant::now();
            show.loaded.step(elapsed.as_secs_f64());
        }
    }

    /// Poll the desktop-wide pointer position: true once it has moved a
    /// few pixels from where it was after start-up.
    fn mouse_moved_globally(&mut self) -> bool {
        // A failed read (another desktop, say) is no sample, not a jump.
        let Some(pos) = present::global_mouse_position() else {
            return false;
        };
        if self.started.elapsed() < INPUT_GRACE {
            self.global_origin = Some(pos);
            return false;
        }
        // On a screen the saver leaves uncovered the mouse is the user's
        // to use; only its arrival on a covered screen counts, from there.
        if cfg!(windows)
            && !self.covered.is_empty()
            && !self
                .covered
                .iter()
                .any(|&(x, y, w, h)| pos.0 >= x && pos.0 < x + w && pos.1 >= y && pos.1 < y + h)
        {
            self.global_origin = Some(pos);
            return false;
        }
        match self.global_origin {
            None => {
                self.global_origin = Some(pos);
                false
            }
            Some(origin) => {
                let threshold = self.move_threshold();
                let far = moved_far(origin, pos, threshold);
                if far {
                    tracing::info!(
                        detector = "cursor poll",
                        dx = pos.0 - origin.0,
                        dy = pos.1 - origin.1,
                        threshold,
                        elapsed_s = self.started.elapsed().as_secs_f64(),
                        "pointer moved"
                    );
                }
                far
            }
        }
    }

    /// [`MOVE_THRESHOLD`] in physical pixels, at the first screen's scale.
    fn move_threshold(&self) -> f64 {
        let scale = self
            .screens
            .first()
            .map_or(1.0, |s| s.window.scale_factor());
        MOVE_THRESHOLD * scale
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop, i: usize) {
        // `DRIVEY_LOSE_DEVICE_AFTER=S`: destroy the device after S seconds,
        // to try the recovery below without a misbehaving driver.
        if let Some(after) = self.lose_device_after
            && self.started.elapsed() >= after
            && let Some(gpu) = &self.gpu
        {
            self.lose_device_after = None;
            tracing::warn!("destroying the GPU device on purpose");
            gpu.device.destroy();
        }
        if self.gpu.as_ref().is_some_and(Gpu::is_lost) {
            // A few rebuilds, then give up: a driver that keeps dropping the
            // device will not do better on the tenth try.
            const MAX_RECOVERIES: u32 = 3;
            let result = if self.recoveries < MAX_RECOVERIES {
                self.recoveries += 1;
                self.recover_gpu()
            } else {
                Err(anyhow::anyhow!(
                    "the GPU device was lost {MAX_RECOVERIES} times"
                ))
            };
            if let Err(e) = result {
                tracing::error!(
                    error = format_args!("{e:#}"),
                    "giving up on the GPU, exiting"
                );
                event_loop.exit();
            }
            return;
        }
        if let Some(limit) = self.options.exit_after
            && self.started.elapsed() >= limit
        {
            tracing::info!(frames = self.frames, "time is up, exiting");
            event_loop.exit();
            return;
        }
        if let Mode::Preview(parent) = self.options.mode
            && !present::parent_alive(parent)
        {
            tracing::info!("the host's preview window is gone, exiting");
            event_loop.exit();
            return;
        }
        if self.exits_on_input() && self.mouse_moved_globally() {
            tracing::info!("mouse moved, exiting");
            event_loop.exit();
            return;
        }
        let t0 = Instant::now();
        self.advance();
        let t1 = Instant::now();

        let middle = self.options.mount;
        let panorama = self.panorama();
        let Some(gpu) = &self.gpu else { return };
        let Some(screen) = self.screens.get_mut(i) else {
            return;
        };
        if !screen.configured {
            if let Err(e) = gpu.configure_surface(&screen.surface, &screen.config) {
                tracing::debug!(
                    window = i + 1,
                    error = format_args!("{e:#}"),
                    "still unconfigured"
                );
                return;
            }
            screen.configured = true;
        }
        let frame = match screen.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t)
            | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
            wgpu::CurrentSurfaceTexture::Outdated => {
                screen.configured = gpu
                    .configure_surface(&screen.surface, &screen.config)
                    .is_ok();
                screen.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                // A lost surface needs creating again, not just configuring.
                tracing::warn!(window = i + 1, "surface lost, creating it again");
                match self.instance.create_surface(Arc::clone(&screen.window)) {
                    Ok(surface) => {
                        screen.configured = gpu.configure_surface(&surface, &screen.config).is_ok();
                        screen.surface = surface;
                    }
                    Err(e) => tracing::error!(error = %e, "could not create the surface again"),
                }
                screen.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                // A hidden window answers at once, so asking again without a
                // wait would keep a core busy.  With a frame rate the next
                // tick asks.
                if self.options.fps == 0 {
                    std::thread::sleep(HIDDEN_WAIT);
                    screen.window.request_redraw();
                }
                return;
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                self.surface_errors += 1;
                if self.surface_errors <= 10 || self.surface_errors.is_multiple_of(1000) {
                    tracing::error!(
                        window = i + 1,
                        count = self.surface_errors,
                        "surface validation error, frame skipped"
                    );
                }
                return;
            }
        };
        let t2 = Instant::now();
        let target = frame.texture.create_view(&Default::default());
        let show = self.drive.as_ref().and_then(|d| d.show.as_ref());
        match (show, screen.role.view(middle, panorama.as_ref())) {
            (Some(show), Some(view)) => {
                let cars = show.loaded.car_instances(&view);
                let frame = Frame {
                    pose: show.loaded.pose(),
                    view,
                    fade: show.fade,
                    time: self.started.elapsed().as_secs_f32(),
                    cars: &cars,
                    dashboard: show.loaded.dashboard_matrices(&view),
                    cockpit: show.loaded.cockpit_visible(&view),
                    look: show.loaded.look,
                    weather: show.loaded.weather.as_ref(),
                    smoke: show.loaded.smoke(),
                    lamps: show.loaded.lamps(),
                };
                screen.renderer.render(gpu, &show.scene, &frame, &target);
            }
            _ => screen.renderer.clear(gpu, &target),
        }
        let t3 = Instant::now();
        screen.window.pre_present_notify();
        gpu.queue.present(frame);
        if self.options.fps == 0 {
            screen.window.request_redraw();
        }
        let t4 = Instant::now();
        for (slot, (a, b)) in self
            .timing
            .iter_mut()
            .zip([(t0, t1), (t1, t2), (t2, t3), (t3, t4)])
        {
            *slot += b.duration_since(a).as_secs_f64();
        }

        self.frames += 1;
        if self.frames.is_multiple_of(600) {
            let now = self.started.elapsed();
            let fps = self.frames as f64 / self.screens.len().max(1) as f64 / now.as_secs_f64();
            let level = self.drive.as_ref().map_or("-", |d| d.schedule.level());
            let per = |t: f64| format!("{:.2}", t * 1000.0 / 600.0);
            tracing::debug!(
                frames = self.frames,
                fps = format_args!("{fps:.1}"),
                level,
                sim_ms = per(self.timing[0]),
                acquire_ms = per(self.timing[1]),
                render_ms = per(self.timing[2]),
                present_ms = per(self.timing[3]),
                "running"
            );
            self.timing = [0.0; 4];
        }
        if let Some(after) = self.options.snapshot_after
            && !self.snapshots_taken
            && self.started.elapsed() >= after
        {
            self.snapshots_taken = true;
            self.snapshot();
        }
    }

    /// Save what every window currently shows to `drivey-<n>.png`.
    fn snapshot(&self) {
        let Some(gpu) = &self.gpu else { return };
        let Some(show) = self.drive.as_ref().and_then(|d| d.show.as_ref()) else {
            return;
        };
        let panorama = self.panorama();
        for (i, screen) in self.screens.iter().enumerate() {
            let (w, h) = (screen.config.width, screen.config.height);
            let Some(view) = screen.role.view(self.options.mount, panorama.as_ref()) else {
                continue;
            };
            let path = format!("drivey-{}.png", i + 1);
            let mut renderer = Renderer::new(gpu, DUMP_FORMAT, w, h);
            let cars = show.loaded.car_instances(&view);
            let frame = Frame {
                pose: show.loaded.pose(),
                view,
                fade: show.fade,
                time: self.started.elapsed().as_secs_f32(),
                cars: &cars,
                dashboard: show.loaded.dashboard_matrices(&view),
                cockpit: show.loaded.cockpit_visible(&view),
                look: show.loaded.look,
                weather: show.loaded.weather.as_ref(),
                smoke: show.loaded.smoke(),
                lamps: show.loaded.lamps(),
            };
            let result = render_to_rgba(gpu, &mut renderer, &show.scene, &frame)
                .and_then(|rgba| drivey_gpu::write_png(std::path::Path::new(&path), &rgba, w, h));
            match result {
                Ok(()) => {
                    tracing::info!(path, ?view, level = %show.loaded.level.name, "saved snapshot")
                }
                Err(e) => tracing::error!(
                    path,
                    error = format_args!("{e:#}"),
                    "could not save snapshot"
                ),
            }
        }
    }

    fn skip_level(&mut self) {
        let now = self.started.elapsed();
        if let Some(drive) = self.drive.as_mut() {
            drive.schedule.skip(now);
        }
    }
}

impl App {}

/// A frame is due (sent by the pacing thread).
#[derive(Debug, Clone, Copy)]
struct Tick;

impl ApplicationHandler<Tick> for App {
    /// With a frame rate set, a thread ticks at that rate and every
    /// screen is drawn on each tick (the present's own vsync wait counts
    /// against the period).  winit's timed wake-ups were far too coarse
    /// on macOS (9 frames a second asked for 30), and skipping vsync
    /// redraws spins, so the thread it is.
    fn user_event(&mut self, event_loop: &ActiveEventLoop, _tick: Tick) {
        for i in 0..self.screens.len() {
            self.redraw(event_loop, i);
        }
    }

    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if !self.screens.is_empty() {
            return;
        }
        if let Err(e) = self.create_windows(event_loop) {
            self.error = Some(e);
            event_loop.exit();
            return;
        }
        // The grace period and the clock start once the windows exist;
        // creating them and opening the GPU can take most of a second.
        self.started = Instant::now();
        if !self.exits_on_input() {
            tracing::info!(
                windows = self.screens.len(),
                "windows open; Space or n changes level (when random), s saves a snapshot, Esc quits"
            );
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(i) = self.index_of(id) else { return };
        match event {
            WindowEvent::RedrawRequested => self.redraw(event_loop, i),
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                tracing::info!(window = i + 1, scale_factor, "display scale changed");
            }
            WindowEvent::Resized(size) => {
                if let Some(gpu) = &self.gpu
                    && size.width > 0
                    && size.height > 0
                {
                    let Some(screen) = self.screens.get_mut(i) else {
                        return;
                    };
                    screen.config.width = size.width;
                    screen.config.height = size.height;
                    screen.configured = match gpu.configure_surface(&screen.surface, &screen.config)
                    {
                        Ok(()) => true,
                        Err(e) => {
                            tracing::error!(
                                window = i + 1,
                                error = format_args!("{e:#}"),
                                "surface not configured after a resize"
                            );
                            false
                        }
                    };
                    screen.renderer.resize(gpu, size.width, size.height);
                    screen.window.request_redraw();
                }
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => event_loop.exit(),
            WindowEvent::Occluded(hidden) => {
                tracing::info!(window = i + 1, hidden, "window occlusion changed");
            }
            WindowEvent::Focused(focused) => {
                tracing::info!(window = i + 1, focused, "window focus changed");
            }
            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        logical_key,
                        physical_key,
                        location,
                        repeat,
                        state: ElementState::Pressed,
                        ..
                    },
                is_synthetic,
                ..
            } => {
                if self.exits_on_input() {
                    // Windows reports keys already down when the window gains
                    // focus (the Enter that pressed the host's Preview button);
                    // those, anything in the first moments, and the auto-repeat
                    // of a key held since before, do not count.
                    if is_synthetic || repeat || self.started.elapsed() < INPUT_GRACE {
                        tracing::debug!(is_synthetic, repeat, ?logical_key, "ignoring key");
                        return;
                    }
                    if is_modifier(&logical_key) {
                        // Once in the log, for diagnosis; then quietly.
                        if !self.modifier_logged {
                            self.modifier_logged = true;
                            tracing::info!(
                                ?logical_key,
                                ?physical_key,
                                ?location,
                                "modifier key alone, ignored"
                            );
                        }
                        return;
                    }
                    tracing::info!(
                        ?logical_key,
                        ?physical_key,
                        ?location,
                        elapsed_s = self.started.elapsed().as_secs_f64(),
                        "key pressed, exiting"
                    );
                    event_loop.exit();
                    return;
                }
                match logical_key {
                    Key::Named(NamedKey::Escape) => event_loop.exit(),
                    Key::Character(c) if c == "q" => event_loop.exit(),
                    Key::Character(c) if c == "s" => self.snapshot(),
                    Key::Character(c) if c == "n" => self.skip_level(),
                    Key::Named(NamedKey::Space | NamedKey::ArrowRight | NamedKey::Enter) => {
                        self.skip_level();
                    }
                    _ => {}
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button,
                device_id,
            } => {
                if self.exits_on_input() && self.started.elapsed() >= INPUT_GRACE {
                    tracing::info!(?button, ?device_id, "mouse button, exiting");
                    event_loop.exit();
                }
            }
            WindowEvent::MouseWheel {
                delta, device_id, ..
            } => {
                if self.exits_on_input() && self.started.elapsed() >= INPUT_GRACE {
                    tracing::info!(?delta, ?device_id, "mouse wheel, exiting");
                    event_loop.exit();
                }
            }
            // Only a touch that begins: a pen hovering over a convertible's
            // screen reports moves, and those are not a user's touch.
            WindowEvent::Touch(touch) => {
                if self.exits_on_input()
                    && touch.phase == winit::event::TouchPhase::Started
                    && self.started.elapsed() >= INPUT_GRACE
                {
                    tracing::info!(device_id = ?touch.device_id, "touch, exiting");
                    event_loop.exit();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if !self.exits_on_input() {
                    return;
                }
                // The first events after the windows appear are synthetic;
                // only a real movement of a few pixels counts.
                let pos = (position.x, position.y);
                if self.started.elapsed() < INPUT_GRACE {
                    self.cursor_origin = Some(pos);
                    return;
                }
                match self.cursor_origin {
                    None => self.cursor_origin = Some(pos),
                    Some(origin) => {
                        let threshold = self.move_threshold();
                        if moved_far(origin, pos, threshold) {
                            tracing::info!(
                                detector = "window event",
                                dx = pos.0 - origin.0,
                                dy = pos.1 - origin.1,
                                threshold,
                                elapsed_s = self.started.elapsed().as_secs_f64(),
                                "mouse moved, exiting"
                            );
                            event_loop.exit();
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// Open the windows and run until the mode's exit condition.
pub fn run(options: Options, loader: Loader) -> Result<()> {
    priority::lower_process_priority();
    priority::lower_thread_priority();
    let event_loop = EventLoop::<Tick>::with_user_event()
        .build()
        .context("creating the event loop")?;
    event_loop.set_control_flow(ControlFlow::Wait);
    if options.fps > 0 {
        // The pacing thread; it ends when the loop is gone and the send
        // fails.
        let proxy = event_loop.create_proxy();
        let period = Duration::from_secs_f64(1.0 / f64::from(options.fps));
        std::thread::Builder::new()
            .name("drivey-pace".into())
            .spawn(move || {
                let mut next = Instant::now();
                loop {
                    next += period;
                    let now = Instant::now();
                    if next > now {
                        std::thread::sleep(next - now);
                    } else {
                        // Behind: keep the rhythm from now rather than catch up.
                        next = now;
                    }
                    if proxy.send_event(Tick).is_err() {
                        break;
                    }
                }
            })
            .context("starting the pacing thread")?;
    }
    let instance = drivey_gpu::instance();
    let mut app = App {
        options,
        loader,
        instance,
        gpu: None,
        screens: Vec::new(),
        drive: None,
        started: Instant::now(),
        frames: 0,
        timing: [0.0; 4],
        cursor_origin: None,
        global_origin: None,
        covered: Vec::new(),
        recoveries: 0,
        surface_errors: 0,
        excluded: wgpu::Backends::empty(),
        modifier_logged: false,
        lose_device_after: std::env::var("DRIVEY_LOSE_DEVICE_AFTER")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map(Duration::from_secs_f64),
        snapshots_taken: false,
        error: None,
    };
    event_loop.run_app(&mut app).context("event loop")?;
    match app.error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modifiers_alone_do_not_count() {
        for key in [
            NamedKey::Alt,
            NamedKey::AltGraph,
            NamedKey::Control,
            NamedKey::Shift,
            NamedKey::Super,
        ] {
            assert!(is_modifier(&Key::Named(key)), "{key:?}");
        }
        for key in [
            NamedKey::Escape,
            NamedKey::Space,
            NamedKey::Enter,
            NamedKey::CapsLock,
        ] {
            assert!(!is_modifier(&Key::Named(key)), "{key:?}");
        }
        assert!(!is_modifier(&Key::Character("a".into())));
    }

    #[test]
    fn threshold_is_a_radius() {
        assert!(!moved_far((0.0, 0.0), (20.0, 20.0), 30.0));
        assert!(moved_far((0.0, 0.0), (25.0, 25.0), 30.0));
    }
}

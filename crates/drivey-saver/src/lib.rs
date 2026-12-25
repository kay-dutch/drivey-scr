//! Drivey as a macOS screen saver: a `ScreenSaverView` subclass that
//! legacyScreenSaver loads from `Drivey.saver`.  Adapted from NoSignal's
//! saver view (MIT; portions copyright (c) 2026 kay-dutch).
//!
//! macOS creates one view per screen in the same process.  They share one
//! wgpu device and one drive: the primary display is the middle screen
//! with the chosen camera, the screens left and right of it continue the
//! view sideways as a seamless panorama, any other screen stays black (the preview in System
//! Settings is a middle screen of its own).  Frames are rendered offscreen with wgpu from the host's animation timer
//! and drawn in `drawRect:` through an `NSBitmapImageRep`, the way NoSignal
//! does: a `CAMetalLayer` on the view showed nothing under
//! legacyScreenSaver, whose window is composited elsewhere, while a view
//! that draws pixels works.  Logs go to stderr, to the unified log (NSLog)
//! and to `$HOME/Library/Logs/Drivey/saver.log` in the host's sandbox
//! container.

#![cfg(target_os = "macos")]

mod surface;

use std::cell::{Cell, RefCell};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use drivey_core::camera::{Mount, Panorama, ScreenRole};
use drivey_core::car::DrivingSide;
use drivey_core::settings::{DEFAULT_LEVEL, LOOK_NAMES, LOOKS, RANDOM};
use drivey_core::{Schedule, Settings, levels};
use drivey_gpu::{DUMP_FORMAT, Frame, Gpu, Loaded, Loader, Offscreen, Renderer, Scene};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageRep, NSButton, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSDeviceRGBColorSpace, NSFont, NSPanel, NSPopUpButton, NSScreen,
    NSTextAlignment, NSTextField, NSView, NSWindow, NSWindowOcclusionState, NSWindowStyleMask,
    NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSDistributedNotificationCenter, NSNotification, NSNumber, NSObject,
    NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimeInterval, NSURL,
};
use objc2_screen_saver::ScreenSaverView;

/// One instance and device for every view in the process.
static INSTANCE: OnceLock<wgpu::Instance> = OnceLock::new();
static GPU: Mutex<Option<Arc<Gpu>>> = Mutex::new(None);

fn instance() -> &'static wgpu::Instance {
    INSTANCE.get_or_init(|| {
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env())
    })
}

/// The shared device.
fn gpu() -> Result<Arc<Gpu>> {
    let mut guard = GPU
        .lock()
        .map_err(|_| anyhow::anyhow!("GPU lock poisoned"))?;
    if let Some(gpu) = &*guard {
        return Ok(Arc::clone(gpu));
    }
    let gpu = Arc::new(Gpu::new(instance(), None, wgpu::Backends::empty())?);
    *guard = Some(Arc::clone(&gpu));
    Ok(gpu)
}

/// The screens left to right, as the settings count them.
fn screens_left_to_right(mtm: MainThreadMarker) -> Vec<Retained<NSScreen>> {
    let mut screens: Vec<Retained<NSScreen>> = NSScreen::screens(mtm).iter().collect();
    screens.sort_by(|a, b| {
        let (fa, fb) = (a.frame(), b.frame());
        fa.origin
            .x
            .total_cmp(&fb.origin.x)
            .then(fa.origin.y.total_cmp(&fb.origin.y))
    });
    screens
}

/// The roles of every screen, left to right, under the saved monitor
/// switches, and the position of `view`'s screen among them; `None`
/// when the view has no screen yet.  The primary display (origin 0,0)
/// is the middle when it is on.
fn screen_roles(view: &NSView, mtm: MainThreadMarker) -> Option<(Vec<ScreenRole>, usize)> {
    let screen = view.window().and_then(|w| w.screen())?;
    let origin = screen.frame().origin;
    let screens = screens_left_to_right(mtm);
    let primary = screens
        .iter()
        .position(|s| s.frame().origin.x == 0.0 && s.frame().origin.y == 0.0)
        .unwrap_or(0);
    let mine = screens
        .iter()
        .position(|s| s.frame().origin == origin)
        .unwrap_or(0);
    let settings = Settings::load();
    let on = settings.screens_on(screens.len());
    Some((ScreenRole::assign(&on, primary), mine))
}

/// How the screens share the view when more than one shows the drive,
/// from the shapes of the middle screen and its neighbours (see
/// [`Panorama`]); `None` with one screen.
fn panorama(mtm: MainThreadMarker) -> Option<Panorama> {
    let screens = screens_left_to_right(mtm);
    let primary = screens
        .iter()
        .position(|s| s.frame().origin.x == 0.0 && s.frame().origin.y == 0.0)
        .unwrap_or(0);
    let settings = Settings::load();
    let on = settings.screens_on(screens.len());
    let roles = ScreenRole::assign(&on, primary);
    let aspect = |role: ScreenRole| {
        roles.iter().position(|&r| r == role).map(|i| {
            let size = screens[i].frame().size;
            size.width / size.height.max(1.0)
        })
    };
    let showing = roles.iter().filter(|&&r| r != ScreenRole::Blank).count();
    (showing > 1).then(|| {
        Panorama::new(
            aspect(ScreenRole::Left),
            aspect(ScreenRole::Middle).unwrap_or(16.0 / 9.0),
            aspect(ScreenRole::Right),
        )
    })
}

/// What a view's screen shows (see [`screen_roles`]).
fn screen_role(view: &NSView, mtm: MainThreadMarker) -> ScreenRole {
    screen_roles(view, mtm).map_or(ScreenRole::Middle, |(roles, mine)| roles[mine])
}

/// A level on screen.
struct Show {
    loaded: Loaded,
    scene: Scene,
    fade: f32,
}

/// The one drive every screen looks at: the level rotation, the level and
/// the car.  The preview gets a drive of its own.
struct Drive {
    /// The settings this drive was built from; a change restarts it.
    settings: Settings,
    gpu: Arc<Gpu>,
    loader: Loader,
    schedule: Schedule,
    show: Option<Show>,
    seed: u64,
    started: Instant,
    last_step: Instant,
    loads: u64,
    /// Views attached; at zero the next view starts a fresh drive.
    live: usize,
    /// The next level, modelled on a thread while this one runs (Star
    /// Gate takes half a second, too long a freeze at the switch).
    preload: Option<Preload>,
}

/// A level being modelled in the background.
struct Preload {
    name: String,
    result: std::sync::mpsc::Receiver<Result<Loaded>>,
}

/// The sim steps at most this often, whichever view asks first.
const MIN_STEP: Duration = Duration::from_millis(4);

static DRIVE: Mutex<Option<Arc<Mutex<Drive>>>> = Mutex::new(None);

impl Drive {
    fn new(is_preview: bool, settings: Settings) -> Result<Drive> {
        tracing::info!(
            level = settings.level,
            minutes = settings.minutes,
            side = ?settings.side,
            camera = ?settings.camera,
            speed_mph = settings.speed,
            cars = settings.cars,
            dashboard = settings.dashboard,
            look = ?settings.look,
            weather = settings.weather,
            fps = settings.fps,
            monitors = ?settings.monitors,
            is_preview,
            "starting a drive"
        );
        let gpu = gpu()?;
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        // The little preview in System Settings shows one level, the
        // default one when the choice is random.
        let names = if is_preview && settings.is_random() {
            vec![DEFAULT_LEVEL.to_string()]
        } else {
            settings.level_names()
        };
        let period = if is_preview { None } else { settings.period() };
        let schedule = Schedule::new(names, period, Duration::ZERO, seed);
        let loader = Loader {
            levels_dir: None,
            side: settings.side,
            speed_mph: settings.speed,
            cars: settings.cars,
            dashboard: settings.dashboard,
            look: settings.look,
            weather: settings.weather,
        };
        let mut drive = Drive {
            settings,
            gpu,
            loader,
            schedule,
            show: None,
            seed,
            started: Instant::now(),
            last_step: Instant::now(),
            loads: 0,
            live: 0,
            preload: None,
        };
        let first = drive.schedule.level().to_string();
        drive.load(&first);
        Ok(drive)
    }

    /// The shared drive, started if there is none alive or the settings
    /// changed since it started (System Settings keeps the saver process
    /// running while the Options sheet saves); or a private one for the
    /// preview.
    fn attach(is_preview: bool) -> Result<Arc<Mutex<Drive>>> {
        let settings = Settings::load();
        if is_preview {
            return Ok(Arc::new(Mutex::new(Drive::new(true, settings)?)));
        }
        let mut guard = DRIVE
            .lock()
            .map_err(|_| anyhow::anyhow!("drive lock poisoned"))?;
        let reuse = matches!(
            &*guard,
            Some(d) if d.lock().is_ok_and(|d| d.live > 0 && d.settings == settings)
        );
        if !reuse {
            *guard = Some(Arc::new(Mutex::new(Drive::new(false, settings)?)));
        }
        let drive = Arc::clone(guard.as_ref().expect("just set"));
        if let Ok(mut d) = drive.lock() {
            d.live += 1;
        }
        Ok(drive)
    }

    fn load(&mut self, name: &str) {
        let loaded = match self.preload.take() {
            Some(preload) if preload.name == name => preload
                .result
                .recv()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("the preloading thread died"))),
            _ => {
                let seed = self.seed.wrapping_add(self.loads);
                self.loads += 1;
                self.loader.load(name, seed)
            }
        };
        match loaded {
            Ok(loaded) => {
                let scene =
                    Scene::new(&self.gpu, &loaded.level, &loaded.models, &loaded.car_models);
                self.show = Some(Show {
                    loaded,
                    scene,
                    fade: 1.0,
                });
            }
            Err(e) => tracing::error!(
                level = name,
                error = format_args!("{e:#}"),
                "could not load level"
            ),
        }
        self.preload();
    }

    /// Start modelling the level after this one on a thread.
    fn preload(&mut self) {
        let Some(name) = self.schedule.upcoming() else {
            return;
        };
        let name = name.to_string();
        let seed = self.seed.wrapping_add(self.loads);
        self.loads += 1;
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
            Ok(_) => self.preload = Some(Preload { name, result: rx }),
            Err(e) => tracing::warn!(error = %e, "no preloading thread; levels load at the switch"),
        }
    }

    /// Advance the rotation and the car; the pose and fade to draw.
    fn advance(&mut self) -> Option<(drivey_core::camera::Pose, f32)> {
        let now = self.started.elapsed();
        let (showing, changed) = self.schedule.tick(now);
        let retry = self.show.is_none() && self.loads.is_multiple_of(600);
        if changed || retry {
            self.load(&showing.level);
        }
        let last_step = self.last_step;
        let show = self.show.as_mut()?;
        show.fade = showing.fade;
        let elapsed = last_step.elapsed();
        if elapsed >= MIN_STEP {
            self.last_step = Instant::now();
            show.loaded.step(elapsed.as_secs_f64());
        }
        Some((show.loaded.pose(), show.fade))
    }
}

/// Everything a running view holds.
struct State {
    drive: Arc<Mutex<Drive>>,
    shared: bool,
    gpu: Arc<Gpu>,
    role: ScreenRole,
    /// The middle screen's mount, from the settings.
    middle: Mount,
    /// How several screens share the view; `None` with one.
    panorama: Option<Panorama>,
    output: Output,
    renderer: Renderer,
    frames: u64,
    /// The last frame, tightly packed RGBA8, for `drawRect:` (the bitmap
    /// output only).
    rgba: Vec<u8>,
    /// Whether `drawRect:` has shown the frame in `rgba`.  When the host
    /// drives drawing itself (macOS 10.15+ calls `drawRect:` on its own
    /// schedule), `drawRect:` renders the next frame on demand.
    drawn: bool,
    /// `DRIVEY_SAVER_SNAPSHOT=file.png`: write a frame there after a
    /// second, for the test host.
    snapshot: Option<std::path::PathBuf>,
}

/// Where a view's frames go.
#[derive(Debug)]
enum Output {
    /// Straight to the screen as IOSurfaces on a layer.
    Layer(surface::SurfaceChain),
    /// Read back into `State::rgba` and drawn by `drawRect:`, the way it
    /// worked first; the fallback, and `DRIVEY_SAVER_FRAMES=bitmap`.
    Bitmap(Offscreen),
}

impl Output {
    /// For `view`'s frames of `size` pixels: IOSurfaces unless they cannot
    /// be made or the bitmap path is asked for.
    fn new(gpu: &Gpu, view: &NSView, size: (u32, u32)) -> Output {
        let bitmap = std::env::var("DRIVEY_SAVER_FRAMES").is_ok_and(|v| v == "bitmap");
        if !bitmap {
            match surface::SurfaceChain::new(gpu, view, size) {
                Ok(chain) => return Output::Layer(chain),
                Err(e) => tracing::warn!(
                    error = format_args!("{e:#}"),
                    "no IOSurface frames; drawing bitmaps instead"
                ),
            }
        }
        Output::Bitmap(Offscreen::new(gpu, size.0, size.1))
    }

    fn size(&self) -> (u32, u32) {
        match self {
            Output::Layer(chain) => chain.size(),
            Output::Bitmap(target) => target.size(),
        }
    }

    /// The texture format the renderer must draw in.
    fn format(&self) -> wgpu::TextureFormat {
        match self {
            Output::Layer(_) => surface::FORMAT,
            Output::Bitmap(_) => DUMP_FORMAT,
        }
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if self.shared
            && let Ok(mut d) = self.drive.lock()
        {
            d.live = d.live.saturating_sub(1);
        }
    }
}

impl State {
    fn new(
        view: &NSView,
        is_preview: bool,
        role: ScreenRole,
        panorama: Option<Panorama>,
        size: (u32, u32),
    ) -> Result<State> {
        let drive = Drive::attach(is_preview)?;
        let middle = drive.lock().map(|d| d.settings.camera).unwrap_or_default();
        let gpu = gpu()?;
        let output = Output::new(&gpu, view, size);
        let (width, height) = output.size();
        let renderer = Renderer::new(&gpu, output.format(), width, height);
        tracing::info!(
            width,
            height,
            is_preview,
            ?role,
            panorama_degrees = panorama.map(|p| p.span.to_degrees().round()),
            fov_y_degrees = panorama.map(|p| p.fov_y.to_degrees().round()),
            ?middle,
            "saver view ready"
        );
        Ok(State {
            drive,
            shared: !is_preview,
            gpu,
            role,
            middle,
            panorama,
            output,
            renderer,
            frames: 0,
            rgba: Vec::new(),
            drawn: true,
            snapshot: std::env::var_os("DRIVEY_SAVER_SNAPSHOT").map(Into::into),
        })
    }

    fn resize(&mut self, size: (u32, u32)) {
        if size.0 == 0 || size.1 == 0 || size == self.output.size() {
            return;
        }
        match &mut self.output {
            Output::Layer(chain) => {
                if let Err(e) = chain.resize(&self.gpu, size) {
                    tracing::error!(
                        error = format_args!("{e:#}"),
                        "could not resize the surfaces"
                    );
                    return;
                }
            }
            Output::Bitmap(target) => *target = Offscreen::new(&self.gpu, size.0, size.1),
        }
        self.renderer.resize(&self.gpu, size.0, size.1);
        tracing::info!(width = size.0, height = size.1, "resized");
    }

    /// Render the next frame: onto the screen, or into `rgba` for
    /// `drawRect:`.  Returns whether there is one.
    fn frame(&mut self) -> bool {
        let Ok(mut drive) = self.drive.lock() else {
            return false;
        };
        let Some((pose, fade)) = drive.advance() else {
            return false;
        };
        let time = drive.started.elapsed().as_secs_f32();
        let Some(show) = drive.show.as_ref() else {
            return false;
        };
        let Some(view) = self.role.view(self.middle, self.panorama.as_ref()) else {
            return false;
        };
        let cars = show.loaded.car_instances(&view);
        let frame = Frame {
            pose,
            view,
            fade,
            time,
            cars: &cars,
            dashboard: show.loaded.dashboard_matrices(&view),
            cockpit: show.loaded.cockpit_visible(&view),
            look: show.loaded.look,
            weather: show.loaded.weather.as_ref(),
        };
        let rendered = match &mut self.output {
            Output::Layer(chain) => {
                self.renderer
                    .render(&self.gpu, &show.scene, &frame, chain.target());
                chain.present(&self.gpu)
            }
            Output::Bitmap(target) => target.render_into(
                &self.gpu,
                &mut self.renderer,
                &show.scene,
                &frame,
                &mut self.rgba,
            ),
        };
        if let Err(e) = rendered {
            tracing::error!(error = format_args!("{e:#}"), "frame failed");
            return false;
        }
        let level = show.loaded.level.name.clone();
        drop(drive);
        self.drawn = false;
        self.frames += 1;
        if self.frames == 1 {
            tracing::info!("first frame rendered");
        }
        if self.frames.is_multiple_of(600) {
            tracing::debug!(frames = self.frames, level, "running");
        }
        if self.frames == 30
            && let Some(path) = self.snapshot.take()
        {
            let (w, h) = self.output.size();
            let rgba = match &self.output {
                Output::Layer(chain) => chain.read_rgba(),
                Output::Bitmap(_) => self.rgba.clone(),
            };
            match drivey_gpu::write_png(&path, &rgba, w, h) {
                Ok(()) => tracing::info!(path = %path.display(), level, "saved snapshot"),
                Err(e) => tracing::error!(error = format_args!("{e:#}"), "could not save snapshot"),
            }
        }
        true
    }
}

struct Ivars {
    state: RefCell<Option<State>>,
    is_preview: Cell<bool>,
    /// What this screen shows; `Blank` stays black.
    role: Cell<ScreenRole>,
    /// Whether the renderer may be started (cleared after a failure).
    enabled: Cell<bool>,
    /// Whether the host stopped this view (`stopAnimation`) since it last
    /// started it; such a view does not start itself again.
    host_stopped: Cell<bool>,
    /// Whether `drawRect:` started the animation itself (for System
    /// Settings' preview) rather than the host.
    self_started: Cell<bool>,
    /// `animateOneFrame` calls, to check on System Settings now and then.
    ticks: Cell<u64>,
    /// The settings file's modification time when the drive started, and
    /// when it was last looked at (see `restart_if_settings_changed`).
    settings_stamp: Cell<Option<std::time::SystemTime>>,
    settings_checked: Cell<Option<Instant>>,
}

define_class!(
    // SAFETY:
    // - ScreenSaverView's subclassing requirement is to override
    //   initWithFrame:isPreview:, which we do.
    // - DriveyView does not implement Drop (its ivars do the cleanup).
    #[unsafe(super(ScreenSaverView, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriveyView"]
    #[ivars = Ivars]
    struct DriveyView;

    unsafe impl NSObjectProtocol for DriveyView {}

    impl DriveyView {
        #[unsafe(method_id(initWithFrame:isPreview:))]
        fn init_with_frame_is_preview(this: Allocated<Self>, frame: NSRect, is_preview: bool) -> Option<Retained<Self>> {
            let this = this.set_ivars(Ivars {
                state: RefCell::new(None),
                is_preview: Cell::new(is_preview),
                role: Cell::new(ScreenRole::Middle),
                enabled: Cell::new(true),
                host_stopped: Cell::new(false),
                self_started: Cell::new(false),
                ticks: Cell::new(0),
                settings_stamp: Cell::new(None),
                settings_checked: Cell::new(None),
            });
            // SAFETY: calling the superclass's designated initializer.
            let this: Option<Retained<Self>> = unsafe { msg_send![super(this), initWithFrame: frame, isPreview: is_preview] };
            this.map(|this| {
                let mtm = MainThreadMarker::from(&*this);
                watch_lifecycle(mtm);
                let role = if is_preview {
                    ScreenRole::Middle
                } else {
                    screen_role(&this, mtm)
                };
                this.ivars().role.set(role);
                let enabled = role != ScreenRole::Blank;
                this.ivars().enabled.set(enabled);
                // The frame rate from the settings; "0" means the
                // display's rate on the desktop and 60 here.
                let fps = match Settings::load().fps {
                    0 => 60,
                    fps => fps.min(60),
                };
                // SAFETY: plain setter on a fully initialised view.
                unsafe { this.setAnimationTimeInterval(1.0 / f64::from(fps) as NSTimeInterval) };
                tracing::info!(
                    is_preview,
                    width = frame.size.width,
                    height = frame.size.height,
                    ?role,
                    "view created"
                );
                this
            })
        }

        #[unsafe(method(hasConfigureSheet))]
        fn has_configure_sheet(&self) -> bool {
            true
        }

        #[unsafe(method_id(configureSheet))]
        fn configure_sheet(&self) -> Option<Retained<NSWindow>> {
            let mtm = MainThreadMarker::from(self);
            // A fresh sheet on every click: a window kept from an earlier
            // click can come back frozen once the host has wedged (see
            // liquid-glass-screensaver's notes).  One Options sheet at a
            // time: an earlier one still up here saves and closes first, and
            // any other Drivey host is told to do the same with its own.
            let stale = SHEET.with(|cell| {
                cell.borrow().as_ref().is_some_and(|old| old.save_if_open("a newer sheet here"))
            });
            announce_options();
            let sheet = SettingsSheet::new(Settings::load(), mtm);
            let window = sheet.window();
            // The host may release this view as soon as it has the window
            // (System Settings asks a throwaway preview view), and the
            // sheet's controls hold their target weakly, so the controller
            // lives in `SHEET`, not in the view (fixed in NoSignal first).
            // The previous one goes now that nothing is shown by it.
            let previous = SHEET.with(|cell| cell.borrow_mut().replace(sheet));
            drop(previous);
            SERVED_OPTIONS.store(true, std::sync::atomic::Ordering::Relaxed);
            tracing::info!(stale, window = window.windowNumber(), "settings sheet requested");
            SHEET.with(|cell| {
                if let Some(sheet) = cell.borrow().as_ref() {
                    sheet.check_shown_later();
                }
            });
            Some(window)
        }

        #[unsafe(method(isOpaque))]
        fn is_opaque(&self) -> bool {
            true
        }

        #[unsafe(method(startAnimation))]
        fn start_animation(&self) {
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), startAnimation] };
            self.ivars().host_stopped.set(false);
            self.ivars().self_started.set(false);
            // The window is known by now: settle the role.
            if !self.ivars().is_preview.get() && self.ivars().state.borrow().is_none() {
                let role = screen_role(self, MainThreadMarker::from(self));
                self.ivars().role.set(role);
                self.ivars().enabled.set(role != ScreenRole::Blank);
            }
            tracing::info!(in_window = self.window().is_some(), role = ?self.ivars().role.get(), "startAnimation");
            self.ensure_state();
        }

        #[unsafe(method(stopAnimation))]
        fn stop_animation(&self) {
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), stopAnimation] };
            self.ivars().host_stopped.set(true);
            // Let the drive go; a later startAnimation starts or joins one
            // again.  The host does not always destroy views it stops, so
            // they must not keep one running.
            let had = self.ivars().state.borrow_mut().take().is_some();
            tracing::info!(had_drive = had, "stopAnimation");
        }

        #[unsafe(method(removeFromSuperview))]
        fn remove_from_superview(&self) {
            // The host sometimes removes a view without ever stopping it.
            let had = self.ivars().state.borrow_mut().take().is_some();
            tracing::info!(had_drive = had, "removeFromSuperview");
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), removeFromSuperview] };
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: NSSize) {
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            let pixels = self.backing_size();
            if let Some(state) = self.ivars().state.borrow_mut().as_mut() {
                state.resize(pixels);
            }
        }

        #[unsafe(method(viewDidChangeBackingProperties))]
        fn view_did_change_backing_properties(&self) {
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), viewDidChangeBackingProperties] };
            let pixels = self.backing_size();
            if let Some(state) = self.ivars().state.borrow_mut().as_mut() {
                state.resize(pixels);
            }
        }

        #[unsafe(method(animateOneFrame))]
        fn animate_one_frame(&self) {
            let ticks = self.ivars().ticks.get() + 1;
            self.ivars().ticks.set(ticks);
            // An animation started for System Settings' preview ends with
            // System Settings (checked every two seconds).
            if self.ivars().self_started.get() && ticks.is_multiple_of(60) && !system_settings_running() {
                tracing::info!("System Settings closed: stopping the preview's animation");
                // SAFETY: plain call on a fully initialised view, on the main
                // thread; no borrow of the view's state is held here.
                unsafe { self.stopAnimation() };
                return;
            }
            self.restart_if_settings_changed();
            self.ensure_state();
            // Frames on the layer are on screen already; only bitmaps need
            // `drawRect:`.
            let redraw = self
                .ivars()
                .state
                .borrow_mut()
                .as_mut()
                .is_some_and(|state| state.frame() && matches!(state.output, Output::Bitmap(_)));
            if redraw {
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            // The System Settings preview is often served by a host that only
            // draws the view and never starts it (always so in a fresh host
            // process, after the last one quit on willstop), which left the
            // preview frozen on its first frame.  A view on screen that the
            // host has not stopped starts its own animation; ghosts (no area)
            // and stopped views stay still.  Only while System Settings is
            // open: WallpaperAgent also keeps a host with a view it only
            // draws, ready for the next run, and starting that one burned a
            // third of a core unseen (found in NoSignal, 2026-12-04).
            // SAFETY: plain query on a fully initialised view.
            let animating = unsafe { self.isAnimating() };
            if !animating
                && !self.ivars().host_stopped.get()
                && bounds.size.width >= 1.0
                && bounds.size.height >= 1.0
                && self.window().is_some_and(|w| w.isVisible())
                && system_settings_running()
            {
                tracing::info!("drawn but never started: starting the animation for System Settings");
                self.ivars().self_started.set(true);
                // SAFETY: plain call on a fully initialised view, on the main
                // thread; no borrow of the view's state is held here.
                unsafe { self.startAnimation() };
            }
            self.restart_if_settings_changed();
            self.ensure_state();
            let mut guard = self.ivars().state.borrow_mut();
            // Nothing new since the last draw: the host is driving the
            // drawing, so render the next frame here and now.
            if let Some(state) = guard.as_mut()
                && state.drawn
            {
                state.frame();
            }
            let Some(state) = guard.as_mut().filter(|s| !s.rgba.is_empty()) else {
                NSColor::blackColor().setFill();
                objc2_app_kit::NSRectFill(bounds);
                return;
            };
            state.drawn = true;
            if state.frames <= 2 {
                tracing::info!(frame = state.frames, "frame drawn in drawRect");
            }
            let (w, h) = state.output.size();
            let rgba = &mut state.rgba;
            let mut planes: [*mut u8; 5] = [
                rgba.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            ];
            // SAFETY: the plane points at `w * h * 4` initialised bytes that
            // stay alive (borrowed from `state`) for the whole draw, and the
            // geometry arguments describe exactly that buffer.
            let rep = unsafe {
                NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                    NSBitmapImageRep::alloc(),
                    planes.as_mut_ptr(),
                    w as isize,
                    h as isize,
                    8,
                    4,
                    true,
                    false,
                    NSDeviceRGBColorSpace,
                    (w * 4) as isize,
                    32,
                )
            };
            if let Some(rep) = rep {
                rep.drawInRect(bounds);
            }
        }
    }
);

impl DriveyView {
    /// The size rendered, in device pixels: the view's backing size times
    /// `DRIVEY_SAVER_SCALE` (default 1; the readback and the blit scale
    /// with the pixel count, so 0.5 costs a quarter).
    fn backing_size(&self) -> (u32, u32) {
        let scale = std::env::var("DRIVEY_SAVER_SCALE")
            .ok()
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| (0.1..=1.0).contains(v))
            .unwrap_or(1.0);
        let size = self.convertSizeToBacking(self.bounds().size);
        (
            (size.width * scale).round().max(1.0) as u32,
            (size.height * scale).round().max(1.0) as u32,
        )
    }

    /// Start again with the new settings when the settings file changed
    /// (looked at once a second).  Options runs in another process, so a
    /// running preview kept the old ones until the next run (found in
    /// NoSignal, 2026-12-04); hand edits of the file count too.
    fn restart_if_settings_changed(&self) {
        let iv = self.ivars();
        if iv.state.borrow().is_none() {
            return;
        }
        let now = Instant::now();
        if iv
            .settings_checked
            .get()
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(1))
        {
            return;
        }
        iv.settings_checked.set(Some(now));
        if settings_stamp() == iv.settings_stamp.get() {
            return;
        }
        tracing::info!("the settings changed: starting again with the new ones");
        iv.state.borrow_mut().take();
        // The monitor switches may have changed too.
        if !iv.is_preview.get() {
            let role = screen_role(self, MainThreadMarker::from(self));
            iv.role.set(role);
            iv.enabled.set(role != ScreenRole::Blank);
        }
        self.ensure_state();
    }

    /// Create the GPU state on first use, once the view has an area: a view
    /// with none is a "ghost" System Settings makes just to ask for the
    /// Options sheet (and may never destroy), and starts nothing.
    fn ensure_state(&self) {
        let size = self.bounds().size;
        if !self.ivars().enabled.get()
            || self.ivars().state.borrow().is_some()
            || size.width < 1.0
            || size.height < 1.0
        {
            return;
        }
        let is_preview = self.ivars().is_preview.get();
        let role = self.ivars().role.get();
        if role == ScreenRole::Blank {
            return;
        }
        let mtm = MainThreadMarker::from(self);
        let panorama = if is_preview { None } else { panorama(mtm) };
        self.ivars().settings_stamp.set(settings_stamp());
        match State::new(self, is_preview, role, panorama, self.backing_size()) {
            Ok(state) => *self.ivars().state.borrow_mut() = Some(state),
            Err(e) => {
                tracing::error!(
                    error = format_args!("{e:#}"),
                    "could not start the renderer"
                );
                // Do not retry every frame.
                self.ivars().enabled.set(false);
            }
        }
    }
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; Lifecycle does not
    // implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriveyLifecycle"]
    struct Lifecycle;

    unsafe impl NSObjectProtocol for Lifecycle {}

    impl Lifecycle {
        #[unsafe(method(screenSaverWillStop:))]
        fn screen_saver_will_stop(&self, _note: &NSNotification) {
            leave_host("com.apple.screensaver.willstop");
        }

        #[unsafe(method(systemWillSleep:))]
        fn system_will_sleep(&self, _note: &NSNotification) {
            leave_host("will sleep");
        }

        #[unsafe(method(optionsOpened:))]
        fn options_opened(&self, note: &NSNotification) {
            // Another host's sheet: ours, if it is still up, saves and goes.
            let from = note.object().and_then(|o| o.downcast::<NSString>().ok());
            if from.is_some_and(|pid| pid.to_string() == std::process::id().to_string()) {
                return;
            }
            SHEET.with(|cell| {
                if let Some(sheet) = cell.borrow().as_ref() {
                    sheet.save_if_open("a sheet in another host");
                }
            });
        }
    }
);

thread_local! {
    /// The process's one lifecycle observer, registered by the first view.
    static LIFECYCLE: std::cell::OnceCell<Retained<Lifecycle>> = const { std::cell::OnceCell::new() };
}

/// Quit the host process when the screen saver stops or the Mac goes to
/// sleep.  legacyScreenSaver does not reliably tear a saver down after a
/// run: views it stops are often never destroyed, and the process lingers
/// wedged, so Preview works once and nothing more (Aerial's
/// ScreenSaverMinimal and liquid-glass-screensaver both document it; this
/// is liquid-glass's fix, by way of NoSignal).  The host is disposable:
/// macOS starts a fresh one for the next run, preview or Options.
///
/// Except a host that has served the Options sheet: System Settings keeps
/// its connection to that one, and when it went away under it ("Legacy
/// screen saver did terminate", ViewBridge error 17) Options showed
/// nothing again until System Settings and legacyScreenSaver were
/// restarted (2026-12-04).
///
/// And no host at all while System Settings is open: it may be connected to
/// any of them, the one drawing its preview too (NoSignal saw the next
/// Options go to a fresh host and never show after that one quit), and the
/// hosts cannot be told apart.  So only a run started by idle time, with
/// System Settings closed, ends with its host.
fn leave_host(why: &str) {
    if SERVED_OPTIONS.load(std::sync::atomic::Ordering::Relaxed) {
        tracing::info!(why, "staying: this host serves the Options sheet");
        return;
    }
    if system_settings_running() {
        tracing::info!(
            why,
            "staying: System Settings is open and may use this host"
        );
        return;
    }
    tracing::info!(why, "leaving the screen saver host process");
    std::process::exit(0);
}

/// Whether System Settings (still `com.apple.systempreferences`) is running.
fn system_settings_running() -> bool {
    objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(
        &NSString::from_str("com.apple.systempreferences"),
    )
    .count()
        > 0
}

/// The distributed notification a new Options sheet sends, with this
/// process's id as its object (sandboxed hosts may send a string, nothing
/// more), so that other Drivey hosts save and close theirs.
const OPTIONS_OPENED: &str = "com.kay-dutch.drivey.options-opened";

/// Tell the other Drivey hosts that this one now shows the Options sheet.
fn announce_options() {
    let pid = NSString::from_str(&std::process::id().to_string());
    // SAFETY: a notification name and a string object, as the distributed
    // centre requires; no user info.
    unsafe {
        NSDistributedNotificationCenter::defaultCenter()
            .postNotificationName_object_userInfo_deliverImmediately(
                &NSString::from_str(OPTIONS_OPENED),
                Some(&pid),
                None,
                true,
            );
    }
}

/// Whether this process has handed System Settings an Options sheet.
static SERVED_OPTIONS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Register the process-wide observer for the saver stopping and for sleep
/// (once; on the main thread).
fn watch_lifecycle(mtm: MainThreadMarker) {
    LIFECYCLE.with(|cell| {
        cell.get_or_init(|| {
            let this = Lifecycle::alloc(mtm).set_ivars(());
            // SAFETY: NSObject's plain init.
            let this: Retained<Lifecycle> = unsafe { msg_send![super(this), init] };
            // SAFETY: the observer is kept alive in `LIFECYCLE` for the life
            // of the process, and the selectors are methods of its class
            // taking one NSNotification.
            unsafe {
                NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    &this,
                    sel!(screenSaverWillStop:),
                    Some(&NSString::from_str("com.apple.screensaver.willstop")),
                    None,
                );
                NSWorkspace::sharedWorkspace()
                    .notificationCenter()
                    .addObserver_selector_name_object(
                        &this,
                        sel!(systemWillSleep:),
                        Some(objc2_app_kit::NSWorkspaceWillSleepNotification),
                        None,
                    );
                NSDistributedNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    &this,
                    sel!(optionsOpened:),
                    Some(&NSString::from_str(OPTIONS_OPENED)),
                    None,
                );
            }
            tracing::info!("watching for the saver stopping and for sleep");
            this
        });
    });
}

/// The settings file's modification time, if there is one.
fn settings_stamp() -> Option<std::time::SystemTime> {
    std::fs::metadata(Settings::path()?).ok()?.modified().ok()
}

/// Dialog choices for the enums, in popup order.
const SIDES: [DrivingSide; 2] = [DrivingSide::Right, DrivingSide::Left];
const MOUNTS: [Mount; 3] = [Mount::Driver, Mount::Hood, Mount::Chase];

/// `DeepDarkNight` → `Deep Dark Night`.
fn pretty(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (i, c) in name.chars().enumerate() {
        if i > 0 && c.is_ascii_uppercase() {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

thread_local! {
    /// The latest settings sheet's controller, kept until the next Options
    /// click replaces it.  Only the main thread touches it.
    static SHEET: RefCell<Option<Retained<SettingsSheet>>> = const { RefCell::new(None) };
}

/// The controls of the settings sheet.
struct SheetIvars {
    window: Retained<NSWindow>,
    level: Retained<NSPopUpButton>,
    minutes: Retained<NSPopUpButton>,
    side: Retained<NSPopUpButton>,
    camera: Retained<NSPopUpButton>,
    speed: Retained<NSPopUpButton>,
    cars: Retained<NSPopUpButton>,
    dashboard: Retained<NSButton>,
    look: Retained<NSPopUpButton>,
    weather: Retained<NSButton>,
    /// One per screen, left to right, toggling freely: ticking the first
    /// again whenever all were off made "screen 2 only" unreachable from
    /// "screen 1 only" (found in NoSignal, 2026-12-10).  All off is
    /// saved as is; the saver then runs on the first screen
    /// (`ScreenRole::assign`), as NoSignal's sheet does.
    screens: Vec<Retained<NSButton>>,
    /// The panel the controls moved to when System Settings did not show
    /// the sheet (see `SettingsSheet::check_shown`).
    panel: RefCell<Option<Retained<NSPanel>>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; SettingsSheet does
    // not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "DriveySettingsSheet"]
    #[ivars = SheetIvars]
    struct SettingsSheet;

    unsafe impl NSObjectProtocol for SettingsSheet {}

    impl SettingsSheet {
        #[unsafe(method(save:))]
        fn save(&self, _sender: Option<&AnyObject>) {
            self.write_settings();
            self.close();
        }

        #[unsafe(method(cancel:))]
        fn cancel(&self, _sender: Option<&AnyObject>) {
            self.close();
        }

        /// A timed look at whether System Settings shows the sheet; `stage`
        /// is the delay as text.
        #[unsafe(method(checkShown:))]
        fn check_shown_selector(&self, stage: &NSString) {
            self.check_shown(&stage.to_string());
        }

        /// While the controls are in the panel: close it once System
        /// Settings has gone.
        #[unsafe(method(watchPanel:))]
        fn watch_panel(&self, _sender: Option<&AnyObject>) {
            if self.ivars().panel.borrow().is_none() {
                return;
            }
            if system_settings_running() {
                self.perform_later(sel!(watchPanel:), None, 0.5);
            } else {
                tracing::info!("System Settings closed: closing the Options panel");
                self.close();
            }
        }

        #[unsafe(method(levelChanged:))]
        fn level_changed(&self, _sender: Option<&AnyObject>) {
            self.update_minutes();
        }


        #[unsafe(method(patreon:))]
        fn patreon(&self, _sender: Option<&AnyObject>) {
            if let Some(url) = NSURL::URLWithString(&NSString::from_str(PATREON_URL)) {
                let opened = NSWorkspace::sharedWorkspace().openURL(&url);
                tracing::info!(url = PATREON_URL, opened, "support link");
            }
        }
    }
);

/// Where the support link goes.
const PATREON_URL: &str = "https://patreon.com/k_dutch";

impl SettingsSheet {
    /// Build the sheet showing `settings`.
    fn new(settings: Settings, mtm: MainThreadMarker) -> Retained<Self> {
        let (w, h) = (440.0, 534.0);
        // SAFETY: a plain titled panel; the style and backing values are
        // ordinary constants.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        // A window made from Rust must not release itself on close: the
        // `Retained` here owns it, and a second release would free it under
        // the host.
        // SAFETY: turning the flag off is what makes holding the window in a
        // `Retained` sound; it is set before anything can close the window.
        unsafe { window.setReleasedWhenClosed(false) };
        let content = window.contentView().expect("a window has a content view");
        let label = |text: &str, x: f64, y: f64, width: f64| {
            let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            l.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, 20.0)));
            content.addSubview(&l);
        };
        let popup = |x: f64, y: f64, width: f64, items: &[String], selected: isize| {
            let p = NSPopUpButton::initWithFrame_pullsDown(
                NSPopUpButton::alloc(mtm),
                NSRect::new(NSPoint::new(x, y), NSSize::new(width, 26.0)),
                false,
            );
            for item in items {
                p.addItemWithTitle(&NSString::from_str(item));
            }
            p.selectItemAtIndex(selected);
            content.addSubview(&p);
            p
        };
        let strings =
            |items: &[&str]| -> Vec<String> { items.iter().map(|s| s.to_string()).collect() };

        // The title: the program and its version.
        let title = NSTextField::labelWithString(
            &NSString::from_str(&format!("drivey-scr v{}", env!("CARGO_PKG_VERSION"))),
            mtm,
        );
        title.setFont(Some(&NSFont::boldSystemFontOfSize(14.0)));
        title.setAlignment(NSTextAlignment::Center);
        title.setFrame(NSRect::new(
            NSPoint::new(20.0, h - 34.0),
            NSSize::new(w - 40.0, 22.0),
        ));
        content.addSubview(&title);

        let mut y = h - 76.0;
        label("Level", 20.0, y + 3.0, 160.0);
        let names = levels::rotation_names();
        let mut level_items = vec!["Random, changing every few minutes".to_string()];
        level_items.extend(names.iter().map(|n| pretty(n)));
        let level_selected = if settings.is_random() {
            0
        } else {
            names
                .iter()
                .position(|n| n.eq_ignore_ascii_case(&settings.level))
                .map_or(0, |i| i as isize + 1)
        };
        let level = popup(180.0, y, 240.0, &level_items, level_selected);
        y -= 40.0;
        label("Minutes per level", 20.0, y + 3.0, 160.0);
        let minutes = popup(
            180.0,
            y,
            240.0,
            &strings(&["One minute", "Three minutes", "Ten minutes", "Never change"]),
            settings.minutes_index() as isize,
        );
        y -= 40.0;
        label("Speed", 20.0, y + 3.0, 160.0);
        let speed_items: Vec<String> = drivey_core::settings::SPEED_CHOICES
            .iter()
            .map(|mph| format!("{mph:.0} mph"))
            .collect();
        let speed = popup(
            180.0,
            y,
            240.0,
            &speed_items,
            settings.speed_index() as isize,
        );
        y -= 40.0;
        label("Other cars", 20.0, y + 3.0, 160.0);
        let cars_items: Vec<String> = drivey_core::settings::CARS_CHOICES
            .iter()
            .map(|n| {
                if *n == 0 {
                    "None".to_string()
                } else {
                    n.to_string()
                }
            })
            .collect();
        let cars = popup(180.0, y, 240.0, &cars_items, settings.cars_index() as isize);
        y -= 40.0;
        label("Driving side", 20.0, y + 3.0, 160.0);
        let side = popup(
            180.0,
            y,
            240.0,
            &strings(&["Right", "Left"]),
            SIDES.iter().position(|&s| s == settings.side).unwrap_or(0) as isize,
        );
        y -= 40.0;
        label("Camera, middle screen", 20.0, y + 3.0, 160.0);
        let camera = popup(
            180.0,
            y,
            240.0,
            &strings(&["Driver's seat", "Hood", "Behind the car"]),
            MOUNTS
                .iter()
                .position(|&m| m == settings.camera)
                .unwrap_or(0) as isize,
        );
        y -= 34.0;
        // SAFETY: no target or action; the state is read back on save.
        let dashboard = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str("Dashboard in the driver's view"),
                None,
                None,
                mtm,
            )
        };
        dashboard.setFrame(NSRect::new(
            NSPoint::new(180.0, y),
            NSSize::new(240.0, 26.0),
        ));
        dashboard.setState(if settings.dashboard {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        content.addSubview(&dashboard);

        y -= 40.0;
        label("Look", 20.0, y + 3.0, 160.0);
        let look = popup(
            180.0,
            y,
            240.0,
            &strings(&LOOK_NAMES),
            LOOKS.iter().position(|&l| l == settings.look).unwrap_or(0) as isize,
        );
        y -= 34.0;
        // SAFETY: no target or action; the state is read back on save.
        let weather = unsafe {
            NSButton::checkboxWithTitle_target_action(
                &NSString::from_str("Weather: rain, snow and storms"),
                None,
                None,
                mtm,
            )
        };
        weather.setFrame(NSRect::new(
            NSPoint::new(180.0, y),
            NSSize::new(240.0, 26.0),
        ));
        weather.setState(if settings.weather {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
        content.addSubview(&weather);

        y -= 40.0;
        label("Screens", 20.0, y + 3.0, 160.0);
        // One checkbox per screen, left to right as the desktop has them,
        // the primary marked; four to a row.
        let all = screens_left_to_right(mtm);
        let primary = all
            .iter()
            .position(|s| s.frame().origin.x == 0.0 && s.frame().origin.y == 0.0)
            .unwrap_or(0);
        // Each row laid out end to end by the boxes' own widths: at a fixed
        // 62-point pitch the 90-wide "(main)" box covered the next one
        // (found in Matrix Dreams, 2026-12-12).
        let mut next_x = 180.0;
        let screens: Vec<Retained<NSButton>> = (0..all.len().max(1))
            .map(|i| {
                let title = if i == primary {
                    format!("{} (main)", i + 1)
                } else {
                    (i + 1).to_string()
                };
                // SAFETY: no target or action; the state is read back on save.
                let b = unsafe {
                    NSButton::checkboxWithTitle_target_action(
                        &NSString::from_str(&title),
                        None,
                        None,
                        mtm,
                    )
                };
                let row = i / 4;
                if i % 4 == 0 {
                    next_x = 180.0;
                }
                b.sizeToFit();
                let width = b.frame().size.width.ceil();
                b.setFrame(NSRect::new(
                    NSPoint::new(next_x, y - row as f64 * 24.0),
                    NSSize::new(width, 26.0),
                ));
                next_x += width + 8.0;
                b.setState(if settings.monitor_on(i) {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                content.addSubview(&b);
                b
            })
            .collect();

        let this = Self::alloc(mtm).set_ivars(SheetIvars {
            window,
            level,
            minutes,
            side,
            camera,
            speed,
            cars,
            dashboard,
            look,
            weather,
            screens,
            panel: RefCell::new(None),
        });
        // SAFETY: NSObject's plain init.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: the target is `this`, kept alive in `SHEET` until the
        // next sheet replaces this one, after this sheet has ended.
        unsafe {
            this.ivars().level.setTarget(Some(&this));
            this.ivars().level.setAction(Some(sel!(levelChanged:)));
        }
        this.update_minutes();

        let button = |title: &str, x: f64, action: objc2::runtime::Sel| {
            // SAFETY: the target is `this`, kept alive in `SHEET` (see
            // above).
            let b = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(&this),
                    Some(action),
                    mtm,
                )
            };
            b.setFrame(NSRect::new(NSPoint::new(x, 36.0), NSSize::new(96.0, 32.0)));
            content.addSubview(&b);
            b
        };
        let cancel = button("Cancel", w - 220.0, sel!(cancel:));
        let save = button("Save", w - 116.0, sel!(save:));
        save.setKeyEquivalent(&NSString::from_str("\r"));
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));

        // A small link in the bottom right corner.
        // SAFETY: the target is `this`, kept alive like the buttons above.
        let link = unsafe {
            NSButton::buttonWithTitle_target_action(
                &NSString::from_str("Support this project on Patreon"),
                Some(&this),
                Some(sel!(patreon:)),
                mtm,
            )
        };
        link.setBordered(false);
        link.setFont(Some(&NSFont::systemFontOfSize(11.0)));
        link.setContentTintColor(Some(&NSColor::linkColor()));
        link.setAlignment(NSTextAlignment::Right);
        link.setFrame(NSRect::new(
            NSPoint::new(w - 260.0, 8.0),
            NSSize::new(244.0, 22.0),
        ));
        content.addSubview(&link);
        this
    }

    fn window(&self) -> Retained<NSWindow> {
        self.ivars().window.clone()
    }

    /// Minutes per level only matter when the level is random.
    fn update_minutes(&self) {
        let iv = self.ivars();
        iv.minutes.setEnabled(iv.level.indexOfSelectedItem() == 0);
    }

    /// Write the settings as the controls stand.
    fn write_settings(&self) {
        let iv = self.ivars();
        let index = |popup: &NSPopUpButton| popup.indexOfSelectedItem().max(0) as usize;
        let level_index = index(&iv.level);
        let mut settings = Settings {
            level: match level_index {
                0 => RANDOM.to_string(),
                i => levels::rotation_names()
                    .get(i - 1)
                    .map_or_else(|| DEFAULT_LEVEL.to_string(), |s| s.to_string()),
            },
            side: SIDES.get(index(&iv.side)).copied().unwrap_or_default(),
            camera: MOUNTS.get(index(&iv.camera)).copied().unwrap_or_default(),
            dashboard: iv.dashboard.state() == NSControlStateValueOn,
            look: LOOKS.get(index(&iv.look)).copied().unwrap_or_default(),
            weather: iv.weather.state() == NSControlStateValueOn,
            // Screens not connected now keep their switches.
            monitors: drivey_core::settings::with_boxes(
                &Settings::load().monitors,
                &iv.screens
                    .iter()
                    .map(|b| b.state() == NSControlStateValueOn)
                    .collect::<Vec<_>>(),
            ),
            ..Settings::default()
        };
        settings.set_minutes_index(index(&iv.minutes));
        settings.set_speed_index(index(&iv.speed));
        settings.set_cars_index(index(&iv.cars));
        let settings = settings.normalized();
        if let Err(e) = settings.save() {
            tracing::error!(error = %e, "could not save settings");
        }
    }

    /// If this sheet is still up, save what it shows and close it, giving
    /// way to `newer`; returns whether it was up.
    fn save_if_open(&self, newer: &str) -> bool {
        let window = self.window();
        let in_panel = self.ivars().panel.borrow().is_some();
        if !in_panel && window.sheetParent().is_none() && !window.isVisible() {
            return false;
        }
        tracing::info!(newer, "an Options sheet still up saves and closes");
        self.write_settings();
        self.close();
        true
    }

    /// Call `selector` on this sheet after `delay` seconds, in every run
    /// loop mode (the host may be in a modal one).
    fn perform_later(&self, selector: objc2::runtime::Sel, arg: Option<&AnyObject>, delay: f64) {
        let modes = NSArray::from_retained_slice(&[NSString::from_str("kCFRunLoopCommonModes")]);
        // SAFETY: `performSelector:withObject:afterDelay:inModes:` retains
        // the receiver and the argument until it fires; `selector` is a
        // method of this class taking one object.
        unsafe {
            let _: () = msg_send![
                self,
                performSelector: selector,
                withObject: arg,
                afterDelay: delay,
                inModes: &*modes
            ];
        }
    }

    /// Look at the sheet 0.1, 0.6 and 1.5 s after handing it over.
    fn check_shown_later(&self) {
        for stage in ["0.1", "0.6", "1.5"] {
            let delay: f64 = stage.parse().expect("a number");
            let arg = NSString::from_str(stage);
            self.perform_later(sel!(checkShown:), Some(&arg), delay);
        }
    }

    /// Whether System Settings shows the sheet; at 0.6 s, if it plainly
    /// does not, move the controls to a panel of our own.
    ///
    /// Apple's bug (macOS 26/27; found by NoSignal, after ascii-reef 1.0.6
    /// and ReMystery): after the screen saver list in System Settings is
    /// closed and opened again, or another saver picked, `configureSheet`
    /// is called and the sheet begun in this process, but it never reaches
    /// System Settings: ViewBridge holds it until the window it is attached
    /// to is joined to a view over there, which no longer happens.  The
    /// pending sheet also keeps the Options button dead until System
    /// Settings restarts.  Ending it frees the button; the panel keeps the
    /// settings reachable.  Shown means any of: the sheet's own window is
    /// on screen (a plain host, like the test harness); System Settings
    /// has an on-screen window of the sheet's size (how macOS 27 shows it,
    /// between 0.1 and 0.6 s after the click); the sheet reports itself
    /// visible (true by 0.6 s when shown, false while it hangs).
    /// `DRIVEY_SHEET_FORCE_PANEL=1` moves it to the panel anyway.
    fn check_shown(&self, stage: &str) {
        if self.ivars().panel.borrow().is_some() {
            return;
        }
        let window = self.window();
        let Some(parent) = window.sheetParent() else {
            tracing::info!(
                stage,
                visible = window.isVisible(),
                "sheet check: not attached (ended or never begun)"
            );
            return;
        };
        let size = window.frame().size;
        let windows = on_screen_windows();
        let me = i64::from(std::process::id());
        let ours = windows
            .iter()
            .any(|w| w.number == window.windowNumber() as i64);
        let similar: Vec<String> = windows
            .iter()
            .filter(|w| {
                w.pid != me
                    && (w.width - size.width).abs() <= 40.0
                    && (w.height - size.height).abs() <= 60.0
            })
            .map(|w| {
                format!(
                    "{}[{}] {}x{} layer {}",
                    w.owner, w.pid, w.width, w.height, w.layer
                )
            })
            .collect();
        let occluded_visible = window
            .occlusionState()
            .contains(NSWindowOcclusionState::Visible);
        tracing::info!(
            stage,
            ours_on_screen = ours,
            ?similar,
            visible = window.isVisible(),
            occluded_visible,
            parent = parent.windowNumber(),
            "sheet check"
        );
        let forced = std::env::var_os("DRIVEY_SHEET_FORCE_PANEL").is_some();
        let shown = ours || !similar.is_empty() || occluded_visible;
        if stage == "0.6" && (forced || !shown) {
            self.move_to_panel(&parent, &windows);
        }
    }

    /// End the pending sheet and show its controls in a floating panel over
    /// System Settings.
    fn move_to_panel(&self, parent: &NSWindow, windows: &[WindowInfo]) {
        let mtm = MainThreadMarker::from(self);
        let window = self.window();
        parent.endSheet(&window);
        window.orderOut(None);
        let Some(content) = window.contentView() else {
            return;
        };
        window.setContentView(None);
        let size = content.frame().size;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), size),
            NSWindowStyleMask::Titled | NSWindowStyleMask::NonactivatingPanel,
            NSBackingStoreType::Buffered,
            false,
        );
        // SAFETY: as for the sheet: the `Retained` owns the panel.
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setTitle(&NSString::from_str("Drivey Options"));
        panel.setContentView(Some(&content));
        panel.setFloatingPanel(true);
        panel.setHidesOnDeactivate(false);
        // NSModalPanelWindowLevel: above System Settings' own windows.
        panel.setLevel(8);
        match system_settings_frame(windows, mtm) {
            Some(frame) => {
                let origin = NSPoint::new(
                    frame.origin.x + (frame.size.width - size.width) / 2.0,
                    frame.origin.y + (frame.size.height - size.height) / 2.0,
                );
                panel.setFrameOrigin(origin);
            }
            None => panel.center(),
        }
        panel.orderFrontRegardless();
        panel.makeKeyWindow();
        tracing::info!(
            panel = panel.windowNumber(),
            "System Settings did not show the sheet: ended it and opened the Options panel"
        );
        self.ivars().panel.replace(Some(panel));
        self.perform_later(sel!(watchPanel:), None, 0.5);
    }

    /// End the sheet the way the host began it, so its completion handler
    /// runs and System Settings can show the sheet again later (or close
    /// the panel the controls moved to).  The controller stays in `SHEET`
    /// until the next click replaces it.
    fn close(&self) {
        if let Some(panel) = self.ivars().panel.take() {
            panel.orderOut(None);
            tracing::info!("Options panel closed");
            return;
        }
        let window = self.ivars().window.clone();
        let parent = window.sheetParent();
        match &parent {
            Some(parent) => parent.endSheet(&window),
            None => window.orderOut(None),
        }
        tracing::info!(had_parent = parent.is_some(), "settings sheet closed");
    }
}

/// One on-screen window, as the window server describes it.
#[derive(Debug)]
struct WindowInfo {
    number: i64,
    pid: i64,
    layer: i64,
    owner: String,
    /// Top-left origin, global coordinates of the window server.
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// Returns a CFArray of CFDictionary, owned by the caller.
    fn CGWindowListCopyWindowInfo(
        option: u32,
        relative_to: u32,
    ) -> *mut NSArray<NSDictionary<NSString, AnyObject>>;
}

/// The windows on screen now (window bounds and owners need no permission;
/// titles would, and are not asked for).
fn on_screen_windows() -> Vec<WindowInfo> {
    const ON_SCREEN_ONLY: u32 = 1;
    const EXCLUDE_DESKTOP: u32 = 16;
    // SAFETY: a "Copy" function: the array is ours to release, which
    // `Retained::from_raw` takes over; CFArray and NSArray are toll-free
    // bridged, as are the dictionaries, strings and numbers inside.
    let Some(list) = (unsafe {
        Retained::from_raw(CGWindowListCopyWindowInfo(
            ON_SCREEN_ONLY | EXCLUDE_DESKTOP,
            0,
        ))
    }) else {
        return Vec::new();
    };
    let number = |d: &NSDictionary<NSString, AnyObject>, key: &str| -> f64 {
        d.objectForKey(&NSString::from_str(key))
            .and_then(|o| o.downcast::<NSNumber>().ok())
            .map_or(0.0, |n| n.doubleValue())
    };
    list.iter()
        .map(|d| {
            let bounds = d
                .objectForKey(&NSString::from_str("kCGWindowBounds"))
                .and_then(|o| o.downcast::<NSDictionary>().ok());
            // SAFETY: the bounds dictionary maps the strings X, Y, Width and
            // Height to numbers.
            let bounds: Option<Retained<NSDictionary<NSString, AnyObject>>> =
                bounds.map(|b| unsafe { Retained::cast_unchecked(b) });
            let edge = |key: &str| bounds.as_ref().map_or(0.0, |b| number(b, key));
            WindowInfo {
                number: number(&d, "kCGWindowNumber") as i64,
                pid: number(&d, "kCGWindowOwnerPID") as i64,
                layer: number(&d, "kCGWindowLayer") as i64,
                owner: d
                    .objectForKey(&NSString::from_str("kCGWindowOwnerName"))
                    .and_then(|o| o.downcast::<NSString>().ok())
                    .map_or_else(String::new, |s| s.to_string()),
                x: edge("X"),
                y: edge("Y"),
                width: edge("Width"),
                height: edge("Height"),
            }
        })
        .collect()
}

/// System Settings' main window, in AppKit screen coordinates.
fn system_settings_frame(windows: &[WindowInfo], mtm: MainThreadMarker) -> Option<NSRect> {
    let pids: Vec<i64> =
        objc2_app_kit::NSRunningApplication::runningApplicationsWithBundleIdentifier(
            &NSString::from_str("com.apple.systempreferences"),
        )
        .iter()
        .map(|app| {
            // SAFETY: `processIdentifier` takes nothing and returns a pid_t.
            let pid: i32 = unsafe { msg_send![&*app, processIdentifier] };
            i64::from(pid)
        })
        .collect();
    let main = windows
        .iter()
        .filter(|w| w.layer == 0 && pids.contains(&w.pid))
        .max_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)))?;
    // The window server counts down from the top of the first screen.
    let top = NSScreen::screens(mtm).iter().next()?.frame().size.height;
    Some(NSRect::new(
        NSPoint::new(main.x, top - main.y - main.height),
        NSSize::new(main.width, main.height),
    ))
}

unsafe extern "C" {
    /// `src/oslog.c`: one line to the unified log, public text.
    fn drivey_os_log(message: *const std::ffi::c_char);
}

/// Log lines go to stderr, to the unified log (read with `log show
/// --predicate 'subsystem == "com.kay-dutch.drivey"'`) and, when it can be
/// opened, to `$HOME/Library/Logs/Drivey/saver.log`, so that what happens
/// inside the screen-saver host can be read afterwards.
#[derive(Clone)]
struct Tee {
    file: Option<Arc<Mutex<std::fs::File>>>,
}

impl Tee {
    fn open() -> Tee {
        let file = std::env::var_os("HOME")
            .map(|h| std::path::PathBuf::from(h).join("Library/Logs/Drivey"))
            .and_then(|dir| {
                std::fs::create_dir_all(&dir).ok()?;
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(dir.join("saver.log"))
                    .ok()
            })
            .map(|f| Arc::new(Mutex::new(f)));
        Tee { file }
    }
}

impl std::io::Write for Tee {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let _ = std::io::stderr().write_all(buf);
        let line = String::from_utf8_lossy(buf);
        let line = line.trim_end();
        if !line.is_empty()
            && let Ok(c) = std::ffi::CString::new(line)
        {
            // SAFETY: a valid NUL-terminated string for the duration of the
            // call; the shim copies it into the log.
            unsafe { drivey_os_log(c.as_ptr()) };
        }
        if let Some(file) = &self.file
            && let Ok(mut f) = file.lock()
        {
            let _ = f.write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(file) = &self.file
            && let Ok(mut f) = file.lock()
        {
            let _ = f.flush();
        }
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Tee {
    type Writer = Tee;

    fn make_writer(&'a self) -> Tee {
        self.clone()
    }
}

/// `define_class!` creates the Objective-C class lazily, on first use from
/// Rust.  legacyScreenSaver looks the principal class up by name as soon as
/// the bundle loads, so register it from a static initializer.
unsafe extern "C" fn register_class() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_env("DRIVEY_LOG").unwrap_or_else(|_| {
                tracing_subscriber::EnvFilter::new(
                    "info,wgpu=warn,wgpu_core=warn,wgpu_hal=warn,naga=warn",
                )
            }),
        )
        .with_writer(Tee::open())
        .with_target(false)
        .compact()
        .try_init();
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        process = std::env::args().next().unwrap_or_default(),
        "Drivey.saver loaded"
    );
    let _ = DriveyView::class();
}

#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static REGISTER_CLASS: unsafe extern "C" fn() = register_class;

#[cfg(test)]
mod tests {
    use super::pretty;

    #[test]
    fn pretty_names() {
        assert_eq!(pretty("DeepDarkNight"), "Deep Dark Night");
        assert_eq!(pretty("City"), "City");
    }
}

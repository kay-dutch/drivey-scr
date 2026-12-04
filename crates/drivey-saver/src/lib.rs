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
use drivey_core::settings::{DEFAULT_LEVEL, LOOKS, RANDOM};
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
    NSControlStateValueOn, NSDeviceRGBColorSpace, NSFont, NSPopUpButton, NSScreen, NSTextAlignment,
    NSTextField, NSView, NSWindow, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSDistributedNotificationCenter, NSNotification, NSObject, NSObjectProtocol, NSPoint, NSRect,
    NSSize, NSString, NSTimeInterval, NSURL,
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
    let on: Vec<bool> = (0..screens.len()).map(|i| settings.monitor_on(i)).collect();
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
    let on: Vec<bool> = (0..screens.len()).map(|i| settings.monitor_on(i)).collect();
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
            // liquid-glass-screensaver's notes).  An earlier sheet still
            // attached is ended first, so it cannot hold up the new one.
            let stale = SHEET.with(|cell| {
                cell.borrow().as_ref().and_then(|old| {
                    let window = old.window();
                    window.sheetParent().map(|parent| parent.endSheet(&window))
                })
            });
            let sheet = SettingsSheet::new(Settings::load(), mtm);
            let window = sheet.window();
            // The host may release this view as soon as it has the window
            // (System Settings asks a throwaway preview view), and the
            // sheet's controls hold their target weakly, so the controller
            // lives in `SHEET`, not in the view (fixed in NoSignal first).
            // The previous one goes now that nothing is shown by it.
            let previous = SHEET.with(|cell| cell.borrow_mut().replace(sheet));
            drop(previous);
            tracing::info!(stale = stale.is_some(), "settings sheet requested");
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
            // and stopped views stay still.
            // SAFETY: plain query on a fully initialised view.
            let animating = unsafe { self.isAnimating() };
            if !animating
                && !self.ivars().host_stopped.get()
                && bounds.size.width >= 1.0
                && bounds.size.height >= 1.0
                && self.window().is_some_and(|w| w.isVisible())
            {
                tracing::info!("drawn but never started: starting the animation");
                // SAFETY: plain call on a fully initialised view, on the main
                // thread; no borrow of the view's state is held here.
                unsafe { self.startAnimation() };
            }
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
fn leave_host(why: &str) {
    tracing::info!(why, "leaving the screen saver host process");
    std::process::exit(0);
}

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
            }
            tracing::info!("watching for the saver stopping and for sleep");
            this
        });
    });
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
    /// One per screen, left to right.
    screens: Vec<Retained<NSButton>>,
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
                monitors: iv
                    .screens
                    .iter()
                    .map(|b| b.state() == NSControlStateValueOn)
                    .collect(),
                ..Settings::default()
            };
            settings.set_minutes_index(index(&iv.minutes));
            settings.set_speed_index(index(&iv.speed));
            settings.set_cars_index(index(&iv.cars));
            let settings = settings.normalized();
            if let Err(e) = settings.save() {
                tracing::error!(error = %e, "could not save settings");
            }
            self.close();
        }

        #[unsafe(method(cancel:))]
        fn cancel(&self, _sender: Option<&AnyObject>) {
            self.close();
        }

        #[unsafe(method(levelChanged:))]
        fn level_changed(&self, _sender: Option<&AnyObject>) {
            self.update_minutes();
        }

        #[unsafe(method(screenToggled:))]
        fn screen_toggled(&self, _sender: Option<&AnyObject>) {
            self.keep_one_screen();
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
        let (w, h) = (440.0, 500.0);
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
            &strings(&["Normal", "Blueprint"]),
            LOOKS.iter().position(|&l| l == settings.look).unwrap_or(0) as isize,
        );

        y -= 40.0;
        label("Screens", 20.0, y + 3.0, 160.0);
        // One checkbox per screen, left to right as the desktop has them,
        // the primary marked; four to a row.
        let all = screens_left_to_right(mtm);
        let primary = all
            .iter()
            .position(|s| s.frame().origin.x == 0.0 && s.frame().origin.y == 0.0)
            .unwrap_or(0);
        let screens: Vec<Retained<NSButton>> = (0..all.len().max(1))
            .map(|i| {
                let title = if i == primary {
                    format!("{} (main)", i + 1)
                } else {
                    (i + 1).to_string()
                };
                // SAFETY: no target yet; it is set once `this` exists.
                let b = unsafe {
                    NSButton::checkboxWithTitle_target_action(
                        &NSString::from_str(&title),
                        None,
                        None,
                        mtm,
                    )
                };
                let (col, row) = (i % 4, i / 4);
                b.setFrame(NSRect::new(
                    NSPoint::new(180.0 + col as f64 * 62.0, y - row as f64 * 24.0),
                    NSSize::new(if i == primary { 90.0 } else { 60.0 }, 26.0),
                ));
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
            screens,
        });
        // SAFETY: NSObject's plain init.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };
        // SAFETY: the target is `this`, kept alive in `SHEET` until the
        // next sheet replaces this one, after this sheet has ended.
        unsafe {
            this.ivars().level.setTarget(Some(&this));
            this.ivars().level.setAction(Some(sel!(levelChanged:)));
            for b in &this.ivars().screens {
                b.setTarget(Some(&this));
                b.setAction(Some(sel!(screenToggled:)));
            }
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

    /// Every screen off is not allowed: the first comes back on.
    fn keep_one_screen(&self) {
        let screens = &self.ivars().screens;
        if !screens.iter().any(|b| b.state() == NSControlStateValueOn)
            && let Some(first) = screens.first()
        {
            first.setState(NSControlStateValueOn);
        }
    }

    /// Minutes per level only matter when the level is random.
    fn update_minutes(&self) {
        let iv = self.ivars();
        iv.minutes.setEnabled(iv.level.indexOfSelectedItem() == 0);
    }

    /// End the sheet the way the host began it, so its completion handler
    /// runs and System Settings can show the sheet again later.  The
    /// controller stays in `SHEET` until the next click replaces it.
    fn close(&self) {
        let window = self.ivars().window.clone();
        let parent = window.sheetParent();
        match &parent {
            Some(parent) => parent.endSheet(&window),
            None => window.orderOut(None),
        }
        tracing::info!(had_parent = parent.is_some(), "settings sheet closed");
    }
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

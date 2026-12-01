//! NoSignal as a macOS screen saver: a `ScreenSaverView` subclass that
//! legacyScreenSaver loads from `NoSignal.saver`.
//!
//! macOS creates one view per screen in the same process.  All views share
//! one [`Engine`], so the channel changes ripple across monitors just as in
//! the stand-alone app.  Frames are rendered on the engine's threads; the
//! view only copies the latest one onto the screen from the host's
//! animation timer.

#![cfg(target_os = "macos")]

use std::cell::RefCell;
use std::sync::{Arc, Mutex};

use nosignal_core::settings::MAX_MONITORS;
use nosignal_core::{Command, Config, EffectsMode, Engine, Frame, Settings, Shuffle, Walk};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::AnyObject;
use objc2::{
    AnyThread, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    sel,
};
use objc2_app_kit::{
    NSBackingStoreType, NSBitmapImageRep, NSButton, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSDeviceRGBColorSpace, NSPopUpButton, NSScreen, NSTextField, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{
    NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSTimeInterval,
};
use objc2_screen_saver::ScreenSaverView;

/// One engine shared by every view in the process, so that multi-monitor
/// choreography works.  Each view takes the monitor index of the screen it
/// is on, counted left to right.
struct Shared {
    engine: Arc<Engine>,
    next_index: usize,
    monitors: usize,
    /// Views currently attached; when it drops to zero the next activation
    /// starts a fresh engine instead of joining a stale one.
    live: usize,
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

/// The screens left to right, as the settings count them.
fn screens_left_to_right(mtm: MainThreadMarker) -> Vec<Retained<NSScreen>> {
    let mut screens: Vec<Retained<NSScreen>> = NSScreen::screens(mtm).iter().collect();
    screens.sort_by(|a, b| {
        let (fa, fb) = (a.frame(), b.frame());
        fa.origin
            .x
            .partial_cmp(&fb.origin.x)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                fa.origin
                    .y
                    .partial_cmp(&fb.origin.y)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    screens
}

/// Which monitor (left to right) a view's window is on.
fn monitor_index(view: &NSView, mtm: MainThreadMarker) -> usize {
    let Some(screen) = view.window().and_then(|w| w.screen()) else {
        return 0;
    };
    let origin = screen.frame().origin;
    screens_left_to_right(mtm)
        .iter()
        .position(|s| s.frame().origin == origin)
        .unwrap_or(0)
}

/// Join the shared engine, or start one sized for all screens.  A preview
/// view (the little picture in System Settings) gets an engine of its own.
fn attach(is_preview: bool, monitor: usize, mtm: MainThreadMarker) -> Option<(Arc<Engine>, usize)> {
    let mut config = Config::default();
    config.apply_settings(&Settings::load());
    if is_preview {
        // The preview is one little set, whatever the monitor switches say.
        config.engine.enabled.clear();
    }
    config.engine.seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_nanos() as u64);
    let start = |monitors: usize| -> Option<Arc<Engine>> {
        let (stations, lineup) = config.prepare().ok()?;
        // The host's animation timer polls for frames; nothing to wake.
        Some(Arc::new(Engine::start(
            &config.engine,
            stations,
            lineup,
            monitors,
            |_| {},
        )))
    };
    if is_preview {
        return start(1).map(|e| (e, 0));
    }
    let mut guard = SHARED.lock().ok()?;
    let screens = NSScreen::screens(mtm).len().max(1);
    let fresh = !matches!(&*guard, Some(s) if s.live > 0 && s.next_index < s.monitors);
    if fresh {
        let engine = start(screens)?;
        *guard = Some(Shared {
            engine,
            next_index: 0,
            monitors: screens,
            live: 0,
        });
    }
    let shared = guard.as_mut()?;
    shared.next_index += 1;
    shared.live += 1;
    Some((Arc::clone(&shared.engine), monitor.min(screens - 1)))
}

struct State {
    engine: Arc<Engine>,
    index: usize,
    last: Option<Frame>,
    /// RGBA copy of the last frame for `NSBitmapImageRep`.
    rgba: Vec<u8>,
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(f) = self.last.take() {
            self.engine.recycle(self.index, f.buf);
        }
        if let Ok(mut guard) = SHARED.lock()
            && let Some(shared) = guard.as_mut()
            && Arc::ptr_eq(&shared.engine, &self.engine)
        {
            shared.live = shared.live.saturating_sub(1);
        }
    }
}

struct Ivars {
    state: RefCell<Option<State>>,
    /// Whether this screen runs the saver (otherwise it stays black).
    enabled: std::cell::Cell<bool>,
    /// The settings sheet while it is open.
    sheet: RefCell<Option<Retained<SettingsSheet>>>,
}

define_class!(
    // SAFETY:
    // - ScreenSaverView's subclassing requirement is to override
    //   initWithFrame:isPreview:, which we do.
    // - NoSignalView does not implement Drop (its ivars do the cleanup).
    #[unsafe(super(ScreenSaverView, NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "NoSignalView"]
    #[ivars = Ivars]
    struct NoSignalView;

    unsafe impl NSObjectProtocol for NoSignalView {}

    impl NoSignalView {
        #[unsafe(method_id(initWithFrame:isPreview:))]
        fn init_with_frame_is_preview(this: Allocated<Self>, frame: NSRect, is_preview: bool) -> Option<Retained<Self>> {
            let this = this.set_ivars(Ivars {
                state: RefCell::new(None),
                enabled: std::cell::Cell::new(true),
                sheet: RefCell::new(None),
            });
            // SAFETY: calling the superclass's designated initializer.
            let this: Option<Retained<Self>> = unsafe { msg_send![super(this), initWithFrame: frame, isPreview: is_preview] };
            this.map(|this| {
                let mtm = MainThreadMarker::from(&*this);
                let monitor = if is_preview { 0 } else { monitor_index(&this, mtm) };
                let enabled = is_preview || Settings::load().monitor_enabled(monitor);
                this.ivars().enabled.set(enabled);
                if enabled && let Some((engine, index)) = attach(is_preview, monitor, mtm) {
                    *this.ivars().state.borrow_mut() = Some(State {
                        engine,
                        index,
                        last: None,
                        rgba: Vec::new(),
                    });
                }
                // SAFETY: plain setter on a fully initialised view.
                unsafe { this.setAnimationTimeInterval(1.0 / 30.0 as NSTimeInterval) };
                this.send_size();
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
            let sheet = SettingsSheet::new(Settings::load(), mtm);
            let window = sheet.window();
            *self.ivars().sheet.borrow_mut() = Some(sheet);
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
            self.send_size();
        }

        #[unsafe(method(stopAnimation))]
        fn stop_animation(&self) {
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), stopAnimation] };
        }

        #[unsafe(method(setFrameSize:))]
        fn set_frame_size(&self, size: objc2_foundation::NSSize) {
            // SAFETY: calling the superclass implementation.
            let _: () = unsafe { msg_send![super(self), setFrameSize: size] };
            self.send_size();
        }

        #[unsafe(method(animateOneFrame))]
        fn animate_one_frame(&self) {
            let mut guard = self.ivars().state.borrow_mut();
            let Some(state) = guard.as_mut() else { return };
            if let Some(frame) = state.engine.take_frame(state.index) {
                if let Some(old) = state.last.replace(frame) {
                    state.engine.recycle(state.index, old.buf);
                }
                drop(guard);
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty: NSRect) {
            let bounds = self.bounds();
            let has_frame = self.ivars().state.borrow().as_ref().is_some_and(|s| s.last.is_some());
            if !has_frame {
                NSColor::blackColor().setFill();
                objc2_app_kit::NSRectFill(bounds);
                return;
            }
            // Our pixels are 0x00RRGGBB; NSBitmapImageRep wants RGB(A) bytes.
            let mut guard = self.ivars().state.borrow_mut();
            let Some(state) = guard.as_mut() else { return };
            let Some(frame) = state.last.as_ref() else { return };
            let (w, h) = (frame.width as usize, frame.height as usize);
            let rgba = &mut state.rgba;
            rgba.resize(w * h * 4, 0xff);
            for (dst, px) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&frame.buf) {
                dst[0] = (px >> 16) as u8;
                dst[1] = (px >> 8) as u8;
                dst[2] = *px as u8;
            }
            let mut planes: [*mut u8; 5] = [rgba.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()];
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

/// The controls of the settings sheet.
struct SheetIvars {
    window: Retained<NSWindow>,
    shuffle: Retained<NSPopUpButton>,
    walk: Retained<NSPopUpButton>,
    ripple: Retained<NSPopUpButton>,
    effects: Retained<NSPopUpButton>,
    monitors: Vec<Retained<NSButton>>,
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements; SettingsSheet does
    // not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "NoSignalSettingsSheet"]
    #[ivars = SheetIvars]
    struct SettingsSheet;

    unsafe impl NSObjectProtocol for SettingsSheet {}

    impl SettingsSheet {
        #[unsafe(method(save:))]
        fn save(&self, _sender: Option<&AnyObject>) {
            let iv = self.ivars();
            let index = |popup: &NSPopUpButton| popup.indexOfSelectedItem().max(0) as usize;
            let mut settings = Settings {
                shuffle: Shuffle::from_index(index(&iv.shuffle)),
                walk: Walk::from_index(index(&iv.walk)),
                effects: EffectsMode::from_index(index(&iv.effects)),
                monitors: std::array::from_fn(|i| {
                    iv.monitors.get(i).is_none_or(|b| b.state() == NSControlStateValueOn)
                }),
                ..Settings::default()
            };
            settings.set_ripple_index(index(&iv.ripple));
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
    }
);

impl SettingsSheet {
    /// Build the sheet showing `settings`.
    fn new(settings: Settings, mtm: MainThreadMarker) -> Retained<Self> {
        let (w, h) = (440.0, 330.0);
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
        let content = window.contentView().expect("a window has a content view");
        let label = |text: &str, x: f64, y: f64, width: f64| {
            let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            l.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(width, 20.0)));
            content.addSubview(&l);
        };
        let popup = |x: f64, y: f64, width: f64, items: &[&str], selected: isize| {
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

        let mut y = h - 44.0;
        label("Channel order", 20.0, y + 3.0, 160.0);
        let shuffle = popup(
            180.0,
            y,
            240.0,
            &[
                "Shuffle once per launch",
                "Reshuffle every full cycle",
                "Completely random",
            ],
            settings.shuffle.index() as isize,
        );
        y -= 40.0;
        label("Monitors, left to right", 20.0, y + 3.0, 180.0);
        let mut monitors = Vec::new();
        for i in 0..MAX_MONITORS {
            // SAFETY: no target or action; the state is read back on save.
            let b = unsafe {
                NSButton::checkboxWithTitle_target_action(
                    &NSString::from_str(&format!("{}", i + 1)),
                    None,
                    None,
                    mtm,
                )
            };
            b.setFrame(NSRect::new(
                NSPoint::new(180.0 + i as f64 * 60.0, y),
                NSSize::new(56.0, 26.0),
            ));
            b.setState(if settings.monitor_enabled(i) {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            });
            content.addSubview(&b);
            monitors.push(b);
        }
        y -= 40.0;
        label("Walk across monitors", 20.0, y + 3.0, 160.0);
        let walk = popup(
            180.0,
            y,
            240.0,
            &[
                "Left to right",
                "Right to left",
                "Random direction each time",
            ],
            settings.walk.index() as isize,
        );
        y -= 40.0;
        label("Transition delay", 20.0, y + 3.0, 160.0);
        let ripple = popup(
            180.0,
            y,
            240.0,
            &["Half a second", "One second", "Three seconds"],
            settings.ripple_index() as isize,
        );
        y -= 40.0;
        label("Reception effects", 20.0, y + 3.0, 160.0);
        let effects = popup(
            180.0,
            y,
            240.0,
            &[
                "Random on every tune",
                "Stick to the channel",
                "The same on all monitors",
            ],
            settings.effects.index() as isize,
        );

        let this = Self::alloc(mtm).set_ivars(SheetIvars {
            window,
            shuffle,
            walk,
            ripple,
            effects,
            monitors,
        });
        // SAFETY: NSObject's plain init.
        let this: Retained<Self> = unsafe { msg_send![super(this), init] };

        let button = |title: &str, x: f64, action: objc2::runtime::Sel| {
            // SAFETY: the target is `this`, kept alive by the view that owns
            // the sheet for as long as the sheet is up.
            let b = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(&this),
                    Some(action),
                    mtm,
                )
            };
            b.setFrame(NSRect::new(NSPoint::new(x, 16.0), NSSize::new(96.0, 32.0)));
            content.addSubview(&b);
            b
        };
        let cancel = button("Cancel", w - 220.0, sel!(cancel:));
        let save = button("Save", w - 116.0, sel!(save:));
        save.setKeyEquivalent(&NSString::from_str("\r"));
        cancel.setKeyEquivalent(&NSString::from_str("\u{1b}"));
        this
    }

    fn window(&self) -> Retained<NSWindow> {
        self.ivars().window.clone()
    }

    fn close(&self) {
        let window = &self.ivars().window;
        if let Some(parent) = window.sheetParent() {
            parent.endSheet(window);
        } else {
            window.close();
        }
    }
}

/// `define_class!` creates the Objective-C class lazily, on first use from
/// Rust.  legacyScreenSaver looks the principal class up by name as soon as
/// the bundle loads, so register it from a static initializer.
unsafe extern "C" fn register_class() {
    // Log to stderr, which the screen-saver host forwards to the system log.
    let _ = tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_target(false)
        .compact()
        .try_init();
    let _ = NoSignalView::class();
}

#[used]
#[unsafe(link_section = "__DATA,__mod_init_func")]
static REGISTER_CLASS: unsafe extern "C" fn() = register_class;

impl NoSignalView {
    /// Tell the engine how many device pixels this view covers.
    fn send_size(&self) {
        if !self.ivars().enabled.get() {
            return;
        }
        let guard = self.ivars().state.borrow();
        let Some(state) = guard.as_ref() else { return };
        let size = self.convertSizeToBacking(self.bounds().size);
        let (w, h) = (
            size.width.round().max(1.0) as u32,
            size.height.round().max(1.0) as u32,
        );
        state.engine.send(
            state.index,
            Command::Resize {
                width: w,
                height: h,
            },
        );
    }
}

//! The Windows settings dialog (`/c`, the control panel's Settings
//! button): plain Win32 controls, the same rows as the macOS sheet.
//! Elsewhere `--configure` prints the settings file.

#![cfg(windows)]

use anyhow::Result;
use drivey_core::camera::Mount;
use drivey_core::car::DrivingSide;
use drivey_core::levels;
use drivey_core::settings::{
    CARS_CHOICES, LOOK_NAMES, LOOKS, RANDOM, SPEED_CHOICES, Settings, with_boxes,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, COLOR_BTNFACE, CreateFontW, DEFAULT_CHARSET,
    DEFAULT_PITCH, DeleteObject, EnumDisplayMonitors, FF_DONTCARE, FW_BOLD, FW_NORMAL,
    GetMonitorInfoW, GetSysColorBrush, HBRUSH, HDC, HFONT, HMONITOR, MONITORINFO,
    OUT_DEFAULT_PRECIS, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForSystem, GetDpiForWindow,
    SetProcessDpiAwarenessContext,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON,
    CB_ADDSTRING, CB_GETCURSEL, CB_SETCURSEL, CBN_SELCHANGE, CBS_DROPDOWNLIST, CreateWindowExW,
    DC_HASDEFID, DM_GETDEFID, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetMessageW, GetSystemMetrics, GetWindowLongPtrW, HMENU, IDC_ARROW, IDC_HAND, IDCANCEL, IDOK,
    IsDialogMessageW, LoadCursorW, MB_ICONERROR, MB_OK, MONITORINFOF_PRIMARY, MSG, MessageBoxW,
    PostQuitMessage, RegisterClassW, SM_CXSCREEN, SM_CYSCREEN, STN_CLICKED, SW_SHOWNORMAL,
    SendMessageW, SetCursor, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage,
    WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY,
    WM_SETCURSOR, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME, WS_OVERLAPPED,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};

/// Static-control styles (`winuser.h`; windows-sys keeps them in a
/// module of their own).
const SS_LEFT: WINDOW_STYLE = 0x0000;
const SS_CENTER: WINDOW_STYLE = 0x0001;
const SS_RIGHT: WINDOW_STYLE = 0x0002;
const SS_NOTIFY: WINDOW_STYLE = 0x0100;
/// `BST_CHECKED`.
const CHECKED: usize = 1;

/// Control identifiers.
const ID_LEVEL: u16 = 100;
const ID_MINUTES: u16 = 101;
const ID_SPEED: u16 = 102;
const ID_CARS: u16 = 103;
const ID_SIDE: u16 = 104;
const ID_CAMERA: u16 = 105;
const ID_DASHBOARD: u16 = 106;
const ID_LINK: u16 = 107;
const ID_LOOK: u16 = 108;
const ID_WEATHER: u16 = 109;
/// The screen checkboxes: `ID_SCREEN + index`.
const ID_SCREEN: u16 = 200;

/// Where the link goes.
const PATREON: &str = "https://patreon.com/k_dutch";

/// Popup order of the enums, as on the Mac.
const SIDES: [DrivingSide; 2] = [DrivingSide::Right, DrivingSide::Left];
const MOUNTS: [Mount; 3] = [Mount::Driver, Mount::Hood, Mount::Chase];

/// NUL-terminated UTF-16.
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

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

/// A monitor: its position on the desktop and whether it is the primary.
struct Monitor {
    x: i32,
    y: i32,
    primary: bool,
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut windows_sys::Win32::Foundation::RECT,
    data: LPARAM,
) -> windows_sys::core::BOOL {
    let empty = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: empty,
        rcWork: empty,
        dwFlags: 0,
    };
    // SAFETY: `info` is a sized MONITORINFO and `monitor` the handle the
    // enumeration passed.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } != 0 {
        // SAFETY: `data` is the `&mut Vec<Monitor>` that `monitors` passed
        // to the enumeration, which outlives it.
        let list = unsafe { &mut *(data as *mut Vec<Monitor>) };
        list.push(Monitor {
            x: info.rcMonitor.left,
            y: info.rcMonitor.top,
            primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    1
}

/// The monitors left to right (then top to bottom), as the saver counts
/// them (winit sorts its monitors the same way).
fn monitors() -> Vec<Monitor> {
    let mut list: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only touches the vector passed through `data`
    // for the duration of the call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect_monitor),
            &mut list as *mut Vec<Monitor> as LPARAM,
        );
    }
    list.sort_by_key(|m| (m.x, m.y));
    if list.is_empty() {
        list.push(Monitor {
            x: 0,
            y: 0,
            primary: true,
        });
    }
    list
}

/// The dialog's state, hung on the window.
struct Dialog {
    level: HWND,
    minutes: HWND,
    speed: HWND,
    cars: HWND,
    side: HWND,
    camera: HWND,
    dashboard: HWND,
    look: HWND,
    weather: HWND,
    /// One checkbox per screen, left to right.
    screens: Vec<HWND>,
    link: HWND,
    fonts: Vec<HFONT>,
    hand: windows_sys::Win32::UI::WindowsAndMessaging::HCURSOR,
    /// What the dialog started from.
    settings: Settings,
    /// Whether Save wrote the file (a `Cell`: the state is only ever
    /// reached through shared references, see `dialog`).
    saved: std::cell::Cell<bool>,
}

impl Dialog {
    /// The settings as the controls stand.
    fn read(&self) -> Settings {
        let pick = |combo: HWND| {
            // SAFETY: `combo` is a live combo box of this dialog.
            unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) }.max(0) as usize
        };
        let mut s = self.settings.clone();
        let names = levels::rotation_names();
        s.level = match pick(self.level) {
            0 => RANDOM.to_string(),
            i => names
                .get(i - 1)
                .map_or_else(|| self.settings.level.clone(), |n| n.to_string()),
        };
        s.set_minutes_index(pick(self.minutes));
        s.set_speed_index(pick(self.speed));
        s.set_cars_index(pick(self.cars));
        s.side = SIDES.get(pick(self.side)).copied().unwrap_or_default();
        s.camera = MOUNTS.get(pick(self.camera)).copied().unwrap_or_default();
        // SAFETY: a live checkbox of this dialog.
        s.dashboard =
            unsafe { SendMessageW(self.dashboard, BM_GETCHECK, 0, 0) } as usize == CHECKED;
        s.look = LOOKS.get(pick(self.look)).copied().unwrap_or_default();
        // SAFETY: a live checkbox of this dialog.
        s.weather = unsafe { SendMessageW(self.weather, BM_GETCHECK, 0, 0) } as usize == CHECKED;
        s.monitors = with_boxes(&self.settings.monitors, &self.screens_on());
        s.normalized()
    }

    /// The screen checkboxes' states.
    fn screens_on(&self) -> Vec<bool> {
        self.screens
            .iter()
            // SAFETY: live checkboxes of this dialog.
            .map(|&c| unsafe { SendMessageW(c, BM_GETCHECK, 0, 0) } as usize == CHECKED)
            .collect()
    }

    /// Minutes per level only matter when the level is random.
    fn update_enabled(&self) {
        // SAFETY: live controls of this dialog.
        unsafe {
            let random = SendMessageW(self.level, CB_GETCURSEL, 0, 0) == 0;
            EnableWindow(self.minutes, i32::from(random));
        }
    }
}

/// The dialog the state hangs on, if the window has one yet.
unsafe fn dialog<'a>(hwnd: HWND) -> Option<&'a Dialog> {
    // SAFETY: GWLP_USERDATA holds either 0 or the `Box<Dialog>` pointer
    // `run` set before any control existed, and the box outlives the
    // window.
    let p = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Dialog;
    // SAFETY: as above.  Only shared references are handed out (the one
    // field that changes, `saved`, is a `Cell`), so the nested calls
    // Windows makes into the window procedure while a handler runs (Save
    // destroys the window, which sends WM_DESTROY at once) may hold
    // overlapping references; all on this one thread.
    unsafe { p.as_ref() }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: a window procedure called by the system on the dialog's
    // thread with that window's handle.
    let state = unsafe { dialog(hwnd) };
    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xffff) as u16;
            let code = (wparam >> 16) as u16;
            match (id, code) {
                (ID_LEVEL, c) if u32::from(c) == CBN_SELCHANGE => {
                    if let Some(d) = state {
                        d.update_enabled();
                    }
                }
                (ID_LINK, c) if u32::from(c) == STN_CLICKED => {
                    let (verb, url) = (wide("open"), wide(PATREON));
                    // SAFETY: NUL-terminated strings; null parameters are
                    // allowed.
                    unsafe {
                        ShellExecuteW(
                            hwnd,
                            verb.as_ptr(),
                            url.as_ptr(),
                            std::ptr::null(),
                            std::ptr::null(),
                            SW_SHOWNORMAL,
                        );
                    }
                }
                (id, _) if i32::from(id) == IDOK => {
                    // Save always saves, whatever the screen boxes say:
                    // they tick freely, and none ticked is saved as the
                    // first on (`Settings::normalized`).  The owner's rule
                    // for all his savers (2026-12-11); refusing with a
                    // message still left users stuck.
                    if let Some(d) = state {
                        let settings = d.read();
                        match settings.save() {
                            Ok(()) => {
                                tracing::info!(
                                    level = settings.level,
                                    minutes = settings.minutes,
                                    speed_mph = settings.speed,
                                    cars = settings.cars,
                                    "settings saved from the dialog"
                                );
                                d.saved.set(true);
                                // SAFETY: our own live window.
                                unsafe { DestroyWindow(hwnd) };
                            }
                            Err(e) => {
                                tracing::error!(error = %e, "saving settings");
                                let (text, title) =
                                    (wide(&format!("Could not save: {e}")), wide("Drivey"));
                                // SAFETY: NUL-terminated strings.
                                unsafe {
                                    MessageBoxW(
                                        hwnd,
                                        text.as_ptr(),
                                        title.as_ptr(),
                                        MB_OK | MB_ICONERROR,
                                    );
                                }
                            }
                        }
                    }
                }
                (id, _) if i32::from(id) == IDCANCEL => {
                    // SAFETY: our own live window.
                    unsafe { DestroyWindow(hwnd) };
                }
                _ => {}
            }
            0
        }
        WM_CTLCOLORSTATIC => {
            // The link in blue on the dialog's background.
            if state.is_some_and(|d| lparam as HWND == d.link) {
                let hdc = wparam as HDC;
                // SAFETY: `hdc` is the device context the system passes
                // for the static control being painted.
                unsafe {
                    SetTextColor(hdc, 0x00cc_6600);
                    SetBkMode(hdc, TRANSPARENT as i32);
                    return GetSysColorBrush(COLOR_BTNFACE) as LRESULT;
                }
            }
            // SAFETY: forwarding to the default procedure.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_SETCURSOR => {
            if let Some(d) = state
                && wparam as HWND == d.link
            {
                // SAFETY: a cursor handle loaded in `run`.
                unsafe { SetCursor(d.hand) };
                return 1;
            }
            // SAFETY: forwarding to the default procedure.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        DM_GETDEFID => (IDOK as LRESULT) | ((DC_HASDEFID as LRESULT) << 16),
        WM_CLOSE => {
            // SAFETY: our own live window.
            unsafe { DestroyWindow(hwnd) };
            0
        }
        WM_DESTROY => {
            // SAFETY: ends the message loop in `run`.
            unsafe { PostQuitMessage(0) };
            0
        }
        // SAFETY: forwarding to the default procedure.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Show the dialog over `parent` (the control panel's window, if the
/// host gave one) and run it to the end.  Returns whether Save was
/// pressed.
pub fn run(parent: Option<isize>) -> Result<bool> {
    let settings = Settings::load();
    // SAFETY: plain calls with no pointers (a failure to set the DPI
    // mode only means a scaled window).
    let (instance, dpi) = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        (GetModuleHandleW(std::ptr::null()), GetDpiForSystem())
    };
    let scale = |x: i32| x * dpi as i32 / 96;
    let font = |points: i32, weight: i32, underline: bool| -> HFONT {
        let face = wide("Segoe UI");
        // SAFETY: a NUL-terminated face name; the other arguments are
        // plain numbers.
        unsafe {
            CreateFontW(
                -(points * dpi as i32 / 72),
                0,
                0,
                0,
                weight,
                0,
                u32::from(underline),
                0,
                u32::from(DEFAULT_CHARSET),
                u32::from(OUT_DEFAULT_PRECIS),
                u32::from(CLIP_DEFAULT_PRECIS),
                u32::from(CLEARTYPE_QUALITY),
                u32::from(DEFAULT_PITCH | FF_DONTCARE),
                face.as_ptr(),
            )
        }
    };
    let normal = font(9, FW_NORMAL as i32, false);
    let bold = font(11, FW_BOLD as i32, false);
    let small = font(8, FW_NORMAL as i32, true);

    let class_name = wide("DriveyConfigure");
    // SAFETY: the class name outlives the registration call; the
    // procedure is a valid `WNDPROC`; the background is a system colour
    // brush index as `winuser.h` allows.
    let class = unsafe {
        WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE as usize + 1) as HBRUSH,
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
        }
    };
    // SAFETY: a fully initialised class description.
    if unsafe { RegisterClassW(&class) } == 0 {
        anyhow::bail!("registering the dialog's window class");
    }

    // Layout in logical pixels.
    const WIDTH: i32 = 440;
    const MARGIN: i32 = 16;
    const LABEL_W: i32 = 150;
    const ROW: i32 = 34;
    let control_x = MARGIN + LABEL_W + 4;
    let control_w = WIDTH - MARGIN - control_x;
    let rows = 8;
    let all = monitors();
    let screen_rows = (all.len() as i32 - 1) / 4;
    let height = 48 + rows * ROW + 22 * screen_rows + 30 + 30 + 44 + 28;

    let style = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let ex_style: WINDOW_EX_STYLE = WS_EX_DLGMODALFRAME;
    let mut rect = windows_sys::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: scale(WIDTH),
        bottom: scale(height),
    };
    // SAFETY: a valid rect pointer and plain styles.
    unsafe { AdjustWindowRectEx(&mut rect, style, 0, ex_style) };
    let (outer_w, outer_h) = (rect.right - rect.left, rect.bottom - rect.top);
    // SAFETY: plain queries.
    let (screen_w, screen_h) =
        unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let title = wide(&format!("drivey-scr v{}", env!("CARGO_PKG_VERSION")));
    let owner: HWND = parent.map_or(std::ptr::null_mut(), |h| h as HWND);
    // SAFETY: the class is registered and the strings are NUL-terminated;
    // `owner` is the handle the host passed or null.
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class_name.as_ptr(),
            title.as_ptr(),
            style,
            ((screen_w - outer_w) / 2).max(0),
            ((screen_h - outer_h) / 2).max(0),
            outer_w,
            outer_h,
            owner,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if hwnd.is_null() {
        anyhow::bail!("creating the dialog window");
    }

    let child = |class: &str,
                 text: &str,
                 style: WINDOW_STYLE,
                 id: u16,
                 x: i32,
                 y: i32,
                 w: i32,
                 h: i32|
     -> HWND {
        let (class, text) = (wide(class), wide(text));
        // SAFETY: `hwnd` is the live parent; strings are NUL-terminated;
        // the id travels in the menu slot as child windows require.
        let c = unsafe {
            CreateWindowExW(
                0,
                class.as_ptr(),
                text.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                scale(x),
                scale(y),
                scale(w),
                scale(h),
                hwnd,
                id as usize as HMENU,
                instance,
                std::ptr::null(),
            )
        };
        // SAFETY: a live child; the font handle stays valid until `run`
        // deletes it after the window is gone.
        unsafe { SendMessageW(c, WM_SETFONT, normal as usize, 1) };
        c
    };
    let combo = |id: u16, y: i32, items: &[String], selected: usize| -> HWND {
        let c = child(
            "COMBOBOX",
            "",
            CBS_DROPDOWNLIST as WINDOW_STYLE | WS_VSCROLL | WS_TABSTOP,
            id,
            control_x,
            y,
            control_w,
            ROW * 8,
        );
        for item in items {
            let item = wide(item);
            // SAFETY: a live combo box and a NUL-terminated string.
            unsafe { SendMessageW(c, CB_ADDSTRING, 0, item.as_ptr() as LPARAM) };
        }
        // SAFETY: a live combo box.
        unsafe { SendMessageW(c, CB_SETCURSEL, selected, 0) };
        c
    };
    let label = |text: &str, y: i32| {
        child("STATIC", text, SS_LEFT, 0, MARGIN, y + 6, LABEL_W, 20);
    };

    let heading = child(
        "STATIC",
        &format!("drivey-scr v{}", env!("CARGO_PKG_VERSION")),
        SS_CENTER,
        0,
        MARGIN,
        12,
        WIDTH - 2 * MARGIN,
        24,
    );
    // SAFETY: a live child and a font that outlives the window.
    unsafe { SendMessageW(heading, WM_SETFONT, bold as usize, 1) };

    let mut y = 48;
    label("Level", y);
    let names = levels::rotation_names();
    let mut level_items = vec!["Random, changing every few minutes".to_string()];
    level_items.extend(names.iter().map(|n| pretty(n)));
    let level_selected = if settings.is_random() {
        0
    } else {
        names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(&settings.level))
            .map_or(0, |i| i + 1)
    };
    let level = combo(ID_LEVEL, y, &level_items, level_selected);
    y += ROW;
    label("Minutes per level", y);
    let minutes_items: Vec<String> = ["One minute", "Three minutes", "Ten minutes", "Never change"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let minutes = combo(ID_MINUTES, y, &minutes_items, settings.minutes_index());
    y += ROW;
    label("Speed", y);
    let speed_items: Vec<String> = SPEED_CHOICES
        .iter()
        .map(|mph| format!("{mph:.0} mph"))
        .collect();
    let speed = combo(ID_SPEED, y, &speed_items, settings.speed_index());
    y += ROW;
    label("Other cars", y);
    // The same choices as the macOS sheet: the numbers themselves.
    let cars_items: Vec<String> = CARS_CHOICES
        .iter()
        .map(|&n| {
            if n == 0 {
                "None".to_string()
            } else {
                n.to_string()
            }
        })
        .collect();
    let cars = combo(ID_CARS, y, &cars_items, settings.cars_index());
    y += ROW;
    label("Driving side", y);
    let side_items: Vec<String> = ["Right", "Left"].iter().map(|s| s.to_string()).collect();
    let side_selected = SIDES.iter().position(|s| *s == settings.side).unwrap_or(0);
    let side = combo(ID_SIDE, y, &side_items, side_selected);
    y += ROW;
    label("Camera, middle screen", y);
    let camera_items: Vec<String> = ["Driver's seat", "Hood", "Behind the car"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let camera_selected = MOUNTS
        .iter()
        .position(|m| *m == settings.camera)
        .unwrap_or(0);
    let camera = combo(ID_CAMERA, y, &camera_items, camera_selected);
    y += ROW;
    // In the same order as the macOS sheet: the dashboard right after the
    // camera it belongs to, then the screens.
    let dashboard = child(
        "BUTTON",
        "Dashboard in the driver's view",
        BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP,
        ID_DASHBOARD,
        control_x,
        y + 4,
        control_w,
        22,
    );
    // SAFETY: a live checkbox.
    unsafe { SendMessageW(dashboard, BM_SETCHECK, usize::from(settings.dashboard), 0) };
    y += 30;
    label("Look", y);
    let look_items: Vec<String> = LOOK_NAMES.iter().map(|s| s.to_string()).collect();
    let look_selected = LOOKS.iter().position(|l| *l == settings.look).unwrap_or(0);
    let look = combo(ID_LOOK, y, &look_items, look_selected);
    y += ROW;
    let weather = child(
        "BUTTON",
        "Weather: rain, snow and storms",
        BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP,
        ID_WEATHER,
        control_x,
        y - 2,
        control_w,
        22,
    );
    // SAFETY: a live checkbox.
    unsafe { SendMessageW(weather, BM_SETCHECK, usize::from(settings.weather), 0) };
    y += 30;
    label("Screens", y);
    // One checkbox per screen, left to right, the primary marked; four
    // to a row.
    // Each row laid out end to end by the boxes' real widths: at a fixed
    // 62-pixel pitch the 90-wide "(main)" box covered the next one, and
    // Windows gave that one's clicks to the first (found in Matrix Dreams,
    // 2026-12-12).  Four fit in the 254-pixel control column.
    let mut next_x = control_x;
    let screens: Vec<HWND> = all
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let title = if m.primary {
                format!("{} (main)", i + 1)
            } else {
                (i + 1).to_string()
            };
            let row = i / 4;
            if i % 4 == 0 {
                next_x = control_x;
            }
            let width = if m.primary { 90 } else { 46 };
            let x = next_x;
            next_x += width + 6;
            let c = child(
                "BUTTON",
                &title,
                BS_AUTOCHECKBOX as WINDOW_STYLE | WS_TABSTOP,
                ID_SCREEN + i as u16,
                x,
                y + 6 + row as i32 * 22,
                width,
                20,
            );
            // SAFETY: a live checkbox.
            unsafe { SendMessageW(c, BM_SETCHECK, usize::from(settings.monitor_on(i)), 0) };
            c
        })
        .collect();
    y += ROW + 22 * screen_rows;
    let button_w = 90;
    child(
        "BUTTON",
        "Save",
        BS_DEFPUSHBUTTON as WINDOW_STYLE | WS_TABSTOP,
        IDOK as u16,
        WIDTH - MARGIN - 2 * button_w - 8,
        y + 6,
        button_w,
        28,
    );
    child(
        "BUTTON",
        "Cancel",
        BS_PUSHBUTTON as WINDOW_STYLE | WS_TABSTOP,
        IDCANCEL as u16,
        WIDTH - MARGIN - button_w,
        y + 6,
        button_w,
        28,
    );
    y += 44;
    let link = child(
        "STATIC",
        "Support this project on Patreon",
        SS_RIGHT | SS_NOTIFY,
        ID_LINK,
        WIDTH - MARGIN - 220,
        y + 2,
        220,
        18,
    );
    // SAFETY: a live child and a font that outlives the window.
    unsafe { SendMessageW(link, WM_SETFONT, small as usize, 1) };

    // SAFETY: a stock cursor.
    let hand = unsafe { LoadCursorW(std::ptr::null_mut(), IDC_HAND) };
    let dialog = Box::new(Dialog {
        level,
        minutes,
        speed,
        cars,
        side,
        camera,
        dashboard,
        look,
        weather,
        screens,
        link,
        fonts: vec![normal, bold, small],
        hand,
        settings,
        saved: std::cell::Cell::new(false),
    });
    let dialog = Box::into_raw(dialog);
    // SAFETY: the pointer stays valid until after the message loop, when
    // it is turned back into a box below.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, dialog as isize);
        (*dialog).update_enabled();
        ShowWindow(hwnd, SW_SHOWNORMAL);
        SetForegroundWindow(hwnd);
    }
    // SAFETY: a live window.
    let window_dpi = unsafe { GetDpiForWindow(hwnd) };
    tracing::info!(dpi, window_dpi, parent = ?parent, "settings dialog open");

    // SAFETY: `MSG` is plain data for which all zeroes is valid.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    // SAFETY: the classic message loop; `msg` is a valid out-pointer and
    // the loop ends when `WM_DESTROY` posts the quit message.
    unsafe {
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    // SAFETY: the window is destroyed, so nothing dereferences the state
    // any more; the pointer came from `Box::into_raw` above.
    let dialog = unsafe { Box::from_raw(dialog) };
    for font in &dialog.fonts {
        // SAFETY: fonts created above and no longer selected anywhere.
        unsafe { DeleteObject(*font) };
    }
    Ok(dialog.saved.get())
}

//! The background app: tray icon, the snap bar while windows are dragged, and the keyboard
//! shortcuts.

use std::cell::RefCell;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, RegisterHotKey, UnregisterHotKey, VK_ESCAPE,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CURSORINFO, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW,
    DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW, EVENT_SYSTEM_MOVESIZEEND,
    EVENT_SYSTEM_MOVESIZESTART, GUI_INMOVESIZE, GUITHREADINFO, GetCursorInfo, GetCursorPos,
    GetForegroundWindow, GetGUIThreadInfo, GetMessageW, GetWindowThreadProcessId, HICON,
    IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE, IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR,
    LoadCursorW, LoadImageW, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW,
    OBJID_WINDOW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SM_CXSMICON, SetForegroundWindow, SetMenuDefaultItem, SetTimer, TPM_NONOTIFY, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WINEVENT_OUTOFCONTEXT,
    WINEVENT_SKIPOWNPROCESS, WM_APP, WM_COPYDATA, WM_DESTROY, WM_HOTKEY, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::hotkeys::{self, Combo};
use crate::i18n::{self, tr};
use crate::monitors::{self, Monitor};
use crate::place;
use crate::settings::{Preset, Settings};
use crate::snapbar::SnapBar;
use crate::system;
use crate::zonekeys;

const WM_TRAY: u32 = WM_APP + 1;
/// From the settings window, after it saved a change to the keyboard shortcuts: read the
/// settings again and take the keys again. The answer is the mask of the keys that place
/// windows another app holds (`hotkeys::bit`). With wparam 1, let go of every key while the
/// window records a shortcut, for `SUSPEND_LIMIT` at most.
pub const WM_SHORTCUTS: u32 = WM_APP + 2;
/// From the thread that placed a window, when Windows refused: wparam 1 when the window runs
/// as administrator.
const WM_PLACE_FAILED: u32 = WM_APP + 3;
/// `COPYDATASTRUCT::dwData` of what went wrong in a `preset` started without a console, to show
/// as a notification.
pub const PROBLEMS: usize = 0x5348_4F4A;
/// Hotkey ids of preset keyboard shortcuts: `PRESET_KEY + index`. The keys that place windows
/// use 1 to 24.
const PRESET_KEY: i32 = 100;
const FLASH_TIMER: usize = 2;
const SUSPEND_TIMER: usize = 3;
/// Should the settings window close while recording, the keys come back after this.
const SUSPEND_LIMIT: u32 = 15_000;
/// The window class of the background app's hidden window, which other processes look for.
pub const CLASS: &str = "ShojiScreens.App";

/// A name only one background app may use. In debug builds, `SHOJISCREENS_INSTANCE` gives a test
/// copy names of its own, so it runs next to the installed one.
pub fn instance(name: &str) -> HSTRING {
    let test = cfg!(debug_assertions)
        .then(|| std::env::var("SHOJISCREENS_INSTANCE").ok())
        .flatten();
    match test {
        Some(suffix) => HSTRING::from(format!("{name}.{suffix}")),
        None => HSTRING::from(name),
    }
}
const ID_PAUSE: usize = 1;
const ID_QUIT: usize = 2;
const ID_SETTINGS: usize = 3;
/// Preset menu items: `ID_PRESET + index`.
const ID_PRESET: usize = 100;
const DRAG_TIMER: usize = 1;

static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

struct App {
    hwnd: HWND,
    icon: HICON,
    paused: bool,
    settings: Settings,
    bar: SnapBar,
    drag: Option<Drag>,
    /// The hotkey ids taken, and the preset id of each preset key among them.
    registered: Vec<i32>,
    preset_keys: Vec<(i32, String)>,
    /// The keys that place windows another app holds, as a mask of `hotkeys::bit`.
    taken: u32,
    /// Where the mini snap bar showed last.
    flashed: Option<Monitor>,
    /// The settings window records a keyboard shortcut: the keys are let go meanwhile.
    suspended: bool,
}

struct Drag {
    hwnd: HWND,
    monitors: Vec<Monitor>,
}

/// Runs `f` on the app, unless the app is already in use further up the stack.
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|a| a.try_borrow_mut().ok()?.as_mut().map(f))
}

pub fn run() -> ExitCode {
    unsafe {
        let _mutex = CreateMutexW(None, false, &instance(r"Local\ShojiScreens.Background"));
        // Already running: launching it again opens the settings.
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return crate::ui::run();
        }
        match start() {
            Ok(hook) => {
                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                let _ = UnhookWinEvent(hook);
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("error: {e}");
                ExitCode::FAILURE
            }
        }
    }
}

fn start() -> windows::core::Result<HWINEVENTHOOK> {
    unsafe {
        // For the mini snap bar's screen reader announcements.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let instance = GetModuleHandleW(None)?.into();
        let class = self::instance(CLASS);
        let class = PCWSTR(class.as_ptr());
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(app_proc),
            hInstance: instance,
            lpszClassName: class,
            ..Default::default()
        });
        // A hidden top-level window, not a message-only one: it must receive TaskbarCreated.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class,
            w!("ShojiScreens"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        TASKBAR_CREATED.store(
            RegisterWindowMessageW(w!("TaskbarCreated")),
            Ordering::Relaxed,
        );
        // Should this app run as administrator, the settings window and `preset` still reach it.
        // Only then: otherwise apps of a lower integrity, such as sandboxed ones, would too.
        if system::elevated() {
            for message in [WM_SHORTCUTS, WM_COPYDATA] {
                let _ = ChangeWindowMessageFilterEx(hwnd, message, MSGFLT_ALLOW, None);
            }
        }
        let mut app = App {
            hwnd,
            icon: tray_icon(),
            paused: false,
            settings: Settings::load().unwrap_or_default(),
            bar: SnapBar::new(instance)?,
            drag: None,
            registered: Vec::new(),
            preset_keys: Vec::new(),
            taken: 0,
            flashed: None,
            suspended: false,
        };
        app.notify(NIM_ADD, None);
        let taken = app.register_keys();
        if !taken.is_empty() {
            let text = tr("Another app uses these keyboard shortcuts, so they do nothing: {}.")
                .replace("{}", &taken.join(", "));
            app.notify(NIM_MODIFY, Some((tr("Keyboard shortcuts"), &text)));
        }
        if system::windows_snap_bar_on() {
            app.notify(
                NIM_MODIFY,
                Some((
                    tr("Two snap bars"),
                    tr(
                        "The Windows snap bar is on and covers the ShojiScreens bar. Click here to turn it off: Explorer restarts for a moment.",
                    ),
                )),
            );
        }
        APP.with_borrow_mut(|a| *a = Some(app));
        Ok(SetWinEventHook(
            EVENT_SYSTEM_MOVESIZESTART,
            EVENT_SYSTEM_MOVESIZEEND,
            None,
            Some(win_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        ))
    }
}

impl App {
    fn notify(&self, message: NOTIFY_ICON_MESSAGE, info: Option<(&str, &str)>) {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAY,
            hIcon: self.icon,
            ..Default::default()
        };
        let tip = if self.paused {
            tr("ShojiScreens (paused)")
        } else {
            "ShojiScreens"
        };
        copy(&mut data.szTip, tip);
        if let Some((title, text)) = info {
            data.uFlags |= NIF_INFO;
            data.dwInfoFlags = NIIF_INFO;
            copy(&mut data.szInfoTitle, title);
            copy(&mut data.szInfo, text);
        }
        unsafe {
            let _ = Shell_NotifyIconW(message, &data);
        }
    }

    /// Takes the keyboard shortcuts the settings ask for, after releasing the ones it held.
    /// Nothing while paused. Returns the ones another app holds, as the window shows them.
    fn register_keys(&mut self) -> Vec<String> {
        unsafe {
            for id in self.registered.drain(..) {
                let _ = UnregisterHotKey(Some(self.hwnd), id);
            }
        }
        self.preset_keys.clear();
        self.taken = 0;
        let mut taken = Vec::new();
        if self.paused || self.suspended {
            return taken;
        }
        let french = i18n::french();
        let take = |id: i32, c: Combo| unsafe {
            RegisterHotKey(Some(self.hwnd), id, c.modifiers(), c.vk.into()).is_ok()
        };
        let mut registered = Vec::new();
        if self.settings.keyboard {
            for (id, combo, _) in hotkeys::zone_keys() {
                if take(id, combo) {
                    registered.push(id);
                } else {
                    self.taken |= hotkeys::bit(id);
                    taken.push(combo.label(french));
                }
            }
        }
        let mut seen = Vec::new();
        for (i, p) in self.settings.presets.iter().enumerate() {
            // The settings window never saves one of the keys that place windows, the same keys
            // for two presets, or a preset without an id: a hand-edited file may.
            let Some(c) = Combo::parse(&p.shortcut).filter(|c| !c.places_windows()) else {
                continue;
            };
            if p.id.is_empty() || seen.contains(&c) {
                continue;
            }
            seen.push(c);
            let id = PRESET_KEY + i as i32;
            if take(id, c) {
                registered.push(id);
                self.preset_keys.push((id, p.id.clone()));
            } else {
                taken.push(format!("{} ({})", c.label(french), p.name));
            }
        }
        self.registered = registered;
        taken
    }

    /// A keyboard shortcut was pressed.
    fn on_key(&mut self, id: i32) {
        if self.paused || self.drag.is_some() {
            return;
        }
        // Read at every key, so edits from the settings window apply at once.
        if let Ok(settings) = Settings::load() {
            self.settings = settings;
        }
        let monitors = monitors::all();
        if monitors.is_empty() {
            return;
        }
        if let Some((_, preset)) = self.preset_keys.iter().find(|(k, _)| *k == id) {
            let preset = preset.clone();
            if let Some(p) = self.settings.preset_by_id(&preset).cloned() {
                self.flash_preset(&p, &monitors);
            }
            // In its own process: launched apps can take seconds to appear.
            spawn_self(&["preset", "--id", &preset]);
            return;
        }
        let Some(key) = hotkeys::zone_keys()
            .into_iter()
            .find(|(k, _, _)| *k == id)
            .map(|(_, _, key)| key)
        else {
            return;
        };
        let hwnd = unsafe { GetForegroundWindow() };
        if !place::is_resizable(hwnd) {
            // The desktop, the taskbar or a window of a fixed size.
            let on = cursor_monitor(&monitors);
            let text = tr("No window to place");
            self.flash(&monitors[on], None, Some(text), text, 2000);
            return;
        }
        let handle = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        let on = monitors
            .iter()
            .position(|m| m.handle == handle)
            .unwrap_or(0);
        // A minimized window has no frame on screen: it counts as covering its monitor.
        let frame = place::visible_frame(hwnd)
            .filter(|_| !place::minimized(hwnd))
            .unwrap_or(monitors[on].work);
        let outcome = zonekeys::plan(&self.settings, &monitors, on, frame, key);
        let lit: Vec<usize> = outcome.layout.iter().filter_map(|(_, z)| *z).collect();
        let layout = outcome.layout.as_ref().map(|(l, _)| (l, lit.as_slice()));
        match (&outcome.text, outcome.target) {
            (None, Some(rect)) => {
                let name = outcome.layout.as_ref().map_or("", |(l, _)| l.name.as_str());
                let announce = tr("Zone {n} of {layout}")
                    .replace("{n}", &lit.first().map_or(0, |z| z + 1).to_string())
                    .replace("{layout}", name);
                self.flash(&monitors[outcome.monitor], layout, None, &announce, 800);
                self.place(hwnd, rect);
            }
            (text, _) => {
                let text = text.as_deref().unwrap_or_default();
                self.flash(&monitors[outcome.monitor], layout, Some(text), text, 2000);
            }
        }
    }

    /// On its own thread, as after a drag. Tells the app when Windows refuses.
    fn place(&self, hwnd: HWND, rect: RECT) {
        let (raw, app) = (hwnd.0 as isize, self.hwnd.0 as isize);
        std::thread::spawn(move || {
            if let Err(e) = place::place(HWND(raw as *mut _), rect) {
                // E_ACCESSDENIED: Windows does not let a program move a window of a program
                // that runs as administrator.
                let admin = usize::from(e.contains("0x80070005"));
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(app as *mut _)),
                        WM_PLACE_FAILED,
                        WPARAM(admin),
                        LPARAM(0),
                    );
                }
            }
        });
    }

    fn flash(
        &mut self,
        monitor: &Monitor,
        layout: Option<(&crate::layout::Layout, &[usize])>,
        text: Option<&str>,
        announce: &str,
        ms: u32,
    ) {
        self.bar.flash(monitor, layout, text, announce);
        self.flashed = Some(monitor.clone());
        unsafe {
            SetTimer(Some(self.hwnd), FLASH_TIMER, ms, None);
        }
    }

    /// The mini snap bar for a preset key: its name, over the layout of the first monitor it
    /// uses, with the zones that get an app lit.
    fn flash_preset(&mut self, preset: &Preset, monitors: &[Monitor]) {
        let first = preset.monitors.iter().find_map(|(id, pm)| {
            let i = monitors
                .iter()
                .position(|m| &m.id == id)
                .filter(|_| pm.used)?;
            let layout = self.settings.layout(&pm.layout)?;
            let lit: Vec<usize> = pm.placed(&layout.usable()).map(|(z, _)| z - 1).collect();
            Some((i, layout, lit))
        });
        let on = first
            .as_ref()
            .map_or_else(|| cursor_monitor(monitors), |(i, _, _)| *i);
        let layout = first.as_ref().map(|(_, l, lit)| (l, lit.as_slice()));
        self.flash(
            &monitors[on],
            layout,
            Some(&preset.name),
            &preset.name,
            1300,
        );
    }

    fn drag_start(&mut self, hwnd: HWND) {
        if self.paused || !place::is_resizable(hwnd) || is_resize() {
            return;
        }
        // A drag takes the bar over from the mini snap bar.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), FLASH_TIMER);
        }
        self.bar.hide();
        // Read at every drag, so edits from the settings window apply at once.
        if let Ok(settings) = Settings::load() {
            self.settings = settings;
        }
        self.drag = Some(Drag {
            hwnd,
            monitors: monitors::all(),
        });
        unsafe {
            SetTimer(Some(self.hwnd), DRAG_TIMER, 15, None);
        }
    }

    /// Follows the cursor. Returns the window and its zone when the drag ended over a zone.
    fn tick(&mut self) -> Option<(HWND, RECT)> {
        let hwnd = self.drag.as_ref()?.hwnd;
        if !in_move_size(hwnd) {
            return self.drag_end(hwnd);
        }
        let mut cursor = POINT::default();
        unsafe { GetCursorPos(&mut cursor).ok()? };
        let drag = self.drag.as_ref()?;
        self.bar.update(cursor, &self.settings, &drag.monitors);
        None
    }

    fn drag_end(&mut self, hwnd: HWND) -> Option<(HWND, RECT)> {
        if self.drag.as_ref()?.hwnd != hwnd {
            return None;
        }
        // Escape cancels the move: Windows puts the window back, and so do we.
        let cancelled = unsafe { GetAsyncKeyState(VK_ESCAPE.0.into()) } < 0;
        let target = self.bar.target().filter(|_| !cancelled);
        self.bar.hide();
        self.drag = None;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), DRAG_TIMER);
        }
        target.map(|t| (hwnd, t))
    }
}

/// Windows shows a sizing arrow during a resize, and the normal or move cursor during a move.
/// Unlike the cursor position, the cursor shape does not lag behind a fast drag.
fn is_resize() -> bool {
    unsafe {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        GetCursorInfo(&mut info).is_ok()
            && [IDC_SIZEWE, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZENESW]
                .into_iter()
                .any(|id| LoadCursorW(None, id).is_ok_and(|c| c == info.hCursor))
    }
}

/// The monitor under the cursor, by index; the first one if none.
fn cursor_monitor(monitors: &[Monitor]) -> usize {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    monitors
        .iter()
        .position(|m| {
            let a = m.area;
            p.x >= a.left && p.x < a.right && p.y >= a.top && p.y < a.bottom
        })
        .unwrap_or(0)
}

fn in_move_size(hwnd: HWND) -> bool {
    unsafe {
        let thread = GetWindowThreadProcessId(hwnd, None);
        let mut info = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        GetGUIThreadInfo(thread, &mut info).is_ok() && info.flags.contains(GUI_INMOVESIZE)
    }
}

/// Places the window on a thread of its own: moving another app's window waits for that app,
/// and a frozen app must not freeze the snap bar and the tray icon with it.
fn place_if(target: Option<Option<(HWND, RECT)>>) {
    if let Some(Some((hwnd, rect))) = target {
        // A window handle is a plain number: it crosses threads as one.
        let raw = hwnd.0 as isize;
        std::thread::spawn(move || place::place(HWND(raw as *mut _), rect));
    }
}

unsafe extern "system" fn win_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    match event {
        EVENT_SYSTEM_MOVESIZESTART => {
            with_app(|app| app.drag_start(hwnd));
        }
        EVENT_SYSTEM_MOVESIZEEND => place_if(with_app(|app| app.drag_end(hwnd))),
        _ => {}
    }
}

unsafe extern "system" fn app_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_TIMER if wparam.0 == DRAG_TIMER => place_if(with_app(App::tick)),
            WM_TIMER if wparam.0 == FLASH_TIMER => {
                let _ = KillTimer(Some(hwnd), FLASH_TIMER);
                with_app(|app| {
                    if app.drag.is_none() {
                        app.bar.hide();
                    }
                });
            }
            WM_HOTKEY => {
                with_app(|app| app.on_key(wparam.0 as i32));
            }
            WM_SHORTCUTS => {
                let suspend = wparam.0 == 1;
                let taken = with_app(|app| {
                    app.suspended = suspend;
                    if suspend {
                        SetTimer(Some(hwnd), SUSPEND_TIMER, SUSPEND_LIMIT, None);
                    } else {
                        let _ = KillTimer(Some(hwnd), SUSPEND_TIMER);
                        if let Ok(settings) = Settings::load() {
                            app.settings = settings;
                        }
                    }
                    app.register_keys();
                    app.taken
                });
                return LRESULT(taken.unwrap_or(0) as isize);
            }
            WM_TIMER if wparam.0 == SUSPEND_TIMER => {
                let _ = KillTimer(Some(hwnd), SUSPEND_TIMER);
                with_app(|app| {
                    app.suspended = false;
                    app.register_keys();
                });
            }
            WM_PLACE_FAILED => {
                with_app(|app| {
                    let text = if wparam.0 == 1 {
                        tr(
                            "This window runs as administrator: Windows does not let ShojiScreens move it.",
                        )
                    } else {
                        tr("Windows did not let ShojiScreens move this window.")
                    };
                    if let Some(m) = app.flashed.clone() {
                        app.flash(&m, None, Some(text), text, 2500);
                    }
                });
            }
            WM_COPYDATA => {
                let data = &*(lparam.0 as *const COPYDATASTRUCT);
                // Only our own message, and no more than a notification shows.
                if data.dwData != PROBLEMS || data.lpData.is_null() || data.cbData > 4096 {
                    return LRESULT(0);
                }
                let units =
                    std::slice::from_raw_parts(data.lpData as *const u16, data.cbData as usize / 2);
                let text = String::from_utf16_lossy(units);
                with_app(|app| app.notify(NIM_MODIFY, Some(("ShojiScreens", &text))));
                return LRESULT(1);
            }
            WM_TRAY => match (lparam.0 & 0xFFFF) as u32 {
                WM_LBUTTONUP => open_settings(),
                WM_RBUTTONUP => {
                    if let Some(paused) = with_app(|app| app.paused) {
                        // The choice is read from the list the menu showed, even if the
                        // presets change while it is open.
                        let presets = preset_names();
                        let chosen = show_menu(hwnd, paused, &presets);
                        command(hwnd, chosen, &presets);
                    }
                }
                // Explorer must restart to apply it; in a thread, so the tray icon comes back.
                NIN_BALLOONUSERCLICK => {
                    std::thread::spawn(|| {
                        if system::set_windows_snap_bar(false).is_ok() {
                            let _ = system::restart_explorer();
                        }
                    });
                }
                _ => {}
            },
            WM_DESTROY => {
                with_app(|app| app.notify(NIM_DELETE, None));
                PostQuitMessage(0);
            }
            // Explorer restarted: the tray is empty again.
            m if m == TASKBAR_CREATED.load(Ordering::Relaxed) => {
                with_app(|app| app.notify(NIM_ADD, None));
            }
            _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
        }
        LRESULT(0)
    }
}

/// In its own process, so the settings window costs nothing once closed.
fn open_settings() {
    spawn_self(&["settings"]);
}

/// Runs this executable with `args` in its own process. A preset that launches apps waits
/// up to 15 seconds, which the background app must not.
fn spawn_self(args: &[&str]) {
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).args(args).spawn();
    }
}

/// The presets of the tray menu: name and keyboard shortcut.
fn preset_names() -> Vec<(String, String)> {
    let french = i18n::french();
    Settings::load()
        .map(|s| {
            s.presets
                .into_iter()
                .map(|p| {
                    let key = Combo::parse(&p.shortcut).map(|c| c.label(french));
                    (p.name, key.unwrap_or_default())
                })
                .collect()
        })
        .unwrap_or_default()
}

fn command(hwnd: HWND, id: usize, presets: &[(String, String)]) {
    match id {
        ID_SETTINGS => open_settings(),
        ID_PAUSE => {
            with_app(|app| {
                app.paused = !app.paused;
                // Paused, it releases the keys too; it reads the settings again on resume.
                if let Ok(settings) = Settings::load() {
                    app.settings = settings;
                }
                app.register_keys();
                app.notify(NIM_MODIFY, None);
            });
        }
        ID_QUIT => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        id if id >= ID_PRESET => {
            if let Some((name, _)) = presets.get(id - ID_PRESET) {
                spawn_self(&["preset", name]);
            }
        }
        _ => {}
    }
}

/// Shows the tray menu and returns the chosen item, 0 when the user closes it.
fn show_menu(hwnd: HWND, paused: bool, presets: &[(String, String)]) -> usize {
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return 0;
        };
        let pause = if paused {
            MF_STRING | MF_CHECKED
        } else {
            MF_STRING
        };
        let _ = AppendMenuW(menu, MF_STRING, ID_SETTINGS, &HSTRING::from(tr("Settings")));
        let _ = SetMenuDefaultItem(menu, ID_SETTINGS as u32, 0);
        if !presets.is_empty()
            && let Ok(sub) = CreatePopupMenu()
        {
            for (i, (name, key)) in presets.iter().enumerate() {
                // A single & would underline the next letter. After a tab, the keyboard
                // shortcut shows on the right.
                let mut label = name.replace('&', "&&");
                if !key.is_empty() {
                    label = format!("{label}\t{key}");
                }
                let label = HSTRING::from(label);
                let _ = AppendMenuW(sub, MF_STRING, ID_PRESET + i, &label);
            }
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                sub.0 as usize,
                &HSTRING::from(tr("Presets")),
            );
        }
        let _ = AppendMenuW(menu, pause, ID_PAUSE, &HSTRING::from(tr("Pause")));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(menu, MF_STRING, ID_QUIT, &HSTRING::from(tr("Quit")));
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        // Without this, the menu does not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            cursor.x,
            cursor.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        chosen.0.max(0) as usize
    }
}

fn copy(dst: &mut [u16], s: &str) {
    let room = dst.len() - 1; // keep the final null
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(room)) {
        *d = c;
    }
}

/// The application icon embedded in the executable, the one the settings window and the
/// Start menu show, at the small-icon size of the current display scale.
fn tray_icon() -> HICON {
    unsafe {
        let size = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForSystem()).max(16);
        let Ok(instance) = GetModuleHandleW(None) else {
            return HICON::default();
        };
        // Resource id 1: the icon build.rs embeds.
        LoadImageW(
            Some(instance.into()),
            PCWSTR(std::ptr::without_provenance(1)),
            IMAGE_ICON,
            size,
            size,
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_tray_uses_the_embedded_application_icon() {
        assert!(!super::tray_icon().is_invalid());
    }
}

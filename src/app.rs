//! The background app: tray icon, and the snap bar while windows are dragged.

use std::cell::RefCell;
use std::process::ExitCode;
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::HiDpi::{GetDpiForSystem, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONUSERCLICK, NOTIFY_ICON_MESSAGE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CURSORINFO, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
    DestroyWindow, DispatchMessageW, EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZESTART,
    GUI_INMOVESIZE, GUITHREADINFO, GetCursorInfo, GetCursorPos, GetGUIThreadInfo, GetMessageW,
    GetWindowThreadProcessId, HICON, IDC_SIZENESW, IDC_SIZENS, IDC_SIZENWSE, IDC_SIZEWE,
    IMAGE_ICON, KillTimer, LR_DEFAULTCOLOR, LoadCursorW, LoadImageW, MF_CHECKED, MF_POPUP,
    MF_SEPARATOR, MF_STRING, MSG, OBJID_WINDOW, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SM_CXSMICON, SetForegroundWindow, SetMenuDefaultItem, SetTimer,
    TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_DESTROY, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::i18n::tr;
use crate::monitors::{self, Monitor};
use crate::place;
use crate::settings::Settings;
use crate::snapbar::SnapBar;
use crate::system;

const WM_TRAY: u32 = WM_APP + 1;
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
        let _mutex = CreateMutexW(None, false, w!(r"Local\ShojiScreens.Background"));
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
        let instance = GetModuleHandleW(None)?.into();
        let class = w!("ShojiScreens.App");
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
        let app = App {
            hwnd,
            icon: tray_icon(),
            paused: false,
            settings: Settings::load().unwrap_or_default(),
            bar: SnapBar::new(instance)?,
            drag: None,
        };
        app.notify(NIM_ADD, None);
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

    fn drag_start(&mut self, hwnd: HWND) {
        if self.paused || !place::is_resizable(hwnd) || is_resize() {
            return;
        }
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

fn preset_names() -> Vec<String> {
    Settings::load()
        .map(|s| s.presets.into_iter().map(|p| p.name).collect())
        .unwrap_or_default()
}

fn command(hwnd: HWND, id: usize, presets: &[String]) {
    match id {
        ID_SETTINGS => open_settings(),
        ID_PAUSE => {
            with_app(|app| {
                app.paused = !app.paused;
                app.notify(NIM_MODIFY, None);
            });
        }
        ID_QUIT => {
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        id if id >= ID_PRESET => {
            if let Some(name) = presets.get(id - ID_PRESET) {
                spawn_self(&["preset", name]);
            }
        }
        _ => {}
    }
}

/// Shows the tray menu and returns the chosen item, 0 when the user closes it.
fn show_menu(hwnd: HWND, paused: bool, presets: &[String]) -> usize {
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
            for (i, name) in presets.iter().enumerate() {
                // A single & would underline the next letter.
                let label = HSTRING::from(name.replace('&', "&&"));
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

//! Windows settings ShojiScreens uses: theme, accent color, Snap, startup.
//! It changes only the Windows snap bar setting, and only when the user asks.

use windows::Win32::Foundation::{
    COLORREF, CloseHandle, ERROR_SUCCESS, GlobalFree, HANDLE, HWND, WIN32_ERROR,
};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW,
    RegGetValueW, RegSetKeyValueW,
};
use windows::Win32::System::RestartManager::{
    CCH_RM_SESSION_KEY, RmEndSession, RmForceShutdown, RmRegisterResources, RmRestart, RmShutdown,
    RmStartSession,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

pub struct Colors {
    pub background: COLORREF,
    pub zone: COLORREF,
    pub accent: COLORREF,
    pub text: COLORREF,
}

pub fn colors() -> Colors {
    let dark = reg_dword(PERSONALIZE, w!("AppsUseLightTheme")) == Some(0);
    // The accent is stored as 0xAABBGGRR, and COLORREF is 0x00BBGGRR.
    let accent = reg_dword(w!(r"Software\Microsoft\Windows\DWM"), w!("AccentColor"))
        .map_or(COLORREF(0x00D7_7800), |c| COLORREF(c & 0x00FF_FFFF));
    if dark {
        Colors {
            background: COLORREF(0x0020_2020),
            zone: COLORREF(0x0050_5050),
            accent,
            text: COLORREF(0x00FF_FFFF),
        }
    } else {
        Colors {
            background: COLORREF(0x00F3_F3F3),
            zone: COLORREF(0x00CC_CCCC),
            accent,
            text: COLORREF(0x0000_0000),
        }
    }
}

const ADVANCED: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced");
const SNAP_BAR: PCWSTR = w!("EnableSnapBar");

/// The Windows snap bar shows when Snap is on and its top-of-screen option is not turned off.
pub fn windows_snap_bar_on() -> bool {
    let snap_on = reg_string(w!(r"Control Panel\Desktop"), w!("WindowArrangementActive"))
        .is_none_or(|v| v != "0");
    snap_on && windows_snap_bar_setting()
}

/// The "Show snap layouts when I drag a window to the top of my screen" Windows setting.
/// It is on when the value is missing.
pub fn windows_snap_bar_setting() -> bool {
    reg_dword(ADVANCED, SNAP_BAR) != Some(0)
}

/// Changes the Windows setting, as the Windows Settings checkbox does. Explorer only reads it
/// again when it restarts: see `restart_explorer`.
pub fn set_windows_snap_bar(on: bool) -> Result<(), String> {
    let value = u32::from(on);
    unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            ADVANCED,
            SNAP_BAR,
            REG_DWORD.0,
            Some((&raw const value).cast()),
            size_of::<u32>() as u32,
        )
    }
    .ok()
    .map_err(|e| format!("cannot change the Windows snap bar setting: {e}"))
}

/// Closes Explorer and starts it again through the Restart Manager, as installers do, so that
/// it reads its settings again. The taskbar disappears for a moment, and File Explorer windows
/// close. It blocks for a few seconds.
pub fn restart_explorer() -> Result<(), String> {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    let explorer = HSTRING::from(format!(r"{windows}\explorer.exe"));
    let fail = |step: &str, e: WIN32_ERROR| format!("cannot restart Explorer ({step}): {e:?}");
    unsafe {
        let mut session = 0;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        let status = RmStartSession(&mut session, None, PWSTR(key.as_mut_ptr()));
        if status != ERROR_SUCCESS {
            return Err(fail("start", status));
        }
        let result = (|| {
            let files = [PCWSTR(explorer.as_ptr())];
            let status = RmRegisterResources(session, Some(&files), None, None);
            if status != ERROR_SUCCESS {
                return Err(fail("register", status));
            }
            let status = RmShutdown(session, RmForceShutdown.0 as u32, None);
            if status != ERROR_SUCCESS {
                return Err(fail("close", status));
            }
            let status = RmRestart(session, None, None);
            if status != ERROR_SUCCESS {
                return Err(fail("start again", status));
            }
            Ok(())
        })();
        let _ = RmEndSession(session);
        result
    }
}

const RUN: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const RUN_VALUE: PCWSTR = w!("ShojiScreens");

/// ShojiScreens starts with Windows when its own value is in the user's Run key.
pub fn starts_with_windows() -> bool {
    let mut size = 0u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            None,
            Some(&mut size),
        )
    };
    status.is_ok()
}

pub fn set_start_with_windows(on: bool) -> Result<(), String> {
    let status = unsafe {
        if on {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let command: Vec<u16> = format!("\"{}\"", exe.display())
                .encode_utf16()
                .chain([0])
                .collect();
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                RUN_VALUE,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * 2) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, RUN_VALUE)
        }
    };
    status
        .ok()
        .map_err(|e| format!("cannot change the startup setting: {e}"))
}

/// Puts `text` on the clipboard. Windows asks for the window that owns the clipboard's content.
pub fn copy_text(owner: Option<HWND>, text: &str) -> Result<(), String> {
    let wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        OpenClipboard(owner).map_err(|e| format!("cannot open the clipboard: {e}"))?;
        let result = (|| -> windows::core::Result<()> {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let target = GlobalLock(memory).cast::<u16>();
            if target.is_null() {
                let error = windows::core::Error::from_thread();
                let _ = GlobalFree(Some(memory));
                return Err(error);
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            let _ = GlobalUnlock(memory);
            // The clipboard owns the memory once it takes it; until then, it is ours to free.
            if let Err(e) = SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(e);
            }
            Ok(())
        })();
        let _ = CloseClipboard();
        result.map_err(|e| format!("cannot copy: {e}"))
    }
}

/// Whether this process runs as administrator.
pub fn elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut size = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some((&raw mut elevation).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

pub fn error_box(text: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(text),
            w!("ShojiScreens"),
            MB_ICONERROR | MB_OK,
        );
    }
}

fn reg_dword(key: PCWSTR, value: PCWSTR) -> Option<u32> {
    let mut data = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then_some(data)
}

fn reg_string(key: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut data = [0u16; 64];
    let mut size = size_of_val(&data) as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
    status
        .is_ok()
        .then(|| String::from_utf16_lossy(&data[..end]))
}

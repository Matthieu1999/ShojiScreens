//! Windows settings that ShojiScreens reads but never changes: theme, accent color, Snap.

use windows::Win32::Foundation::COLORREF;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW,
    RegSetKeyValueW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW, SW_SHOWNORMAL};
use windows::core::{HSTRING, PCWSTR, w};

const PERSONALIZE: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");

pub struct Colors {
    pub background: COLORREF,
    pub zone: COLORREF,
    pub accent: COLORREF,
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
        }
    } else {
        Colors {
            background: COLORREF(0x00F3_F3F3),
            zone: COLORREF(0x00CC_CCCC),
            accent,
        }
    }
}

pub fn taskbar_is_light() -> bool {
    reg_dword(PERSONALIZE, w!("SystemUsesLightTheme")) == Some(1)
}

/// The Windows snap bar shows when Snap is on and its top-of-screen option is not turned off.
pub fn windows_snap_bar_on() -> bool {
    let snap_on = reg_string(w!(r"Control Panel\Desktop"), w!("WindowArrangementActive"))
        .is_none_or(|v| v != "0");
    let bar_on = reg_dword(
        w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced"),
        w!("EnableSnapBar"),
    ) != Some(0);
    snap_on && bar_on
}

/// Opens Settings > System > Multitasking, where the user turns the Windows snap bar off.
pub fn open_multitasking_settings() {
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("ms-settings:multitasking"),
            None,
            None,
            SW_SHOWNORMAL,
        );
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

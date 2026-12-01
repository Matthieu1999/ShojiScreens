//! Windows settings that ShojiScreens reads but never changes: theme, accent color, Snap.

use windows::Win32::Foundation::COLORREF;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, w};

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

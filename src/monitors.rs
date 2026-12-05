//! Connected monitors, with an identity that survives reboots and reconnections.

use std::collections::HashMap;

use windows::Win32::Devices::Display::{
    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
    DISPLAYCONFIG_DEVICE_INFO_HEADER, DISPLAYCONFIG_MODE_INFO, DISPLAYCONFIG_PATH_INFO,
    DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME, DisplayConfigGetDeviceInfo,
    GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS, QueryDisplayConfig,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::core::BOOL;

#[derive(Clone, Debug)]
pub struct Monitor {
    /// Device path of the monitor on its connector: stable across reboots.
    pub id: String,
    pub name: String,
    /// 1-based, by position: left to right, then top to bottom.
    pub number: usize,
    pub primary: bool,
    pub area: RECT,
    /// The area minus the taskbar.
    pub work: RECT,
    pub handle: HMONITOR,
}

pub fn all() -> Vec<Monitor> {
    let names = display_names();
    let mut handles: Vec<HMONITOR> = Vec::new();
    unsafe extern "system" fn push(m: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        unsafe { (*(data.0 as *mut Vec<HMONITOR>)).push(m) };
        true.into()
    }
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(push), LPARAM(&raw mut handles as isize));
    }

    let mut monitors: Vec<Monitor> = handles
        .into_iter()
        .filter_map(|handle| {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            let ok = unsafe { GetMonitorInfoW(handle, (&raw mut info).cast::<MONITORINFO>()) };
            if !ok.as_bool() {
                return None;
            }
            let device = wide(&info.szDevice);
            let (name, id) = names.get(&device).cloned().unwrap_or_default();
            Some(Monitor {
                id: if id.is_empty() { device } else { id },
                name,
                number: 0,
                primary: info.monitorInfo.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
                area: info.monitorInfo.rcMonitor,
                work: info.monitorInfo.rcWork,
                handle,
            })
        })
        .collect();

    monitors.sort_by_key(|m| (m.area.left, m.area.top));
    for (i, m) in monitors.iter_mut().enumerate() {
        m.number = i + 1;
        if m.name.is_empty() {
            m.name = format!("Display {}", m.number);
        }
    }
    monitors
}

impl Monitor {
    /// The display scale Windows applies on this monitor: 1.5 at 150 %.
    pub fn scale(&self) -> f64 {
        let (mut x, mut y) = (96, 96);
        let _ = unsafe { GetDpiForMonitor(self.handle, MDT_EFFECTIVE_DPI, &mut x, &mut y) };
        f64::from(x) / 96.0
    }
}

pub fn by_handle(handle: HMONITOR) -> Option<Monitor> {
    all().into_iter().find(|m| m.handle == handle)
}

/// Monitor name and device path for each GDI device name (`\\.\DISPLAY1`).
fn display_names() -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    unsafe {
        let (mut npaths, mut nmodes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut npaths, &mut nmodes).is_err() {
            return out;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); npaths as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nmodes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut npaths,
            paths.as_mut_ptr(),
            &mut nmodes,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return out;
        }
        for path in &paths[..npaths as usize] {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME {
                header: header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>(),
                    path.sourceInfo.adapterId,
                    path.sourceInfo.id,
                ),
                ..Default::default()
            };
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: header(
                    DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>(),
                    path.targetInfo.adapterId,
                    path.targetInfo.id,
                ),
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut source.header) == 0
                && DisplayConfigGetDeviceInfo(&mut target.header) == 0
            {
                // A mirrored source has several targets: keep the first one.
                out.entry(wide(&source.viewGdiDeviceName)).or_insert((
                    wide(&target.monitorFriendlyDeviceName),
                    wide(&target.monitorDevicePath),
                ));
            }
        }
    }
    out
}

fn header(
    kind: windows::Win32::Devices::Display::DISPLAYCONFIG_DEVICE_INFO_TYPE,
    size: usize,
    adapter: windows::Win32::Foundation::LUID,
    id: u32,
) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: kind,
        size: size as u32,
        adapterId: adapter,
        id,
    }
}

fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

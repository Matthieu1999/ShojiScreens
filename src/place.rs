//! Moving windows into zones.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsIconic, IsZoomed,
    SW_RESTORE, SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WS_THICKFRAME,
};

/// Only resizable windows can be placed. This also rules out the desktop and the taskbar.
pub fn is_resizable(hwnd: HWND) -> bool {
    !hwnd.is_invalid()
        && unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) } & WS_THICKFRAME.0 as isize != 0
}

pub fn foreground() -> Result<HWND, String> {
    let hwnd = unsafe { GetForegroundWindow() };
    if is_resizable(hwnd) {
        Ok(hwnd)
    } else {
        Err("the foreground window is not a resizable window".into())
    }
}

/// Places the visible frame of `hwnd` exactly on `target`, in physical pixels.
pub fn place(hwnd: HWND, target: RECT) -> Result<(), String> {
    unsafe {
        if IsZoomed(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // A window that lands on a monitor with another display scale resizes itself:
        // the second pass corrects that.
        for _ in 0..2 {
            // Windows draw invisible resize borders outside their visible frame.
            let mut outer = RECT::default();
            GetWindowRect(hwnd, &mut outer).map_err(|e| e.to_string())?;
            let frame = visible_frame(hwnd).unwrap_or(outer);
            let left = target.left - (frame.left - outer.left);
            let top = target.top - (frame.top - outer.top);
            let right = target.right + (outer.right - frame.right);
            let bottom = target.bottom + (outer.bottom - frame.bottom);
            SetWindowPos(
                hwnd,
                None,
                left,
                top,
                right - left,
                bottom - top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            )
            .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Where a window is, as `place` puts it: its visible frame, in physical pixels. None for a
/// minimized or maximized window, which sits in no zone.
pub fn frame(hwnd: HWND) -> Option<RECT> {
    let resting = !maximized(hwnd) && !minimized(hwnd);
    resting.then(|| visible_frame(hwnd)).flatten()
}

pub fn minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd).as_bool() }
}

pub fn maximized(hwnd: HWND) -> bool {
    unsafe { IsZoomed(hwnd).as_bool() }
}

pub fn visible_frame(hwnd: HWND) -> Option<RECT> {
    let mut frame = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .ok()
    .map(|()| frame)
}

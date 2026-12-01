mod grid;

use std::process::ExitCode;

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_STYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsZoomed, SW_RESTORE,
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, ShowWindow, WS_THICKFRAME,
};

const USAGE: &str = "\
Usage: shojiscreens snap <grid> <zone>

Moves the foreground window to a zone of its monitor's work area.

  <grid>  column weights, optionally followed by 'x' and row weights
  <zone>  cell number (left to right, then top to bottom), or a span A-B

Examples:
  shojiscreens snap 1,2,1 2       wide center column
  shojiscreens snap 1,1x1,1 3     bottom-left quarter
  shojiscreens snap 1,1x1,1 2-4   right half";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.as_slice() {
        [cmd, grid, zone] if cmd == "snap" => snap(grid, zone),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn snap(grid: &str, zone: &str) -> Result<(), String> {
    unsafe {
        // Real pixels on every monitor, whatever its display scale. Fails only if already set.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);

        let hwnd = GetForegroundWindow();
        // Also rules out the desktop and the taskbar, which must never be moved.
        if hwnd.is_invalid() || GetWindowLongPtrW(hwnd, GWL_STYLE) & WS_THICKFRAME.0 as isize == 0 {
            return Err("the foreground window is not a resizable window".into());
        }

        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitor,
        )
        .as_bool()
        {
            return Err("cannot read the monitor of the foreground window".into());
        }
        let target = grid::zone_rect(grid, zone, monitor.rcWork)?;

        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }

        // Windows draw invisible resize borders outside their visible frame: place the frame.
        let (mut outer, mut frame) = (RECT::default(), RECT::default());
        GetWindowRect(hwnd, &mut outer).map_err(|e| e.to_string())?;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            frame = outer;
        }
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
        .map_err(|e| e.to_string())
    }
}

// A GUI program, so that launching it from a shortcut or a Stream Deck never flashes a console.
#![windows_subsystem = "windows"]

mod app;
mod apps;
mod cli;
mod desktop;
mod hotkeys;
mod i18n;
mod layout;
mod monitors;
mod place;
mod presets;
mod recorder;
mod settings;
mod snapbar;
mod system;
mod ui;
mod update;
mod zonekeys;

use std::process::ExitCode;

use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};

fn main() -> ExitCode {
    unsafe {
        // Print into the caller's console, when there is one.
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        // Real pixels on every monitor, whatever its display scale.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        app::run()
    } else {
        cli::run(&args)
    }
}

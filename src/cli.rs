//! Command line: `snap` and `list`.

use std::process::ExitCode;

use serde_json::json;
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};

use crate::monitors::{self, Monitor};
use crate::place;
use crate::settings::Settings;

pub const USAGE: &str = "\
Usage:
  shojiscreens snap <layout> <zone> [--monitor <n>]
  shojiscreens list [--json]
  shojiscreens settings

snap       Moves the foreground window to a zone of a layout, on its own monitor or on monitor <n>.
           <zone> is a zone number, or a span A-B covering zones A to B.
list       Lists the monitors with their numbers, and the layouts with their ids.
settings   Opens the settings window.

Examples:
  shojiscreens snap wide-center 2
  shojiscreens snap grid-2x2 3-4 --monitor 2";

pub fn run(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["snap", layout, zone] => snap(layout, zone, None),
        ["snap", layout, zone, "--monitor", n] => snap(layout, zone, Some(n)),
        ["list"] => list(false),
        ["list", "--json"] => list(true),
        ["settings"] => return crate::ui::run(),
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

fn snap(layout_id: &str, zone: &str, monitor: Option<&str>) -> Result<(), String> {
    let settings = Settings::load()?;
    let layout = settings.layout(layout_id).ok_or_else(|| {
        format!("unknown layout '{layout_id}': `shojiscreens list` shows the layouts")
    })?;
    let hwnd = place::foreground()?;
    let monitor = match monitor {
        Some(n) => by_number(n)?,
        None => monitors::by_handle(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
            .ok_or("cannot find the monitor of the foreground window")?,
    };
    place::place(hwnd, layout.zone_rect(zone, monitor.work)?)
}

fn by_number(n: &str) -> Result<Monitor, String> {
    let all = monitors::all();
    n.parse::<usize>()
        .ok()
        .and_then(|n| all.iter().find(|m| m.number == n).cloned())
        .ok_or_else(|| format!("invalid monitor '{n}': monitors are 1 to {}", all.len()))
}

fn list(as_json: bool) -> Result<(), String> {
    let settings = Settings::load()?;
    let monitors = monitors::all();
    let builtins = crate::layout::builtins().len();
    let layouts = settings.all_layouts();

    if as_json {
        let monitors: Vec<_> = monitors
            .iter()
            .map(|m| {
                json!({
                    "number": m.number,
                    "id": m.id,
                    "name": m.name,
                    "primary": m.primary,
                    "x": m.area.left,
                    "y": m.area.top,
                    "width": m.area.right - m.area.left,
                    "height": m.area.bottom - m.area.top,
                })
            })
            .collect();
        let layouts: Vec<_> = layouts
            .iter()
            .enumerate()
            .map(|(i, l)| {
                json!({
                    "id": l.id,
                    "name": l.name,
                    "zones": l.zone_count(),
                    "builtin": i < builtins,
                })
            })
            .collect();
        let out = json!({ "monitors": monitors, "layouts": layouts });
        println!(
            "{}",
            serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
        );
        return Ok(());
    }

    println!("Monitors");
    for m in &monitors {
        println!(
            "  {}  {:<24} {} x {} at ({}, {}){}",
            m.number,
            m.name,
            m.area.right - m.area.left,
            m.area.bottom - m.area.top,
            m.area.left,
            m.area.top,
            if m.primary { "  primary" } else { "" }
        );
    }
    println!("\nLayouts");
    for l in &layouts {
        println!("  {:<20} {:<26} {} zones", l.id, l.name, l.zone_count());
    }
    Ok(())
}

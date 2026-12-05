//! Command line: `snap`, `preset`, `list`, `settings` and `quit`.

use std::process::ExitCode;

use serde_json::json;
use windows::Win32::Foundation::{CloseHandle, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
};
use windows::core::{PCWSTR, w};

use crate::monitors::{self, Monitor};
use crate::place;
use crate::presets;
use crate::settings::Settings;

pub const USAGE: &str = "\
Usage:
  shojiscreens snap <layout> <zone> [--monitor <n>] [--app <exe> [--launch]]
  shojiscreens preset <name>
  shojiscreens list [--json]
  shojiscreens settings
  shojiscreens quit

snap      Moves a window to a zone of a layout, on the window's monitor or on monitor <n>.
           <zone> is a zone number, or a span A-B covering zones A to B.
           The window is the foreground one, or with --app the most recently used window of
           that app (an executable name or path); --launch starts the app if it has none.
preset     Places the apps of a preset, as set in the settings window.
list       Lists the monitors with their numbers, the layouts with their ids, and the presets.
settings   Opens the settings window.
quit       Closes the background app and the settings window, and waits until they exit.

Examples:
  shojiscreens snap wide-center 2
  shojiscreens snap grid-2x2 3-4 --monitor 2
  shojiscreens snap wide-center 1 --app chrome.exe --launch
  shojiscreens preset \"Morning\"";

#[derive(Debug, Default, PartialEq)]
struct SnapOptions<'a> {
    monitor: Option<&'a str>,
    app: Option<&'a str>,
    launch: bool,
}

impl<'a> SnapOptions<'a> {
    fn parse(mut rest: &[&'a str]) -> Option<Self> {
        let mut o = SnapOptions::default();
        loop {
            rest = match rest {
                [] => return (!o.launch || o.app.is_some()).then_some(o),
                ["--monitor", n, more @ ..] if o.monitor.is_none() => {
                    o.monitor = Some(n);
                    more
                }
                ["--app", a, more @ ..] if o.app.is_none() => {
                    o.app = Some(a);
                    more
                }
                ["--launch", more @ ..] if !o.launch => {
                    o.launch = true;
                    more
                }
                _ => return None,
            }
        }
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["snap", layout, zone, rest @ ..] => match SnapOptions::parse(rest) {
            Some(options) => snap(layout, zone, options),
            None => return usage(),
        },
        ["preset", name] => preset(name),
        ["list"] => list(false),
        ["list", "--json"] => list(true),
        ["settings"] => return crate::ui::run(),
        ["quit"] => {
            quit();
            Ok(())
        }
        _ => return usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

/// Asks the background app and the settings window to close, as their own Quit does, and
/// waits up to 5 seconds for each. The installer uses it before replacing or removing files.
fn quit() {
    let background = unsafe { FindWindowW(w!("ShojiScreens.App"), PCWSTR::null()) }
        .ok()
        .filter(|&hwnd| crate::apps::is_ours(hwnd));
    for hwnd in [background, crate::ui::find_window()].into_iter().flatten() {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid);
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            if let Ok(process) = process {
                WaitForSingleObject(process, 5000);
                let _ = CloseHandle(process);
            }
        }
    }
}

fn snap(layout_id: &str, zone: &str, options: SnapOptions) -> Result<(), String> {
    let settings = Settings::load()?;
    let layout = settings.layout(layout_id).ok_or_else(|| {
        format!("unknown layout '{layout_id}': `shojiscreens list` shows the layouts")
    })?;
    // Checked before anything is launched or moved.
    layout.zone_rect(
        zone,
        &layout.windows(Default::default(), &Default::default(), 1.0),
    )?;
    let (hwnd, launched) = match options.app {
        Some(app) => presets::app_window(app, options.launch)?,
        None => (place::foreground()?, false),
    };
    let monitor = match options.monitor {
        Some(n) => by_number(n)?,
        None => monitors::by_handle(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
            .ok_or("cannot find the monitor of the window")?,
    };
    let rect = layout.zone_rect(zone, &settings.windows(&layout, &monitor))?;
    place::place(hwnd, rect)?;
    if launched {
        presets::settle(&[(hwnd, rect)]);
    }
    Ok(())
}

fn preset(name: &str) -> Result<(), String> {
    let settings = Settings::load()?;
    let preset = settings
        .preset(name)
        .ok_or_else(|| format!("unknown preset '{name}': `shojiscreens list` shows the presets"))?;
    let problems = presets::activate(preset, &settings);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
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
        let presets: Vec<_> = settings.presets.iter().map(|p| &p.name).collect();
        let out = json!({ "monitors": monitors, "layouts": layouts, "presets": presets });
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
    if !settings.presets.is_empty() {
        println!("\nPresets");
        for p in &settings.presets {
            println!("  {:<26} {} apps", p.name, settings.placed_apps(p));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_options_in_any_order_once_each() {
        assert_eq!(SnapOptions::parse(&[]), Some(SnapOptions::default()));
        let all = SnapOptions::parse(&["--launch", "--app", "code.exe", "--monitor", "2"]).unwrap();
        assert_eq!(
            all,
            SnapOptions {
                monitor: Some("2"),
                app: Some("code.exe"),
                launch: true
            }
        );
        assert_eq!(
            SnapOptions::parse(&["--launch"]),
            None,
            "--launch needs --app"
        );
        assert_eq!(SnapOptions::parse(&["--monitor"]), None);
        assert_eq!(
            SnapOptions::parse(&["--monitor", "1", "--monitor", "2"]),
            None
        );
        assert_eq!(SnapOptions::parse(&["--force"]), None);
    }
}

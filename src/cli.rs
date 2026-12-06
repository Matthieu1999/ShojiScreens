//! Command line: `snap`, `preset`, `list`, `settings` and `quit`.

use std::process::ExitCode;

use serde_json::json;
use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, WPARAM,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::Threading::{
    CreateMutexW, OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetWindowThreadProcessId, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
    WM_CLOSE, WM_COPYDATA,
};
use windows::core::PCWSTR;

use crate::monitors::{self, Monitor};
use crate::place;
use crate::presets;
use crate::settings::Settings;

pub const USAGE: &str = "\
Usage:
  shojiscreens snap <layout> <zone> [--monitor <n>] [--app <exe> [--launch]]
  shojiscreens preset <name>
  shojiscreens preset --id <id>
  shojiscreens list [--json]
  shojiscreens settings
  shojiscreens quit

snap      Moves a window to a zone of a layout, on the window's monitor or on monitor <n>.
           <zone> is a zone number, or a span A-B covering zones A to B.
           The window is the foreground one, or with --app the most recently used window of
           that app (an executable name or path); --launch starts the app if it has none.
preset     Places the apps of a preset, as set in the settings window. With --id, finds it by
           the id its desktop shortcut and Copy command use: a rename does not change it.
list       Lists the monitors with their numbers, the layouts with their ids, and the presets
           with their ids.
settings   Opens the settings window.
quit       Closes the background app and the settings window, and waits until they exit.

Examples:
  shojiscreens snap wide-center 2
  shojiscreens snap grid-2x2 3-4 --monitor 2
  shojiscreens snap wide-center 1 --app chrome.exe --launch
  shojiscreens preset \"Morning\"
  shojiscreens preset --id 3f9a6c1e";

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
        ["preset", "--id", id] => reported(preset(PresetBy::Id(id))),
        ["preset", name] => reported(preset(PresetBy::Name(name))),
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
    for hwnd in [background(), crate::ui::find_window()]
        .into_iter()
        .flatten()
    {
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
    layout.zone_rect(zone, &layout.windows(Default::default(), 1.0))?;
    let (hwnd, launched) = match options.app {
        Some(app) => presets::app_window(app, options.launch)?,
        None => (place::foreground()?, false),
    };
    let monitor = match options.monitor {
        Some(n) => by_number(n)?,
        None => monitors::by_handle(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })
            .ok_or("cannot find the monitor of the window")?,
    };
    let rect = layout.zone_rect(zone, &layout.windows(monitor.work, monitor.scale()))?;
    place::place(hwnd, rect)?;
    if launched {
        presets::settle(&[(hwnd, rect)]);
    }
    Ok(())
}

enum PresetBy<'a> {
    Name(&'a str),
    Id(&'a str),
}

fn preset(by: PresetBy) -> Result<(), String> {
    let settings = Settings::load()?;
    let preset = match by {
        PresetBy::Name(name) => settings.preset(name).ok_or_else(|| {
            format!("unknown preset '{name}': `shojiscreens list` shows the presets")
        })?,
        PresetBy::Id(id) => settings
            .preset_by_id(id)
            .ok_or_else(|| format!("no preset has the id '{id}': it may have been deleted"))?,
    };
    // One preset at a time: a keyboard shortcut pressed twice, or the tray menu and a key,
    // would otherwise start the same apps twice. Released when this process ends.
    let name = crate::app::instance(r"Local\ShojiScreens.Preset");
    let _running = unsafe { CreateMutexW(None, true, &name) };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err(format!(
            "{}: another preset is still being activated",
            preset.name
        ));
    }
    let problems = presets::activate(preset, &settings);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("{}: {}", preset.name, problems.join("\n")))
    }
}

/// A `preset` started by a desktop shortcut or a keyboard shortcut has no console to print its
/// problems in: the background app shows them as a notification instead, or a message box when
/// it does not run.
fn reported(result: Result<(), String>) -> Result<(), String> {
    let console =
        unsafe { GetStdHandle(STD_ERROR_HANDLE) }.is_ok_and(|h| !h.is_invalid() && !h.0.is_null());
    if let (Err(e), false) = (&result, console) {
        let wide: Vec<u16> = e.encode_utf16().take(2000).collect();
        let data = COPYDATASTRUCT {
            dwData: crate::app::PROBLEMS,
            cbData: (wide.len() * 2) as u32,
            lpData: wide.as_ptr() as *mut _,
        };
        let shown = background().is_some_and(|hwnd| {
            let mut answer = 0;
            let sent = unsafe {
                SendMessageTimeoutW(
                    hwnd,
                    WM_COPYDATA,
                    WPARAM(0),
                    LPARAM(&raw const data as isize),
                    SMTO_ABORTIFHUNG,
                    3000,
                    Some(&mut answer),
                )
            };
            sent.0 != 0 && answer == 1
        });
        if !shown {
            crate::system::error_box(e);
        }
    }
    result
}

/// The background app's window, when it runs.
pub fn background() -> Option<HWND> {
    unsafe { FindWindowW(&crate::app::instance(crate::app::CLASS), PCWSTR::null()) }
        .ok()
        .filter(|&hwnd| crate::apps::is_ours(hwnd))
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
        // Next to the names, which scripts already read: each preset's id, by name.
        let ids: serde_json::Map<String, serde_json::Value> = settings
            .presets
            .iter()
            .map(|p| (p.name.clone(), p.id.clone().into()))
            .collect();
        let out = json!({ "monitors": monitors, "layouts": layouts, "presets": presets, "preset_ids": ids });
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
            let id = if p.id.is_empty() {
                String::new()
            } else {
                format!("  --id {}", p.id)
            };
            println!("  {:<26} {} apps{id}", p.name, settings.placed_apps(p));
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

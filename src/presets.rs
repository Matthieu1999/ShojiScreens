//! Placing apps in zones: a whole preset, or one app from the command line.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};

use crate::apps::{self, AppWindow};
use crate::monitors::{self, Monitor};
use crate::place;
use crate::settings::{Entry, Preset, Settings};

const LAUNCH_LIMIT: Duration = Duration::from_secs(15);

/// Places every entry of a preset. Open windows are taken most recently used first, one per
/// entry; apps marked "launch if closed" are started and placed when their window appears.
/// Returns what could not be done.
pub fn activate(preset: &Preset, settings: &Settings) -> Vec<String> {
    let monitors = monitors::all();
    let open = apps::windows();
    let mut problems = Vec::new();
    let mut taken: Vec<HWND> = Vec::new();
    let mut waiting: Vec<(&Entry, RECT)> = Vec::new();

    for entry in &preset.entries {
        let rect = match target(entry, settings, &monitors) {
            Ok(rect) => rect,
            Err(problem) => {
                problems.push(problem);
                continue;
            }
        };
        if let Some(hwnd) = find(entry, &open, &taken) {
            taken.push(hwnd);
            report(place::place(hwnd, rect), entry, &mut problems);
        } else if entry.launch_if_closed {
            match apps::launch(&entry.launch) {
                Ok(()) => waiting.push((entry, rect)),
                Err(e) => problems.push(format!("{}: {e}", entry.app)),
            }
        }
    }

    let mut launched = Vec::new();
    let deadline = Instant::now() + LAUNCH_LIMIT;
    while !waiting.is_empty() && Instant::now() < deadline {
        sleep(Duration::from_millis(250));
        let open = apps::windows();
        waiting.retain(|&(entry, rect)| match find(entry, &open, &taken) {
            Some(hwnd) => {
                taken.push(hwnd);
                report(place::place(hwnd, rect), entry, &mut problems);
                launched.push((hwnd, rect));
                false
            }
            None => true,
        });
    }
    settle(&launched);
    for (entry, _) in waiting {
        problems.push(format!(
            "{}: no window appeared within {} seconds",
            entry.app,
            LAUNCH_LIMIT.as_secs()
        ));
    }
    problems
}

/// The most recently used window of `app`, started first if it has none and `launch` is set.
/// Also says whether the app was started.
pub fn app_window(app: &str, launch: bool) -> Result<(HWND, bool), String> {
    let entry = Entry {
        app: apps::file_name(app).into(),
        launch: app.into(),
        ..Default::default()
    };
    if let Some(hwnd) = find(&entry, &apps::windows(), &[]) {
        return Ok((hwnd, false));
    }
    if !launch {
        return Err(format!(
            "{app} has no open window (add --launch to start it)"
        ));
    }
    apps::launch(app)?;
    let deadline = Instant::now() + LAUNCH_LIMIT;
    while Instant::now() < deadline {
        sleep(Duration::from_millis(250));
        if let Some(hwnd) = find(&entry, &apps::windows(), &[]) {
            return Ok((hwnd, true));
        }
    }
    Err(format!(
        "{app}: no window appeared within {} seconds",
        LAUNCH_LIMIT.as_secs()
    ))
}

/// Apps often move their new window to where it was last time, just after it appears:
/// place launched windows once more after a moment.
pub fn settle(launched: &[(HWND, RECT)]) {
    if launched.is_empty() {
        return;
    }
    sleep(Duration::from_secs(1));
    for &(hwnd, rect) in launched {
        let _ = place::place(hwnd, rect);
    }
}

fn target(entry: &Entry, settings: &Settings, monitors: &[Monitor]) -> Result<RECT, String> {
    let monitor = monitors
        .iter()
        .find(|m| m.id == entry.monitor)
        .ok_or_else(|| format!("{}: its monitor is not connected", entry.app))?;
    let layout = settings.layout(&entry.layout).ok_or_else(|| {
        format!(
            "{}: the layout '{}' no longer exists",
            entry.app, entry.layout
        )
    })?;
    layout
        .zone_rect(&entry.zone, monitor.work)
        .map_err(|e| format!("{}: {e}", entry.app))
}

fn find(entry: &Entry, open: &[AppWindow], taken: &[HWND]) -> Option<HWND> {
    open.iter()
        .find(|w| !taken.contains(&w.hwnd) && apps::matches(w, &entry.app, &entry.title))
        .map(|w| w.hwnd)
}

fn report(result: Result<(), String>, entry: &Entry, problems: &mut Vec<String>) {
    if let Err(e) = result {
        problems.push(format!("{}: {e}", entry.app));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(hwnd: isize, exe: &str, title: &str) -> AppWindow {
        AppWindow {
            hwnd: HWND(hwnd as *mut _),
            exe: exe.into(),
            launch: String::new(),
            title: title.into(),
        }
    }

    fn entry(app: &str, title: &str) -> Entry {
        Entry {
            app: app.into(),
            title: title.into(),
            ..Default::default()
        }
    }

    #[test]
    fn two_entries_for_one_app_take_two_windows_most_recent_first() {
        let windows = [
            open(1, "code.exe", "notes - Visual Studio Code"),
            open(2, "chrome.exe", "Mail"),
            open(3, "code.exe", "api - Visual Studio Code"),
        ];
        let e = entry("code.exe", "");
        let first = find(&e, &windows, &[]).unwrap();
        assert_eq!(first.0 as isize, 1);
        let second = find(&e, &windows, &[first]).unwrap();
        assert_eq!(second.0 as isize, 3);
        assert!(find(&e, &windows, &[first, second]).is_none());
        let titled = find(&entry("code.exe", "API"), &windows, &[]).unwrap();
        assert_eq!(titled.0 as isize, 3);
    }

    #[test]
    fn unplaceable_entries_say_why() {
        let settings = Settings::default();
        let mut e = entry("app.exe", "");
        e.layout = "columns-2".into();
        e.zone = "1".into();
        e.monitor = "unplugged".into();
        assert!(
            target(&e, &settings, &[])
                .unwrap_err()
                .contains("not connected")
        );
    }
}

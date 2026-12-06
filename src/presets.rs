//! Placing apps in zones: a whole preset, or one app from the command line. Also the reverse:
//! a preset made from where the windows are.

use std::collections::BTreeMap;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, RECT};

use crate::apps::{self, AppWindow};
use crate::layout::Layout;
use crate::monitors::{self, Monitor};
use crate::place;
use crate::settings::{Preset, PresetMonitor, Settings, Slot};

const LAUNCH_LIMIT: Duration = Duration::from_secs(15);

/// Places the app of every zone of the monitors a preset uses. Open windows are taken most
/// recently used first, one per zone; apps marked "launch if closed" are started and placed
/// when their window appears. Disconnected monitors are skipped. Returns what could not be done.
pub fn activate(preset: &Preset, settings: &Settings) -> Vec<String> {
    let monitors = monitors::all();
    let open = apps::windows();
    let mut problems = Vec::new();
    let mut taken: Vec<HWND> = Vec::new();
    let mut waiting: Vec<(&Slot, RECT)> = Vec::new();

    for (slot, rect) in targets(preset, settings, &monitors, &mut problems) {
        if let Some(hwnd) = find(slot, &open, &taken) {
            taken.push(hwnd);
            report(place::place(hwnd, rect), slot, &mut problems);
        } else if slot.launch_if_closed {
            match apps::launch(&slot.launch) {
                Ok(()) => waiting.push((slot, rect)),
                Err(e) => problems.push(format!("{}: {e}", slot.app)),
            }
        }
    }

    let mut launched = Vec::new();
    let deadline = Instant::now() + LAUNCH_LIMIT;
    while !waiting.is_empty() && Instant::now() < deadline {
        sleep(Duration::from_millis(250));
        let open = apps::windows();
        waiting.retain(|&(slot, rect)| match find(slot, &open, &taken) {
            Some(hwnd) => {
                taken.push(hwnd);
                report(place::place(hwnd, rect), slot, &mut problems);
                launched.push((hwnd, rect));
                false
            }
            None => true,
        });
    }
    settle(&launched);
    for (slot, _) in waiting {
        problems.push(format!(
            "{}: no window appeared within {} seconds",
            slot.app,
            LAUNCH_LIMIT.as_secs()
        ));
    }
    problems
}

/// The most recently used window of `app`, started first if it has none and `launch` is set.
/// Also says whether the app was started.
pub fn app_window(app: &str, launch: bool) -> Result<(HWND, bool), String> {
    let slot = Slot {
        app: apps::file_name(app).into(),
        launch: app.into(),
        ..Default::default()
    };
    if let Some(hwnd) = find(&slot, &apps::windows(), &[]) {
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
        if let Some(hwnd) = find(&slot, &apps::windows(), &[]) {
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

/// Where each app of the preset goes, on the connected monitors it uses.
fn targets<'a>(
    preset: &'a Preset,
    settings: &Settings,
    monitors: &[Monitor],
    problems: &mut Vec<String>,
) -> Vec<(&'a Slot, RECT)> {
    let mut out = Vec::new();
    for (id, m) in preset.monitors.iter().filter(|(_, m)| m.used) {
        // The preset works with the monitors at hand.
        let Some(monitor) = monitors.iter().find(|x| &x.id == id) else {
            continue;
        };
        let Some(layout) = settings.layout(&m.layout) else {
            problems.push(format!(
                "{}: the layout '{}' no longer exists",
                monitor.name, m.layout
            ));
            continue;
        };
        let windows = layout.windows(monitor.work, monitor.scale());
        let usable = layout.usable();
        out.extend(
            m.placed(&usable)
                .filter_map(|(z, slot)| Some((slot, windows[z - 1]?))),
        );
    }
    out
}

fn find(slot: &Slot, open: &[AppWindow], taken: &[HWND]) -> Option<HWND> {
    open.iter()
        .find(|w| !taken.contains(&w.hwnd) && apps::matches(w, &slot.app, &slot.title))
        .map(|w| w.hwnd)
}

fn report(result: Result<(), String>, slot: &Slot, problems: &mut Vec<String>) {
    if let Err(e) = result {
        problems.push(format!("{}: {e}", slot.app));
    }
}

/// What "Capture my windows" found.
pub struct Capture {
    /// The monitors whose windows fill zones, as a preset would place them.
    pub monitors: BTreeMap<String, PresetMonitor>,
    /// The other windows, the most recently used first, with why they are in no zone.
    pub elsewhere: Vec<(AppWindow, Elsewhere)>,
}

/// Why a captured window is in no zone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Elsewhere {
    OutsideZones,
    Minimized,
    Maximized,
}

/// On each monitor, the layout whose zones hold the most windows, its snap bar layouts first,
/// and the app of each of those zones. Minimized and maximized windows sit in no zone.
pub fn capture(settings: &Settings) -> Capture {
    let all = apps::windows();
    // The windows that can be in a zone, by their index in `all`, and their frames.
    let (resting, frames): (Vec<usize>, Vec<RECT>) = all
        .iter()
        .enumerate()
        .filter_map(|(i, w)| place::frame(w.hwnd).map(|f| (i, f)))
        .unzip();
    let mut in_zone = vec![false; all.len()];
    let mut out = BTreeMap::new();
    for m in monitors::all() {
        let mut layouts = settings.favorites(&m.id);
        for l in settings.all_layouts() {
            if !layouts.iter().any(|f| f.id == l.id) {
                layouts.push(l);
            }
        }
        if let Some((layout, zones)) = best_fit(&layouts, |l| l.windows(m.work, m.scale()), &frames)
        {
            let zones = zones
                .into_iter()
                .map(|(zone, f)| {
                    in_zone[resting[f]] = true;
                    let w = &all[resting[f]];
                    let slot = Slot {
                        app: w.exe.clone(),
                        name: apps::display_name(&w.launch, &w.exe),
                        launch: w.launch.clone(),
                        ..Default::default()
                    };
                    (zone, slot)
                })
                .collect();
            let monitor = PresetMonitor {
                name: m.name.clone(),
                used: true,
                layout: layout.id.clone(),
                zones,
            };
            out.insert(m.id, monitor);
        }
    }
    let elsewhere = all
        .into_iter()
        .zip(in_zone)
        .filter(|(_, in_zone)| !in_zone)
        .map(|(w, _)| {
            let why = if place::minimized(w.hwnd) {
                Elsewhere::Minimized
            } else if place::maximized(w.hwnd) {
                Elsewhere::Maximized
            } else {
                Elsewhere::OutsideZones
            };
            (w, why)
        })
        .collect();
    Capture {
        monitors: out,
        elsewhere,
    }
}

/// The layout whose zones hold the most windows, the first one on a tie, with the window in
/// each of its zones: a zone number and an index in `frames`, most recently used first.
/// `windows` says where a window goes in each zone of a layout; empty zones hold none.
fn best_fit<'a>(
    layouts: &'a [Layout],
    windows: impl Fn(&Layout) -> Vec<Option<RECT>>,
    frames: &[RECT],
) -> Option<(&'a Layout, Vec<(usize, usize)>)> {
    let mut best: Option<(&Layout, Vec<(usize, usize)>)> = None;
    for layout in layouts {
        let mut free = vec![true; frames.len()];
        let mut found = Vec::new();
        for (i, zone) in windows(layout).into_iter().enumerate() {
            let Some(zone) = zone else { continue };
            if let Some(w) = (0..frames.len()).find(|&w| free[w] && fills(frames[w], zone)) {
                free[w] = false;
                found.push((i + 1, w));
            }
        }
        if !found.is_empty() && best.as_ref().is_none_or(|(_, b)| found.len() > b.len()) {
            best = Some((layout, found));
        }
    }
    best
}

/// Whether a window fills a zone, give or take a few pixels: some apps size their window in
/// steps, such as a terminal's character cells.
pub fn fills(frame: RECT, zone: RECT) -> bool {
    const SLACK: i32 = 24;
    (frame.left - zone.left).abs() <= SLACK
        && (frame.top - zone.top).abs() <= SLACK
        && (frame.right - zone.right).abs() <= SLACK
        && (frame.bottom - zone.bottom).abs() <= SLACK
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{self, Spacing};
    use windows::Win32::Graphics::Gdi::HMONITOR;

    fn open(hwnd: isize, exe: &str, title: &str) -> AppWindow {
        AppWindow {
            hwnd: HWND(hwnd as *mut _),
            exe: exe.into(),
            launch: String::new(),
            title: title.into(),
        }
    }

    fn slot(app: &str, title: &str) -> Slot {
        Slot {
            app: app.into(),
            title: title.into(),
            ..Default::default()
        }
    }

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn builtin(id: &str) -> Layout {
        layout::builtins().into_iter().find(|l| l.id == id).unwrap()
    }

    #[test]
    fn two_zones_for_one_app_take_two_windows_most_recent_first() {
        let windows = [
            open(1, "code.exe", "notes - Visual Studio Code"),
            open(2, "chrome.exe", "Mail"),
            open(3, "code.exe", "api - Visual Studio Code"),
        ];
        let s = slot("code.exe", "");
        let first = find(&s, &windows, &[]).unwrap();
        assert_eq!(first.0 as isize, 1);
        let second = find(&s, &windows, &[first]).unwrap();
        assert_eq!(second.0 as isize, 3);
        assert!(find(&s, &windows, &[first, second]).is_none());
        let titled = find(&slot("code.exe", "API"), &windows, &[]).unwrap();
        assert_eq!(titled.0 as isize, 3);
    }

    #[test]
    fn only_used_connected_monitors_and_their_zones_are_placed() {
        let work = rect(0, 0, 1000, 500);
        let monitor = Monitor {
            id: "here".into(),
            name: "Here".into(),
            number: 1,
            primary: true,
            area: work,
            work,
            handle: HMONITOR::default(),
        };
        let mut p = Preset::named("Desk".into());
        let used = |layout: &str, zones: &[(usize, &str)]| PresetMonitor {
            used: true,
            layout: layout.into(),
            zones: zones.iter().map(|&(z, a)| (z, slot(a, ""))).collect(),
            ..Default::default()
        };
        p.monitors.insert(
            "here".into(),
            used("columns-2", &[(2, "b.exe"), (3, "aside.exe")]),
        );
        p.monitors
            .insert("unplugged".into(), used("columns-2", &[(1, "c.exe")]));
        let mut off = used("columns-2", &[(1, "d.exe")]);
        off.used = false;
        p.monitors.insert("off".into(), off);

        let mut problems = Vec::new();
        let placed = targets(
            &p,
            &Settings::default(),
            std::slice::from_ref(&monitor),
            &mut problems,
        );
        let placed: Vec<_> = placed.iter().map(|(s, r)| (s.app.as_str(), *r)).collect();
        assert_eq!(placed, [("b.exe", rect(500, 0, 1000, 500))]);
        assert!(problems.is_empty());

        p.monitors.get_mut("here").unwrap().layout = "deleted".into();
        assert!(targets(&p, &Settings::default(), &[monitor], &mut problems).is_empty());
        assert!(problems[0].contains("no longer exists"));
    }

    #[test]
    fn presets_place_nothing_in_empty_space_and_keep_the_spacing() {
        let work = rect(0, 0, 1000, 500);
        let monitor = Monitor {
            id: "here".into(),
            name: "Here".into(),
            number: 1,
            primary: true,
            area: work,
            work,
            handle: HMONITOR::default(),
        };
        let mut halves = builtin("columns-2");
        halves.id = "halves".into();
        halves.set_empty(0, true);
        halves.spacing = Spacing {
            all: 10,
            ..Default::default()
        };
        let settings = Settings {
            layouts: vec![halves],
            ..Default::default()
        };
        let mut p = Preset::named("Desk".into());
        p.monitors.insert(
            "here".into(),
            PresetMonitor {
                used: true,
                layout: "halves".into(),
                zones: [(1, slot("a.exe", "")), (2, slot("b.exe", ""))].into(),
                ..Default::default()
            },
        );
        let mut problems = Vec::new();
        let placed = targets(&p, &settings, &[monitor], &mut problems);
        let placed: Vec<_> = placed.iter().map(|(s, r)| (s.app.as_str(), *r)).collect();
        assert_eq!(placed, [("b.exe", rect(505, 10, 990, 490))]);
        assert_eq!(settings.placed_apps(&p), 1);
    }

    #[test]
    fn capture_finds_the_layout_that_holds_the_most_windows() {
        let area = rect(0, 0, 1200, 600);
        let layouts = [
            builtin("columns-2"),
            builtin("columns-3"),
            builtin("grid-2x2"),
        ];
        let frames = [
            rect(400, 0, 800, 600),   // middle third
            rect(10, 5, 395, 598),    // left third, a few pixels off
            rect(100, 100, 300, 300), // floating
            rect(0, 0, 400, 600),     // left third again, used less recently
        ];
        let fit = |l: &Layout| l.windows(area, 1.0);
        let (layout, zones) = best_fit(&layouts, fit, &frames).unwrap();
        assert_eq!(layout.id, "columns-3");
        assert_eq!(
            zones,
            [(1, 1), (2, 0)],
            "one window per zone, most recent first"
        );

        let halves = [rect(0, 0, 600, 600), rect(600, 0, 1200, 600)];
        let (layout, _) = best_fit(&layouts, fit, &halves).unwrap();
        assert_eq!(layout.id, "columns-2");
        assert!(best_fit(&layouts, fit, &[rect(100, 100, 300, 300)]).is_none());
    }

    #[test]
    fn capture_reads_windows_placed_with_spacing_and_skips_empty_zones() {
        let area = rect(0, 0, 1200, 600);
        let around = Spacing {
            all: 40,
            ..Default::default()
        };
        let mut wide = builtin("wide-center");
        wide.set_empty(0, true);
        wide.spacing = around;
        let layouts = [wide];
        let fit = |l: &Layout| l.windows(area, 1.0);
        // Where wide-center puts windows with 40 px all around: 40..300, 340..860, 900..1160.
        let frames = [rect(340, 40, 860, 560), rect(40, 40, 300, 560)];
        let (_, zones) = best_fit(&layouts, fit, &frames).unwrap();
        assert_eq!(zones, [(2, 0)], "the empty first zone holds no window");
    }
}

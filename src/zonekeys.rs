//! Placing the active window from the keyboard: in zone N of its monitor's keyboard layout, or
//! in the zone beside it, then on the next monitor. Pure geometry, so it can be tested.

use windows::Win32::Foundation::RECT;

use crate::hotkeys::{DOWN, LEFT, RIGHT, UP, ZoneKey};
use crate::i18n::tr;
use crate::layout::Layout;
use crate::monitors::Monitor;
use crate::presets;
use crate::settings::Settings;

/// What a key press does: where the window goes, if anywhere, and what the mini snap bar shows.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub target: Option<RECT>,
    /// The monitor the mini snap bar shows on, by index in the monitors given.
    pub monitor: usize,
    /// The layout it shows, with the zone lit, from 0.
    pub layout: Option<(Layout, Option<usize>)>,
    /// Why nothing moves.
    pub text: Option<String>,
}

/// Where a key sends a window whose visible frame is `frame`, on monitor `on`.
pub fn plan(
    settings: &Settings,
    monitors: &[Monitor],
    on: usize,
    frame: RECT,
    key: ZoneKey,
) -> Outcome {
    let layout_of = |i: usize| {
        let m = &monitors[i];
        let layout = settings.keyboard_layout(&m.id)?;
        let windows = layout.windows(m.work, m.scale());
        Some((layout, windows))
    };
    let Some((layout, windows)) = layout_of(on) else {
        return Outcome {
            target: None,
            monitor: on,
            layout: None,
            text: Some(tr("No layout for the keyboard shortcuts").into()),
        };
    };
    let miss = |layout: Layout, lit: Option<usize>, text: String| Outcome {
        target: None,
        monitor: on,
        layout: Some((layout, lit)),
        text: Some(text),
    };
    match key {
        ZoneKey::Zone(n) => match windows.get(n - 1) {
            None => {
                let text = tr("{layout} has zones 1 to {count}.")
                    .replace("{layout}", &layout.name)
                    .replace("{count}", &windows.len().to_string());
                miss(layout, None, text)
            }
            Some(None) => {
                let text = tr("Zone {n} is empty space.").replace("{n}", &n.to_string());
                miss(layout, None, text)
            }
            Some(&Some(rect)) => Outcome {
                target: Some(rect),
                monitor: on,
                layout: Some((layout, Some(n - 1))),
                text: None,
            },
        },
        ZoneKey::Arrow(dir) => {
            let current = current(frame, &windows);
            let from = current.and_then(|i| windows[i]).unwrap_or(frame);
            if let Some(i) = beside(from, &windows, dir) {
                return Outcome {
                    target: windows[i],
                    monitor: on,
                    layout: Some((layout, Some(i))),
                    text: None,
                };
            }
            let areas: Vec<RECT> = monitors.iter().map(|m| m.area).collect();
            let entered = next_monitor(on, &areas, dir).and_then(|next| {
                let (layout, windows) = layout_of(next)?;
                let i = entry(from, &windows, dir)?;
                Some(Outcome {
                    target: windows[i],
                    monitor: next,
                    layout: Some((layout, Some(i))),
                    text: None,
                })
            });
            entered.unwrap_or_else(|| miss(layout, current, tr("No zone further that way.").into()))
        }
    }
}

/// The zone a window is in: the one it fills, else the one that holds its centre.
fn current(frame: RECT, windows: &[Option<RECT>]) -> Option<usize> {
    let zones = || {
        windows
            .iter()
            .enumerate()
            .filter_map(|(i, w)| Some((i, (*w)?)))
    };
    let (cx, cy) = (
        (frame.left + frame.right) / 2,
        (frame.top + frame.bottom) / 2,
    );
    zones()
        .find(|&(_, w)| presets::fills(frame, w))
        .or_else(|| {
            zones().find(|&(_, w)| w.left <= cx && cx < w.right && w.top <= cy && cy < w.bottom)
        })
        .map(|(i, _)| i)
}

/// How far `to` lies past `from` in `dir`, and how much they overlap across it, when it lies
/// that way at all. A couple of pixels of slack for rounding.
fn ahead(from: RECT, to: RECT, dir: u16) -> Option<(i32, i32)> {
    let across = |a0: i32, a1: i32, b0: i32, b1: i32| a1.min(b1) - a0.max(b0);
    let (gap, overlap) = match dir {
        RIGHT => (
            to.left - from.right,
            across(from.top, from.bottom, to.top, to.bottom),
        ),
        LEFT => (
            from.left - to.right,
            across(from.top, from.bottom, to.top, to.bottom),
        ),
        DOWN => (
            to.top - from.bottom,
            across(from.left, from.right, to.left, to.right),
        ),
        UP => (
            from.top - to.bottom,
            across(from.left, from.right, to.left, to.right),
        ),
        _ => return None,
    };
    (gap >= -2).then_some((gap, overlap))
}

/// The zone beside `from` in `dir`: among those ahead that overlap it across, the nearest, then
/// the one that overlaps it most. Empty space is skipped.
fn beside(from: RECT, windows: &[Option<RECT>], dir: u16) -> Option<usize> {
    windows
        .iter()
        .enumerate()
        .filter_map(|(i, w)| Some((i, ahead(from, (*w)?, dir)?)))
        .filter(|(_, (_, overlap))| *overlap > 0)
        .min_by_key(|(_, (gap, overlap))| ((*gap).max(0), -overlap))
        .map(|(i, _)| i)
}

/// The monitor beside monitor `on` in `dir`, the nearest first. Windows never wrap around.
fn next_monitor(on: usize, areas: &[RECT], dir: u16) -> Option<usize> {
    areas
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != on)
        .filter_map(|(i, a)| Some((i, ahead(areas[on], *a, dir)?)))
        .filter(|(_, (_, overlap))| *overlap > 0)
        .min_by_key(|(_, (gap, overlap))| (*gap, -overlap))
        .map(|(i, _)| i)
}

/// The zone a window enters on the next monitor: in the row or column nearest the edge it comes
/// through, the one most across from where it was.
fn entry(from: RECT, windows: &[Option<RECT>], dir: u16) -> Option<usize> {
    let zones: Vec<(usize, RECT)> = windows
        .iter()
        .enumerate()
        .filter_map(|(i, w)| Some((i, (*w)?)))
        .collect();
    // How near a zone is to the edge the window comes through: higher is nearer.
    let near = |z: RECT| match dir {
        UP => z.bottom,
        DOWN => -z.top,
        LEFT => z.right,
        _ => -z.left,
    };
    let best = zones.iter().map(|&(_, z)| near(z)).max()?;
    let (vertical, centre) = (
        dir == UP || dir == DOWN,
        ((from.left + from.right) / 2, (from.top + from.bottom) / 2),
    );
    zones
        .into_iter()
        .filter(|&(_, z)| near(z) >= best - 2)
        .min_by_key(|&(_, z)| {
            let (overlap, distance) = if vertical {
                (
                    from.right.min(z.right) - from.left.max(z.left),
                    ((z.left + z.right) / 2 - centre.0).abs(),
                )
            } else {
                (
                    from.bottom.min(z.bottom) - from.top.max(z.top),
                    ((z.top + z.bottom) / 2 - centre.1).abs(),
                )
            };
            (-overlap.max(0), distance)
        })
        .map(|(i, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout;
    use crate::settings::MonitorSettings;
    use windows::Win32::Graphics::Gdi::HMONITOR;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    fn monitor(id: &str, area: RECT) -> Monitor {
        Monitor {
            id: id.into(),
            name: id.into(),
            number: 1,
            primary: false,
            area,
            work: area,
            handle: HMONITOR::default(),
        }
    }

    /// The owner's two monitors: an ultrawide, and a second one above it, off to the right.
    fn desk(main: &str, top: &str) -> (Settings, Vec<Monitor>) {
        let mut s = Settings::default();
        for (id, l) in [("main", main), ("top", top)] {
            s.monitors.insert(
                id.into(),
                MonitorSettings {
                    keyboard_layout: Some(l.into()),
                    ..Default::default()
                },
            );
        }
        let monitors = vec![
            monitor("main", rect(0, 0, 5120, 1440)),
            monitor("top", rect(841, -1440, 4281, 0)),
        ];
        (s, monitors)
    }

    fn lit(o: &Outcome) -> Option<usize> {
        o.layout.as_ref().and_then(|(_, z)| *z)
    }

    #[test]
    fn a_digit_puts_the_window_in_that_zone_of_the_keyboard_layout() {
        let (s, m) = desk("columns-4", "columns-2");
        let o = plan(&s, &m, 0, rect(10, 10, 300, 300), ZoneKey::Zone(3));
        assert_eq!(o.target, Some(rect(2560, 0, 3840, 1440)));
        assert_eq!((o.monitor, lit(&o), o.text), (0, Some(2), None));

        let o = plan(&s, &m, 0, rect(10, 10, 300, 300), ZoneKey::Zone(5));
        assert_eq!(o.target, None);
        let name = s.layout("columns-4").unwrap().name;
        let text = tr("{layout} has zones 1 to {count}.")
            .replace("{layout}", &name)
            .replace("{count}", "4");
        assert_eq!(o.text, Some(text));
    }

    #[test]
    fn empty_space_is_never_a_target() {
        let (mut s, m) = desk("columns-3", "columns-2");
        let mut three = s.layout("columns-3").unwrap();
        three.set_empty(1, true);
        s.set_builtin(&three);
        let o = plan(&s, &m, 0, rect(0, 0, 1706, 1440), ZoneKey::Zone(2));
        assert_eq!(o.target, None);
        assert_eq!(
            o.text,
            Some(tr("Zone {n} is empty space.").replace("{n}", "2"))
        );
        // The arrow skips it.
        let o = plan(&s, &m, 0, rect(0, 0, 1706, 1440), ZoneKey::Arrow(RIGHT));
        assert_eq!(lit(&o), Some(2));
    }

    #[test]
    fn arrows_go_by_position_not_by_number() {
        let (s, m) = desk("grid-2x2", "columns-2");
        // Zone 1 is top left, 2 bottom left, 3 top right.
        let top_left = rect(0, 0, 2560, 720);
        let o = plan(&s, &m, 0, top_left, ZoneKey::Arrow(RIGHT));
        assert_eq!(
            (lit(&o), o.target),
            (Some(2), Some(rect(2560, 0, 5120, 720)))
        );
        let o = plan(&s, &m, 0, top_left, ZoneKey::Arrow(DOWN));
        assert_eq!(lit(&o), Some(1));
        // A floating window goes by its centre's zone.
        let o = plan(&s, &m, 0, rect(100, 100, 900, 600), ZoneKey::Arrow(RIGHT));
        assert_eq!(lit(&o), Some(2));
    }

    #[test]
    fn arrows_cross_to_the_next_monitor_and_never_wrap() {
        let (s, m) = desk("columns-4", "columns-2");
        // From the second quarter of the main monitor, Up enters the monitor above, in the
        // zone most across from it: its left half, 841 to 2561.
        let o = plan(&s, &m, 0, rect(1280, 0, 2560, 1440), ZoneKey::Arrow(UP));
        assert_eq!((o.monitor, lit(&o)), (1, Some(0)));
        assert_eq!(o.target, Some(rect(841, -1440, 2561, 0)));
        // From its right quarter, the right half.
        let o = plan(&s, &m, 0, rect(3840, 0, 5120, 1440), ZoneKey::Arrow(UP));
        assert_eq!((o.monitor, lit(&o)), (1, Some(1)));
        // Down from the top monitor comes back.
        let o = plan(&s, &m, 1, rect(841, -1440, 2561, 0), ZoneKey::Arrow(DOWN));
        assert_eq!(o.monitor, 0);
        // Nothing left of the first quarter, and no monitor there: nothing moves.
        let o = plan(&s, &m, 0, rect(0, 0, 1280, 1440), ZoneKey::Arrow(LEFT));
        assert_eq!((o.target, o.monitor, lit(&o)), (None, 0, Some(0)));
        assert_eq!(o.text.as_deref(), Some(tr("No zone further that way.")));
        // Down from the main monitor: nothing below.
        let o = plan(&s, &m, 0, rect(0, 0, 1280, 1440), ZoneKey::Arrow(DOWN));
        assert_eq!(o.target, None);
    }

    #[test]
    fn spacing_between_windows_does_not_hide_the_zone_beside() {
        let (mut s, m) = desk("columns-2", "columns-2");
        let mut two = s.layout("columns-2").unwrap();
        two.spacing = layout::Spacing {
            all: 40,
            ..Default::default()
        };
        s.set_builtin(&two);
        let first = two.windows(m[0].work, 1.0)[0].unwrap();
        let o = plan(&s, &m, 0, first, ZoneKey::Arrow(RIGHT));
        assert_eq!(lit(&o), Some(1));
        assert_eq!(o.target, two.windows(m[0].work, 1.0)[1]);
    }
}

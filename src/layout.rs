//! Layouts as split trees: a monitor is split into columns or rows, and each part is either
//! a zone or split again, independently of its neighbours.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::RECT;

use crate::i18n::tr;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub id: String,
    pub name: String,
    pub root: Split,
    /// Space around the windows placed with this layout: its screen edges, and between windows.
    #[serde(default, skip_serializing_if = "Spacing::is_zero")]
    pub spacing: Spacing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Dir {
    Columns,
    Rows,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Split {
    pub dir: Dir,
    pub parts: Vec<Part>,
}

/// A part of a split: its relative size among its siblings, and either a zone (no split) or a split.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub size: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<Split>,
    /// A zone that stays free: no window goes there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub empty: bool,
    /// Space around the windows of this zone, on top of the monitor's.
    #[serde(default, skip_serializing_if = "Spacing::is_zero")]
    pub space: Spacing,
}

impl Part {
    pub fn zone(size: f64) -> Self {
        Part {
            size,
            ..Default::default()
        }
    }

    pub fn split(size: f64, dir: Dir, sizes: &[f64]) -> Self {
        Part {
            size,
            split: Some(Split::even(dir, sizes)),
            ..Default::default()
        }
    }
}

/// Space kept free around windows, in pixels at 100 % display scale. A layout's spacing keeps
/// the screen edges free, and the space between windows; a zone's adds to that zone's sides,
/// and its `between` is unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Spacing {
    /// `all` on every side and between windows, rather than each side on its own.
    pub all_around: bool,
    pub all: u32,
    pub top: u32,
    pub right: u32,
    pub bottom: u32,
    pub left: u32,
    pub between: u32,
}

impl Default for Spacing {
    fn default() -> Self {
        Spacing {
            all_around: true,
            all: 0,
            top: 0,
            right: 0,
            bottom: 0,
            left: 0,
            between: 0,
        }
    }
}

/// More than any monitor needs; values from a hand-edited file are cut to it.
const MAX_SPACE: u32 = 2000;

/// Spacing never makes a window smaller than this, in pixels at 100 %, nor than its zone.
const MIN_WINDOW: (f64, f64) = (120.0, 80.0);

impl Spacing {
    /// Top, right, bottom, left, then between windows, in physical pixels at `scale`.
    pub fn sides(&self, scale: f64) -> [i32; 5] {
        let px = if self.all_around {
            [self.all; 5]
        } else {
            [self.top, self.right, self.bottom, self.left, self.between]
        };
        px.map(|p| (f64::from(p.min(MAX_SPACE)) * scale).round() as i32)
    }

    pub fn is_zero(&self) -> bool {
        self.sides(1.0) == [0; 5]
    }
}

impl Split {
    pub fn even(dir: Dir, sizes: &[f64]) -> Self {
        Split {
            dir,
            parts: sizes.iter().map(|&s| Part::zone(s)).collect(),
        }
    }
}

impl Layout {
    /// Zone rectangles in tree order: the parts of a split from left to right or top to bottom,
    /// each part's zones before the next part's. In a grid, that is column by column.
    pub fn zones(&self, area: RECT) -> Vec<RECT> {
        let mut out = Vec::new();
        collect(&self.root, area, &mut out);
        out.into_iter().map(|(rect, _)| rect).collect()
    }

    pub fn zone_count(&self) -> usize {
        self.zones(RECT::default()).len()
    }

    /// Whether each zone, in tree order, takes windows: empty zones do not.
    pub fn usable(&self) -> Vec<bool> {
        let mut out = Vec::new();
        collect(&self.root, RECT::default(), &mut out);
        out.into_iter().map(|(_, part)| !part.empty).collect()
    }

    /// What the zones split: `work` minus the layout's space at the screen edges.
    pub fn area(&self, work: RECT, scale: f64) -> RECT {
        let [top, right, bottom, left, _] = self.spacing.sides(scale);
        let area = RECT {
            left: work.left + left,
            top: work.top + top,
            right: work.right - right,
            bottom: work.bottom - bottom,
        };
        at_least(area, work, min_window(scale))
    }

    /// Where a window goes in each zone, in tree order, or None for an empty zone. The zones
    /// split the `area`, so dragging a line still moves zones the same way. Then each zone keeps
    /// half the space between windows on the sides it shares with another zone, and its own space.
    pub fn windows(&self, work: RECT, scale: f64) -> Vec<Option<RECT>> {
        let between = self.spacing.sides(scale)[4];
        let min = min_window(scale);
        let area = self.area(work, scale);
        // Rounded so that two neighbours are exactly `between` apart.
        let (before, after) = (between - between / 2, between / 2);
        let mut zones = Vec::new();
        collect(&self.root, area, &mut zones);
        zones
            .into_iter()
            .map(|(z, part)| {
                let [top, right, bottom, left, _] = part.space.sides(scale);
                let shared = |edge: i32, side: i32, gap: i32| if edge == side { 0 } else { gap };
                let window = RECT {
                    left: z.left + left + shared(z.left, area.left, before),
                    top: z.top + top + shared(z.top, area.top, before),
                    right: z.right - right - shared(z.right, area.right, after),
                    bottom: z.bottom - bottom - shared(z.bottom, area.bottom, after),
                };
                (!part.empty).then(|| at_least(window, z, min))
            })
            .collect()
    }

    /// Where a window goes for a 1-based zone `N`, or for the span `A-B` covering zones A to B,
    /// out of the rectangles `windows` gives. An empty zone cannot be a target.
    pub fn zone_rect(&self, zone: &str, windows: &[Option<RECT>]) -> Result<RECT, String> {
        let pick = |s: &str| match s.trim().parse::<usize>() {
            Ok(n) if (1..=windows.len()).contains(&n) => windows[n - 1]
                .ok_or_else(|| format!("zone {n} of layout '{}' is empty space", self.id)),
            _ => Err(format!(
                "invalid zone '{s}': layout '{}' has zones 1 to {}",
                self.id,
                windows.len()
            )),
        };
        let (a, b) = match zone.split_once('-') {
            Some((a, b)) => (pick(a)?, pick(b)?),
            None => (pick(zone)?, pick(zone)?),
        };
        Ok(RECT {
            left: a.left.min(b.left),
            top: a.top.min(b.top),
            right: a.right.max(b.right),
            bottom: a.bottom.max(b.bottom),
        })
    }

    /// Checks a layout read from the settings file.
    pub fn validate(&self) -> Result<(), String> {
        fn check(split: &Split) -> bool {
            !split.parts.is_empty()
                && split.parts.iter().all(|p| {
                    p.size.is_finite() && p.size > 0.0 && p.split.as_ref().is_none_or(check)
                })
        }
        if self.id.trim().is_empty() {
            return Err("a layout has an empty id".into());
        }
        if !check(&self.root) {
            return Err(format!(
                "layout '{}' has an empty split or a size that is not a positive number",
                self.id
            ));
        }
        Ok(())
    }
}

fn collect<'a>(split: &'a Split, area: RECT, out: &mut Vec<(RECT, &'a Part)>) {
    let (start, end) = match split.dir {
        Dir::Columns => (area.left, area.right),
        Dir::Rows => (area.top, area.bottom),
    };
    let edges = edges(split.parts.iter().map(|p| p.size), start, end);
    for (part, e) in split.parts.iter().zip(edges.windows(2)) {
        let rect = match split.dir {
            Dir::Columns => RECT {
                left: e[0],
                right: e[1],
                ..area
            },
            Dir::Rows => RECT {
                top: e[0],
                bottom: e[1],
                ..area
            },
        };
        match &part.split {
            Some(s) => collect(s, rect, out),
            None => out.push((rect, part)),
        }
    }
}

fn min_window(scale: f64) -> (i32, i32) {
    let px = |v: f64| (v * scale).round() as i32;
    (px(MIN_WINDOW.0), px(MIN_WINDOW.1))
}

/// `r`, or where it is narrower or shorter than `min`, that size centered on it, never larger
/// than `outer` nor out of it.
fn at_least(r: RECT, outer: RECT, (min_w, min_h): (i32, i32)) -> RECT {
    let fit = |a: i32, b: i32, lo: i32, hi: i32, min: i32| {
        let min = min.min(hi - lo);
        if b - a >= min {
            return (a, b);
        }
        let start = ((a + b) / 2 - min / 2).clamp(lo, hi - min);
        (start, start + min)
    };
    let (left, right) = fit(r.left, r.right, outer.left, outer.right, min_w);
    let (top, bottom) = fit(r.top, r.bottom, outer.top, outer.bottom, min_h);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

/// Splits `start..end` proportionally to `sizes`. Neighbours share an edge, so zones never
/// leave gaps or overlap, whatever the rounding.
fn edges(sizes: impl Iterator<Item = f64> + Clone, start: i32, end: i32) -> Vec<i32> {
    let total: f64 = sizes.clone().sum();
    let len = f64::from(end - start);
    let mut acc = 0.0;
    let mut out = vec![start];
    for s in sizes {
        acc += s;
        out.push(start + (len * acc / total).round() as i32);
    }
    if let Some(last) = out.last_mut() {
        *last = end;
    }
    out
}

/// A rectangle in fractions of the layout area, for the settings window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frac {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A line between two neighbouring parts of a split, for the layout editor.
#[derive(Clone, Debug, PartialEq)]
pub struct Divider {
    /// Part indices from the root to the split.
    pub path: Vec<usize>,
    /// The line is between parts `index` and `index + 1`.
    pub index: usize,
    /// `Columns`: a vertical line that moves along x. `Rows`: a horizontal line.
    pub dir: Dir,
    /// Position along `dir`, as a fraction of the layout.
    pub at: f64,
    /// Start and end across `dir`, as fractions of the layout.
    pub span: (f64, f64),
    /// Start and end of the split along `dir`.
    range: (f64, f64),
}

/// The smallest part a divider can leave, as a fraction of its split.
const MIN_PART: f64 = 0.04;

impl Layout {
    /// `ncols` columns of `nrows` rows each: every column's rows can then move on their own.
    pub fn grid(id: &str, name: &str, ncols: usize, nrows: usize) -> Layout {
        let column = if nrows > 1 {
            Part::split(1.0, Dir::Rows, &vec![1.0; nrows])
        } else {
            Part::zone(1.0)
        };
        Layout {
            id: id.into(),
            name: name.into(),
            root: Split {
                dir: Dir::Columns,
                parts: vec![column; ncols.max(1)],
            },
            spacing: Spacing::default(),
        }
    }

    /// Zones in tree order and every divider, in fractions of the layout area.
    pub fn fractions(&self) -> (Vec<Frac>, Vec<Divider>) {
        let (mut zones, mut dividers) = (Vec::new(), Vec::new());
        let all = Frac {
            x: 0.0,
            y: 0.0,
            w: 1.0,
            h: 1.0,
        };
        walk(&self.root, all, &mut Vec::new(), &mut zones, &mut dividers);
        (zones, dividers)
    }

    /// Moves a divider to `at` (a fraction of the layout), within its split, and never
    /// closer than `MIN_PART` to the next divider. A divider from an older tree is ignored.
    pub fn set_divider(&mut self, d: &Divider, at: f64) {
        let Some(split) = self.split_mut(&d.path) else {
            return;
        };
        if d.index + 1 >= split.parts.len() || d.range.1 <= d.range.0 {
            return;
        }
        let total: f64 = split.parts.iter().map(|p| p.size).sum();
        let before: f64 = split.parts[..d.index].iter().map(|p| p.size).sum();
        let pair = split.parts[d.index].size + split.parts[d.index + 1].size;
        let (lo, hi) = (
            before / total + MIN_PART,
            (before + pair) / total - MIN_PART,
        );
        let u = (at - d.range.0) / (d.range.1 - d.range.0);
        if lo > hi || !u.is_finite() {
            return;
        }
        let first = u.clamp(lo, hi) * total - before;
        split.parts[d.index].size = first;
        split.parts[d.index + 1].size = pair - first;
    }

    /// Splits a zone in two. Along its own split's direction, the zone gives half of its
    /// size to a new neighbour; across it, the zone becomes a split of two. Both halves are
    /// empty when the zone was, and keep its space.
    pub fn split_zone(&mut self, zone: usize, dir: Dir) {
        let Some((parent, i)) = self.leaf(zone) else {
            return;
        };
        let Some(split) = self.split_mut(&parent) else {
            return;
        };
        if split.dir == dir {
            split.parts[i].size /= 2.0;
            let twin = split.parts[i].clone();
            split.parts.insert(i + 1, twin);
        } else {
            let part = &mut split.parts[i];
            let half = Part {
                size: 1.0,
                ..part.clone()
            };
            *part = Part {
                size: part.size,
                split: Some(Split {
                    dir,
                    parts: vec![half.clone(), half],
                }),
                ..Default::default()
            };
        }
    }

    /// Makes a zone empty space, or a zone for windows again. The last zone that takes windows
    /// stays one.
    pub fn set_empty(&mut self, zone: usize, empty: bool) -> bool {
        let others = self
            .usable()
            .iter()
            .enumerate()
            .filter(|&(i, u)| *u && i != zone)
            .count();
        if empty && others == 0 {
            return false;
        }
        self.zone_mut(zone).map(|p| p.empty = empty).is_some()
    }

    /// A zone, by its index in tree order.
    pub fn zone(&self, zone: usize) -> Option<&Part> {
        let mut out = Vec::new();
        collect(&self.root, RECT::default(), &mut out);
        out.into_iter().nth(zone).map(|(_, part)| part)
    }

    pub fn zone_mut(&mut self, zone: usize) -> Option<&mut Part> {
        let (parent, i) = self.leaf(zone)?;
        self.split_mut(&parent)?.parts.get_mut(i)
    }

    /// Removes a zone; its neighbours share the space. A split left with one part merges
    /// into its parent, and that part keeps its settings. Neither the last zone of a layout nor
    /// its last zone that takes windows can be removed.
    pub fn remove_zone(&mut self, zone: usize) -> bool {
        let usable = self.usable();
        let last_usable =
            usable.get(zone) == Some(&true) && usable.iter().filter(|u| **u).count() <= 1;
        if usable.len() <= 1 || last_usable {
            return false;
        }
        let Some((parent, i)) = self.leaf(zone) else {
            return false;
        };
        let Some(split) = self.split_mut(&parent) else {
            return false;
        };
        split.parts.remove(i);
        if split.parts.len() == 1 {
            let only = split.parts.remove(0);
            match parent.split_last() {
                None => {
                    self.root = match only.split {
                        Some(split) => split,
                        None => Split {
                            dir: self.root.dir,
                            parts: vec![Part { size: 1.0, ..only }],
                        },
                    };
                }
                Some((&j, grandparent)) => {
                    if let Some(g) = self.split_mut(grandparent) {
                        g.parts[j] = Part {
                            size: g.parts[j].size,
                            ..only
                        };
                    }
                }
            }
        }
        true
    }

    /// The parent split path and index of a zone, in tree order.
    fn leaf(&self, zone: usize) -> Option<(Vec<usize>, usize)> {
        fn visit(split: &Split, path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, usize)>) {
            for (i, part) in split.parts.iter().enumerate() {
                match &part.split {
                    Some(s) => {
                        path.push(i);
                        visit(s, path, out);
                        path.pop();
                    }
                    None => out.push((path.clone(), i)),
                }
            }
        }
        let mut leaves = Vec::new();
        visit(&self.root, &mut Vec::new(), &mut leaves);
        leaves.into_iter().nth(zone)
    }

    fn split_mut(&mut self, path: &[usize]) -> Option<&mut Split> {
        let mut split = &mut self.root;
        for &i in path {
            split = split.parts.get_mut(i)?.split.as_mut()?;
        }
        Some(split)
    }
}

fn walk(
    split: &Split,
    area: Frac,
    path: &mut Vec<usize>,
    zones: &mut Vec<Frac>,
    dividers: &mut Vec<Divider>,
) {
    let total: f64 = split.parts.iter().map(|p| p.size).sum();
    let (start, len, span) = match split.dir {
        Dir::Columns => (area.x, area.w, (area.y, area.y + area.h)),
        Dir::Rows => (area.y, area.h, (area.x, area.x + area.w)),
    };
    let mut acc = 0.0;
    for (i, part) in split.parts.iter().enumerate() {
        let a = start + len * acc / total;
        acc += part.size;
        let b = start + len * acc / total;
        let rect = match split.dir {
            Dir::Columns => Frac {
                x: a,
                w: b - a,
                ..area
            },
            Dir::Rows => Frac {
                y: a,
                h: b - a,
                ..area
            },
        };
        if i + 1 < split.parts.len() {
            dividers.push(Divider {
                path: path.clone(),
                index: i,
                dir: split.dir,
                at: b,
                span,
                range: (start, start + len),
            });
        }
        match &part.split {
            Some(s) => {
                path.push(i);
                walk(s, rect, path, zones, dividers);
                path.pop();
            }
            None => zones.push(rect),
        }
    }
}

/// Sticks a divider position to the nearest half, third, quarter or sixth of the layout
/// when it is within 1.2 % of it.
pub fn snap(at: f64) -> f64 {
    for n in [2.0, 3.0, 4.0, 6.0] {
        let c = (at * n).round() / n;
        if c > 0.0 && c < 1.0 && (at - c).abs() < 0.012 {
            return c;
        }
    }
    at
}

/// The layouts every user has, named in the interface language. Their lines and zones are fixed,
/// and a copy can be edited; their spacing and empty zones can be set (`Settings` keeps them).
/// Their ids never change.
pub fn builtins() -> Vec<Layout> {
    use Dir::*;
    let cols = |id: &str, name: &str, sizes: &[f64]| Layout {
        id: id.into(),
        name: name.into(),
        root: Split::even(Columns, sizes),
        spacing: Spacing::default(),
    };
    let grid = Layout::grid;
    let rows = |id: &str, name: &str, n: usize| Layout {
        id: id.into(),
        name: name.into(),
        root: Split::even(Rows, &vec![1.0; n]),
        spacing: Spacing::default(),
    };
    vec![
        cols("columns-2", tr("2 columns"), &[1.0, 1.0]),
        cols("two-thirds", tr("Two thirds, one third"), &[2.0, 1.0]),
        cols("columns-3", tr("3 columns"), &[1.0, 1.0, 1.0]),
        cols(
            "wide-center",
            tr("3 columns, wide center"),
            &[1.0, 2.0, 1.0],
        ),
        cols("columns-4", tr("4 columns"), &[1.0, 1.0, 1.0, 1.0]),
        Layout {
            id: "half-and-quarters".into(),
            name: tr("Half and two quarters").into(),
            root: Split {
                dir: Columns,
                parts: vec![Part::zone(1.0), Part::split(1.0, Rows, &[1.0, 1.0])],
            },
            spacing: Spacing::default(),
        },
        grid("grid-2x2", tr("2 × 2 grid"), 2, 2),
        grid("grid-3x2", tr("3 × 2 grid"), 3, 2),
        grid("grid-4x2", tr("4 × 2 grid"), 4, 2),
        rows("rows-2", tr("2 rows"), 2),
        rows("rows-3", tr("3 rows"), 3),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    const AREA: RECT = RECT {
        left: 0,
        top: 0,
        right: 1200,
        bottom: 600,
    };

    fn builtin(id: &str) -> Layout {
        builtins().into_iter().find(|l| l.id == id).unwrap()
    }

    /// Where windows go in `AREA` without any spacing.
    fn plain(l: &Layout) -> Vec<Option<RECT>> {
        l.windows(AREA, 1.0)
    }

    fn spaced(id: &str, spacing: Spacing) -> Layout {
        Layout {
            spacing,
            ..builtin(id)
        }
    }

    fn sides(top: u32, right: u32, bottom: u32, left: u32, between: u32) -> Spacing {
        Spacing {
            all_around: false,
            top,
            right,
            bottom,
            left,
            between,
            ..Default::default()
        }
    }

    impl Layout {
        fn with_id(self, id: &str, name: &str) -> Layout {
            Layout {
                id: id.into(),
                name: name.into(),
                ..self
            }
        }
    }

    #[test]
    fn builtins_are_valid_with_unique_ids() {
        let all = builtins();
        for l in &all {
            l.validate().unwrap();
        }
        let mut ids: Vec<_> = all.iter().map(|l| &l.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), all.len());
    }

    #[test]
    fn wide_center_columns() {
        let z = builtin("wide-center").zones(AREA);
        assert_eq!(
            z,
            [
                rect(0, 0, 300, 600),
                rect(300, 0, 900, 600),
                rect(900, 0, 1200, 600)
            ]
        );
    }

    #[test]
    fn grids_are_numbered_column_by_column() {
        let z = builtin("grid-2x2").zones(AREA);
        assert_eq!(z[0], rect(0, 0, 600, 300));
        assert_eq!(z[1], rect(0, 300, 600, 600));
        assert_eq!(z[2], rect(600, 0, 1200, 300));
        assert_eq!(z[3], rect(600, 300, 1200, 600));
    }

    #[test]
    fn a_divider_moves_only_inside_its_own_column() {
        let mut l = builtin("grid-3x2");
        let left = l.root.parts[0].split.as_mut().unwrap();
        left.parts[0].size = 2.0; // left column: top row takes two thirds
        let z = l.zones(AREA);
        assert_eq!(z[0], rect(0, 0, 400, 400));
        assert_eq!(z[1], rect(0, 400, 400, 600));
        assert_eq!(z[2], rect(400, 0, 800, 300), "middle column unchanged");
    }

    #[test]
    fn spans_cover_both_zones_in_either_order() {
        let l = builtin("columns-4");
        let center_half = Ok(rect(300, 0, 900, 600));
        assert_eq!(l.zone_rect("2-3", &plain(&l)), center_half);
        assert_eq!(l.zone_rect("3-2", &plain(&l)), center_half);
        let l = builtin("half-and-quarters");
        assert_eq!(l.zone_rect("2", &plain(&l)), Ok(rect(600, 0, 1200, 300)));
    }

    #[test]
    fn rounded_zones_share_edges_and_fill_the_area() {
        let area = rect(-1920, 48, -919, 1080); // odd width, left of the primary monitor
        let z = builtin("columns-3").zones(area);
        assert_eq!(z[0].left, -1920);
        assert_eq!(z[0].right, z[1].left);
        assert_eq!(z[1].right, z[2].left);
        assert_eq!(z[2].right, -919);
        assert!(z.iter().all(|r| r.top == 48 && r.bottom == 1080));
    }

    #[test]
    fn rejects_bad_zones() {
        let l = builtin("columns-3");
        for zone in ["0", "4", "1-4", "", "a", "-1", "2-"] {
            assert!(l.zone_rect(zone, &plain(&l)).is_err(), "{zone}");
        }
    }

    #[test]
    fn rejects_bad_layouts() {
        let mut l = builtin("columns-2");
        l.root.parts[1].size = 0.0;
        assert!(l.validate().is_err());
        l.root.parts[1].size = f64::NAN;
        assert!(l.validate().is_err());
        l.root.parts.clear();
        assert!(l.validate().is_err());
        let mut nested = builtin("grid-2x2");
        nested.root.parts[0].split.as_mut().unwrap().parts.clear();
        assert!(nested.validate().is_err());
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn fractions_list_zones_and_dividers() {
        let (zones, dividers) = builtin("grid-3x2").fractions();
        assert_eq!(zones.len(), 6);
        assert_eq!(dividers.len(), 5, "2 between columns, 1 inside each column");
        assert!(close(zones[2].x, 1.0 / 3.0) && close(zones[2].w, 1.0 / 3.0));
    }

    #[test]
    fn moving_a_divider_inside_a_column_leaves_the_others() {
        let mut l = builtin("grid-3x2");
        let (_, dividers) = l.fractions();
        let left_rows = dividers.iter().find(|d| d.path == [0]).unwrap().clone();
        l.set_divider(&left_rows, 0.7);
        let (zones, _) = l.fractions();
        assert!(close(zones[0].h, 0.7));
        assert!(close(zones[2].h, 0.5), "middle column unchanged");
    }

    #[test]
    fn dividers_stay_inside_their_split() {
        let mut l = builtin("columns-3");
        let d = l.fractions().1[0].clone();
        l.set_divider(&d, 0.9); // past the second divider at 2/3
        let (zones, _) = l.fractions();
        assert!(close(zones[0].w + zones[1].w, 2.0 / 3.0));
        assert!(zones[1].w >= MIN_PART * 0.99);
        let stale = Divider { path: vec![7], ..d };
        l.set_divider(&stale, 0.5); // ignored, no panic
    }

    #[test]
    fn splitting_along_or_across() {
        let mut l = builtin("columns-2");
        l.split_zone(1, Dir::Columns); // along: a new column
        assert_eq!(l.root.parts.len(), 3);
        assert!(close(l.fractions().0[2].w, 0.25));
        l.split_zone(0, Dir::Rows); // across: the left column gets rows
        assert_eq!(l.zone_count(), 4);
        assert!(close(l.fractions().0[1].y, 0.5));
    }

    #[test]
    fn removing_zones_merges_single_parts() {
        let mut l = builtin("half-and-quarters");
        assert!(l.remove_zone(2)); // bottom-right: the right column is a single zone again
        assert_eq!(
            l,
            builtin("columns-2").with_id("half-and-quarters", "Half and two quarters")
        );
        assert!(l.remove_zone(0));
        assert_eq!(l.zone_count(), 1);
        assert!(!l.remove_zone(0), "the last zone stays");
        assert!(!l.remove_zone(5));
    }

    #[test]
    fn snapping_to_common_fractions() {
        assert!(close(snap(0.505), 0.5));
        assert!(close(snap(0.330), 1.0 / 3.0));
        assert!(close(snap(0.745), 0.75));
        assert!(close(snap(0.42), 0.42), "nothing near");
    }

    #[test]
    fn json_round_trip() {
        let l = builtin("half-and-quarters");
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&json).unwrap(), l);
    }

    #[test]
    fn without_spacing_windows_fill_their_zones() {
        for l in builtins() {
            let zones: Vec<_> = l.zones(AREA).into_iter().map(Some).collect();
            assert_eq!(plain(&l), zones, "{}", l.id);
        }
    }

    #[test]
    fn spacing_all_around_keeps_the_edges_and_the_space_between_windows() {
        let around = Spacing {
            all: 10,
            ..Default::default()
        };
        let l = spaced("wide-center", around);
        let w: Vec<RECT> = l.windows(AREA, 1.0).into_iter().flatten().collect();
        // Zones split 10..1190: edges at 305 and 895; each window keeps half the space.
        assert_eq!(w[0], rect(10, 10, 300, 590));
        assert_eq!(w[1], rect(310, 10, 890, 590));
        assert_eq!(w[2], rect(900, 10, 1190, 590));
        // At 150 %, the space is 15 px.
        let w = l.windows(AREA, 1.5);
        assert_eq!(w[0].unwrap().left, 15);
        assert_eq!(w[1].unwrap().left - w[0].unwrap().right, 15);
    }

    #[test]
    fn each_side_on_its_own() {
        let l = spaced("grid-2x2", sides(40, 0, 0, 0, 7));
        let w: Vec<RECT> = l.windows(AREA, 1.0).into_iter().flatten().collect();
        assert_eq!(
            w[0],
            rect(0, 40, 597, 317),
            "top kept free, 3 px of the 7 below"
        );
        assert_eq!(w[1], rect(0, 324, 597, 600), "4 px above: 7 between them");
        assert_eq!(w[2].left - w[0].right, 7);
    }

    #[test]
    fn a_zone_adds_its_own_space_and_an_empty_zone_takes_no_window() {
        let mut l = builtin("wide-center");
        l.zone_mut(1).unwrap().space = sides(0, 50, 20, 50, 0);
        assert!(l.set_empty(0, true));
        let w = l.windows(AREA, 1.0);
        assert_eq!(w[0], None);
        assert_eq!(w[1], Some(rect(350, 0, 850, 580)));
        assert_eq!(w[2], Some(rect(900, 0, 1200, 600)));
        assert_eq!(l.usable(), [false, true, true]);
        assert!(
            l.zone_rect("1", &w).is_err(),
            "no window goes to empty space"
        );
        assert_eq!(l.zone_rect("2-3", &w), Ok(rect(350, 0, 1200, 600)));
    }

    #[test]
    fn spacing_never_makes_a_window_too_small() {
        let l = spaced("columns-4", sides(0, 0, 0, 0, 280));
        let w = l.windows(AREA, 1.0);
        // Zones are 300 wide: 20 px would be left, so the window keeps 120 px, centered.
        let middle = w[1].unwrap();
        assert_eq!(middle.right - middle.left, 120);
        assert!(middle.left >= 300 && middle.right <= 600);
        // A zone narrower than that stays whole.
        let tiny = rect(0, 0, 400, 600);
        let l = spaced("columns-4", sides(0, 0, 0, 0, 80));
        let w = l.windows(tiny, 1.0);
        assert_eq!(w[0], Some(rect(0, 0, 100, 600)));
    }

    #[test]
    fn the_last_zone_for_windows_stays_one() {
        let mut l = builtin("columns-2");
        assert!(l.set_empty(0, true));
        assert!(
            !l.set_empty(1, true),
            "the other zone is the last one for windows"
        );
        assert!(!l.remove_zone(1));
        assert!(l.remove_zone(0), "empty space can be removed");
        assert_eq!(l.usable(), [true]);
    }

    #[test]
    fn split_and_merged_zones_keep_their_settings() {
        let mut l = builtin("half-and-quarters");
        let space = sides(5, 6, 7, 8, 0);
        l.zone_mut(0).unwrap().space = space;
        l.set_empty(0, true);
        l.split_zone(0, Dir::Rows); // across the columns: the zone becomes a split of two
        l.split_zone(0, Dir::Rows); // along the new rows: a third part
        assert_eq!(l.usable(), [false, false, false, true, true]);
        for z in 0..3 {
            assert_eq!(l.zone_mut(z).unwrap().space, space);
        }
        // The right column's last row, merged up when its neighbour goes, keeps its space.
        l.zone_mut(4).unwrap().space = space;
        assert!(l.remove_zone(3));
        assert_eq!(l.zone_count(), 4);
        assert_eq!(l.zone_mut(3).unwrap().space, space);
        assert!(l.usable()[3]);
    }

    #[test]
    fn zone_settings_are_saved_only_when_set() {
        let mut l = builtin("columns-2");
        let json = serde_json::to_string(&l).unwrap();
        assert!(!json.contains("empty") && !json.contains("space"), "{json}");
        l.spacing = sides(30, 0, 0, 0, 8);
        l.set_empty(0, true);
        l.zone_mut(1).unwrap().space = Spacing {
            all: 12,
            ..Default::default()
        };
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&json).unwrap(), l);
    }
}

//! Layouts as split trees: a monitor is split into columns or rows, and each part is either
//! a zone or split again, independently of its neighbours.

use serde::{Deserialize, Serialize};
use windows::Win32::Foundation::RECT;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub id: String,
    pub name: String,
    pub root: Split,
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub size: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split: Option<Split>,
}

impl Part {
    pub fn zone(size: f64) -> Self {
        Part { size, split: None }
    }

    pub fn split(size: f64, dir: Dir, sizes: &[f64]) -> Self {
        Part {
            size,
            split: Some(Split::even(dir, sizes)),
        }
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
        out
    }

    pub fn zone_count(&self) -> usize {
        self.zones(RECT::default()).len()
    }

    /// Rectangle of a 1-based zone `N`, or of the span `A-B` covering zones A to B.
    pub fn zone_rect(&self, zone: &str, area: RECT) -> Result<RECT, String> {
        let zones = self.zones(area);
        let pick = |s: &str| match s.trim().parse::<usize>() {
            Ok(n) if (1..=zones.len()).contains(&n) => Ok(zones[n - 1]),
            _ => Err(format!(
                "invalid zone '{s}': layout '{}' has zones 1 to {}",
                self.id,
                zones.len()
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

fn collect(split: &Split, area: RECT, out: &mut Vec<RECT>) {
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
            None => out.push(rect),
        }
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

/// The layouts every user has. They are read-only; a copy can be edited.
pub fn builtins() -> Vec<Layout> {
    use Dir::*;
    let cols = |id: &str, name: &str, sizes: &[f64]| Layout {
        id: id.into(),
        name: name.into(),
        root: Split::even(Columns, sizes),
    };
    let grid = |id: &str, name: &str, ncols: usize, nrows: usize| Layout {
        id: id.into(),
        name: name.into(),
        root: Split {
            dir: Columns,
            parts: vec![Part::split(1.0, Rows, &vec![1.0; nrows]); ncols],
        },
    };
    let rows = |id: &str, name: &str, n: usize| Layout {
        id: id.into(),
        name: name.into(),
        root: Split::even(Rows, &vec![1.0; n]),
    };
    vec![
        cols("columns-2", "2 columns", &[1.0, 1.0]),
        cols("two-thirds", "Two thirds, one third", &[2.0, 1.0]),
        cols("columns-3", "3 columns", &[1.0, 1.0, 1.0]),
        cols("wide-center", "3 columns, wide center", &[1.0, 2.0, 1.0]),
        cols("columns-4", "4 columns", &[1.0, 1.0, 1.0, 1.0]),
        Layout {
            id: "half-and-quarters".into(),
            name: "Half and two quarters".into(),
            root: Split {
                dir: Columns,
                parts: vec![Part::zone(1.0), Part::split(1.0, Rows, &[1.0, 1.0])],
            },
        },
        grid("grid-2x2", "2 × 2 grid", 2, 2),
        grid("grid-3x2", "3 × 2 grid", 3, 2),
        grid("grid-4x2", "4 × 2 grid", 4, 2),
        rows("rows-2", "2 rows", 2),
        rows("rows-3", "3 rows", 3),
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
        assert_eq!(l.zone_rect("2-3", AREA), center_half);
        assert_eq!(l.zone_rect("3-2", AREA), center_half);
        assert_eq!(
            builtin("half-and-quarters").zone_rect("2", AREA),
            Ok(rect(600, 0, 1200, 300))
        );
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
            assert!(l.zone_rect(zone, AREA).is_err(), "{zone}");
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

    #[test]
    fn json_round_trip() {
        let l = builtin("half-and-quarters");
        let json = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<Layout>(&json).unwrap(), l);
    }
}

//! Grid layouts: weighted columns and rows; a zone is one cell or a span of cells.

use windows::Win32::Foundation::RECT;

/// Returns the rectangle of `zone` in `grid`, laid over `area`.
///
/// `grid` is comma-separated column weights, optionally followed by `x` and row weights:
/// `1,2,1` (three columns, the middle one twice as wide) or `1,1x1,1` (two by two).
/// `zone` is a 1-based cell number, counted left to right then top to bottom, or a span
/// `A-B` covering every cell between A and B: `2`, `2-4`.
pub fn zone_rect(grid: &str, zone: &str, area: RECT) -> Result<RECT, String> {
    let (cols, rows) = grid.split_once('x').unwrap_or((grid, "1"));
    let xs = edges(&weights(cols)?, area.left, area.right);
    let ys = edges(&weights(rows)?, area.top, area.bottom);
    let ncols = xs.len() - 1;
    let cells = ncols * (ys.len() - 1);

    let cell = |s: &str| match s.trim().parse::<usize>() {
        Ok(n) if (1..=cells).contains(&n) => Ok(((n - 1) % ncols, (n - 1) / ncols)),
        _ => Err(format!(
            "invalid zone '{s}': expected a cell from 1 to {cells}"
        )),
    };
    let ((ca, ra), (cb, rb)) = match zone.split_once('-') {
        Some((a, b)) => (cell(a)?, cell(b)?),
        None => (cell(zone)?, cell(zone)?),
    };

    Ok(RECT {
        left: xs[ca.min(cb)],
        top: ys[ra.min(rb)],
        right: xs[ca.max(cb) + 1],
        bottom: ys[ra.max(rb) + 1],
    })
}

fn weights(s: &str) -> Result<Vec<u16>, String> {
    s.split(',')
        .map(|w| match w.trim().parse::<u16>() {
            Ok(n) if n > 0 => Ok(n),
            _ => Err(format!(
                "invalid weight '{w}': expected an integer from 1 to 65535"
            )),
        })
        .collect()
}

/// Splits `start..end` into tracks proportional to `weights`. Neighbours share an edge,
/// so zones never leave gaps or overlap, whatever the rounding.
fn edges(weights: &[u16], start: i32, end: i32) -> Vec<i32> {
    let total: i64 = weights.iter().map(|&w| i64::from(w)).sum();
    let len = i64::from(end - start);
    let mut acc = 0;
    let mut out = vec![start];
    for &w in weights {
        acc += i64::from(w);
        out.push(start + (len * acc / total) as i32);
    }
    out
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
        right: 1000,
        bottom: 500,
    };

    #[test]
    fn weighted_columns() {
        assert_eq!(zone_rect("1,2,1", "2", AREA), Ok(rect(250, 0, 750, 500)));
        assert_eq!(zone_rect("1,2,1", "3", AREA), Ok(rect(750, 0, 1000, 500)));
    }

    #[test]
    fn cells_are_numbered_left_to_right_then_top_to_bottom() {
        assert_eq!(zone_rect("1,1x1,1", "3", AREA), Ok(rect(0, 250, 500, 500)));
        assert_eq!(zone_rect("1,1x1,1", "2", AREA), Ok(rect(500, 0, 1000, 250)));
    }

    #[test]
    fn spans_cover_the_bounding_box_in_either_order() {
        let right_half = Ok(rect(500, 0, 1000, 500));
        assert_eq!(zone_rect("1,1x1,1", "2-4", AREA), right_half);
        assert_eq!(zone_rect("1,1x1,1", "4-2", AREA), right_half);
        assert_eq!(
            zone_rect("1,1,1,1", "2-3", AREA),
            Ok(rect(250, 0, 750, 500))
        );
    }

    #[test]
    fn rounded_thirds_share_edges() {
        let thirds: Vec<_> = ["1", "2", "3"]
            .iter()
            .map(|z| zone_rect("1,1,1", z, AREA).unwrap())
            .collect();
        assert_eq!(thirds[0].right, thirds[1].left);
        assert_eq!(thirds[1].right, thirds[2].left);
        assert_eq!(thirds[2].right, 1000);
    }

    #[test]
    fn follows_the_work_area_of_any_monitor() {
        // A monitor left of the primary one, with a 48 px taskbar at the top.
        let area = rect(-1920, 48, 0, 1080);
        assert_eq!(zone_rect("1,1", "2", area), Ok(rect(-960, 48, 0, 1080)));
    }

    #[test]
    fn rejects_bad_input() {
        for (grid, zone) in [
            ("1,2,1", "0"),
            ("1,2,1", "4"),
            ("1,1x1,1", "1-5"),
            ("1,0", "1"),
            ("a,b", "1"),
            ("1,,1", "1"),
            ("1,1", "x"),
        ] {
            assert!(zone_rect(grid, zone, AREA).is_err(), "{grid} {zone}");
        }
    }
}

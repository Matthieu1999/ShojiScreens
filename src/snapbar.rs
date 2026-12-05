//! The snap bar: while a window is dragged to the top of a monitor, the monitor's favorite
//! layouts appear. Hovering a zone previews it, and dropping the window there places it.

use std::cell::RefCell;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, CreateSolidBrush,
    DeleteDC, DeleteObject, EndPaint, FillRect, GetStockObject, HDC, InvalidateRect, NULL_BRUSH,
    NULL_PEN, PAINTSTRUCT, PS_SOLID, RoundRect, SRCCOPY, SelectObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, GetClientRect, HWND_TOPMOST, LWA_ALPHA, RegisterClassW,
    SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes,
    SetWindowPos, ShowWindow, WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WNDPROC, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::layout::Layout;
use crate::monitors::Monitor;
use crate::settings::Settings;
use crate::system::{self, Colors};

/// What the bar and the preview paint, in client coordinates: each zone of each thumbnail,
/// and whether it takes windows.
struct View {
    thumbs: Vec<Vec<(RECT, bool)>>,
    hover: Option<(usize, usize)>,
    colors: Colors,
}

thread_local! {
    static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
}

pub struct SnapBar {
    bar: HWND,
    preview: HWND,
    shown: Option<Shown>,
}

struct Shown {
    monitor: Monitor,
    scale: f64,
    rect: RECT,
    layouts: Vec<Layout>,
    /// Where a window goes in each zone of each layout, with the monitor's spacing.
    windows: Vec<Vec<Option<RECT>>>,
    thumbs: Vec<RECT>,
    hover: Option<(usize, usize)>,
}

impl SnapBar {
    pub fn new(instance: HINSTANCE) -> windows::core::Result<Self> {
        let window = |class: PCWSTR, alpha: u8, wndproc: WNDPROC| unsafe {
            let wc = WNDCLASSW {
                lpfnWndProc: wndproc,
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&wc);
            // Click-through and never activated: the dragged window keeps the mouse and the focus.
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT,
                class,
                w!("ShojiScreens"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?;
            SetLayeredWindowAttributes(hwnd, Default::default(), alpha, LWA_ALPHA)?;
            let round = DWMWCP_ROUND;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const round).cast(),
                size_of_val(&round) as u32,
            );
            Ok::<_, windows::core::Error>(hwnd)
        };
        Ok(SnapBar {
            bar: window(w!("ShojiScreens.Bar"), 255, Some(bar_proc))?,
            preview: window(w!("ShojiScreens.Preview"), 90, Some(preview_proc))?,
            shown: None,
        })
    }

    /// Shows, updates or hides the bar for the cursor position during a drag.
    pub fn update(&mut self, cursor: POINT, settings: &Settings, monitors: &[Monitor]) {
        let Some(monitor) = monitors.iter().find(|m| inside(m.area, cursor)) else {
            return self.hide();
        };
        if let Some(s) = &mut self.shown {
            let margin = px(48.0, s.scale);
            if s.monitor.id == monitor.id
                && (inside(inflate(s.rect, margin), cursor) || near_top(cursor, monitor, s.scale))
            {
                let hover = hit(s, cursor);
                if hover != s.hover {
                    s.hover = hover;
                    self.refresh();
                }
                return;
            }
            self.hide();
        }
        let scale = monitor.scale();
        if !near_top(cursor, monitor, scale) || !settings.monitor(&monitor.id).snap_bar {
            return;
        }
        let layouts = settings.favorites(&monitor.id);
        if layouts.is_empty() {
            return;
        }
        let (rect, thumbs) = geometry(layouts.len(), monitor.area, monitor.work, scale);
        let windows = layouts
            .iter()
            .map(|l| settings.windows(l, monitor))
            .collect();
        self.shown = Some(Shown {
            monitor: monitor.clone(),
            scale,
            rect,
            layouts,
            windows,
            thumbs,
            hover: None,
        });
        unsafe {
            let _ = SetWindowPos(
                self.bar,
                Some(HWND_TOPMOST),
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        self.refresh();
    }

    /// Where the window goes for the zone under the cursor, in screen coordinates.
    pub fn target(&self) -> Option<RECT> {
        let s = self.shown.as_ref()?;
        let (l, z) = s.hover?;
        *s.windows.get(l)?.get(z)?
    }

    pub fn hide(&mut self) {
        self.shown = None;
        VIEW.with_borrow_mut(|v| *v = None);
        unsafe {
            let _ = ShowWindow(self.preview, SW_HIDE);
            let _ = ShowWindow(self.bar, SW_HIDE);
        }
    }

    /// Repaints the bar, and moves the preview to the hovered zone.
    fn refresh(&self) {
        let Some(s) = &self.shown else { return };
        let (dx, dy) = (s.rect.left, s.rect.top);
        let inset = px(2.0, s.scale);
        let thumbs = s
            .layouts
            .iter()
            .zip(&s.thumbs)
            .map(|(l, t)| {
                l.zones(*t)
                    .into_iter()
                    .zip(l.usable())
                    .map(|(z, usable)| {
                        let r = RECT {
                            left: z.left - dx + inset,
                            top: z.top - dy + inset,
                            right: z.right - dx - inset,
                            bottom: z.bottom - dy - inset,
                        };
                        (r, usable)
                    })
                    .collect()
            })
            .collect();
        VIEW.with_borrow_mut(|v| {
            *v = Some(View {
                thumbs,
                hover: s.hover,
                colors: system::colors(),
            })
        });
        unsafe {
            let _ = InvalidateRect(Some(self.bar), None, false);
            match self.target() {
                Some(z) => {
                    let _ = SetWindowPos(
                        self.preview,
                        Some(HWND_TOPMOST),
                        z.left,
                        z.top,
                        z.right - z.left,
                        z.bottom - z.top,
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    let _ = InvalidateRect(Some(self.preview), None, false);
                    // Keep the bar above the preview.
                    let _ = SetWindowPos(
                        self.bar,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
                    );
                }
                None => {
                    let _ = ShowWindow(self.preview, SW_HIDE);
                }
            }
        }
    }
}

/// The zone under the cursor, unless it is empty space.
fn hit(s: &Shown, cursor: POINT) -> Option<(usize, usize)> {
    let l = s.thumbs.iter().position(|t| inside(*t, cursor))?;
    let z = s.layouts[l]
        .zones(s.thumbs[l])
        .iter()
        .position(|z| inside(*z, cursor))?;
    s.windows[l][z].map(|_| (l, z))
}

fn near_top(cursor: POINT, monitor: &Monitor, scale: f64) -> bool {
    cursor.y < monitor.area.top + px(24.0, scale)
}

fn px(v: f64, scale: f64) -> i32 {
    (v * scale).round() as i32
}

fn inside(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn inflate(r: RECT, d: i32) -> RECT {
    RECT {
        left: r.left - d,
        top: r.top - d,
        right: r.right + d,
        bottom: r.bottom + d,
    }
}

/// The bar, centered near the top of the monitor, and one thumbnail per layout at the
/// proportions of the work area. Thumbnails shrink so that the bar never exceeds 90 % of the width.
fn geometry(count: usize, area: RECT, work: RECT, scale: f64) -> (RECT, Vec<RECT>) {
    let n = count as i32;
    let (pad, gap) = (px(10.0, scale), px(18.0, scale));
    // Never wider than 16:9: on an ultrawide monitor, full proportions make thin, stretched thumbnails.
    let ratio =
        (f64::from(work.right - work.left) / f64::from(work.bottom - work.top)).min(16.0 / 9.0);
    let mut h = px(72.0, scale);
    let mut w = (f64::from(h) * ratio).round() as i32;
    let width = |w: i32| n * w + (n - 1) * gap + 2 * pad;
    let max = (area.right - area.left) * 9 / 10;
    if width(w) > max {
        w = (max - (n - 1) * gap - 2 * pad) / n;
        h = (f64::from(w) / ratio).round() as i32;
    }
    let left = area.left + (area.right - area.left - width(w)) / 2;
    let top = area.top + px(12.0, scale);
    let bar = RECT {
        left,
        top,
        right: left + width(w),
        bottom: top + h + 2 * pad,
    };
    let thumbs = (0..n)
        .map(|i| {
            let x = left + pad + i * (w + gap);
            RECT {
                left: x,
                top: top + pad,
                right: x + w,
                bottom: top + pad + h,
            }
        })
        .collect();
    (bar, thumbs)
}

unsafe extern "system" fn bar_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    on_message(h, m, w, l, false)
}

unsafe extern "system" fn preview_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    on_message(h, m, w, l, true)
}

fn on_message(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, preview: bool) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let mut client = RECT::default();
                let _ = GetClientRect(hwnd, &mut client);
                VIEW.with(|v| {
                    if let Ok(v) = v.try_borrow()
                        && let Some(view) = v.as_ref()
                        && client.right > 0
                    {
                        paint(hdc, client, view, preview);
                    }
                });
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

/// The preview is a plain accent rectangle; the bar draws its thumbnails.
/// Double-buffered, so the bar never flickers while the hovered zone changes.
fn paint(hdc: HDC, client: RECT, view: &View, preview: bool) {
    let thumbs: &[Vec<(RECT, bool)>] = if preview { &[] } else { &view.thumbs };
    unsafe {
        let mem = CreateCompatibleDC(Some(hdc));
        let bitmap = CreateCompatibleBitmap(hdc, client.right, client.bottom);
        let old = SelectObject(mem, bitmap.into());
        let fill = |color, rect: &RECT| {
            let brush = CreateSolidBrush(color);
            FillRect(mem, rect, brush);
            let _ = DeleteObject(brush.into());
        };
        fill(
            if preview {
                view.colors.accent
            } else {
                view.colors.background
            },
            &client,
        );
        let old_pen = SelectObject(mem, GetStockObject(NULL_PEN));
        let radius = 8;
        // Empty space is only outlined: no window goes there.
        let outline = CreatePen(PS_SOLID, 1, view.colors.zone);
        for (l, zones) in thumbs.iter().enumerate() {
            for (z, (r, usable)) in zones.iter().enumerate() {
                if !usable {
                    SelectObject(mem, outline.into());
                    let old_brush = SelectObject(mem, GetStockObject(NULL_BRUSH));
                    let _ = RoundRect(mem, r.left, r.top, r.right, r.bottom, radius, radius);
                    SelectObject(mem, old_brush);
                    SelectObject(mem, GetStockObject(NULL_PEN));
                    continue;
                }
                let color = if view.hover == Some((l, z)) {
                    view.colors.accent
                } else {
                    view.colors.zone
                };
                let brush = CreateSolidBrush(color);
                let old_brush = SelectObject(mem, brush.into());
                let _ = RoundRect(mem, r.left, r.top, r.right, r.bottom, radius, radius);
                SelectObject(mem, old_brush);
                let _ = DeleteObject(brush.into());
            }
        }
        SelectObject(mem, old_pen);
        let _ = DeleteObject(outline.into());
        let _ = BitBlt(
            hdc,
            0,
            0,
            client.right,
            client.bottom,
            Some(mem),
            0,
            0,
            SRCCOPY,
        );
        SelectObject(mem, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(mem);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: RECT = RECT {
        left: 0,
        top: 0,
        right: 5120,
        bottom: 1440,
    };
    const WORK: RECT = RECT {
        left: 0,
        top: 0,
        right: 5120,
        bottom: 1392,
    };

    #[test]
    fn bar_is_centered_with_thumbnails_inside() {
        let (bar, thumbs) = geometry(4, AREA, WORK, 1.0);
        assert_eq!(bar.left - AREA.left, AREA.right - bar.right);
        assert_eq!(thumbs.len(), 4);
        for t in &thumbs {
            assert!(t.left >= bar.left && t.right <= bar.right);
            assert!(t.top >= bar.top && t.bottom <= bar.bottom);
            assert_eq!(t.bottom - t.top, 72);
            assert_eq!(t.right - t.left, 128, "16:9 on a 32:9 monitor");
        }
    }

    #[test]
    fn portrait_monitors_keep_portrait_thumbnails() {
        let portrait = RECT {
            right: 1080,
            bottom: 1920,
            ..AREA
        };
        let (_, thumbs) = geometry(2, portrait, portrait, 1.0);
        assert_eq!(thumbs[0].right - thumbs[0].left, 41);
    }

    #[test]
    fn many_layouts_shrink_to_fit() {
        let narrow = RECT {
            right: 1280,
            bottom: 1024,
            ..AREA
        };
        let (bar, _) = geometry(12, narrow, narrow, 1.5);
        assert!(bar.right - bar.left <= 1280 * 9 / 10);
        assert!(bar.left >= 0);
    }
}

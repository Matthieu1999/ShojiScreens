//! The snap bar: while a window is dragged to the top of a monitor, the monitor's favorite
//! layouts appear. Hovering a zone previews it, and dropping the window there places it.
//! Holding Ctrl and hovering a second zone of the same layout spans both.
//!
//! The same window also shows the mini snap bar for a moment after a keyboard shortcut: one
//! layout with its zones numbered and the target lit, or a line saying why nothing moved.

use std::cell::RefCell;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW, CreatePen,
    CreateSolidBrush, DT_CALCRECT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteDC, DeleteObject, DrawTextW, EndPaint, FW_NORMAL, FW_SEMIBOLD, FillRect, GetDC,
    GetStockObject, HDC, HFONT, InvalidateRect, NULL_BRUSH, NULL_PEN, PAINTSTRUCT, PS_SOLID,
    ReleaseDC, RoundRect, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CLSID_AccPropServices, IAccPropServices, LiveSetting_Property_GUID, NotifyWinEvent, Polite,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL};
use windows::Win32::UI::WindowsAndMessaging::{
    CHILDID_SELF, CreateWindowExW, DefWindowProcW, EVENT_OBJECT_LIVEREGIONCHANGED, GetClientRect,
    HWND_TOPMOST, LWA_ALPHA, OBJID_CLIENT, RegisterClassW, SW_HIDE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_SHOWWINDOW, SetLayeredWindowAttributes, SetWindowPos, SetWindowTextW,
    ShowWindow, WM_ERASEBKGND, WM_PAINT, WNDCLASSW, WNDPROC, WS_EX_LAYERED, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::layout::Layout;
use crate::monitors::Monitor;
use crate::settings::Settings;
use crate::system::{self, Colors};

/// What the bar and the preview paint, in client coordinates.
struct View {
    /// Each zone of each thumbnail, and whether it takes windows.
    thumbs: Vec<Vec<(RECT, bool)>>,
    /// The zones painted in the accent color.
    lit: Vec<(usize, usize)>,
    /// One accent shape over a span of zones, gutters included.
    span: Option<RECT>,
    /// Zone numbers, as the keyboard shortcuts count them.
    numbers: bool,
    /// A line under the thumbnail, and where.
    text: Option<(RECT, String)>,
    scale: f64,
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
    /// Where a window goes in each zone of each layout, with its spacing.
    windows: Vec<Vec<Option<RECT>>>,
    thumbs: Vec<RECT>,
    hover: Option<(usize, usize)>,
    /// The zone hovered first while Ctrl is held: the span goes from it to `hover`.
    anchor: Option<(usize, usize)>,
}

impl Shown {
    /// The layout and the two ends of a span, when Ctrl spans two zones of one layout.
    fn span(&self) -> Option<(usize, usize, usize)> {
        let ((l, z), (al, az)) = (self.hover?, self.anchor?);
        (l == al && z != az).then_some((l, az, z))
    }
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
        let bar = window(w!("ShojiScreens.Bar"), 255, Some(bar_proc))?;
        live_region(bar);
        Ok(SnapBar {
            bar,
            preview: window(w!("ShojiScreens.Preview"), 90, Some(preview_proc))?,
            shown: None,
        })
    }

    /// Shows, updates or hides the bar for the cursor position during a drag.
    pub fn update(&mut self, cursor: POINT, settings: &Settings, monitors: &[Monitor]) {
        let Some(monitor) = monitors.iter().find(|m| inside(m.area, cursor)) else {
            return self.hide();
        };
        // Read here rather than from messages: this thread gets no keyboard input.
        let ctrl = unsafe { GetAsyncKeyState(VK_CONTROL.0.into()) } < 0;
        if let Some(s) = &mut self.shown {
            let margin = px(48.0, s.scale);
            if s.monitor.id == monitor.id
                && (inside(inflate(s.rect, margin), cursor) || near_top(cursor, monitor, s.scale))
            {
                let hover = hit(s, cursor);
                // The first zone hovered with Ctrl anchors the span, until Ctrl is released or
                // another layout is hovered.
                let anchor = match (ctrl, hover) {
                    (false, _) => None,
                    (true, Some(h)) if s.anchor.is_none_or(|a| a.0 != h.0) => Some(h),
                    (true, _) => s.anchor,
                };
                if hover != s.hover || anchor != s.anchor {
                    s.hover = hover;
                    s.anchor = anchor;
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
            .map(|l| l.windows(monitor.work, scale))
            .collect();
        self.shown = Some(Shown {
            monitor: monitor.clone(),
            scale,
            rect,
            layouts,
            windows,
            thumbs,
            hover: None,
            anchor: None,
        });
        self.show_bar(rect);
        self.refresh();
    }

    /// Where the window goes for the zone, or the span, under the cursor, in screen coordinates.
    pub fn target(&self) -> Option<RECT> {
        let s = self.shown.as_ref()?;
        let (l, z) = s.hover?;
        let window = (*s.windows.get(l)?.get(z)?)?;
        match s.span() {
            Some((l, a, _)) => Some(union(window, s.windows[l][a]?)),
            None => Some(window),
        }
    }

    pub fn hide(&mut self) {
        self.shown = None;
        VIEW.with_borrow_mut(|v| *v = None);
        unsafe {
            let _ = ShowWindow(self.preview, SW_HIDE);
            let _ = ShowWindow(self.bar, SW_HIDE);
        }
    }

    /// The mini snap bar: `layout` with its zones numbered and `lit` lit, and `text` under it,
    /// at the top of `monitor`. Screen readers hear `announce`. Hidden by `hide`.
    pub fn flash(
        &mut self,
        monitor: &Monitor,
        layout: Option<(&Layout, &[usize])>,
        text: Option<&str>,
        announce: &str,
    ) {
        if self.shown.is_some() {
            return;
        }
        let scale = monitor.scale();
        let (pad, gap) = (px(10.0, scale), px(6.0, scale));
        let thumb = layout.map(|_| geometry(1, monitor.area, monitor.work, scale).1[0]);
        let (tw, th) = thumb.map_or((0, 0), |t| (t.right - t.left, t.bottom - t.top));
        let text_size = text.map(|t| measure(t, px(280.0, scale).max(tw), scale));
        let (xw, xh) = text_size.unwrap_or((0, 0));
        let width = tw.max(xw) + 2 * pad;
        let height = pad
            + th
            + if text.is_some() && thumb.is_some() {
                gap
            } else {
                0
            }
            + xh
            + pad;
        let left = monitor.area.left + (monitor.area.right - monitor.area.left - width) / 2;
        let top = monitor.area.top + px(12.0, scale);
        let inset = px(2.0, scale);
        let mut thumbs = Vec::new();
        let mut lit = Vec::new();
        if let (Some((layout, zones)), Some(t)) = (layout, thumb) {
            let at = RECT {
                left: (width - tw) / 2,
                top: pad,
                right: (width - tw) / 2 + tw,
                bottom: pad + th,
            };
            thumbs.push(
                layout
                    .zones(at)
                    .into_iter()
                    .zip(layout.usable())
                    .map(|(z, usable)| (deflate(z, inset), usable))
                    .collect(),
            );
            lit = zones.iter().map(|&z| (0, z)).collect();
            debug_assert_eq!(t.right - t.left, tw);
        }
        let text = text.map(|t| {
            let y = height - pad - xh;
            (
                RECT {
                    left: pad,
                    top: y,
                    right: width - pad,
                    bottom: y + xh,
                },
                t.to_string(),
            )
        });
        VIEW.with_borrow_mut(|v| {
            *v = Some(View {
                thumbs,
                lit,
                span: None,
                numbers: true,
                text,
                scale,
                colors: system::colors(),
            })
        });
        unsafe {
            let _ = ShowWindow(self.preview, SW_HIDE);
        }
        self.show_bar(RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        });
        unsafe {
            let _ = InvalidateRect(Some(self.bar), None, false);
            let _ = SetWindowTextW(self.bar, &HSTRING::from(announce));
            NotifyWinEvent(
                EVENT_OBJECT_LIVEREGIONCHANGED,
                self.bar,
                OBJID_CLIENT.0,
                CHILDID_SELF as i32,
            );
        }
    }

    fn show_bar(&self, rect: RECT) {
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
    }

    /// Repaints the bar, and moves the preview to the hovered zone or span.
    fn refresh(&self) {
        let Some(s) = &self.shown else { return };
        let (dx, dy) = (s.rect.left, s.rect.top);
        let inset = px(2.0, s.scale);
        let thumbs: Vec<Vec<(RECT, bool)>> = s
            .layouts
            .iter()
            .zip(&s.thumbs)
            .map(|(l, t)| {
                l.zones(*t)
                    .into_iter()
                    .zip(l.usable())
                    .map(|(z, usable)| {
                        let r = RECT {
                            left: z.left - dx,
                            top: z.top - dy,
                            right: z.right - dx,
                            bottom: z.bottom - dy,
                        };
                        (deflate(r, inset), usable)
                    })
                    .collect()
            })
            .collect();
        let (lit, span) = match s.span() {
            Some((l, a, b)) => (Vec::new(), Some(union(thumbs[l][a].0, thumbs[l][b].0))),
            None => (s.hover.into_iter().collect(), None),
        };
        VIEW.with_borrow_mut(|v| {
            *v = Some(View {
                thumbs,
                lit,
                span,
                numbers: false,
                text: None,
                scale: s.scale,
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

/// Lets screen readers read the mini snap bar's text when it changes: Windows reads a window's
/// name, and a live region is announced without taking the focus.
fn live_region(hwnd: HWND) {
    unsafe {
        let Ok(services) = CoCreateInstance::<_, IAccPropServices>(
            &CLSID_AccPropServices,
            None,
            CLSCTX_INPROC_SERVER,
        ) else {
            return;
        };
        let _ = services.SetHwndProp(
            hwnd,
            OBJID_CLIENT.0 as u32,
            CHILDID_SELF,
            LiveSetting_Property_GUID,
            &VARIANT::from(Polite.0),
        );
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

fn deflate(r: RECT, d: i32) -> RECT {
    inflate(r, -d)
}

fn union(a: RECT, b: RECT) -> RECT {
    RECT {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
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

fn font(size: f64, scale: f64, weight: u32) -> HFONT {
    unsafe {
        CreateFontW(
            -px(size, scale),
            0,
            0,
            0,
            weight as i32,
            0,
            0,
            0,
            Default::default(),
            Default::default(),
            Default::default(),
            Default::default(),
            0,
            w!("Segoe UI"),
        )
    }
}

const TEXT_SIZE: f64 = 13.0;

/// The size `text` takes, wrapped at `max_width`.
fn measure(text: &str, max_width: i32, scale: f64) -> (i32, i32) {
    unsafe {
        let dc = GetDC(None);
        let f = font(TEXT_SIZE, scale, FW_NORMAL.0);
        let old = SelectObject(dc, f.into());
        let mut r = RECT {
            right: max_width,
            ..Default::default()
        };
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        DrawTextW(
            dc,
            &mut wide,
            &mut r,
            DT_CALCRECT | DT_WORDBREAK | DT_NOPREFIX | DT_CENTER,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(f.into());
        ReleaseDC(None, dc);
        (r.right - r.left, r.bottom - r.top)
    }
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
        let round = |color, r: &RECT| {
            let brush = CreateSolidBrush(color);
            let old_brush = SelectObject(mem, brush.into());
            let _ = RoundRect(mem, r.left, r.top, r.right, r.bottom, radius, radius);
            SelectObject(mem, old_brush);
            let _ = DeleteObject(brush.into());
        };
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
                let lit = view.lit.contains(&(l, z));
                round(
                    if lit {
                        view.colors.accent
                    } else {
                        view.colors.zone
                    },
                    r,
                );
            }
        }
        if let Some(span) = view.span.filter(|_| !preview) {
            round(view.colors.accent, &span);
        }
        SelectObject(mem, old_pen);
        let _ = DeleteObject(outline.into());
        if !preview {
            SetBkMode(mem, TRANSPARENT);
            if view.numbers {
                let f = font(11.0, view.scale, FW_SEMIBOLD.0);
                let old_font = SelectObject(mem, f.into());
                for (l, zones) in thumbs.iter().enumerate() {
                    for (z, (r, usable)) in zones.iter().enumerate() {
                        // Too narrow for a number to read: left blank.
                        if !usable || r.right - r.left < px(14.0, view.scale) {
                            continue;
                        }
                        let lit = view.lit.contains(&(l, z));
                        SetTextColor(mem, if lit { white() } else { view.colors.text });
                        let mut wide: Vec<u16> = (z + 1).to_string().encode_utf16().collect();
                        let mut r = *r;
                        DrawTextW(
                            mem,
                            &mut wide,
                            &mut r,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                }
                SelectObject(mem, old_font);
                let _ = DeleteObject(f.into());
            }
            if let Some((r, text)) = &view.text {
                let f = font(TEXT_SIZE, view.scale, FW_NORMAL.0);
                let old_font = SelectObject(mem, f.into());
                SetTextColor(mem, view.colors.text);
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                let mut r = *r;
                DrawTextW(
                    mem,
                    &mut wide,
                    &mut r,
                    DT_CENTER | DT_WORDBREAK | DT_NOPREFIX,
                );
                SelectObject(mem, old_font);
                let _ = DeleteObject(f.into());
            }
        }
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

fn white() -> windows::Win32::Foundation::COLORREF {
    windows::Win32::Foundation::COLORREF(0x00FF_FFFF)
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

    fn shown(layout: &str, hover: (usize, usize), anchor: Option<(usize, usize)>) -> Shown {
        let layout = crate::layout::builtins()
            .into_iter()
            .find(|l| l.id == layout)
            .unwrap();
        let (rect, thumbs) = geometry(1, AREA, WORK, 1.0);
        Shown {
            monitor: crate::monitors::Monitor {
                id: "m".into(),
                name: "m".into(),
                number: 1,
                primary: true,
                area: AREA,
                work: WORK,
                handle: Default::default(),
            },
            scale: 1.0,
            rect,
            windows: vec![layout.windows(WORK, 1.0)],
            layouts: vec![layout],
            thumbs,
            hover: Some(hover),
            anchor,
        }
    }

    #[test]
    fn ctrl_spans_from_the_first_zone_to_the_hovered_one() {
        let bar = |s: Shown| SnapBar {
            bar: HWND::default(),
            preview: HWND::default(),
            shown: Some(s),
        };
        // Half and two quarters: zone 1 the left half, 2 and 3 the right quarters.
        let one = bar(shown("half-and-quarters", (0, 1), None));
        assert_eq!(
            one.target(),
            Some(RECT {
                left: 2560,
                top: 0,
                right: 5120,
                bottom: 696
            })
        );
        let span = bar(shown("half-and-quarters", (0, 1), Some((0, 0))));
        assert_eq!(
            span.target(),
            Some(RECT {
                left: 0,
                top: 0,
                right: 5120,
                bottom: 1392
            })
        );
        // The same zone twice is no span.
        let same = bar(shown("half-and-quarters", (0, 1), Some((0, 1))));
        assert_eq!(same.target(), one.target());
    }
}

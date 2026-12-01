//! The settings window: monitors and their snap bars, the layout library and editor, general options.

slint::include_modules!();

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{PCWSTR, w};

use crate::layout::{self, Dir, Divider, Layout};
use crate::monitors::{self, Monitor};
use crate::settings::{MonitorSettings, Settings};
use crate::system;

struct State {
    settings: Settings,
    monitors: Vec<Monitor>,
    monitor: usize,
    /// Index in `settings.all_layouts()`: built-in layouts first.
    layout: usize,
    zone: Option<usize>,
    dividers: Vec<Divider>,
    // Updated in place, so the line being dragged is not recreated under the cursor.
    zones_model: Rc<VecModel<ZoneView>>,
    dividers_model: Rc<VecModel<DividerView>>,
}

pub fn run() -> ExitCode {
    unsafe {
        let _mutex = CreateMutexW(None, false, w!(r"Local\ShojiScreens.Settings"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Ok(hwnd) = FindWindowW(PCWSTR::null(), w!("ShojiScreens Settings")) {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
            return ExitCode::SUCCESS;
        }
    }
    // A damaged file is shown, never replaced: the user decides what to do with it.
    let settings = match Settings::load() {
        Ok(settings) => settings,
        Err(e) => {
            system::error_box(&format!(
                "{e}\n\nFix or delete this file, then open the settings again."
            ));
            return ExitCode::FAILURE;
        }
    };
    match open(settings) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            system::error_box(&format!("The settings window cannot open: {e}"));
            ExitCode::FAILURE
        }
    }
}

fn open(settings: Settings) -> Result<(), slint::PlatformError> {
    let ui = SettingsWindow::new()?;
    let monitors = monitors::all();
    let state = Rc::new(RefCell::new(State {
        settings,
        monitor: monitors.iter().position(|m| m.primary).unwrap_or(0),
        monitors,
        layout: 0,
        zone: None,
        dividers: Vec::new(),
        zones_model: Rc::new(VecModel::default()),
        dividers_model: Rc::new(VecModel::default()),
    }));
    {
        let s = state.borrow();
        ui.set_editor_zones(ModelRc::from(s.zones_model.clone()));
        ui.set_editor_dividers(ModelRc::from(s.dividers_model.clone()));
    }
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    show_all(&ui, &mut state.borrow_mut());
    show_general(&ui);
    wire(&ui, &state);

    // The user may turn the Windows snap bar off in Windows Settings while this window is open.
    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_windows_bar_on(system::windows_snap_bar_on());
        }
    });
    ui.run()
}

/// Runs `f` with the window and the state, from a UI callback.
fn with(
    ui: &slint::Weak<SettingsWindow>,
    state: &Rc<RefCell<State>>,
    f: impl FnOnce(&SettingsWindow, &mut State),
) {
    if let (Some(ui), Ok(mut s)) = (ui.upgrade(), state.try_borrow_mut()) {
        f(&ui, &mut s);
    }
}

fn wire(ui: &SettingsWindow, state: &Rc<RefCell<State>>) {
    macro_rules! on {
        ($setter:ident, |$ui:ident, $s:ident $(, $arg:ident)*| $body:block) => {{
            let (weak, state) = (ui.as_weak(), state.clone());
            ui.$setter(move |$($arg),*| with(&weak, &state, |$ui, $s| $body));
        }};
    }

    on!(on_select_monitor, |ui, s, i| {
        s.monitor = i as usize;
        s.zone = None;
        show_monitors(ui, s);
        show_editor(ui, s);
    });
    on!(on_set_snap_bar, |ui, s, on| {
        if let Some(m) = s.monitor_settings() {
            m.snap_bar = on;
        }
        save(ui, s);
        show_monitors(ui, s);
    });
    on!(on_move_favorite, |ui, s, i, delta| {
        if let Some(m) = s.monitor_settings() {
            let (i, j) = (i as usize, (i + delta) as usize);
            if i < m.favorites.len() && j < m.favorites.len() {
                m.favorites.swap(i, j);
            }
        }
        save(ui, s);
        show_monitors(ui, s);
    });
    on!(on_remove_favorite, |ui, s, i| {
        if let Some(m) = s.monitor_settings()
            && (i as usize) < m.favorites.len()
        {
            m.favorites.remove(i as usize);
        }
        save(ui, s);
        show_monitors(ui, s);
    });
    on!(on_add_favorite, |ui, s, i| {
        let Some(id) = s
            .settings
            .all_layouts()
            .get(i as usize)
            .map(|l| l.id.clone())
        else {
            return;
        };
        if let Some(m) = s.monitor_settings()
            && !m.favorites.contains(&id)
        {
            m.favorites.push(id);
        }
        save(ui, s);
        show_monitors(ui, s);
    });

    on!(on_select_layout, |ui, s, i| {
        s.layout = i as usize;
        s.zone = None;
        show_layouts(ui, s);
    });
    on!(on_rename_layout, |ui, s, name| {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let id = s.selected().id;
        if let Some(new_id) = s.settings.rename_layout(&id, name) {
            save(ui, s);
            // Not the name field itself: the caret stays where the user is typing.
            ui.set_layout_id(new_id.into());
            show_layout_list(ui, s);
            show_monitors(ui, s);
        }
    });
    on!(on_select_zone, |ui, s, i| {
        s.zone = Some(i as usize);
        show_editor(ui, s);
    });
    on!(on_move_divider, |ui, s, id, at, free| {
        let Some(d) = s.dividers.get(id as usize).cloned() else {
            return;
        };
        let at = if free {
            f64::from(at)
        } else {
            layout::snap(f64::from(at))
        };
        if let Some(l) = s.custom_mut() {
            l.set_divider(&d, at);
        }
        show_editor(ui, s);
    });
    on!(on_divider_released, |ui, s| {
        save(ui, s);
        show_layout_list(ui, s);
        show_monitors(ui, s);
    });
    on!(on_split_zone, |ui, s, columns| {
        let dir = if columns { Dir::Columns } else { Dir::Rows };
        if let (Some(z), Some(l)) = (s.zone, s.custom_mut()) {
            l.split_zone(z, dir);
        }
        save(ui, s);
        show_all(ui, s);
    });
    on!(on_remove_zone, |ui, s| {
        if let (Some(z), Some(l)) = (s.zone, s.custom_mut())
            && l.remove_zone(z)
        {
            s.zone = None;
        }
        save(ui, s);
        show_all(ui, s);
    });
    on!(on_new_grid, |ui, s, cols, rows| {
        let name = format!("Grid {cols} × {rows}");
        let id = s
            .settings
            .add_layout(Layout::grid("", &name, cols as usize, rows as usize));
        s.select(&id);
        save(ui, s);
        show_all(ui, s);
    });
    on!(on_duplicate_layout, |ui, s| {
        let mut copy = s.selected();
        copy.name = format!("{} copy", copy.name);
        let id = s.settings.add_layout(copy);
        s.select(&id);
        save(ui, s);
        show_all(ui, s);
    });
    on!(on_delete_layout, |ui, s| {
        if s.is_builtin() {
            return;
        }
        let id = s.selected().id;
        s.settings.delete_layout(&id);
        s.layout = s.layout.min(s.settings.all_layouts().len() - 1);
        s.zone = None;
        save(ui, s);
        show_all(ui, s);
    });

    on!(on_set_start_with_windows, |ui, _s, on| {
        if let Err(e) = system::set_start_with_windows(on) {
            ui.set_error(e.into());
        }
        show_general(ui);
    });
    on!(on_open_windows_settings, |_ui, _s| {
        system::open_multitasking_settings();
    });
}

impl State {
    fn selected(&self) -> Layout {
        let all = self.settings.all_layouts();
        all[self.layout.min(all.len() - 1)].clone()
    }

    fn is_builtin(&self) -> bool {
        self.layout < layout::builtins().len()
    }

    fn select(&mut self, id: &str) {
        self.layout = self
            .settings
            .all_layouts()
            .iter()
            .position(|l| l.id == id)
            .unwrap_or(0);
        self.zone = None;
    }

    fn custom_mut(&mut self) -> Option<&mut Layout> {
        let id = self.selected().id;
        self.settings.layouts.iter_mut().find(|l| l.id == id)
    }

    /// The selected monitor's settings, created on first change. Favorites that no longer
    /// exist are dropped, so indices match what the window shows.
    fn monitor_settings(&mut self) -> Option<&mut MonitorSettings> {
        let monitor = self.monitors.get(self.monitor)?;
        let existing: Vec<String> = self
            .settings
            .all_layouts()
            .into_iter()
            .map(|l| l.id)
            .collect();
        let m = self
            .settings
            .monitors
            .entry(monitor.id.clone())
            .or_default();
        m.name = monitor.name.clone();
        m.favorites.retain(|f| existing.contains(f));
        Some(m)
    }

    fn work_ratio(&self) -> f32 {
        self.monitors.get(self.monitor).map_or(16.0 / 9.0, |m| {
            (m.work.right - m.work.left) as f32 / (m.work.bottom - m.work.top).max(1) as f32
        })
    }
}

fn save(ui: &SettingsWindow, s: &State) {
    ui.set_error(match s.settings.save() {
        Ok(()) => SharedString::new(),
        Err(e) => e.into(),
    });
}

fn show_all(ui: &SettingsWindow, s: &mut State) {
    show_monitors(ui, s);
    show_layouts(ui, s);
}

fn show_monitors(ui: &SettingsWindow, s: &State) {
    let union = s
        .monitors
        .iter()
        .fold(None, |acc: Option<(i32, i32, i32, i32)>, m| {
            let a = m.area;
            Some(match acc {
                None => (a.left, a.top, a.right, a.bottom),
                Some((l, t, r, b)) => {
                    (l.min(a.left), t.min(a.top), r.max(a.right), b.max(a.bottom))
                }
            })
        });
    let (l, t, r, b) = union.unwrap_or((0, 0, 16, 9));
    let (w, h) = ((r - l).max(1) as f32, (b - t).max(1) as f32);
    let items: Vec<MonitorItem> = s
        .monitors
        .iter()
        .map(|m| MonitorItem {
            name: m.name.clone().into(),
            number: m.number as i32,
            primary: m.primary,
            x: (m.area.left - l) as f32 / w,
            y: (m.area.top - t) as f32 / h,
            w: (m.area.right - m.area.left) as f32 / w,
            h: (m.area.bottom - m.area.top) as f32 / h,
        })
        .collect();
    ui.set_monitors(ModelRc::new(VecModel::from(items)));
    ui.set_arrangement_ratio(w / h);
    ui.set_selected_monitor(s.monitor as i32);
    ui.set_monitor_ratio(s.work_ratio());

    let id = s
        .monitors
        .get(s.monitor)
        .map(|m| m.id.as_str())
        .unwrap_or("");
    ui.set_monitor_snap_bar(s.settings.monitor(id).snap_bar);
    let favorites: Vec<LayoutItem> = s
        .settings
        .favorites(id)
        .iter()
        .map(|l| item(l, false))
        .collect();
    ui.set_favorites(ModelRc::new(VecModel::from(favorites)));
    let names: Vec<SharedString> = s
        .settings
        .all_layouts()
        .iter()
        .map(|l| l.name.clone().into())
        .collect();
    ui.set_layout_names(ModelRc::new(VecModel::from(names)));
}

fn show_layouts(ui: &SettingsWindow, s: &mut State) {
    show_layout_list(ui, s);
    let l = s.selected();
    ui.set_layout_name(l.name.into());
    ui.set_layout_id(l.id.into());
    ui.set_layout_builtin(s.is_builtin());
    show_editor(ui, s);
}

fn show_layout_list(ui: &SettingsWindow, s: &State) {
    let builtins = layout::builtins().len();
    let items: Vec<LayoutItem> = s
        .settings
        .all_layouts()
        .iter()
        .enumerate()
        .map(|(i, l)| item(l, i < builtins))
        .collect();
    ui.set_layouts(ModelRc::new(VecModel::from(items)));
    ui.set_selected_layout(s.layout as i32);
}

fn show_editor(ui: &SettingsWindow, s: &mut State) {
    let (zones, dividers) = s.selected().fractions();
    let zone_views = zones
        .iter()
        .enumerate()
        .map(|(i, z)| ZoneView {
            x: z.x as f32,
            y: z.y as f32,
            w: z.w as f32,
            h: z.h as f32,
            number: i as i32 + 1,
            selected: s.zone == Some(i),
        })
        .collect();
    let divider_views = dividers
        .iter()
        .enumerate()
        .map(|(i, d)| DividerView {
            id: i as i32,
            vertical: d.dir == Dir::Columns,
            at: d.at as f32,
            start: d.span.0 as f32,
            end: d.span.1 as f32,
        })
        .collect();
    sync(&s.zones_model, zone_views);
    sync(&s.dividers_model, divider_views);
    s.dividers = dividers;
    ui.set_selected_zone(s.zone.map_or(-1, |z| z as i32));
    ui.set_monitor_ratio(s.work_ratio());
}

fn show_general(ui: &SettingsWindow) {
    ui.set_start_with_windows(system::starts_with_windows());
    ui.set_windows_bar_on(system::windows_snap_bar_on());
}

fn item(l: &Layout, builtin: bool) -> LayoutItem {
    let zones: Vec<Zone> = l
        .fractions()
        .0
        .iter()
        .map(|z| Zone {
            x: z.x as f32,
            y: z.y as f32,
            w: z.w as f32,
            h: z.h as f32,
        })
        .collect();
    LayoutItem {
        id: l.id.clone().into(),
        name: l.name.clone().into(),
        builtin,
        zones: ModelRc::new(VecModel::from(zones)),
    }
}

/// Changes only the rows that differ, so the items on screen stay the same objects.
fn sync<T: Clone + PartialEq + 'static>(model: &VecModel<T>, rows: Vec<T>) {
    if model.row_count() != rows.len() {
        model.set_vec(rows);
        return;
    }
    for (i, row) in rows.into_iter().enumerate() {
        if model.row_data(i).as_ref() != Some(&row) {
            model.set_row_data(i, row);
        }
    }
}

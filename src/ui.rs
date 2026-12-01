//! The settings window: monitors and their snap bars, the layout library and editor, presets,
//! general options.

slint::include_modules!();

use std::cell::RefCell;
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};
use windows::core::{PCWSTR, PWSTR, w};

use crate::apps::{self, AppWindow};
use crate::i18n::{self, tr};
use crate::layout::{self, Dir, Divider, Layout};
use crate::monitors::{self, Monitor};
use crate::settings::{Entry, MonitorSettings, Preset, Settings};
use crate::system;
use crate::update;

/// The release the last check found, for the install and "What's new" buttons.
static AVAILABLE: std::sync::Mutex<Option<update::Release>> = std::sync::Mutex::new(None);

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
    preset: Option<usize>,
    /// Open app windows, offered as apps to add to a preset.
    open: Vec<AppWindow>,
    // Updated in place, so a title being typed keeps its caret.
    entries_model: Rc<VecModel<EntryView>>,
}

/// The open settings window, found by its title in either interface language.
pub fn find_window() -> Option<HWND> {
    [
        w!("ShojiScreens Settings"),
        w!("Paramètres de ShojiScreens"),
    ]
    .into_iter()
    .find_map(|title| unsafe { FindWindowW(PCWSTR::null(), title) }.ok())
}

pub fn run() -> ExitCode {
    unsafe {
        let _mutex = CreateMutexW(None, false, w!(r"Local\ShojiScreens.Settings"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if let Some(hwnd) = find_window() {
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
                "{e}\n\n{}",
                tr("Fix or delete this file, then open the settings again.")
            ));
            return ExitCode::FAILURE;
        }
    };
    match open(settings) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            system::error_box(&format!("{} {e}", tr("The settings window cannot open:")));
            ExitCode::FAILURE
        }
    }
}

fn open(settings: Settings) -> Result<(), slint::PlatformError> {
    let ui = SettingsWindow::new()?;
    // After the window exists, as Slint requires; Windows display language, not its formats.
    let _ = slint::select_bundled_translation(i18n::code());
    let monitors = monitors::all();
    let state = Rc::new(RefCell::new(State {
        preset: (!settings.presets.is_empty()).then_some(0),
        settings,
        monitor: monitors.iter().position(|m| m.primary).unwrap_or(0),
        monitors,
        layout: 0,
        zone: None,
        dividers: Vec::new(),
        zones_model: Rc::new(VecModel::default()),
        dividers_model: Rc::new(VecModel::default()),
        open: apps::windows(),
        entries_model: Rc::new(VecModel::default()),
    }));
    {
        let s = state.borrow();
        ui.set_editor_zones(ModelRc::from(s.zones_model.clone()));
        ui.set_editor_dividers(ModelRc::from(s.dividers_model.clone()));
        ui.set_entries(ModelRc::from(s.entries_model.clone()));
    }
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    show_all(&ui, &mut state.borrow_mut());
    show_preset_name(&ui, &state.borrow());
    show_general(&ui);
    wire(&ui, &state);

    // The user may change the Windows snap bar in Windows Settings while this window is open.
    let weak = ui.as_weak();
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(ui) = weak.upgrade() {
            ui.set_windows_bar(system::windows_snap_bar_setting());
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
    on!(on_set_own_favorites, |ui, s, own| {
        let common = s.settings.favorites.clone();
        if let Some(m) = s.monitor_settings() {
            m.own_favorites = Some(own);
            // A new own list starts as a copy of the common one.
            if own && m.favorites.is_empty() {
                m.favorites = common;
            }
        }
        save(ui, s);
        show_monitors(ui, s);
    });
    on!(on_move_favorite, |ui, s, i, delta| {
        if let Some(list) = s.favorites_mut() {
            let (i, j) = (i as usize, (i + delta) as usize);
            if i < list.len() && j < list.len() {
                list.swap(i, j);
            }
        }
        save(ui, s);
        show_monitors(ui, s);
    });
    on!(on_remove_favorite, |ui, s, i| {
        if let Some(list) = s.favorites_mut()
            && (i as usize) < list.len()
        {
            list.remove(i as usize);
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
        if let Some(list) = s.favorites_mut()
            && !list.contains(&id)
        {
            list.push(id);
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
        let name = format!("{} {cols} × {rows}", tr("Grid"));
        let id = s
            .settings
            .add_layout(Layout::grid("", &name, cols as usize, rows as usize));
        s.select(&id);
        save(ui, s);
        show_all(ui, s);
    });
    on!(on_duplicate_layout, |ui, s| {
        let mut copy = s.selected();
        copy.name = format!("{} ({})", copy.name, tr("copy"));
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
    // Network calls run off the UI thread; the release found is kept for the install button.
    {
        let weak = ui.as_weak();
        ui.on_check_updates(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_update_state(1);
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let result = update::check();
                let _ = weak.upgrade_in_event_loop(move |ui| match result {
                    Ok(update::Check::UpToDate) => ui.set_update_state(2),
                    Ok(update::Check::NoRelease) => ui.set_update_state(3),
                    Ok(update::Check::Available(release)) => {
                        ui.set_update_version(release.version.clone().into());
                        ui.set_update_state(if release.installer.is_some() { 4 } else { 8 });
                        if let Ok(mut available) = AVAILABLE.lock() {
                            *available = Some(release);
                        }
                    }
                    Err(e) => {
                        ui.set_update_error(e.into());
                        ui.set_update_state(7);
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_install_update(move || {
            let installer = AVAILABLE
                .lock()
                .ok()
                .and_then(|r| r.as_ref()?.installer.clone());
            let Some(installer) = installer else { return };
            if let Some(ui) = weak.upgrade() {
                ui.set_update_state(5);
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let result = update::download(&installer).and_then(|path| update::run(&path));
                let _ = weak.upgrade_in_event_loop(move |ui| match result {
                    Ok(()) => ui.set_update_state(6),
                    Err(e) => {
                        ui.set_update_error(e.into());
                        ui.set_update_state(7);
                    }
                });
            });
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_open_release_page(move || {
            let release = AVAILABLE.lock().ok().and_then(|r| r.clone());
            if let (Some(Err(e)), Some(ui)) =
                (release.map(|r| update::open_page(&r)), weak.upgrade())
            {
                ui.set_error(e.into());
            }
        });
    }
    on!(on_set_windows_bar, |ui, _s, on| {
        match system::set_windows_snap_bar(on) {
            Ok(()) => ui.set_explorer_restart_needed(true),
            Err(e) => ui.set_error(e.into()),
        }
        show_general(ui);
    });
    {
        // Restarting Explorer takes a few seconds: off the UI thread, so the window stays live.
        let weak = ui.as_weak();
        ui.on_restart_explorer(move || {
            if let Some(ui) = weak.upgrade() {
                ui.set_explorer_restarting(true);
            }
            let weak = weak.clone();
            std::thread::spawn(move || {
                let result = system::restart_explorer();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_explorer_restarting(false);
                    match result {
                        Ok(()) => ui.set_explorer_restart_needed(false),
                        Err(e) => ui.set_error(e.into()),
                    }
                });
            });
        });
    }

    on!(on_select_preset, |ui, s, i| {
        s.preset = Some(i as usize);
        show_presets(ui, s);
        show_preset_name(ui, s);
    });
    on!(on_new_preset, |ui, s| {
        let name = s.settings.free_preset_name(tr("New preset"), None);
        s.settings.presets.push(Preset {
            name,
            entries: Vec::new(),
        });
        s.preset = Some(s.settings.presets.len() - 1);
        save(ui, s);
        show_presets(ui, s);
        show_preset_name(ui, s);
    });
    on!(on_delete_preset, |ui, s| {
        if let Some(i) = s.preset.filter(|&i| i < s.settings.presets.len()) {
            s.settings.presets.remove(i);
            let left = s.settings.presets.len();
            s.preset = (left > 0).then(|| i.min(left - 1));
        }
        save(ui, s);
        show_presets(ui, s);
        show_preset_name(ui, s);
    });
    on!(on_rename_preset, |ui, s, name| {
        let (Some(i), false) = (s.preset, name.trim().is_empty()) else {
            return;
        };
        let name = s.settings.free_preset_name(&name, Some(i));
        if let Some(p) = s.settings.presets.get_mut(i) {
            p.name = name;
        }
        save(ui, s);
        // Not the name field itself: the caret stays where the user is typing.
        show_presets(ui, s);
    });
    on!(on_activate_preset, |_ui, s| {
        // In its own process: launched apps can take seconds to appear.
        if let (Some(p), Ok(exe)) = (s.current_preset(), std::env::current_exe()) {
            let _ = std::process::Command::new(exe)
                .args(["preset", &p.name])
                .spawn();
        }
    });
    on!(on_refresh_open_windows, |ui, s| {
        s.open = apps::windows();
        show_presets(ui, s);
    });
    on!(on_add_open_window, |ui, s, i| {
        let Some(window) = s.open.get(i as usize).cloned() else {
            return;
        };
        let handle = unsafe { MonitorFromWindow(window.hwnd, MONITOR_DEFAULTTONEAREST) };
        let monitor = s
            .monitors
            .iter()
            .find(|m| m.handle == handle)
            .map(|m| m.id.clone());
        s.add_entry(window.exe, window.launch, monitor);
        save(ui, s);
        show_entries(ui, s);
    });
    {
        // The file dialog runs its own message loop: open it before taking the state.
        let (weak, state) = (ui.as_weak(), state.clone());
        ui.on_add_program(move || {
            let Some(path) = pick_program() else { return };
            with(&weak, &state, |ui, s| {
                s.add_entry(apps::file_name(&path).to_lowercase(), path.clone(), None);
                save(ui, s);
                show_entries(ui, s);
            });
        });
    }
    on!(on_set_entry_title, |ui, s, i, title| {
        if let Some(e) = s.entry_mut(i) {
            e.title = title.to_string();
        }
        // No refresh: the field being typed in already shows it.
        save(ui, s);
    });
    on!(on_set_entry_launch, |ui, s, i, on| {
        if let Some(e) = s.entry_mut(i) {
            e.launch_if_closed = on;
        }
        save(ui, s);
        show_entries(ui, s);
    });
    on!(on_set_entry_monitor, |ui, s, i, m| {
        let Some(id) = s.monitors.get(m as usize).map(|m| m.id.clone()) else {
            return;
        };
        if let Some(e) = s.entry_mut(i) {
            e.monitor = id;
        }
        save(ui, s);
        show_entries(ui, s);
    });
    on!(on_set_entry_layout, |ui, s, i, l| {
        let Some(id) = s
            .settings
            .all_layouts()
            .get(l as usize)
            .map(|l| l.id.clone())
        else {
            return;
        };
        if let Some(e) = s.entry_mut(i) {
            e.layout = id;
            e.zone = "1".into();
        }
        save(ui, s);
        show_entries(ui, s);
    });
    on!(on_set_entry_zone, |ui, s, i, z, extend| {
        if let Some(e) = s.entry_mut(i) {
            e.zone = pick_zone(&e.zone, z as usize + 1, extend);
        }
        save(ui, s);
        show_entries(ui, s);
    });
    on!(on_remove_entry, |ui, s, i| {
        if let Some(p) = s.preset_mut()
            && (i as usize) < p.entries.len()
        {
            p.entries.remove(i as usize);
        }
        save(ui, s);
        show_entries(ui, s);
    });
}

/// A click picks one zone; Shift+click extends from the first zone already picked.
fn pick_zone(current: &str, clicked: usize, extend: bool) -> String {
    let first = current
        .split('-')
        .next()
        .and_then(|a| a.trim().parse::<usize>().ok());
    match first {
        Some(a) if extend && a != clicked => format!("{a}-{clicked}"),
        _ => clicked.to_string(),
    }
}

fn pick_program() -> Option<String> {
    let filter: Vec<u16> = "Programs (*.exe)\0*.exe\0\0".encode_utf16().collect();
    let mut file = [0u16; 1024];
    let mut dialog = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: find_window().unwrap_or_default(),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut dialog) }.as_bool() {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(String::from_utf16_lossy(&file[..end]))
}

impl State {
    fn current_preset(&self) -> Option<&Preset> {
        self.settings.presets.get(self.preset?)
    }

    fn preset_mut(&mut self) -> Option<&mut Preset> {
        self.settings.presets.get_mut(self.preset?)
    }

    fn entry_mut(&mut self, i: i32) -> Option<&mut Entry> {
        self.preset_mut()?.entries.get_mut(i as usize)
    }

    /// Adds an app on a monitor (the main one if none), in zone 1 of its first favorite layout.
    fn add_entry(&mut self, app: String, launch: String, monitor: Option<String>) {
        let Some(monitor) = monitor.or_else(|| {
            self.monitors
                .iter()
                .find(|m| m.primary)
                .map(|m| m.id.clone())
        }) else {
            return;
        };
        let layout = self
            .settings
            .favorites(&monitor)
            .first()
            .map_or_else(|| "columns-2".to_string(), |l| l.id.clone());
        if let Some(p) = self.preset_mut() {
            p.entries.push(Entry {
                app,
                launch,
                monitor,
                layout,
                zone: "1".into(),
                ..Default::default()
            });
        }
    }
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

    /// The selected monitor's settings, created on first change.
    fn monitor_settings(&mut self) -> Option<&mut MonitorSettings> {
        let monitor = self.monitors.get(self.monitor)?;
        let m = self
            .settings
            .monitors
            .entry(monitor.id.clone())
            .or_default();
        m.name = monitor.name.clone();
        // Written out, so that editing a list back to the defaults keeps it the monitor's own.
        m.own_favorites = Some(m.uses_own_favorites());
        Some(m)
    }

    /// The list the Monitors tab edits: the selected monitor's own list, or the common one.
    /// Layouts that no longer exist are dropped, so indices match what the window shows.
    fn favorites_mut(&mut self) -> Option<&mut Vec<String>> {
        let existing: Vec<String> = self
            .settings
            .all_layouts()
            .into_iter()
            .map(|l| l.id)
            .collect();
        let list = if self.monitor_settings()?.uses_own_favorites() {
            &mut self.monitor_settings()?.favorites
        } else {
            &mut self.settings.favorites
        };
        list.retain(|f| existing.contains(f));
        Some(list)
    }

    fn work_ratio(&self) -> f32 {
        self.monitors.get(self.monitor).map_or(16.0 / 9.0, |m| {
            (m.work.right - m.work.left) as f32 / (m.work.bottom - m.work.top).max(1) as f32
        })
    }
}

/// Thumbnails are never wider than 16:9, so they stay readable on ultrawide monitors.
/// Portrait monitors keep portrait thumbnails.
fn thumb_ratio(ratio: f32) -> f32 {
    ratio.min(16.0 / 9.0)
}

impl State {
    fn monitor_title(&self) -> String {
        self.monitors
            .get(self.monitor)
            .map(|m| format!("{} · {}", m.number, m.name))
            .unwrap_or_default()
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
    show_presets(ui, s);
}

fn show_presets(ui: &SettingsWindow, s: &State) {
    let names: Vec<SharedString> = s
        .settings
        .presets
        .iter()
        .map(|p| p.name.clone().into())
        .collect();
    ui.set_presets(ModelRc::new(VecModel::from(names)));
    ui.set_selected_preset(s.preset.map_or(-1, |p| p as i32));
    let monitors: Vec<SharedString> = s
        .monitors
        .iter()
        .map(|m| format!("{} · {}", m.number, m.name).into())
        .collect();
    ui.set_monitor_names(ModelRc::new(VecModel::from(monitors)));
    let open: Vec<SharedString> = s
        .open
        .iter()
        .map(|w| format!("{} — {}", w.exe, w.title).into())
        .collect();
    ui.set_open_windows(ModelRc::new(VecModel::from(open)));
    show_entries(ui, s);
}

fn show_preset_name(ui: &SettingsWindow, s: &State) {
    ui.set_preset_name(
        s.current_preset()
            .map(|p| p.name.clone())
            .unwrap_or_default()
            .into(),
    );
}

fn show_entries(_ui: &SettingsWindow, s: &State) {
    let all = s.settings.all_layouts();
    let rows = s
        .current_preset()
        .map(|p| p.entries.iter().map(|e| entry_view(e, s, &all)).collect())
        .unwrap_or_default();
    sync(&s.entries_model, rows);
}

fn entry_view(e: &Entry, s: &State, all: &[Layout]) -> EntryView {
    let monitor = s.monitors.iter().position(|m| m.id == e.monitor);
    let layout = all.iter().position(|l| l.id == e.layout);
    let span = layout
        .map(|l| all[l].zone_span(&e.zone))
        .unwrap_or_default();
    let zones: Vec<ZoneView> = layout
        .map(|l| all[l].fractions().0)
        .unwrap_or_default()
        .iter()
        .enumerate()
        .map(|(i, z)| ZoneView {
            x: z.x as f32,
            y: z.y as f32,
            w: z.w as f32,
            h: z.h as f32,
            number: i as i32 + 1,
            selected: span.contains(&i),
        })
        .collect();
    let problem = if monitor.is_none() {
        1
    } else if layout.is_none() {
        2
    } else if span.is_empty() {
        3
    } else {
        0
    };
    let ratio = thumb_ratio(monitor.map_or(16.0 / 9.0, |m| {
        let w = s.monitors[m].work;
        (w.right - w.left) as f32 / (w.bottom - w.top).max(1) as f32
    }));
    EntryView {
        app: e.app.clone().into(),
        title: e.title.clone().into(),
        monitor: monitor.map_or(-1, |m| m as i32),
        layout: layout.map_or(-1, |l| l as i32),
        zones: ModelRc::new(VecModel::from(zones)),
        ratio,
        launch: e.launch_if_closed,
        problem,
    }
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
    ui.set_thumb_ratio(thumb_ratio(s.work_ratio()));
    ui.set_monitor_title(s.monitor_title().into());

    let id = s
        .monitors
        .get(s.monitor)
        .map(|m| m.id.as_str())
        .unwrap_or("");
    let monitor = s.settings.monitor(id);
    ui.set_monitor_snap_bar(monitor.snap_bar);
    ui.set_monitor_own_favorites(monitor.uses_own_favorites());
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
    ui.set_windows_bar(system::windows_snap_bar_setting());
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

#[cfg(test)]
mod tests {
    use super::pick_zone;

    #[test]
    fn clicks_pick_a_zone_and_shift_clicks_a_span() {
        assert_eq!(pick_zone("1", 3, false), "3");
        assert_eq!(pick_zone("2", 4, true), "2-4");
        assert_eq!(pick_zone("2-4", 1, true), "2-1");
        assert_eq!(pick_zone("2", 2, true), "2");
        assert_eq!(pick_zone("", 5, true), "5");
    }
}

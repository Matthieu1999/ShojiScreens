//! The settings window: monitors and their snap bars, the layout library and editor, presets,
//! general options.

slint::include_modules!();

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::process::ExitCode;
use std::rc::Rc;
use std::time::Duration;

use slint::{
    ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, SharedString, Timer, TimerMode,
    VecModel,
};
use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HWND};
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetForegroundWindow, SMTO_ABORTIFHUNG, SW_RESTORE, SendMessageTimeoutW,
    SetForegroundWindow, ShowWindow,
};
use windows::core::{PCWSTR, PWSTR, w};

use crate::apps::{self, AppWindow};
use crate::desktop;
use crate::hotkeys::{self, Combo};
use crate::i18n::{self, tr};
use crate::layout::{self, Dir, Divider, Frac, Layout, Part, Spacing, Split};
use crate::monitors::{self, Monitor};
use crate::presets;
use crate::recorder::{self, Event};
use crate::settings::{MonitorSettings, Preset, PresetMonitor, Settings, Slot};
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
    /// A new layout being shaped in the "New layout" dialog, not saved yet: while there is one,
    /// the editor works on it instead of the selected layout.
    draft: Option<Layout>,
    zone: Option<usize>,
    dividers: Vec<Divider>,
    // Updated in place, so the line being dragged is not recreated under the cursor.
    zones_model: Rc<VecModel<ZoneView>>,
    dividers_model: Rc<VecModel<DividerView>>,
    preset: Option<usize>,
    presets: PresetsTab,
    /// While a keyboard shortcut is recorded: the id of the preset it is for, and what stops
    /// it after a while, or when the window is left.
    recording: Option<(String, Timer)>,
}

/// The open settings window, found by its title in either interface language.
pub fn find_window() -> Option<HWND> {
    [
        w!("ShojiScreens Settings"),
        w!("Paramètres de ShojiScreens"),
    ]
    .into_iter()
    .find_map(|title| unsafe { FindWindowW(PCWSTR::null(), title) }.ok())
    .filter(|&hwnd| apps::is_ours(hwnd))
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
    // App names and icons come from the Windows shell, which needs COM on this thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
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
        draft: None,
        zones_model: Rc::new(VecModel::default()),
        dividers_model: Rc::new(VecModel::default()),
        presets: PresetsTab::default(),
        recording: None,
    }));
    {
        let s = state.borrow();
        ui.set_editor_zones(ModelRc::from(s.zones_model.clone()));
        ui.set_editor_dividers(ModelRc::from(s.dividers_model.clone()));
    }
    ui.set_version(env!("CARGO_PKG_VERSION").into());
    {
        let mut s = state.borrow_mut();
        // Presets from before 0.9 get their id now, saved so that it never changes.
        if s.settings.give_ids() {
            save(&ui, &s);
        }
    }
    show_all(&ui, &mut state.borrow_mut());
    show_preset_name(&ui, &state.borrow());
    show_general(&ui, &state.borrow());
    shortcuts_changed(&ui);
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
    on!(on_move_favorite, |ui, s, from, to| {
        if let Some(list) = s.favorites_mut() {
            move_item(list, from, to);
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
    on!(on_set_keyboard_layout, |ui, s, id| {
        if let Some(m) = s.monitor_settings() {
            m.keyboard_layout = Some(id.to_string());
        }
        save(ui, s);
        show_monitors(ui, s);
    });
    on!(on_toggle_favorite, |ui, s, id| {
        if let Some(list) = s.favorites_mut() {
            match list.iter().position(|f| f.as_str() == id.as_str()) {
                Some(i) => _ = list.remove(i),
                None => list.push(id.to_string()),
            }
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
    // -1: none, so the space panel edits the whole layout.
    on!(on_select_zone, |ui, s, i| {
        s.zone = usize::try_from(i).ok();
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
    on!(on_set_zone_empty, |ui, s, empty| {
        if let Some(z) = s.zone {
            s.tweak(|l| _ = l.set_empty(z, empty));
        }
        save(ui, s);
        show_all(ui, s);
    });
    on!(on_space_all_around, |ui, s, all| {
        s.edit_space(|sp| set_all_around(sp, all));
        save(ui, s);
        show_editor(ui, s);
    });
    // Saved once the slider is released: the background app reads the file at each drag.
    on!(on_edit_space, |ui, s, side, v| {
        s.edit_space(|sp| set_side(sp, &side, v));
        show_editor(ui, s);
    });
    on!(on_space_done, |ui, s| {
        save(ui, s);
    });
    on!(on_new_draft, |ui, s| {
        s.draft = Some(new_grid(ui.get_draft_columns(), ui.get_draft_rows()));
        s.zone = None;
        ui.set_draft_name("".into());
        ui.set_draft_open(true);
        show_editor(ui, s);
    });
    on!(on_draft_grid, |ui, s, cols, rows| {
        if s.draft.is_some() {
            s.draft = Some(new_grid(cols, rows));
            s.zone = None;
            show_editor(ui, s);
        }
    });
    on!(on_cancel_draft, |ui, s| {
        s.draft = None;
        s.zone = None;
        ui.set_draft_open(false);
        show_all(ui, s);
    });
    on!(on_create_draft, |ui, s, name| {
        let Some(mut draft) = s.draft.take() else {
            return;
        };
        if !name.trim().is_empty() {
            draft.name = name.trim().into();
        }
        let id = s.settings.add_layout(draft);
        s.select(&id);
        ui.set_draft_open(false);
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

    on!(on_set_start_with_windows, |ui, s, on| {
        if let Err(e) = system::set_start_with_windows(on) {
            ui.set_error(e.into());
        }
        show_general(ui, s);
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
    {
        let weak = ui.as_weak();
        ui.on_open_discord(move || {
            if let (Err(e), Some(ui)) = (update::open_discord(), weak.upgrade()) {
                ui.set_error(e.into());
            }
        });
    }
    on!(on_set_keyboard, |ui, s, on| {
        s.settings.keyboard = on;
        save(ui, s);
        shortcuts_changed(ui);
        show_monitors(ui, s);
    });
    on!(on_set_windows_bar, |ui, s, on| {
        match system::set_windows_snap_bar(on) {
            Ok(()) => ui.set_explorer_restart_needed(true),
            Err(e) => ui.set_error(e.into()),
        }
        show_general(ui, s);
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
        s.presets.reset();
        show_presets(ui, s);
        show_preset_name(ui, s);
    });
    on!(on_new_preset, |ui, s| {
        // Every monitor is used, with its first snap bar layout, and the main one is shown.
        let monitors = s
            .monitors
            .iter()
            .map(|m| (m.id.clone(), true, s.settings.first_layout(&m.id)))
            .collect();
        let focus = s.monitors.iter().position(|m| m.primary).unwrap_or(0);
        s.presets.new = Some(NewPreset { monitors, focus });
        let name = s.settings.free_preset_name(tr("New preset"), None);
        ui.set_new_preset_name(name.into());
        ui.set_new_preset_open(true);
        show_new_preset(ui, s);
    });
    on!(on_toggle_new_monitor, |ui, s, i| {
        if let Some(m) = s
            .presets
            .new
            .as_mut()
            .and_then(|n| n.monitors.get_mut(i as usize))
        {
            m.1 = !m.1;
        }
        show_new_preset(ui, s);
    });
    on!(on_focus_new_monitor, |ui, s, i| {
        // A click on a monitor the preset does not use uses it.
        if let Some(n) = s.presets.new.as_mut()
            && let Some(m) = n.monitors.get_mut(i as usize)
        {
            m.1 = true;
            n.focus = i as usize;
        }
        show_new_preset(ui, s);
    });
    on!(on_pick_new_grid, |ui, s, layout| {
        if let Some(n) = s.presets.new.as_mut()
            && let Some(m) = n.monitors.get_mut(n.focus)
            && m.1
        {
            m.2 = layout.to_string();
        }
        show_new_preset(ui, s);
    });
    on!(on_create_preset, |ui, s, name| {
        let Some(new) = s.presets.new.take() else {
            return;
        };
        let Some(first) = new.monitors.iter().find(|m| m.1).map(|m| m.0.clone()) else {
            s.presets.new = Some(new);
            return;
        };
        let name = match name.trim() {
            "" => tr("New preset"),
            name => name,
        };
        let mut preset = Preset::named(s.settings.free_preset_name(name, None));
        for (id, used, layout) in new.monitors {
            let monitor = PresetMonitor {
                name: s
                    .monitors
                    .iter()
                    .find(|m| m.id == id)
                    .map(|m| m.name.clone())
                    .unwrap_or_default(),
                used,
                layout,
                ..Default::default()
            };
            preset.monitors.insert(id, monitor);
        }
        ui.set_new_preset_open(false);
        add_preset(ui, s, preset);
        // On the panel of its first monitor, ready for an app per zone.
        s.presets.monitor = Some(first);
        show_preset(ui, s);
        ui.set_name_flash(NAME_CREATED);
    });
    on!(on_cancel_new_preset, |ui, s| {
        s.presets.new = None;
        ui.set_new_preset_open(false);
        ui.set_name_flash(NAME_CANCELLED);
    });
    on!(on_capture_preset, |ui, s| {
        s.presets.capture = Some(CaptureDraft::new(presets::capture(&s.settings)));
        let name = s.settings.free_preset_name(tr("My setup"), None);
        ui.set_capture_name(name.into());
        ui.set_recaptured(-1);
        ui.set_capture_open(true);
        show_capture(ui, s);
    });
    on!(on_recapture, |ui, s| {
        let found = presets::capture(&s.settings);
        let windows: usize = found.monitors.values().map(|m| m.zones.len()).sum();
        s.presets.capture = Some(CaptureDraft::new(found));
        ui.set_recaptured(windows as i32);
        show_capture(ui, s);
    });
    on!(on_toggle_capture_monitor, |ui, s, i| {
        if let (Some(c), Some(m)) = (s.presets.capture.as_mut(), s.monitors.get(i as usize))
            && !c.off.remove(&m.id)
        {
            c.off.insert(m.id.clone());
        }
        show_capture(ui, s);
    });
    on!(on_toggle_capture_zone, |ui, s, i, zone| {
        if let (Some(c), Some(m)) = (s.presets.capture.as_mut(), s.monitors.get(i as usize)) {
            let key = (m.id.clone(), zone as usize);
            if !c.dropped.remove(&key) {
                c.dropped.insert(key);
            }
        }
        show_capture(ui, s);
    });
    on!(on_create_capture, |ui, s, name| {
        let Some(monitors) = s.presets.capture.as_ref().map(CaptureDraft::monitors) else {
            return;
        };
        if !monitors.values().any(|m| m.used) {
            return;
        }
        let name = match name.trim() {
            "" => tr("My setup"),
            name => name,
        };
        let mut preset = Preset::named(s.settings.free_preset_name(name, None));
        preset.monitors = monitors;
        s.presets.capture = None;
        ui.set_capture_open(false);
        add_preset(ui, s, preset);
        ui.set_name_flash(NAME_CREATED);
    });
    on!(on_cancel_capture, |ui, s| {
        s.presets.capture = None;
        ui.set_capture_open(false);
        ui.set_name_flash(NAME_CANCELLED);
    });
    on!(on_duplicate_preset, |ui, s| {
        let Some(mut copy) = s.current_preset().cloned() else {
            return;
        };
        copy.name = s
            .settings
            .free_preset_name(&format!("{} ({})", copy.name, tr("copy")), None);
        // Two presets cannot share a keyboard shortcut.
        copy.shortcut.clear();
        add_preset(ui, s, copy);
    });
    on!(on_delete_preset, |ui, s| {
        if let Some(i) = s.preset.filter(|&i| i < s.settings.presets.len()) {
            s.settings.presets.remove(i);
            let left = s.settings.presets.len();
            s.preset = (left > 0).then(|| i.min(left - 1));
        }
        s.presets.reset();
        save(ui, s);
        shortcuts_changed(ui);
        show_presets(ui, s);
        show_preset_name(ui, s);
    });
    on!(on_rename_preset, |ui, s, name| {
        let Some(i) = s.preset.filter(|&i| i < s.settings.presets.len()) else {
            return;
        };
        let name = name.trim();
        if name.is_empty() {
            ui.set_name_flash(NAME_KEPT);
        } else if name != s.settings.presets[i].name {
            let old = s.settings.presets[i].name.clone();
            s.settings.presets[i].name = s.settings.free_preset_name(name, Some(i));
            save(ui, s);
            // It works either way, by the preset's id; its name follows the preset's.
            desktop::rename(&s.settings.presets[i].id, &old, &s.settings.presets[i].name);
            ui.set_name_flash(NAME_SAVED);
            show_presets(ui, s);
            show_preset_name(ui, s);
        }
    });
    {
        let (weak, state) = (ui.as_weak(), state.clone());
        ui.on_activate_preset(move || {
            let name = state
                .try_borrow()
                .ok()
                .and_then(|s| Some(s.current_preset()?.name.clone()));
            let (Some(name), Some(ui)) = (name, weak.upgrade()) else {
                return;
            };
            notify(&ui, NOTICE_ACTIVATING, name.clone());
            let weak = weak.clone();
            std::thread::spawn(move || {
                let result = activate_elsewhere(&name);
                let _ = weak.upgrade_in_event_loop(move |ui| match result {
                    Ok(()) => notify(&ui, NOTICE_ACTIVATED, name),
                    Err(e) => notify(&ui, NOTICE_PROBLEMS, e),
                });
            });
        });
    }
    on!(on_copy_preset_command, |ui, s| {
        let Some(p) = s.current_preset() else { return };
        let command = preset_command(&p.id);
        match system::copy_text(find_window(), &command) {
            Ok(()) => ui.set_command_copied(command.into()),
            Err(e) => ui.set_error(e.into()),
        }
    });
    on!(on_create_desktop_shortcut, |ui, s| {
        let Some(p) = s.current_preset() else { return };
        if let Err(e) = desktop::create(&p.id, &p.name) {
            ui.set_error(e.into());
        }
        show_activate_from(ui, s);
    });
    on!(on_remove_desktop_shortcut, |ui, s| {
        let Some(p) = s.current_preset() else { return };
        if let Err(e) = desktop::remove(&p.id, &p.name) {
            ui.set_error(e.into());
        }
        show_activate_from(ui, s);
    });
    {
        let (weak, state) = (ui.as_weak(), state.clone());
        ui.on_record_shortcut(move || {
            let (w, st) = (weak.clone(), state.clone());
            let started = recorder::start(move |event| {
                with(&w, &st, |ui, s| on_recorded(ui, s, event));
            });
            if !started {
                return;
            }
            with(&weak, &state, |ui, s| {
                // The background app lets go of its keys meanwhile, so that they reach the window.
                tell_background(1);
                ui.set_shortcut_held(SharedString::new());
                ui.set_shortcut_message(SharedString::new());
                ui.set_shortcut_recording(true);
                // Stops after 10 seconds, or as soon as another window is active: keys must not
                // stay kept from the other apps.
                let (w, st) = (weak.clone(), state.clone());
                let started = std::time::Instant::now();
                let timer = Timer::default();
                timer.start(TimerMode::Repeated, Duration::from_millis(250), move || {
                    let left = find_window() != Some(unsafe { GetForegroundWindow() });
                    if left || started.elapsed() > Duration::from_secs(10) {
                        with(&w, &st, stop_recording);
                    }
                });
                let preset = s.current_preset().map(|p| p.id.clone()).unwrap_or_default();
                s.recording = Some((preset, timer));
            });
        });
    }
    on!(on_cancel_shortcut, |ui, s| { stop_recording(ui, s) });
    on!(on_remove_shortcut, |ui, s| {
        if let Some(p) = s.preset_mut() {
            p.shortcut.clear();
        }
        save(ui, s);
        shortcuts_changed(ui);
        show_activate_from(ui, s);
        show_shortcut_message(ui, true, tr("Removed."));
    });
    on!(on_set_monitor_used, |ui, s, i, on| {
        let Some(id) = s.presets.monitors.get(i as usize).cloned() else {
            return;
        };
        if let Some(m) = s.preset_monitor_mut(&id) {
            m.used = on;
        }
        if !on && s.presets.zone.as_ref().is_some_and(|(z, _)| *z == id) {
            s.presets.zone = None;
        }
        save(ui, s);
        show_presets(ui, s);
    });
    on!(on_open_monitor, |ui, s, i| {
        s.presets.reset();
        s.presets.monitor = s.presets.monitors.get(i as usize).cloned();
        show_preset(ui, s);
        show_zone(ui, s);
    });
    on!(on_close_panel, |ui, s| {
        s.presets.reset();
        show_preset(ui, s);
        show_zone(ui, s);
    });
    on!(on_start_change, |ui, s| {
        let Some(id) = s.presets.monitor.clone() else {
            return;
        };
        let current = s
            .current_preset()
            .and_then(|p| p.monitors.get(&id))
            .map_or_else(|| s.settings.first_layout(&id), |m| m.layout.clone());
        s.presets.change = Some((id, current));
        show_preset(ui, s);
    });
    on!(on_preview_grid, |ui, s, layout| {
        if let Some((_, tried)) = &mut s.presets.change {
            *tried = layout.to_string();
        }
        show_preset(ui, s);
    });
    on!(on_confirm_change, |ui, s| {
        let Some((id, layout)) = s.presets.change.take() else {
            return;
        };
        let usable = s
            .settings
            .layout(&layout)
            .map_or_else(Vec::new, |l| l.usable());
        if let Some(m) = s.preset_monitor_mut(&id) {
            m.zones = plan(&m.zones, &usable).zones;
            m.layout = layout;
        }
        save(ui, s);
        show_presets(ui, s);
    });
    on!(on_cancel_change, |ui, s| {
        s.presets.change = None;
        show_preset(ui, s);
    });
    on!(on_pick_zone, |ui, s, i, zone| {
        if let Some(id) = s.presets.monitors.get(i as usize).cloned() {
            open_zone(ui, s, id, zone as usize);
        }
    });
    on!(on_show_assigned, |ui, s, i| {
        // An app kept aside has no zone on the map to open.
        if let Some((id, zone, false)) = s.presets.assigned.get(i as usize).cloned() {
            open_zone(ui, s, id, zone);
        }
    });
    on!(on_search_apps, |ui, s, query| {
        s.presets.app_query = query.to_string();
        show_apps(ui, s);
    });
    on!(on_assign_app, |ui, s, other, i| {
        let list = if other {
            &s.presets.others
        } else {
            &s.presets.open
        };
        // An app with no open window is started, unless the user unticks it.
        if let Some(app) = list.get(i as usize).cloned() {
            assign(ui, s, &app, other);
        }
    });
    {
        // The file dialog runs its own message loop: open it before taking the state.
        let (weak, state) = (ui.as_weak(), state.clone());
        ui.on_browse_program(move || {
            let Some(path) = pick_program() else { return };
            with(&weak, &state, |ui, s| {
                let exe = apps::file_name(&path).to_lowercase();
                let app = App {
                    name: apps::display_name(&path, &exe),
                    exe,
                    launch: path.clone(),
                };
                s.presets.browsed.push(app.clone());
                assign(ui, s, &app, true);
            });
        });
    }
    on!(on_set_zone_filter, |ui, s, title| {
        if let Some(slot) = s.zone_slot_mut() {
            slot.title = title.to_string();
        }
        // No refresh: the field being typed in already shows it.
        save(ui, s);
    });
    on!(on_set_zone_launch, |ui, s, on| {
        if let Some(slot) = s.zone_slot_mut() {
            slot.launch_if_closed = on;
        }
        save(ui, s);
        show_preset(ui, s);
    });
    on!(on_clear_zone, |ui, s| {
        if let Some((id, zone)) = s.presets.zone.clone()
            && let Some(m) = s.preset_monitor_mut(&id)
        {
            m.zones.remove(&zone);
        }
        save(ui, s);
        show_presets(ui, s);
    });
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

// What the notice at the bottom of the window says: see `notice` in settings.slint.
const NOTICE_ACTIVATING: i32 = 1;
const NOTICE_ACTIVATED: i32 = 2;
const NOTICE_PROBLEMS: i32 = 3;

/// The command that activates a preset, to paste in PowerShell, cmd or a launcher. It names the
/// preset by its id: hexadecimal digits, which no shell reads as anything else, and which a
/// rename does not change.
fn preset_command(id: &str) -> String {
    debug_assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
    format!("shojiscreens preset --id {id}")
}

/// What a recorded key does: refused, or saved as the preset's keyboard shortcut.
fn on_recorded(ui: &SettingsWindow, s: &mut State, event: Event) {
    let Some(preset) = s.recording.as_ref().map(|(id, _)| id.clone()) else {
        return;
    };
    let french = i18n::french();
    let c = match event {
        Event::Held(c) => {
            let held = c.label(french);
            let held = if held.is_empty() {
                held
            } else {
                format!("{held} + …")
            };
            ui.set_shortcut_held(held.into());
            return;
        }
        Event::Cancelled | Event::Tabbed => return stop_recording(ui, s),
        Event::Pressed(c) => c,
    };
    ui.set_shortcut_held(SharedString::new());
    let key = c.label(french);
    // Refusals that leave recording on: another key may do.
    if !hotkeys::known_key(c.vk) {
        return show_shortcut_message(
            ui,
            false,
            tr("Choose a letter, a digit, an F key or an arrow."),
        );
    }
    if !c.alt && !c.win {
        return show_shortcut_message(ui, false, tr("Add Alt or Win to that key."));
    }
    // Alt alone with a key is an app's: Alt + F4 closes windows, Alt + a letter opens menus.
    if !c.win && !c.ctrl && !c.shift {
        return show_shortcut_message(
            ui,
            false,
            tr("Alt alone is not enough: add Ctrl, Shift or Win."),
        );
    }
    if let Some(typed) = c.typed_character() {
        let text = tr("On your keyboard, {key} types {char}. Choose another one.")
            .replace("{key}", &key)
            .replace("{char}", &typed);
        return show_shortcut_message(ui, false, &text);
    }
    stop_recording(ui, s);
    if c.places_windows() {
        let text =
            tr("ShojiScreens uses {key} to place windows. The keyboard shortcut stays as it was.")
                .replace("{key}", &key);
        return show_shortcut_message(ui, false, &text);
    }
    // The preset recording began for, even if another one is shown now.
    let Some(i) = s.settings.presets.iter().position(|p| p.id == preset) else {
        return;
    };
    let other = s
        .settings
        .presets
        .iter()
        .enumerate()
        .find(|(j, p)| *j != i && Combo::parse(&p.shortcut) == Some(c));
    if let Some((_, other)) = other {
        let text =
            tr("The preset {name} already uses {key}. The keyboard shortcut stays as it was.")
                .replace("{name}", &other.name)
                .replace("{key}", &key);
        return show_shortcut_message(ui, false, &text);
    }
    if Combo::parse(&s.settings.presets[i].shortcut) == Some(c) {
        return show_shortcut_message(ui, true, tr("Saved."));
    }
    // Tried before ShojiScreens takes it, which it does once it is saved.
    let free = c.available();
    s.settings.presets[i].shortcut = c.to_setting();
    save(ui, s);
    shortcuts_changed(ui);
    show_activate_from(ui, s);
    if free {
        show_shortcut_message(ui, true, tr("Saved."));
    } else {
        let text = tr("Saved, but another app uses {key}: it does nothing for now.")
            .replace("{key}", &key);
        show_shortcut_message(ui, false, &text);
    }
}

fn stop_recording(ui: &SettingsWindow, s: &mut State) {
    recorder::finish();
    s.recording = None;
    ui.set_shortcut_recording(false);
    ui.set_shortcut_held(SharedString::new());
    // The background app takes its keys again.
    shortcuts_changed(ui);
}

fn show_shortcut_message(ui: &SettingsWindow, ok: bool, text: &str) {
    ui.set_shortcut_message_ok(ok);
    ui.set_shortcut_message(text.into());
}

/// Tells the background app the keyboard shortcuts changed, and shows the keys that place
/// windows another app holds. Without the background app, there is nothing to show.
fn shortcuts_changed(ui: &SettingsWindow) {
    let taken = tell_background(0);
    let french = i18n::french();
    let keys: Vec<String> = hotkeys::zone_keys()
        .into_iter()
        .filter(|(id, _, _)| taken.is_some_and(|t| t & hotkeys::bit(*id) != 0))
        .map(|(_, c, _)| c.label(french))
        .collect();
    ui.set_keys_taken_count(keys.len() as i32);
    ui.set_keys_taken(keys.join(", ").into());
}

/// Sends `app::WM_SHORTCUTS` to the background app, when it runs, and returns its answer.
fn tell_background(wparam: usize) -> Option<u32> {
    let app = crate::cli::background()?;
    let mut answer = 0usize;
    let sent = unsafe {
        SendMessageTimeoutW(
            app,
            crate::app::WM_SHORTCUTS,
            WPARAM(wparam),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut answer),
        )
    };
    (sent.0 != 0).then_some(answer as u32)
}

/// "Activate it from": the preset's keyboard shortcut and whether it has a desktop shortcut.
fn show_activate_from(ui: &SettingsWindow, s: &State) {
    let preset = s.current_preset();
    let key = preset
        .and_then(|p| Combo::parse(&p.shortcut))
        .map(|c| c.label(i18n::french()))
        .unwrap_or_default();
    ui.set_preset_shortcut(key.into());
    ui.set_desktop_shortcut(preset.is_some_and(|p| !desktop::find(&p.id, &p.name).is_empty()));
}

// What a rename or a dialog did, shown by the preset's name: see `name-flash` in settings.slint.
const NAME_SAVED: i32 = 1;
const NAME_KEPT: i32 = 2;
const NAME_CREATED: i32 = 3;
const NAME_CANCELLED: i32 = 4;

/// Shows a notice for a few seconds; "activating" stays until the result replaces it.
fn notify(ui: &SettingsWindow, kind: i32, text: String) {
    ui.set_notice(kind);
    ui.set_notice_text(text.clone().into());
    if kind == NOTICE_ACTIVATING {
        return;
    }
    let weak = ui.as_weak();
    Timer::single_shot(Duration::from_secs(5), move || {
        // Unless a newer notice replaced it.
        if let Some(ui) = weak.upgrade()
            && ui.get_notice() == kind
            && ui.get_notice_text() == text.as_str()
        {
            ui.set_notice(0);
        }
    });
}

/// Activates a preset in its own process, as the tray menu does: launched apps can take seconds
/// to appear, and the activation carries on if this window closes. Returns what it reported.
fn activate_elsewhere(name: &str) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    // One file per activation: two can run at once.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let log = std::env::temp_dir().join(format!(
        "shojiscreens-preset-{}-{stamp}.txt",
        std::process::id()
    ));
    let file = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let status = std::process::Command::new(exe)
        .args(["preset", name])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(file)
        .status()
        .map_err(|e| e.to_string())?;
    let report = std::fs::read_to_string(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    if status.success() {
        return Ok(());
    }
    let lines: Vec<&str> = report
        .lines()
        .map(|l| l.trim_start_matches("error: ").trim())
        .filter(|l| !l.is_empty())
        .collect();
    Err(lines.join("; "))
}

fn add_preset(ui: &SettingsWindow, s: &mut State, mut preset: Preset) {
    preset.id = s.settings.free_preset_id();
    s.settings.presets.push(preset);
    s.preset = Some(s.settings.presets.len() - 1);
    s.presets.reset();
    save(ui, s);
    show_presets(ui, s);
    show_preset_name(ui, s);
}

/// The apps of a monitor once it has a grid whose zones take windows or not, as
/// `Layout::usable` says. Each app keeps its zone when the grid has it and it takes windows; the
/// others (those kept aside already included) fill the free zones in turn, and any left over are
/// kept aside, numbered after the grid's zones.
fn plan(zones: &BTreeMap<usize, Slot>, usable: &[bool]) -> Plan {
    let count = usable.len();
    let takes = |z: usize| z.checked_sub(1).and_then(|i| usable.get(i)) == Some(&true);
    let mut out: BTreeMap<usize, Slot> = zones
        .iter()
        .filter(|(z, _)| takes(**z))
        .map(|(&z, slot)| (z, slot.clone()))
        .collect();
    let kept = out.len();
    let mut moved = Vec::new();
    let mut aside = Vec::new();
    let mut free = (1..=count).filter(|&z| takes(z) && !zones.contains_key(&z));
    for slot in zones
        .iter()
        .filter(|(z, _)| !takes(**z))
        .map(|(_, slot)| slot)
    {
        match free.next() {
            Some(z) => {
                moved.push((slot.clone(), z));
                out.insert(z, slot.clone());
            }
            None => {
                aside.push(slot.clone());
                out.insert(count + aside.len(), slot.clone());
            }
        }
    }
    let empty = (1..=count)
        .filter(|&z| takes(z) && !out.contains_key(&z))
        .collect();
    Plan {
        zones: out,
        kept,
        moved,
        aside,
        empty,
    }
}

/// What `plan` does to a monitor's apps.
struct Plan {
    zones: BTreeMap<usize, Slot>,
    /// How many apps keep their zone.
    kept: usize,
    /// Apps that get an empty zone, with its number.
    moved: Vec<(Slot, usize)>,
    aside: Vec<Slot>,
    /// Zones left without an app.
    empty: Vec<usize>,
}

fn open_zone(ui: &SettingsWindow, s: &mut State, id: String, zone: usize) {
    s.presets.reset();
    s.presets.zone = Some((id.clone(), zone));
    s.presets.monitor = Some(id);
    s.presets.windows = apps::windows();
    show_preset(ui, s);
    show_zone(ui, s);
}

/// Puts an app in the zone being edited, in place of the one there.
fn assign(ui: &SettingsWindow, s: &mut State, app: &App, launch_if_closed: bool) {
    let Some((id, zone)) = s.presets.zone.clone() else {
        return;
    };
    let slot = Slot {
        app: app.exe.clone(),
        name: app.name.clone(),
        launch: app.launch.clone(),
        launch_if_closed,
        ..Default::default()
    };
    if let Some(m) = s.preset_monitor_mut(&id) {
        m.used = true;
        m.zones.insert(zone, slot);
    }
    save(ui, s);
    show_presets(ui, s);
}

/// The group of a built-in layout in the grid list: 1 columns, 2 rows, 3 grids, 4 other.
fn kind_of(l: &Layout) -> i32 {
    let flat = |s: &Split| s.parts.iter().all(|p| p.split.is_none());
    let root = &l.root;
    if flat(root) {
        return if root.dir == Dir::Columns { 1 } else { 2 };
    }
    // A grid: every part split the other way into the same number of zones.
    let cells = |p: &Part| {
        p.split
            .as_ref()
            .filter(|s| s.dir != root.dir && flat(s))
            .map(|s| s.parts.len())
    };
    let first = root.parts.first().and_then(cells);
    if first.is_some() && root.parts.iter().all(|p| cells(p) == first) {
        3
    } else {
        4
    }
}

/// An app offered for a zone.
#[derive(Clone)]
struct App {
    exe: String,
    launch: String,
    name: String,
}

/// What the Presets tab shows besides the settings themselves.
#[derive(Default)]
struct PresetsTab {
    /// Monitor ids in the order of `preset-monitors`: the connected ones, then the
    /// disconnected ones the preset uses.
    monitors: Vec<String>,
    /// The rows of `assigned-apps`: monitor id, zone, and whether it is kept aside.
    assigned: Vec<(String, usize, bool)>,
    /// The monitor shown in the panel, also while one of its zones or a new grid for it is.
    monitor: Option<String>,
    /// A new grid being tried for a monitor: the monitor id and the layout id.
    change: Option<(String, String)>,
    /// The zone being given an app: a monitor id and a zone number.
    zone: Option<(String, usize)>,
    app_query: String,
    /// Open windows when the zone was opened, the most recently used first.
    windows: Vec<AppWindow>,
    /// The rows of `open-apps` and `other-apps`.
    open: Vec<App>,
    others: Vec<App>,
    /// Programs picked with "Browse" while the window is open.
    browsed: Vec<App>,
    /// Names and icons by what starts the app: reading them takes a few milliseconds.
    looks: HashMap<String, (String, Image)>,
    /// The "New preset" dialog, while it is open.
    new: Option<NewPreset>,
    /// The "Capture my windows" dialog, while it is open.
    capture: Option<CaptureDraft>,
}

/// What the "New preset" dialog will create: each connected monitor, with whether the preset
/// uses it and its layout id, and the one whose layout the dialog shows.
struct NewPreset {
    monitors: Vec<(String, bool, String)>,
    focus: usize,
}

/// What "Capture my windows" found, and what the user leaves out of the preset.
struct CaptureDraft {
    found: presets::Capture,
    /// Monitors left aside, by id.
    off: HashSet<String>,
    /// Zones whose window is left aside: a monitor id and a zone number.
    dropped: HashSet<(String, usize)>,
}

impl CaptureDraft {
    fn new(found: presets::Capture) -> Self {
        Self {
            found,
            off: HashSet::new(),
            dropped: HashSet::new(),
        }
    }

    /// The monitors of the preset to create: only the apps kept, and a monitor left aside, or
    /// whose apps all are, unused.
    fn monitors(&self) -> BTreeMap<String, PresetMonitor> {
        let mut out = self.found.monitors.clone();
        for (id, m) in &mut out {
            m.zones
                .retain(|&z, _| !self.off.contains(id) && !self.dropped.contains(&(id.clone(), z)));
            m.used = !m.zones.is_empty();
        }
        out
    }
}

impl PresetsTab {
    /// Back to the preset's overview, as when it is selected.
    fn reset(&mut self) {
        self.monitor = None;
        self.change = None;
        self.zone = None;
        self.app_query.clear();
    }

    fn look(&mut self, launch: &str, exe: &str) -> (String, Image) {
        let key = if launch.is_empty() { exe } else { launch };
        self.looks
            .entry(key.to_string())
            .or_insert_with(|| {
                let icon = apps::icon(launch, 48)
                    .map(|(w, h, pixels)| {
                        Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&pixels, w, h))
                    })
                    .unwrap_or_default();
                (apps::display_name(launch, exe), icon)
            })
            .clone()
    }

    /// A zone's app, by the name saved with it when there is one.
    fn look_slot(&mut self, slot: &Slot) -> (String, Image) {
        let (name, icon) = self.look(&slot.launch, &slot.app);
        let name = if slot.name.is_empty() {
            name
        } else {
            slot.name.clone()
        };
        (name, icon)
    }
}

impl State {
    fn current_preset(&self) -> Option<&Preset> {
        self.settings.presets.get(self.preset?)
    }

    fn preset_mut(&mut self) -> Option<&mut Preset> {
        self.settings.presets.get_mut(self.preset?)
    }

    /// A monitor of the current preset, added unused with its first layout on first change.
    fn preset_monitor_mut(&mut self, id: &str) -> Option<&mut PresetMonitor> {
        let layout = self.settings.first_layout(id);
        let name = self
            .monitors
            .iter()
            .find(|m| m.id == id)
            .map(|m| m.name.clone());
        let m = self
            .preset_mut()?
            .monitors
            .entry(id.to_string())
            .or_insert_with(|| PresetMonitor {
                layout,
                ..Default::default()
            });
        if let Some(name) = name {
            m.name = name;
        }
        Some(m)
    }

    fn zone_slot_mut(&mut self) -> Option<&mut Slot> {
        let (id, zone) = self.presets.zone.clone()?;
        self.preset_mut()?
            .monitors
            .get_mut(&id)?
            .zones
            .get_mut(&zone)
    }
}

impl State {
    /// The layout the editor shows: the new one being made, or the selected one.
    fn selected(&self) -> Layout {
        if let Some(draft) = &self.draft {
            return draft.clone();
        }
        let all = self.settings.all_layouts();
        all[self.layout.min(all.len() - 1)].clone()
    }

    fn is_builtin(&self) -> bool {
        self.draft.is_none() && self.layout < layout::builtins().len()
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
        if self.draft.is_some() {
            return self.draft.as_mut();
        }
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

    /// Changes the selected layout's space or its zones' settings. A built-in layout keeps them
    /// in the settings, since its lines and zones are fixed.
    fn tweak(&mut self, f: impl FnOnce(&mut Layout)) {
        if let Some(l) = self.custom_mut() {
            f(l);
            return;
        }
        let mut l = self.selected();
        f(&mut l);
        self.settings.set_builtin(&l);
    }

    /// Changes the space the panel shows: the selected zone's, or the whole layout's.
    fn edit_space(&mut self, f: impl FnOnce(&mut Spacing)) {
        let zone = self.zone;
        self.tweak(|l| match zone {
            Some(z) => {
                if let Some(part) = l.zone_mut(z) {
                    f(&mut part.space);
                }
            }
            None => f(&mut l.spacing),
        });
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

fn show_presets(ui: &SettingsWindow, s: &mut State) {
    let items: Vec<PresetItem> = s
        .settings
        .presets
        .iter()
        .map(|p| PresetItem {
            name: p.name.clone().into(),
            apps: s.settings.placed_apps(p) as i32,
        })
        .collect();
    ui.set_preset_items(model(items));
    ui.set_selected_preset(s.preset.map_or(-1, |p| p as i32));
    show_preset(ui, s);
    show_zone(ui, s);
}

fn show_preset_name(ui: &SettingsWindow, s: &State) {
    ui.set_preset_name(
        s.current_preset()
            .map(|p| p.name.clone())
            .unwrap_or_default()
            .into(),
    );
    // Messages belong to the preset they were about.
    ui.set_shortcut_message(SharedString::new());
    ui.set_command_copied(SharedString::new());
    show_activate_from(ui, s);
}

/// The map, the panel on the right and what activating the preset does.
fn show_preset(ui: &SettingsWindow, s: &mut State) {
    let Some(preset) = s.current_preset().cloned() else {
        return;
    };
    let mut ids: Vec<String> = s.monitors.iter().map(|m| m.id.clone()).collect();
    for (id, m) in &preset.monitors {
        if m.used && !ids.contains(id) {
            ids.push(id.clone());
        }
    }
    let (places, _) = arrangement(&s.monitors);
    let mut views = Vec::new();
    let mut assigned = Vec::new();
    let mut starts = Vec::new();
    for id in &ids {
        let connected = s.monitors.iter().position(|m| &m.id == id);
        let pm = preset.monitors.get(id);
        let used = pm.is_some_and(|m| m.used);
        let layout = pm
            .and_then(|m| s.settings.layout(&m.layout))
            .or_else(|| s.settings.layout(&s.settings.first_layout(id)))
            .unwrap_or_else(|| layout::builtins().remove(0));
        let usable = layout.usable();
        let slots = pm.map(|m| m.zones.clone()).unwrap_or_default();
        // A grid being tried shows on the map with the apps it would get, until it is confirmed.
        let tried = s
            .presets
            .change
            .as_ref()
            .filter(|(m, _)| m == id)
            .and_then(|(_, l)| s.settings.layout(l));
        let previewing = tried.is_some();
        let (shown, shown_slots) = match tried {
            Some(l) => {
                let zones = plan(&slots, &l.usable()).zones;
                (l, zones)
            }
            None => (layout, slots.clone()),
        };
        let name = match connected {
            Some(i) => s.monitors[i].name.clone(),
            None => pm
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| tr("Disconnected monitor").into()),
        };
        let title = match connected {
            Some(i) => format!("{} · {}", s.monitors[i].number, name),
            None => name.clone(),
        };

        let mut zones = Vec::new();
        if used && connected.is_some() {
            // Empty space takes no app: it is left out of the map.
            let shown_usable = shown.usable();
            for (i, f) in shown.fractions().0.iter().enumerate() {
                if !shown_usable[i] {
                    continue;
                }
                let n = i + 1;
                let (app, icon) = shown_slots
                    .get(&n)
                    .map(|slot| s.presets.look_slot(slot))
                    .unwrap_or_default();
                zones.push(PresetZone {
                    x: f.x as f32,
                    y: f.y as f32,
                    w: f.w as f32,
                    h: f.h as f32,
                    number: n as i32,
                    app: app.into(),
                    icon,
                    selected: !previewing && s.presets.zone == Some((id.clone(), n)),
                });
            }
        }
        let mut aside = Vec::new();
        for (&zone, slot) in slots.iter().filter(|_| used) {
            let (app, icon) = s.presets.look_slot(slot);
            let off = zone.checked_sub(1).and_then(|i| usable.get(i)) != Some(&true);
            if off {
                aside.push(app.clone());
            } else if slot.launch_if_closed {
                starts.push(app.clone());
            }
            let row = AssignedApp {
                name: app.into(),
                icon,
                monitor: name.clone().into(),
                zone: zone as i32,
                aside: off,
                launch: slot.launch_if_closed,
            };
            assigned.push((row, (id.clone(), zone, off)));
        }

        let (x, y, w, h) = connected.map_or((0.0, 0.0, 0.0, 0.0), |i| places[i]);
        views.push(PresetMonitorView {
            title: title.into(),
            detail: connected
                .map(|i| {
                    let a = s.monitors[i].area;
                    format!("{} × {}", a.right - a.left, a.bottom - a.top)
                })
                .unwrap_or_default()
                .into(),
            primary: connected.is_some_and(|i| s.monitors[i].primary),
            connected: connected.is_some(),
            x,
            y,
            w,
            h,
            ratio: thumb_ratio(connected.map_or(16.0 / 9.0, |i| ratio(&s.monitors[i]))),
            used,
            layout_name: shown.name.clone().into(),
            placed: zones.iter().filter(|z| !z.app.is_empty()).count() as i32,
            zones: model(zones),
            aside: aside.join(", ").into(),
            previewing,
        });
    }
    // The apps kept aside last: they have no zone to open.
    assigned.sort_by_key(|(row, _)| row.aside);
    let (rows, keys): (Vec<AssignedApp>, Vec<_>) = assigned.into_iter().unzip();
    s.presets.assigned = keys;

    // The panel shows the preset, or a monitor, a grid tried for it or one of its zones.
    let panel_monitor = s
        .presets
        .monitor
        .as_ref()
        .and_then(|id| ids.iter().position(|m| m == id));
    if panel_monitor.is_none() {
        s.presets.reset();
    }
    let panel = if s.presets.zone.is_some() {
        3
    } else if s.presets.change.is_some() {
        2
    } else if s.presets.monitor.is_some() {
        1
    } else {
        0
    };
    ui.set_preset_panel(panel);
    ui.set_panel_monitor(panel_monitor.unwrap_or(0) as i32);
    ui.set_panel_used(panel_monitor.is_some_and(|i| views[i].used));
    ui.set_preset_used(views.iter().filter(|v| v.used).count() as i32);
    ui.set_preset_apps(s.settings.placed_apps(&preset) as i32);
    ui.set_preset_start_count(starts.len() as i32);
    ui.set_preset_starts(starts.join(", ").into());
    ui.set_preset_monitors(model(views));
    ui.set_assigned_apps(model(rows));
    s.presets.monitors = ids;
    show_change(ui, s);
}

/// The grids offered for a monitor, the one tried chosen, and what changing to it would do.
fn show_change(ui: &SettingsWindow, s: &mut State) {
    let Some((id, tried)) = s.presets.change.clone() else {
        return;
    };
    let monitor = s.monitors.iter().find(|m| m.id == id);
    ui.set_picker_ratio(thumb_ratio(monitor.map_or(16.0 / 9.0, ratio)));
    let slots = s
        .current_preset()
        .and_then(|p| p.monitors.get(&id))
        .map(|m| m.zones.clone())
        .unwrap_or_default();
    let current = s
        .current_preset()
        .and_then(|p| p.monitors.get(&id))
        .map_or_else(|| s.settings.first_layout(&id), |m| m.layout.clone());
    ui.set_grid_groups(group_model(layout_groups(
        &s.settings,
        |_| true,
        |l| l.id == tried,
    )));
    ui.set_change_current_name(
        s.settings
            .layout(&current)
            .map(|l| l.name)
            .unwrap_or_default()
            .into(),
    );
    let mut notes = Vec::new();
    if tried == current {
        notes.push(ChangeNote {
            kind: 4,
            ..Default::default()
        });
    } else {
        let usable = s
            .settings
            .layout(&tried)
            .map_or_else(Vec::new, |l| l.usable());
        let plan = plan(&slots, &usable);
        if plan.kept > 0 {
            notes.push(ChangeNote {
                kind: 0,
                count: plan.kept as i32,
                ..Default::default()
            });
        }
        for (slot, zone) in &plan.moved {
            notes.push(ChangeNote {
                kind: 1,
                app: s.presets.look_slot(slot).0.into(),
                zone: *zone as i32,
                ..Default::default()
            });
        }
        for slot in &plan.aside {
            notes.push(ChangeNote {
                kind: 2,
                app: s.presets.look_slot(slot).0.into(),
                ..Default::default()
            });
        }
        if !plan.empty.is_empty() {
            let zones: Vec<String> = plan.empty.iter().map(|z| z.to_string()).collect();
            notes.push(ChangeNote {
                kind: 3,
                count: zones.len() as i32,
                zones: zones.join(", ").into(),
                ..Default::default()
            });
        }
    }
    ui.set_change_current(current.into());
    ui.set_change_notes(model(notes));
}

/// The zones of a layout that take windows, numbered from 1, for the map of a dialog.
fn draft_zones(layout: &Layout) -> Vec<DraftZone> {
    let usable = layout.usable();
    layout
        .fractions()
        .0
        .iter()
        .enumerate()
        .filter(|&(i, _)| usable[i])
        .map(|(i, f)| DraftZone {
            x: f.x as f32,
            y: f.y as f32,
            w: f.w as f32,
            h: f.h as f32,
            number: i as i32 + 1,
            ..Default::default()
        })
        .collect()
}

/// A monitor drawn where it sits on the map of a dialog.
fn draft_monitor(s: &State, id: &str) -> DraftMonitor {
    let (places, _) = arrangement(&s.monitors);
    let i = s.monitors.iter().position(|m| m.id == id);
    let (x, y, w, h) = i.map_or((0.0, 0.0, 0.0, 0.0), |i| places[i]);
    DraftMonitor {
        title: i
            .map(|i| format!("{} · {}", s.monitors[i].number, s.monitors[i].name))
            .unwrap_or_default()
            .into(),
        x,
        y,
        w,
        h,
        ..Default::default()
    }
}

/// The "New preset" dialog: the monitors and their grids, and the grids of the one shown.
fn show_new_preset(ui: &SettingsWindow, s: &State) {
    let Some(new) = &s.presets.new else {
        return;
    };
    let views: Vec<DraftMonitor> = new
        .monitors
        .iter()
        .map(|(id, used, layout)| {
            let layout = s.settings.layout(layout);
            DraftMonitor {
                on: *used,
                found: true,
                layout_name: layout
                    .as_ref()
                    .map(|l| l.name.clone())
                    .unwrap_or_default()
                    .into(),
                zones: model(
                    layout
                        .filter(|_| *used)
                        .map(|l| draft_zones(&l))
                        .unwrap_or_default(),
                ),
                ..draft_monitor(s, id)
            }
        })
        .collect();
    let shown = new.monitors.get(new.focus);
    let shape = shown
        .and_then(|(id, ..)| s.monitors.iter().find(|m| &m.id == id))
        .map_or(16.0 / 9.0, ratio);
    ui.set_new_preset_grids(group_model(layout_groups(
        &s.settings,
        |_| true,
        |l| shown.is_some_and(|(_, used, id)| *used && l.id == *id),
    )));
    ui.set_new_preset_ratio(thumb_ratio(shape));
    ui.set_new_preset_focus(new.focus as i32);
    ui.set_new_preset_used(new.monitors.iter().filter(|m| m.1).count() as i32);
    ui.set_new_preset_monitors(model(views));
}

/// The "Capture my windows" dialog: what was found on each monitor, what the user leaves aside,
/// and the windows in no zone.
fn show_capture(ui: &SettingsWindow, s: &mut State) {
    // Put back at the end: the names and icons below need the tab mutably.
    let Some(c) = s.presets.capture.take() else {
        return;
    };
    let mut views = Vec::new();
    for m in &s.monitors {
        let found = c.found.monitors.get(&m.id);
        let layout = found.and_then(|f| s.settings.layout(&f.layout));
        let on = found.is_some() && !c.off.contains(&m.id);
        let mut zones = Vec::new();
        if let (Some(f), Some(l), true) = (found, &layout, on) {
            for mut z in draft_zones(l) {
                if let Some(slot) = f.zones.get(&(z.number as usize)) {
                    let (app, icon) = s.presets.look_slot(slot);
                    z.app = app.into();
                    z.icon = icon;
                    z.kept = !c.dropped.contains(&(m.id.clone(), z.number as usize));
                }
                zones.push(z);
            }
        }
        views.push(DraftMonitor {
            on,
            found: found.is_some(),
            layout_name: layout.map(|l| l.name).unwrap_or_default().into(),
            zones: model(zones),
            windows: found.map_or(0, |f| f.zones.len()) as i32,
            aside: c.dropped.iter().filter(|(id, _)| *id == m.id).count() as i32,
            ..draft_monitor(s, &m.id)
        });
    }
    let loose: Vec<LooseWindow> = c
        .found
        .elsewhere
        .iter()
        .map(|(w, why)| {
            let (name, icon) = s.presets.look(&w.launch, &w.exe);
            LooseWindow {
                name: name.into(),
                icon,
                why: match why {
                    presets::Elsewhere::OutsideZones => 0,
                    presets::Elsewhere::Minimized => 1,
                    presets::Elsewhere::Maximized => 2,
                },
            }
        })
        .collect();
    let kept = c.monitors();
    ui.set_capture_monitors(model(views));
    ui.set_capture_windows(model(loose));
    ui.set_capture_found(!c.found.monitors.is_empty());
    ui.set_capture_kept(kept.values().map(|m| m.zones.len()).sum::<usize>() as i32);
    ui.set_capture_kept_monitors(kept.values().filter(|m| m.used).count() as i32);
    s.presets.capture = Some(c);
}

/// Every layout that `shown` keeps, by group: 1 columns, 2 rows, 3 grids, 4 other built-ins,
/// 5 the user's. `chosen` marks the ones to highlight.
fn layout_groups(
    settings: &Settings,
    shown: impl Fn(&Layout) -> bool,
    chosen: impl Fn(&Layout) -> bool,
) -> Vec<(i32, Vec<LayoutItem>)> {
    let builtins = layout::builtins().len();
    let all = settings.all_layouts();
    (1..=5)
        .map(|kind| {
            let grids = all
                .iter()
                .enumerate()
                .filter(|&(i, l)| shown(l) && kind == if i < builtins { kind_of(l) } else { 5 })
                .map(|(i, l)| LayoutItem {
                    chosen: chosen(l),
                    ..item(l, i < builtins)
                })
                .collect();
            (kind, grids)
        })
        .collect()
}

/// The groups that hold a layout, for a grid list.
fn group_model(groups: Vec<(i32, Vec<LayoutItem>)>) -> ModelRc<GridGroup> {
    model(
        groups
            .into_iter()
            .filter(|(_, grids)| !grids.is_empty())
            .map(|(kind, grids)| GridGroup {
                kind,
                grids: model(grids),
            })
            .collect(),
    )
}

/// A grid for the "New layout" dialog, named after its size until the user names it.
fn new_grid(cols: i32, rows: i32) -> Layout {
    let name = format!("{} {cols} × {rows}", tr("Grid"));
    Layout::grid("", &name, cols.max(1) as usize, rows.max(1) as usize)
}

/// Moves the item at `from` to `to`, shifting those between. Out-of-range places change nothing.
fn move_item<T>(list: &mut Vec<T>, from: i32, to: i32) {
    let (from, to) = (from as usize, to as usize);
    if from < list.len() && to < list.len() {
        let moved = list.remove(from);
        list.insert(to, moved);
    }
}

/// The panel of the zone being given an app.
fn show_zone(ui: &SettingsWindow, s: &mut State) {
    let Some((id, n)) = s.presets.zone.clone() else {
        return;
    };
    let slot = s
        .current_preset()
        .and_then(|p| p.monitors.get(&id)?.zones.get(&n))
        .cloned();
    let (app, icon) = slot
        .as_ref()
        .map(|slot| s.presets.look_slot(slot))
        .unwrap_or_default();
    ui.set_zone_number(n as i32);
    ui.set_zone_app(app.into());
    ui.set_zone_icon(icon);
    ui.set_zone_filled(slot.is_some());
    ui.set_zone_filter(
        slot.as_ref()
            .map(|s| s.title.clone())
            .unwrap_or_default()
            .into(),
    );
    ui.set_zone_launch(slot.is_some_and(|s| s.launch_if_closed));
    ui.set_app_query(s.presets.app_query.clone().into());
    show_apps(ui, s);
}

/// The apps offered for the zone being edited, matching the search: those with an open window,
/// one row each, then the other programs of the presets and those browsed for.
fn show_apps(ui: &SettingsWindow, s: &mut State) {
    let current = s.presets.zone.clone().and_then(|(id, n)| {
        let p = s.current_preset()?;
        Some(p.monitors.get(&id)?.zones.get(&n)?.app.clone())
    });
    let mut open: Vec<App> = Vec::new();
    for w in s.presets.windows.clone() {
        if !open.iter().any(|a| a.exe == w.exe) {
            let name = s.presets.look(&w.launch, &w.exe).0;
            open.push(App {
                exe: w.exe,
                launch: w.launch,
                name,
            });
        }
    }
    let known: Vec<(String, String, String)> = s
        .settings
        .presets
        .iter()
        .flat_map(|p| p.monitors.values())
        .flat_map(|m| m.zones.values())
        .map(|slot| (slot.app.clone(), slot.launch.clone(), slot.name.clone()))
        .chain(
            s.presets
                .browsed
                .iter()
                .map(|a| (a.exe.clone(), a.launch.clone(), a.name.clone())),
        )
        .collect();
    let mut others: Vec<App> = Vec::new();
    for (exe, launch, name) in known {
        if open
            .iter()
            .chain(&others)
            .any(|a| a.exe.eq_ignore_ascii_case(&exe))
        {
            continue;
        }
        let name = if name.is_empty() {
            s.presets.look(&launch, &exe).0
        } else {
            name
        };
        others.push(App { exe, launch, name });
    }
    others.sort_by_key(|a| a.name.to_lowercase());

    let query = s.presets.app_query.trim().to_lowercase();
    let wanted = |a: &App| {
        query.is_empty() || a.name.to_lowercase().contains(&query) || a.exe.contains(&query)
    };
    open.retain(wanted);
    others.retain(wanted);
    let mut choices = |list: &[App]| -> Vec<AppChoice> {
        list.iter()
            .map(|a| AppChoice {
                name: a.name.clone().into(),
                detail: a.exe.clone().into(),
                icon: s.presets.look(&a.launch, &a.exe).1,
                selected: current
                    .as_ref()
                    .is_some_and(|c| c.eq_ignore_ascii_case(&a.exe)),
            })
            .collect()
    };
    ui.set_open_apps(model(choices(&open)));
    ui.set_other_apps(model(choices(&others)));
    s.presets.open = open;
    s.presets.others = others;
}

fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

/// Where each monitor sits in the box around them all, in fractions, and that box's ratio.
fn arrangement(monitors: &[Monitor]) -> (Vec<(f32, f32, f32, f32)>, f32) {
    let union = monitors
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
    let places = monitors
        .iter()
        .map(|m| {
            (
                (m.area.left - l) as f32 / w,
                (m.area.top - t) as f32 / h,
                (m.area.right - m.area.left) as f32 / w,
                (m.area.bottom - m.area.top) as f32 / h,
            )
        })
        .collect();
    (places, w / h)
}

/// The shape of a monitor's work area: width over height.
fn ratio(m: &Monitor) -> f32 {
    (m.work.right - m.work.left) as f32 / (m.work.bottom - m.work.top).max(1) as f32
}

fn show_monitors(ui: &SettingsWindow, s: &State) {
    let (places, arrangement_ratio) = arrangement(&s.monitors);
    let items: Vec<MonitorItem> = s
        .monitors
        .iter()
        .zip(places)
        .map(|(m, (x, y, w, h))| MonitorItem {
            name: m.name.clone().into(),
            number: m.number as i32,
            primary: m.primary,
            x,
            y,
            w,
            h,
        })
        .collect();
    ui.set_monitors(ModelRc::new(VecModel::from(items)));
    ui.set_arrangement_ratio(arrangement_ratio);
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
    let favorites = s.settings.favorites(id);
    let in_bar = |l: &Layout| favorites.iter().any(|f| f.id == l.id);
    ui.set_snap_groups(group_model(layout_groups(&s.settings, |_| true, in_bar)));
    let keyboard = s.settings.keyboard_layout(id);
    let chosen = |l: &Layout| keyboard.as_ref().is_some_and(|k| k.id == l.id);
    let pick = |l: &Layout| LayoutItem {
        chosen: chosen(l),
        ..item(l, false)
    };
    ui.set_keyboard_favorites(model(favorites.iter().map(pick).collect()));
    let others: Vec<LayoutItem> = s
        .settings
        .all_layouts()
        .iter()
        .filter(|l| !in_bar(l))
        .map(pick)
        .collect();
    ui.set_keyboard_others(model(others));
    if let Some(k) = &keyboard {
        ui.set_keyboard_layout(item(k, false));
        ui.set_keyboard_count(k.zone_count().min(9) as i32);
    }
    let favorites: Vec<LayoutItem> = favorites.iter().map(|l| item(l, false)).collect();
    ui.set_favorites(ModelRc::new(VecModel::from(favorites)));
}

fn spacing_view(sp: &Spacing) -> SpacingView {
    let v = |p: u32| p as i32;
    SpacingView {
        all_around: sp.all_around,
        all: v(sp.all),
        top: v(sp.top),
        right: v(sp.right),
        bottom: v(sp.bottom),
        left: v(sp.left),
        between: v(sp.between),
    }
}

/// Switching to each side for the first time starts every side from the space all around, so
/// that nothing moves.
fn set_all_around(sp: &mut Spacing, all: bool) {
    if !all && sp.all_around && [sp.top, sp.right, sp.bottom, sp.left, sp.between] == [0; 5] {
        (sp.top, sp.right, sp.bottom, sp.left, sp.between) =
            (sp.all, sp.all, sp.all, sp.all, sp.all);
    }
    sp.all_around = all;
}

fn set_side(sp: &mut Spacing, side: &str, v: i32) {
    let v = v.max(0) as u32;
    match side {
        "all" => sp.all = v,
        "top" => sp.top = v,
        "right" => sp.right = v,
        "bottom" => sp.bottom = v,
        "left" => sp.left = v,
        "between" => sp.between = v,
        _ => {}
    }
}

/// Where windows go with `layout` on the selected monitor, for the editor: the layout's space at
/// the screen edges in fractions of the work area (left, top, right, bottom), then each zone's
/// window in fractions of the zones' area, with its size in pixels. None for empty space.
fn editor_windows(layout: &Layout, s: &State) -> ([f32; 4], Vec<Option<(Frac, String)>>) {
    let Some(m) = s.monitors.get(s.monitor) else {
        let zones = layout.fractions().0;
        let usable = layout.usable();
        let windows = zones
            .into_iter()
            .zip(usable)
            .map(|(z, u)| u.then(|| (z, String::new())))
            .collect();
        return ([0.0; 4], windows);
    };
    let (work, scale) = (m.work, m.scale());
    let area = layout.area(work, scale);
    let part = |v: i32, of: i32| v as f32 / of.max(1) as f32;
    let (work_w, work_h) = (work.right - work.left, work.bottom - work.top);
    let insets = [
        part(area.left - work.left, work_w),
        part(area.top - work.top, work_h),
        part(work.right - area.right, work_w),
        part(work.bottom - area.bottom, work_h),
    ];
    let (w, h) = (
        f64::from((area.right - area.left).max(1)),
        f64::from((area.bottom - area.top).max(1)),
    );
    let windows = layout
        .windows(work, scale)
        .into_iter()
        .map(|r| {
            r.map(|r| {
                let frac = Frac {
                    x: f64::from(r.left - area.left) / w,
                    y: f64::from(r.top - area.top) / h,
                    w: f64::from(r.right - r.left) / w,
                    h: f64::from(r.bottom - r.top) / h,
                };
                (frac, format!("{} × {}", r.right - r.left, r.bottom - r.top))
            })
        })
        .collect();
    (insets, windows)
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
    let layout = s.selected();
    let (zones, dividers) = layout.fractions();
    let (insets, windows) = editor_windows(&layout, s);
    let zone_views = zones
        .iter()
        .zip(&windows)
        .enumerate()
        .map(|(i, (z, window))| {
            let (w, size) = window.clone().unwrap_or((*z, String::new()));
            ZoneView {
                x: z.x as f32,
                y: z.y as f32,
                w: z.w as f32,
                h: z.h as f32,
                number: i as i32 + 1,
                selected: s.zone == Some(i),
                empty: windows[i].is_none(),
                wx: w.x as f32,
                wy: w.y as f32,
                ww: w.w as f32,
                wh: w.h as f32,
                size: size.into(),
            }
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
    // What the selected zone allows: the last zone for windows stays one.
    let usable = layout.usable();
    let others = |z: usize| usable.iter().enumerate().any(|(i, u)| *u && i != z);
    let selected = s.zone.filter(|&z| z < usable.len());
    ui.set_zone_empty(selected.is_some_and(|z| !usable[z]));
    ui.set_zone_can_empty(selected.is_some_and(others));
    ui.set_zone_can_remove(selected.is_some_and(|z| usable.len() > 1 && (!usable[z] || others(z))));
    let space = match selected {
        Some(z) => layout.zone(z).map(|p| p.space).unwrap_or_default(),
        None => layout.spacing,
    };
    ui.set_editor_space(spacing_view(&space));
    let [left, top, right, bottom] = insets;
    ui.set_inset_left(left);
    ui.set_inset_top(top);
    ui.set_inset_right(right);
    ui.set_inset_bottom(bottom);
}

fn show_general(ui: &SettingsWindow, s: &State) {
    ui.set_start_with_windows(system::starts_with_windows());
    ui.set_windows_bar(system::windows_snap_bar_setting());
    ui.set_keyboard(s.settings.keyboard);
}

fn item(l: &Layout, builtin: bool) -> LayoutItem {
    let zones: Vec<Zone> = l
        .fractions()
        .0
        .iter()
        .zip(l.usable())
        .map(|(z, usable)| Zone {
            x: z.x as f32,
            y: z.y as f32,
            w: z.w as f32,
            h: z.h as f32,
            empty: !usable,
        })
        .collect();
    LayoutItem {
        id: l.id.clone().into(),
        name: l.name.clone().into(),
        builtin,
        zones: ModelRc::new(VecModel::from(zones)),
        chosen: false,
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
    use super::*;

    #[test]
    fn a_copied_command_names_the_preset_by_its_id() {
        let mut settings = Settings::default();
        settings
            .presets
            .push(Preset::named("Evil $(calc) \"`".into()));
        settings.give_ids();
        let id = settings.presets[0].id.clone();
        assert_eq!(
            preset_command(&id),
            format!("shojiscreens preset --id {id}")
        );
        assert!(
            preset_command(&id)
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || " -".contains(c))
        );
    }

    #[test]
    fn the_grid_list_groups_built_in_layouts_by_shape() {
        let kind =
            |id: &str| kind_of(&layout::builtins().into_iter().find(|l| l.id == id).unwrap());
        assert_eq!(kind("columns-2"), 1);
        assert_eq!(kind("two-thirds"), 1);
        assert_eq!(kind("rows-3"), 2);
        assert_eq!(kind("grid-3x2"), 3);
        assert_eq!(kind("half-and-quarters"), 4);
    }

    #[test]
    fn another_grid_keeps_zones_fills_empty_ones_then_keeps_the_rest_aside() {
        let app = |name: &str| Slot {
            app: format!("{name}.exe"),
            ..Default::default()
        };
        let apps = |zones: &BTreeMap<usize, Slot>| -> Vec<(usize, String)> {
            zones.iter().map(|(&z, s)| (z, s.app.clone())).collect()
        };
        // Zones 1, 3 and 4 hold an app; zone 5 holds one kept aside by a smaller grid.
        let zones: BTreeMap<usize, Slot> =
            [(1, app("a")), (3, app("c")), (4, app("d")), (5, app("e"))].into();

        let p = plan(&zones, &[true; 3]);
        assert_eq!(p.kept, 2);
        assert_eq!(p.moved.len(), 1, "d gets the empty zone 2");
        assert_eq!(p.moved[0].1, 2);
        assert_eq!(p.aside.len(), 1, "e has no zone left");
        assert!(p.empty.is_empty());
        assert_eq!(
            apps(&p.zones),
            [(1, "a.exe"), (2, "d.exe"), (3, "c.exe"), (4, "e.exe")].map(|(z, a)| (z, a.into()))
        );

        let p = plan(&zones, &[true; 6]);
        assert_eq!(p.kept, 4, "every app keeps its zone");
        assert_eq!(p.empty, [2, 6]);

        let p = plan(&zones, &[true]);
        assert_eq!(p.kept, 1);
        assert_eq!(p.aside.len(), 3);
        assert_eq!(p.zones.len(), 4, "nothing is lost");

        // Zone 1 became empty space: its app moves to the free zone 2, and none is offered zone 1.
        let p = plan(&zones, &[false, true, true, true, true]);
        assert_eq!(p.kept, 3);
        assert_eq!(p.moved.len(), 1);
        assert_eq!(p.moved[0].1, 2);
        assert!(
            p.empty.is_empty(),
            "empty space is not a zone without an app"
        );
        assert!(!p.zones.contains_key(&1));
    }

    #[test]
    fn a_capture_creates_only_what_the_user_keeps() {
        let monitor = |apps: &[(usize, &str)]| PresetMonitor {
            used: true,
            layout: "columns-3".into(),
            zones: apps
                .iter()
                .map(|&(z, app)| {
                    let slot = Slot {
                        app: app.into(),
                        ..Default::default()
                    };
                    (z, slot)
                })
                .collect(),
            ..Default::default()
        };
        let mut c = CaptureDraft::new(presets::Capture {
            monitors: [
                ("a".to_string(), monitor(&[(1, "x.exe"), (3, "y.exe")])),
                ("b".to_string(), monitor(&[(2, "z.exe")])),
            ]
            .into(),
            elsewhere: Vec::new(),
        });
        assert_eq!(
            c.monitors(),
            c.found.monitors,
            "everything found, by default"
        );

        c.dropped.insert(("a".into(), 3));
        c.off.insert("b".into());
        let kept = c.monitors();
        assert_eq!(kept["a"].zones.keys().collect::<Vec<_>>(), [&1]);
        assert!(kept["a"].used);
        assert!(
            !kept["b"].used && kept["b"].zones.is_empty(),
            "monitor left aside"
        );
        assert_eq!(kept["b"].layout, "columns-3");

        c.dropped.insert(("a".into(), 1));
        assert!(
            c.monitors().values().all(|m| !m.used),
            "nothing left to create"
        );
    }

    #[test]
    fn a_new_layout_is_shaped_apart_until_it_is_created() {
        let mut s = State {
            settings: Settings::default(),
            monitors: Vec::new(),
            monitor: 0,
            layout: 0,
            draft: None,
            zone: None,
            dividers: Vec::new(),
            zones_model: Rc::new(VecModel::default()),
            dividers_model: Rc::new(VecModel::default()),
            preset: None,
            presets: PresetsTab::default(),
            recording: None,
        };
        assert!(s.is_builtin(), "the first layout is a built-in one");
        s.draft = Some(new_grid(3, 2));
        assert!(!s.is_builtin(), "the draft can be shaped");
        s.custom_mut().unwrap().split_zone(0, Dir::Rows);
        assert_eq!(s.selected().fractions().0.len(), 7);
        assert!(s.settings.layouts.is_empty(), "nothing saved yet");
        s.draft = None;
        assert_eq!(
            s.selected().fractions().0.len(),
            2,
            "back to the selected layout"
        );
    }

    #[test]
    fn a_dragged_layout_lands_where_it_is_dropped() {
        let mut list = vec!['a', 'b', 'c', 'd'];
        move_item(&mut list, 0, 2);
        assert_eq!(list, ['b', 'c', 'a', 'd']);
        move_item(&mut list, 3, 0);
        assert_eq!(list, ['d', 'b', 'c', 'a']);
        move_item(&mut list, -1, 0);
        move_item(&mut list, 0, 4);
        assert_eq!(list, ['d', 'b', 'c', 'a'], "out of range: no change");
    }
}

//! The settings file, shared by the background app, the settings window and the command line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::{self, Layout, Spacing};

/// The snap bar's layouts until the user changes them.
const DEFAULT_FAVORITES: [&str; 4] = ["columns-2", "wide-center", "columns-4", "grid-2x2"];

fn default_favorites() -> Vec<String> {
    DEFAULT_FAVORITES.map(String::from).to_vec()
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The user's own layouts. Built-in layouts are not stored.
    pub layouts: Vec<Layout>,
    /// Layout ids of the snap bar, in order, on every monitor without its own list.
    pub favorites: Vec<String>,
    /// Per-monitor settings, by monitor id.
    pub monitors: BTreeMap<String, MonitorSettings>,
    pub presets: Vec<Preset>,
    /// What is set on built-in layouts, by layout id: their lines and zones are fixed.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub builtin_layouts: BTreeMap<String, BuiltinSettings>,
    /// Win + Ctrl + Alt + 1 to 9 and the arrows place the active window. On when missing.
    pub keyboard: bool,
}

/// What can be set on a built-in layout: its spacing, and its zones' settings by zone number.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuiltinSettings {
    pub spacing: Spacing,
    pub zones: BTreeMap<usize, ZoneSettings>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ZoneSettings {
    pub empty: bool,
    pub space: Spacing,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            layouts: Vec::new(),
            favorites: default_favorites(),
            monitors: BTreeMap::new(),
            presets: Vec::new(),
            builtin_layouts: BTreeMap::new(),
            keyboard: true,
        }
    }
}

/// A saved arrangement: on each monitor it uses, a grid, and the app of each zone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    /// Unique and stable, in hexadecimal: `preset --id <id>`, desktop shortcuts and keyboard
    /// shortcuts find the preset by it, whatever its name. Given when missing: see `give_ids`.
    pub id: String,
    /// Unique: the tray menu and `preset "<name>"` use it.
    pub name: String,
    /// The keyboard shortcut that activates it, as `hotkeys::Combo` writes it. Empty: none.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub shortcut: String,
    /// By monitor id. The preset leaves the other monitors as they are.
    pub monitors: BTreeMap<String, PresetMonitor>,
    /// The format before version 0.4, read once and moved into `monitors`.
    #[serde(skip_serializing)]
    entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PresetMonitor {
    /// Last known name, to show the monitor while it is disconnected.
    pub name: String,
    /// Off: the preset leaves this monitor alone, and keeps its grid and apps for later.
    pub used: bool,
    pub layout: String,
    /// The app of each zone, by zone number: one window per zone. Zones the layout lacks are
    /// kept, so that trying another grid loses nothing, but they are not placed.
    pub zones: BTreeMap<usize, Slot>,
}

/// The app of a zone.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Slot {
    /// Executable file name that identifies the app's windows, such as `chrome.exe`.
    pub app: String,
    /// The name people know it by, such as "Google Chrome".
    pub name: String,
    /// What starts the app: an executable path, or `shell:AppsFolder\<id>` for a Store app.
    pub launch: String,
    /// When not empty, only windows whose title contains it, ignoring case.
    pub title: String,
    pub launch_if_closed: bool,
}

/// One app of a preset in the format before version 0.4, where each app had its own layout.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
struct Entry {
    app: String,
    launch: String,
    title: String,
    monitor: String,
    layout: String,
    /// A zone number, or a span `A-B`.
    zone: String,
    launch_if_closed: bool,
}

impl Preset {
    pub fn named(name: String) -> Self {
        Preset {
            name,
            ..Default::default()
        }
    }

    /// Moves the entries of the format before 0.4 into `monitors`. A monitor takes the layout
    /// of its first entry. Each entry goes to the first zone of its span, or to the first free
    /// zone when that one is taken or its layout differs: no app is lost.
    fn migrate(&mut self) {
        for e in std::mem::take(&mut self.entries) {
            let m = self
                .monitors
                .entry(e.monitor)
                .or_insert_with(|| PresetMonitor {
                    used: true,
                    layout: e.layout.clone(),
                    ..Default::default()
                });
            let wanted = (e.layout == m.layout)
                .then(|| e.zone.split('-').next()?.trim().parse::<usize>().ok())
                .flatten()
                .filter(|z| *z >= 1 && !m.zones.contains_key(z));
            let zone =
                wanted.unwrap_or_else(|| (1..).find(|z| !m.zones.contains_key(z)).unwrap_or(1));
            m.zones.insert(
                zone,
                Slot {
                    app: e.app,
                    launch: e.launch,
                    title: e.title,
                    launch_if_closed: e.launch_if_closed,
                    ..Default::default()
                },
            );
        }
    }
}

impl PresetMonitor {
    /// The apps placed with a layout whose zones take windows or not, as `Layout::usable`
    /// says: the others are kept aside.
    pub fn placed<'a>(&'a self, usable: &[bool]) -> impl Iterator<Item = (usize, &'a Slot)> {
        self.zones
            .iter()
            .filter(move |(z, _)| usable.get(*z - 1) == Some(&true))
            .map(|(z, s)| (*z, s))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorSettings {
    /// Last known name, to recognise a disconnected monitor.
    pub name: String,
    /// This monitor's own snap bar layouts, used when `own_favorites` is on.
    pub favorites: Vec<String>,
    /// Whether this monitor uses its own list instead of the common one. Files written before
    /// the common list existed lack it: a monitor whose list was changed then keeps it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub own_favorites: Option<bool>,
    pub snap_bar: bool,
    /// The layout keyboard shortcuts use on this monitor. None: its first snap bar layout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyboard_layout: Option<String>,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        MonitorSettings {
            name: String::new(),
            favorites: default_favorites(),
            own_favorites: None,
            snap_bar: true,
            keyboard_layout: None,
        }
    }
}

impl MonitorSettings {
    pub fn uses_own_favorites(&self) -> bool {
        self.own_favorites
            .unwrap_or_else(|| self.favorites != DEFAULT_FAVORITES)
    }
}

/// `%APPDATA%\ShojiScreens\settings.json`.
pub fn path() -> PathBuf {
    let appdata = std::env::var_os("APPDATA").unwrap_or_default();
    Path::new(&appdata)
        .join("ShojiScreens")
        .join("settings.json")
}

impl Settings {
    pub fn load() -> Result<Self, String> {
        Self::load_from(&path())
    }

    /// A missing file gives the defaults. A damaged file is an error, so that nothing
    /// overwrites the user's settings with the defaults.
    pub fn load_from(path: &Path) -> Result<Self, String> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
        };
        // Some editors, and PowerShell 5.1, start UTF-8 files with a byte order mark.
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let mut settings: Self = serde_json::from_str(text)
            .map_err(|e| format!("{} is damaged: {e}", path.display()))?;
        settings
            .validate()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        for p in &mut settings.presets {
            p.migrate();
        }
        Ok(settings)
    }

    pub fn save(&self) -> Result<(), String> {
        self.save_to(&path())
    }

    /// Writes a temporary file then renames it, so a crash never leaves a half-written file.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        let tmp = path.with_extension("json.tmp");
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&tmp, json).map_err(fail)?;
        std::fs::rename(&tmp, path).map_err(fail)
    }

    /// Adds a custom layout under an id made from its name, and returns that id.
    pub fn add_layout(&mut self, mut layout: Layout) -> String {
        layout.id = self.free_id(&layout.name);
        let id = layout.id.clone();
        self.layouts.push(layout);
        id
    }

    /// Renames a custom layout. Its id follows the name, and the favorites that use it follow
    /// the id. Returns the new id.
    pub fn rename_layout(&mut self, id: &str, name: &str) -> Option<String> {
        let i = self.layouts.iter().position(|l| l.id == id)?;
        let new_id = self.free_id_except(name, id);
        let layout = &mut self.layouts[i];
        layout.name = name.into();
        layout.id = new_id.clone();
        let lists = std::iter::once(&mut self.favorites)
            .chain(self.monitors.values_mut().map(|m| &mut m.favorites));
        for f in lists.flatten().filter(|f| *f == id) {
            *f = new_id.clone();
        }
        for m in self
            .presets
            .iter_mut()
            .flat_map(|p| p.monitors.values_mut())
        {
            if m.layout == id {
                m.layout = new_id.clone();
            }
        }
        Some(new_id)
    }

    /// The apps a preset places: those in the zones of the monitors it uses.
    pub fn placed_apps(&self, preset: &Preset) -> usize {
        preset
            .monitors
            .values()
            .filter(|m| m.used)
            .map(|m| {
                let usable = self.layout(&m.layout).map_or_else(Vec::new, |l| l.usable());
                m.placed(&usable).count()
            })
            .sum()
    }

    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
    }

    pub fn preset_by_id(&self, id: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.id == id)
    }

    /// Gives every preset without a valid id, or with the id of a preset before it, a new one.
    /// Returns whether it gave any: the settings window then saves them, so they stay.
    pub fn give_ids(&mut self) -> bool {
        let mut seen: Vec<String> = Vec::new();
        let mut changed = false;
        for i in 0..self.presets.len() {
            let id = &self.presets[i].id;
            let valid = id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit());
            if !valid || seen.contains(id) {
                let fresh = self.free_preset_id();
                self.presets[i].id = fresh;
                changed = true;
            }
            seen.push(self.presets[i].id.clone());
        }
        changed
    }

    /// A random id that no preset has: 8 lowercase hexadecimal digits.
    pub fn free_preset_id(&self) -> String {
        use std::hash::BuildHasher;
        // Each RandomState is seeded by the system's random source.
        let random = std::collections::hash_map::RandomState::new();
        (0u64..)
            .map(|n| format!("{:08x}", random.hash_one(n) as u32))
            .find(|id| !self.presets.iter().any(|p| &p.id == id))
            .unwrap_or_default()
    }

    /// The layout keyboard shortcuts use on a monitor: the one chosen in Monitors if it still
    /// exists, otherwise its first snap bar layout.
    pub fn keyboard_layout(&self, monitor_id: &str) -> Option<Layout> {
        self.monitor(monitor_id)
            .keyboard_layout
            .and_then(|id| self.layout(&id))
            .or_else(|| self.favorites(monitor_id).into_iter().next())
            .or_else(|| self.layout("columns-2"))
    }

    /// `name`, or `name 2`, `name 3`... so that no other preset has it.
    pub fn free_preset_name(&self, name: &str, except: Option<usize>) -> String {
        let taken = |n: &str| {
            self.presets
                .iter()
                .enumerate()
                .any(|(i, p)| Some(i) != except && p.name == n)
        };
        let base = name.trim();
        let mut candidate = base.to_string();
        let mut n = 2;
        while taken(&candidate) {
            candidate = format!("{base} {n}");
            n += 1;
        }
        candidate
    }

    /// Deletes a custom layout and removes it from the favorites. Presets that used it take the
    /// monitor's first snap bar layout instead; apps in zones it lacks are kept aside.
    pub fn delete_layout(&mut self, id: &str) {
        self.layouts.retain(|l| l.id != id);
        self.favorites.retain(|f| f != id);
        for m in self.monitors.values_mut() {
            m.favorites.retain(|f| f != id);
        }
        let users: Vec<(usize, String)> = self
            .presets
            .iter()
            .enumerate()
            .flat_map(|(i, p)| {
                p.monitors
                    .iter()
                    .filter(|(_, m)| m.layout == id)
                    .map(move |(monitor, _)| (i, monitor.clone()))
            })
            .collect();
        for (i, monitor) in users {
            let fallback = self.first_layout(&monitor);
            if let Some(m) = self.presets[i].monitors.get_mut(&monitor) {
                m.layout = fallback;
            }
        }
    }

    /// The layout a monitor starts with in a preset: its first snap bar layout.
    pub fn first_layout(&self, monitor_id: &str) -> String {
        self.favorites(monitor_id)
            .first()
            .map_or_else(|| "columns-2".into(), |l| l.id.clone())
    }

    fn free_id(&self, name: &str) -> String {
        self.free_id_except(name, "")
    }

    /// A lowercase, dash-separated id made from `name`, unused by any layout but `except`.
    fn free_id_except(&self, name: &str, except: &str) -> String {
        let mut base = String::new();
        for c in name.trim().to_lowercase().chars() {
            if c.is_alphanumeric() {
                base.push(c);
            } else if !base.ends_with('-') && !base.is_empty() {
                base.push('-');
            }
        }
        let base = match base.trim_end_matches('-') {
            "" => "layout".to_string(),
            b => b.to_string(),
        };
        let taken = |id: &str| id != except && self.all_layouts().iter().any(|l| l.id == id);
        let mut id = base.clone();
        let mut n = 2;
        while taken(&id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        id
    }

    fn validate(&self) -> Result<(), String> {
        let builtins = layout::builtins();
        for (i, l) in self.layouts.iter().enumerate() {
            l.validate()?;
            if builtins
                .iter()
                .chain(&self.layouts[..i])
                .any(|o| o.id == l.id)
            {
                return Err(format!("two layouts have the id '{}'", l.id));
            }
        }
        Ok(())
    }

    /// Built-in layouts first, with what is set on them, then the user's.
    pub fn all_layouts(&self) -> Vec<Layout> {
        let mut all = layout::builtins();
        for l in &mut all {
            let Some(set) = self.builtin_layouts.get(&l.id) else {
                continue;
            };
            l.spacing = set.spacing;
            for (&n, z) in &set.zones {
                if let Some(part) = n.checked_sub(1).and_then(|i| l.zone_mut(i)) {
                    part.empty = z.empty;
                    part.space = z.space;
                }
            }
        }
        all.extend(self.layouts.iter().cloned());
        all
    }

    /// Keeps what is set on a built-in layout: its spacing and its zones' settings.
    pub fn set_builtin(&mut self, l: &Layout) {
        let zones = (0..l.zone_count())
            .filter_map(|i| {
                let part = l.zone(i)?;
                let set = part.empty || !part.space.is_zero();
                let zone = ZoneSettings {
                    empty: part.empty,
                    space: part.space,
                };
                set.then_some((i + 1, zone))
            })
            .collect();
        let set = BuiltinSettings {
            spacing: l.spacing,
            zones,
        };
        if set.spacing.is_zero() && set.zones.is_empty() {
            self.builtin_layouts.remove(&l.id);
        } else {
            self.builtin_layouts.insert(l.id.clone(), set);
        }
    }

    pub fn layout(&self, id: &str) -> Option<Layout> {
        self.all_layouts().into_iter().find(|l| l.id == id)
    }

    pub fn monitor(&self, id: &str) -> MonitorSettings {
        self.monitors.get(id).cloned().unwrap_or_default()
    }

    /// The snap bar layouts of a monitor that still exist, in order: its own list if it has one,
    /// the common list otherwise.
    pub fn favorites(&self, monitor_id: &str) -> Vec<Layout> {
        let monitor = self.monitor(monitor_id);
        let ids = if monitor.uses_own_favorites() {
            &monitor.favorites
        } else {
            &self.favorites
        };
        let all = self.all_layouts();
        ids.iter()
            .filter_map(|id| all.iter().find(|l| &l.id == id).cloned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, content: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("shojiscreens-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    fn with_custom(id: &str) -> Settings {
        Settings {
            layouts: vec![Layout {
                id: id.into(),
                ..layout::builtins()[0].clone()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn save_then_load_round_trip() {
        let path = temp_file("round-trip.json", "");
        let mut s = with_custom("mine");
        s.monitors.insert("m".into(), MonitorSettings::default());
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), Ok(s));
    }

    #[test]
    fn ids_follow_names_and_stay_unique() {
        let mut s = Settings::default();
        let named = |name: &str| Layout {
            name: name.into(),
            ..layout::builtins()[0].clone()
        };
        let a = s.add_layout(named("2 columns"));
        assert_eq!(a, "2-columns");
        let mut grid = layout::Layout::grid("", "2 × 2 grid", 2, 2);
        assert_eq!(s.add_layout(grid.clone()), "2-2-grid");
        grid.name = "grid 2x2".into(); // slug "grid-2x2" is a built-in id
        assert_eq!(s.add_layout(grid), "grid-2x2-2");
        assert_eq!(s.free_id("  ***  "), "layout");
    }

    #[test]
    fn renaming_and_deleting_update_the_favorites() {
        let mut s = with_custom("mine");
        s.monitors.insert(
            "m".into(),
            MonitorSettings {
                favorites: vec!["mine".into(), "rows-2".into()],
                ..Default::default()
            },
        );
        let mut work = Preset::named("Work".into());
        work.monitors.insert(
            "m".into(),
            PresetMonitor {
                used: true,
                layout: "mine".into(),
                ..Default::default()
            },
        );
        s.presets.push(work);
        assert_eq!(
            s.rename_layout("mine", "Main and side"),
            Some("main-and-side".into())
        );
        assert_eq!(s.monitor("m").favorites, ["main-and-side", "rows-2"]);
        assert_eq!(s.presets[0].monitors["m"].layout, "main-and-side");
        assert_eq!(
            s.rename_layout("main-and-side", "Main and side"),
            Some("main-and-side".into())
        );
        assert_eq!(
            s.rename_layout("rows-2", "Nope"),
            None,
            "built-ins cannot be renamed"
        );
        s.delete_layout("main-and-side");
        assert!(s.layouts.is_empty());
        assert_eq!(s.monitor("m").favorites, ["rows-2"]);
        assert_eq!(
            s.presets[0].monitors["m"].layout, "rows-2",
            "the preset takes the monitor's first snap bar layout"
        );
    }

    #[test]
    fn presets_of_the_old_format_keep_every_app() {
        let old = r#"{ "presets": [ { "name": "Work", "entries": [
            { "app": "code.exe", "monitor": "a", "layout": "columns-3", "zone": "2-3", "launch_if_closed": true },
            { "app": "chrome.exe", "monitor": "a", "layout": "columns-3", "zone": "2" },
            { "app": "slack.exe", "monitor": "a", "layout": "rows-2", "zone": "1", "title": "Team" },
            { "app": "mail.exe", "monitor": "b", "layout": "columns-2", "zone": "2" }
        ] } ] }"#;
        let s = Settings::load_from(&temp_file("old-presets.json", old)).unwrap();
        let p = &s.presets[0];
        let a = &p.monitors["a"];
        assert!(a.used);
        assert_eq!(a.layout, "columns-3", "the first entry's layout");
        let apps: Vec<_> = a.zones.iter().map(|(z, s)| (*z, s.app.as_str())).collect();
        assert_eq!(
            apps,
            [(1, "chrome.exe"), (2, "code.exe"), (3, "slack.exe")],
            "a span starts at its first zone; a taken zone or another layout takes a free zone"
        );
        assert!(a.zones[&2].launch_if_closed);
        assert_eq!(a.zones[&3].title, "Team");
        assert_eq!(p.monitors["b"].zones[&2].app, "mail.exe");
        assert_eq!(s.placed_apps(p), 4);

        // Saved in the new format only, and read back the same.
        let path = temp_file("migrated.json", "");
        s.save_to(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("entries"));
        assert_eq!(Settings::load_from(&path), Ok(s));
    }

    #[test]
    fn apps_in_zones_the_layout_lacks_are_kept_aside() {
        let mut s = Settings::default();
        let mut p = Preset::named("Desk".into());
        let slot = |app: &str| Slot {
            app: app.into(),
            ..Default::default()
        };
        p.monitors.insert(
            "m".into(),
            PresetMonitor {
                used: true,
                layout: "columns-2".into(),
                zones: [(1, slot("a.exe")), (4, slot("b.exe"))].into(),
                ..Default::default()
            },
        );
        s.presets.push(p.clone());
        assert_eq!(s.placed_apps(&p), 1);
        p.monitors.get_mut("m").unwrap().layout = "columns-4".into();
        assert_eq!(s.placed_apps(&p), 2);
        p.monitors.get_mut("m").unwrap().used = false;
        assert_eq!(s.placed_apps(&p), 0);
    }

    #[test]
    fn preset_names_stay_unique() {
        let mut s = Settings::default();
        assert_eq!(s.free_preset_name(" Work ", None), "Work");
        for name in ["Work", "Work 2"] {
            s.presets.push(Preset::named(name.into()));
        }
        assert_eq!(s.free_preset_name("Work", None), "Work 3");
        assert_eq!(
            s.free_preset_name("Work", Some(0)),
            "Work",
            "renaming to its own name"
        );
        assert!(s.preset("Work 2").is_some() && s.preset("Play").is_none());
    }

    #[test]
    fn favorites_default_and_skip_unknown_layouts() {
        let mut s = with_custom("mine");
        assert_eq!(s.favorites("new-monitor").len(), DEFAULT_FAVORITES.len());
        assert!(s.monitor("new-monitor").snap_bar);
        s.monitors.insert(
            "m".into(),
            MonitorSettings {
                favorites: vec!["mine".into(), "deleted".into(), "rows-2".into()],
                own_favorites: Some(true),
                ..Default::default()
            },
        );
        let ids: Vec<_> = s.favorites("m").into_iter().map(|l| l.id).collect();
        assert_eq!(ids, ["mine", "rows-2"]);
    }

    #[test]
    fn monitors_share_the_common_list_unless_they_have_their_own() {
        let mut s = with_custom("mine");
        s.favorites = vec!["mine".into(), "rows-2".into()];
        let ids = |s: &Settings, m: &str| -> Vec<String> {
            s.favorites(m).into_iter().map(|l| l.id).collect()
        };
        assert_eq!(ids(&s, "any"), ["mine", "rows-2"]);
        s.monitors.insert(
            "own".into(),
            MonitorSettings {
                favorites: vec!["columns-3".into()],
                own_favorites: Some(true),
                ..Default::default()
            },
        );
        assert_eq!(ids(&s, "own"), ["columns-3"]);
        s.monitors.get_mut("own").unwrap().own_favorites = Some(false);
        assert_eq!(ids(&s, "own"), ["mine", "rows-2"]);
    }

    #[test]
    fn older_files_keep_the_lists_that_were_changed() {
        // Written before the common list: no `favorites` at the top, no `own_favorites`.
        let old = r#"{ "monitors": {
            "changed": { "favorites": ["columns-2", "rows-3"], "snap_bar": true },
            "untouched": { "favorites": ["columns-2", "wide-center", "columns-4", "grid-2x2"] }
        } }"#;
        let s = Settings::load_from(&temp_file("old.json", old)).unwrap();
        assert!(s.monitor("changed").uses_own_favorites());
        assert_eq!(s.favorites("changed").len(), 2);
        assert!(!s.monitor("untouched").uses_own_favorites());
        assert_eq!(s.favorites, DEFAULT_FAVORITES);
    }

    #[test]
    fn built_in_layouts_keep_their_spacing_and_empty_zones() {
        let path = temp_file("builtin-spacing.json", "");
        let mut s = Settings::default();
        let mut wide = s.layout("wide-center").unwrap();
        wide.spacing = Spacing {
            all: 16,
            ..Default::default()
        };
        wide.set_empty(0, true);
        wide.zone_mut(1).unwrap().space.all = 40;
        s.set_builtin(&wide);
        assert_eq!(s.layout("wide-center"), Some(wide.clone()));
        assert_eq!(s.favorites("any")[1], wide, "the snap bar gets them too");
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path), Ok(s.clone()));

        // Back to nothing set: nothing is kept.
        s.set_builtin(&layout::builtins()[3]);
        assert!(s.builtin_layouts.is_empty());
    }

    #[test]
    fn presets_get_stable_unique_ids_and_keep_their_shortcut() {
        let mut s = Settings::default();
        for name in ["A", "B", "C"] {
            s.presets.push(Preset::named(name.into()));
        }
        s.presets[1].id = "0000abcd".into();
        s.presets[2].id = "0000abcd".into(); // a hand-edited copy
        s.presets[2].shortcut = "Ctrl+Alt+M".into();
        assert!(s.give_ids());
        assert_eq!(s.presets[1].id, "0000abcd", "a valid id is kept");
        let ids: Vec<String> = s.presets.iter().map(|p| p.id.clone()).collect();
        assert!(
            ids.iter()
                .all(|id| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit()))
        );
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
        assert!(!s.give_ids(), "nothing left to give");
        assert_eq!(s.preset_by_id(&ids[2]).map(|p| p.name.as_str()), Some("C"));

        let path = temp_file("ids.json", "");
        s.save_to(&path).unwrap();
        let loaded = Settings::load_from(&path).unwrap();
        assert_eq!(loaded, s);
        assert_eq!(loaded.presets[2].shortcut, "Ctrl+Alt+M");
    }

    #[test]
    fn keyboard_shortcuts_are_on_unless_turned_off_and_use_the_chosen_layout() {
        let old = temp_file(
            "no-keyboard.json",
            r#"{ "favorites": ["rows-2", "columns-3"] }"#,
        );
        let mut s = Settings::load_from(&old).unwrap();
        assert!(s.keyboard, "a file from before keeps the keys on");
        assert_eq!(
            s.keyboard_layout("m").unwrap().id,
            "rows-2",
            "the first snap bar layout"
        );
        s.monitors.insert(
            "m".into(),
            MonitorSettings {
                keyboard_layout: Some("grid-2x2".into()),
                ..Default::default()
            },
        );
        assert_eq!(s.keyboard_layout("m").unwrap().id, "grid-2x2");
        s.monitors.get_mut("m").unwrap().keyboard_layout = Some("deleted".into());
        assert_eq!(s.keyboard_layout("m").unwrap().id, "rows-2");
        s.keyboard = false;
        let path = temp_file("keyboard-off.json", "");
        s.save_to(&path).unwrap();
        assert!(!Settings::load_from(&path).unwrap().keyboard);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let path = std::env::temp_dir().join("shojiscreens-test-does-not-exist.json");
        assert_eq!(Settings::load_from(&path), Ok(Settings::default()));
    }

    #[test]
    fn custom_layouts_come_after_the_builtins() {
        let s = with_custom("mine");
        let path = temp_file("custom.json", &serde_json::to_string(&s).unwrap());
        let loaded = Settings::load_from(&path).unwrap();
        assert_eq!(loaded, s);
        assert_eq!(loaded.all_layouts().last().unwrap().id, "mine");
        assert!(loaded.layout("columns-2").is_some());
    }

    #[test]
    fn a_byte_order_mark_is_accepted() {
        let path = temp_file("bom.json", "\u{feff}{\"layouts\": []}");
        assert_eq!(Settings::load_from(&path), Ok(Settings::default()));
    }

    #[test]
    fn damaged_or_invalid_files_are_errors() {
        assert!(Settings::load_from(&temp_file("damaged.json", "{ not json")).is_err());
        let clash = serde_json::to_string(&with_custom("columns-2")).unwrap();
        assert!(Settings::load_from(&temp_file("clash.json", &clash)).is_err());
    }
}

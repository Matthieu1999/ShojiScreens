//! The settings file, shared by the background app, the settings window and the command line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::{self, Layout};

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
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            layouts: Vec::new(),
            favorites: default_favorites(),
            monitors: BTreeMap::new(),
            presets: Vec::new(),
        }
    }
}

/// A saved arrangement: which app goes in which zone of which monitor.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Preset {
    /// Unique: the tray menu and `preset "<name>"` use it.
    pub name: String,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// Executable file name that identifies the app's windows, such as `chrome.exe`.
    pub app: String,
    /// What starts the app: an executable path, or `shell:AppsFolder\<id>` for a Store app.
    pub launch: String,
    /// When not empty, only windows whose title contains it, ignoring case.
    pub title: String,
    pub monitor: String,
    pub layout: String,
    /// A zone number, or a span `A-B`.
    pub zone: String,
    pub launch_if_closed: bool,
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
}

impl Default for MonitorSettings {
    fn default() -> Self {
        MonitorSettings {
            name: String::new(),
            favorites: default_favorites(),
            own_favorites: None,
            snap_bar: true,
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
        let settings: Self = serde_json::from_str(text)
            .map_err(|e| format!("{} is damaged: {e}", path.display()))?;
        settings
            .validate()
            .map_err(|e| format!("{}: {e}", path.display()))?;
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
        for e in self.presets.iter_mut().flat_map(|p| &mut p.entries) {
            if e.layout == id {
                e.layout = new_id.clone();
            }
        }
        Some(new_id)
    }

    pub fn preset(&self, name: &str) -> Option<&Preset> {
        self.presets.iter().find(|p| p.name == name)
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

    /// Deletes a custom layout and removes it from the favorites.
    pub fn delete_layout(&mut self, id: &str) {
        self.layouts.retain(|l| l.id != id);
        self.favorites.retain(|f| f != id);
        for m in self.monitors.values_mut() {
            m.favorites.retain(|f| f != id);
        }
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

    /// Built-in layouts first, then the user's.
    pub fn all_layouts(&self) -> Vec<Layout> {
        let mut all = layout::builtins();
        all.extend(self.layouts.iter().cloned());
        all
    }

    pub fn layout(&self, id: &str) -> Option<Layout> {
        self.all_layouts().into_iter().find(|l| l.id == id)
    }

    pub fn monitor(&self, id: &str) -> MonitorSettings {
        self.monitors.get(id).cloned().unwrap_or_default()
    }

    /// The favorite layouts of a monitor that still exist, in order.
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
        s.presets.push(Preset {
            name: "Work".into(),
            entries: vec![Entry {
                layout: "mine".into(),
                ..Default::default()
            }],
        });
        assert_eq!(
            s.rename_layout("mine", "Main and side"),
            Some("main-and-side".into())
        );
        assert_eq!(s.monitor("m").favorites, ["main-and-side", "rows-2"]);
        assert_eq!(s.presets[0].entries[0].layout, "main-and-side");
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
    }

    #[test]
    fn preset_names_stay_unique() {
        let mut s = Settings::default();
        assert_eq!(s.free_preset_name(" Work ", None), "Work");
        for name in ["Work", "Work 2"] {
            s.presets.push(Preset {
                name: name.into(),
                ..Default::default()
            });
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

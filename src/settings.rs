//! The settings file, shared by the background app, the settings window and the command line.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::layout::{self, Layout};

/// Favorite layouts of a monitor the user has not configured yet.
const DEFAULT_FAVORITES: [&str; 4] = ["columns-2", "wide-center", "columns-4", "grid-2x2"];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The user's own layouts. Built-in layouts are not stored.
    pub layouts: Vec<Layout>,
    /// Per-monitor settings, by monitor id.
    pub monitors: BTreeMap<String, MonitorSettings>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorSettings {
    /// Last known name, to recognise a disconnected monitor.
    pub name: String,
    /// Layout ids shown in the snap bar, in order. Unknown ids are skipped.
    pub favorites: Vec<String>,
    pub snap_bar: bool,
}

impl Default for MonitorSettings {
    fn default() -> Self {
        MonitorSettings {
            name: String::new(),
            favorites: DEFAULT_FAVORITES.map(String::from).to_vec(),
            snap_bar: true,
        }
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
        let settings: Self = serde_json::from_str(&text)
            .map_err(|e| format!("{} is damaged: {e}", path.display()))?;
        settings
            .validate()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(settings)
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
    pub fn favorites(&self, monitor_id: &str) -> Vec<Layout> {
        let all = self.all_layouts();
        self.monitor(monitor_id)
            .favorites
            .iter()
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
    fn favorites_default_and_skip_unknown_layouts() {
        let mut s = with_custom("mine");
        assert_eq!(s.favorites("new-monitor").len(), DEFAULT_FAVORITES.len());
        assert!(s.monitor("new-monitor").snap_bar);
        s.monitors.insert(
            "m".into(),
            MonitorSettings {
                favorites: vec!["mine".into(), "deleted".into(), "rows-2".into()],
                ..Default::default()
            },
        );
        let ids: Vec<_> = s.favorites("m").into_iter().map(|l| l.id).collect();
        assert_eq!(ids, ["mine", "rows-2"]);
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
    fn damaged_or_invalid_files_are_errors() {
        assert!(Settings::load_from(&temp_file("damaged.json", "{ not json")).is_err());
        let clash = serde_json::to_string(&with_custom("columns-2")).unwrap();
        assert!(Settings::load_from(&temp_file("clash.json", &clash)).is_err());
    }
}

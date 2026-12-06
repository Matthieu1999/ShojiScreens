//! Desktop shortcuts that activate a preset: this executable with `preset --id <id>`, so that
//! renaming the preset does not break them. The settings window's thread has COM started.

use std::path::{Path, PathBuf};

use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree, IPersistFile, STGM_READ,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{
    FOLDERID_Desktop, IShellLinkW, KF_FLAG_DEFAULT, SHGetKnownFolderPath, ShellLink,
};
use windows::core::{HSTRING, Interface};

fn arguments(id: &str) -> String {
    format!("preset --id {id}")
}

/// The user's Desktop folder, wherever it is: OneDrive can move it.
fn folder() -> Result<PathBuf, String> {
    // Tests put their shortcuts in a folder of their own.
    #[cfg(debug_assertions)]
    if let Some(dir) = std::env::var_os("SHOJISCREENS_DESKTOP") {
        return Ok(dir.into());
    }
    unsafe {
        let path = SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None)
            .map_err(|e| format!("cannot find the Desktop folder: {e}"))?;
        let text = path.to_string();
        CoTaskMemFree(Some(path.0 as *const _));
        text.map(PathBuf::from).map_err(|e| e.to_string())
    }
}

/// The shortcuts on the Desktop that activate preset `id` with this executable.
pub fn find(id: &str) -> Vec<PathBuf> {
    let (Ok(dir), Ok(exe)) = (folder(), std::env::current_exe()) else {
        return Vec::new();
    };
    let wanted = arguments(id);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")))
        .filter(|p| {
            read(p).is_some_and(|(target, args)| same_file(&target, &exe) && args == wanted)
        })
        .collect()
}

/// What a shortcut starts, and with which arguments.
fn read(path: &Path) -> Option<(PathBuf, String)> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        link.cast::<IPersistFile>()
            .ok()?
            .Load(&HSTRING::from(path), STGM_READ)
            .ok()?;
        let mut target = [0u16; 1024];
        link.GetPath(&mut target, std::ptr::null_mut(), 0).ok()?;
        let mut args = [0u16; 1024];
        link.GetArguments(&mut args).ok()?;
        Some((PathBuf::from(wide(&target)), wide(&args)))
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a.as_os_str().eq_ignore_ascii_case(b.as_os_str()),
    }
}

/// Puts a shortcut named after the preset on the Desktop. Returns where.
pub fn create(id: &str, name: &str) -> Result<PathBuf, String> {
    let dir = folder()?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let path = free_path(&dir, name);
    let fail = |e: windows::core::Error| format!("cannot create the desktop shortcut: {e}");
    unsafe {
        let link: IShellLinkW =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).map_err(fail)?;
        link.SetPath(&HSTRING::from(exe.as_path())).map_err(fail)?;
        link.SetArguments(&HSTRING::from(arguments(id)))
            .map_err(fail)?;
        link.SetIconLocation(&HSTRING::from(exe.as_path()), 0)
            .map_err(fail)?;
        link.SetDescription(&HSTRING::from(format!("ShojiScreens: {name}")))
            .map_err(fail)?;
        // Its own identity, so that two presets pinned to the taskbar or Start stay two.
        let store: IPropertyStore = link.cast().map_err(fail)?;
        let app_id = PROPVARIANT::from(format!("ShojiScreens.Preset.{id}").as_str());
        store
            .SetValue(&PKEY_AppUserModel_ID, &app_id)
            .map_err(fail)?;
        store.Commit().map_err(fail)?;
        link.cast::<IPersistFile>()
            .map_err(fail)?
            .Save(&HSTRING::from(path.as_path()), true)
            .map_err(fail)?;
    }
    Ok(path)
}

/// Deletes the preset's shortcuts from the Desktop, at the user's request.
pub fn remove(id: &str) -> Result<(), String> {
    for path in find(id) {
        std::fs::remove_file(&path)
            .map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
    }
    Ok(())
}

/// Renames the preset's shortcuts after its new name, when no other file has it. They work
/// either way: they find the preset by its id.
pub fn rename(id: &str, name: &str) {
    let Ok(dir) = folder() else { return };
    for path in find(id) {
        let to = dir.join(format!("{}.lnk", file_name(name)));
        if !to.exists() {
            let _ = std::fs::rename(&path, &to);
        }
    }
}

/// `name.lnk` in `dir`, or `name (2).lnk` and so on when another file has it.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let base = file_name(name);
    let mut path = dir.join(format!("{base}.lnk"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base} ({n}).lnk"));
        n += 1;
    }
    path
}

/// A file name from a preset's name: characters Windows refuses become `_`, and so does the
/// start of a name Windows keeps for devices, such as CON.
fn file_name(name: &str) -> String {
    let mut s: String = name
        .chars()
        .map(|c| {
            if c < ' ' || r#"\/:*?"<>|"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    s = s.trim().trim_end_matches(['.', ' ']).to_string();
    if s.is_empty() {
        s = "ShojiScreens".into();
    }
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let device = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if device {
        s.insert(0, '_');
    }
    s
}

fn wide(s: &[u16]) -> String {
    let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
    String::from_utf16_lossy(&s[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names_windows_accepts() {
        assert_eq!(file_name("Morning"), "Morning");
        assert_eq!(file_name(r#"a/b\c:d*e?f"g<h>i|j"#), "a_b_c_d_e_f_g_h_i_j");
        assert_eq!(file_name("Work. "), "Work");
        assert_eq!(file_name("con"), "_con");
        assert_eq!(file_name("COM1.setup"), "_COM1.setup");
        assert_eq!(file_name("Console"), "Console");
        assert_eq!(file_name("  "), "ShojiScreens");
        assert_eq!(file_name("tab\there"), "tab_here");
    }

    #[test]
    fn a_shortcut_is_found_by_its_preset_id_and_removed() {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let dir = std::env::temp_dir().join(format!("shojiscreens-desktop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: no other test reads this variable.
        unsafe { std::env::set_var("SHOJISCREENS_DESKTOP", &dir) };
        let first = create("0badcafe", "Morning").unwrap();
        assert_eq!(first, dir.join("Morning.lnk"));
        let second = create("12345678", "Morning").unwrap();
        assert_eq!(second, dir.join("Morning (2).lnk"), "the name was taken");
        assert_eq!(find("0badcafe"), std::slice::from_ref(&first));
        // Its own identity for the taskbar was saved with it.
        let app_id = unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.cast::<IPersistFile>()
                .unwrap()
                .Load(&HSTRING::from(first.as_path()), STGM_READ)
                .unwrap();
            let value = link
                .cast::<IPropertyStore>()
                .unwrap()
                .GetValue(&PKEY_AppUserModel_ID)
                .unwrap();
            value.to_string()
        };
        assert_eq!(app_id, "ShojiScreens.Preset.0badcafe");
        rename("12345678", "Evening");
        assert_eq!(find("12345678"), [dir.join("Evening.lnk")]);
        remove("0badcafe").unwrap();
        assert!(!first.exists());
        assert!(find("0badcafe").is_empty());
        assert_eq!(
            find("12345678").len(),
            1,
            "the other preset's shortcut stays"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

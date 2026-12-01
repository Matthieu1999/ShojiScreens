//! Open app windows, and what identifies their app: the executable, and the Store app id.

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW,
    GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

use crate::place;

#[derive(Clone, Debug)]
pub struct AppWindow {
    pub hwnd: HWND,
    /// Executable file name, lowercase, such as `chrome.exe`.
    pub exe: String,
    /// What starts the app: the executable path, or `shell:AppsFolder\<id>` for a Store app.
    pub launch: String,
    pub title: String,
}

/// Resizable app windows on the current virtual desktop, the most recently used first.
pub fn windows() -> Vec<AppWindow> {
    let mut hwnds: Vec<HWND> = Vec::new();
    unsafe extern "system" fn push(hwnd: HWND, data: LPARAM) -> BOOL {
        unsafe { (*(data.0 as *mut Vec<HWND>)).push(hwnd) };
        true.into()
    }
    // EnumWindows lists top-level windows in z-order: the most recently used first.
    unsafe {
        let _ = EnumWindows(Some(push), LPARAM(&raw mut hwnds as isize));
    }
    let own = unsafe { GetCurrentProcessId() };
    hwnds.into_iter().filter_map(|h| describe(h, own)).collect()
}

/// Whether a window belongs to `app` (a file name or a path) and its title contains `title`.
pub fn matches(window: &AppWindow, app: &str, title: &str) -> bool {
    file_name(app).eq_ignore_ascii_case(&window.exe)
        && (title.is_empty()
            || window
                .title
                .to_lowercase()
                .contains(&title.trim().to_lowercase()))
}

pub fn launch(target: &str) -> Result<(), String> {
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    // ShellExecute reports success with a value above 32.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(format!("cannot start {target}"))
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn describe(hwnd: HWND, own_process: u32) -> Option<AppWindow> {
    unsafe {
        let tool = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize != 0;
        let owned = GetWindow(hwnd, GW_OWNER).is_ok_and(|o| !o.is_invalid());
        if !IsWindowVisible(hwnd).as_bool() || !place::is_resizable(hwnd) || tool || owned {
            return None;
        }
        // Cloaked windows are on another virtual desktop, or suspended Store apps.
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return None;
        }
        let mut text = [0u16; 512];
        let n = GetWindowTextW(hwnd, &mut text);
        let title = String::from_utf16_lossy(&text[..n.max(0) as usize]);
        if title.is_empty() {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == own_process {
            return None;
        }
        let (mut path, mut app_id) = process(pid)?;
        // Store apps draw inside ApplicationFrameHost; their own process owns the core window.
        if file_name(&path).eq_ignore_ascii_case("applicationframehost.exe") {
            let core = FindWindowExW(
                Some(hwnd),
                None,
                w!("Windows.UI.Core.CoreWindow"),
                PCWSTR::null(),
            )
            .ok()?;
            let mut core_pid = 0;
            GetWindowThreadProcessId(core, Some(&mut core_pid));
            (path, app_id) = process(core_pid)?;
        }
        Some(AppWindow {
            hwnd,
            exe: file_name(&path).to_lowercase(),
            launch: app_id.map_or(path.clone(), |id| format!(r"shell:AppsFolder\{id}")),
            title,
        })
    }
}

/// The executable path of a process, and its Store app id if it is a packaged app.
fn process(pid: u32) -> Option<(String, Option<String>)> {
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut path = [0u16; 1024];
        let mut len = path.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let mut id = [0u16; 512];
        let mut id_len = id.len() as u32;
        let app_id = (GetApplicationUserModelId(handle, &mut id_len, Some(PWSTR(id.as_mut_ptr())))
            == ERROR_SUCCESS)
            .then(|| {
                let end = id.iter().position(|&c| c == 0).unwrap_or(id.len());
                String::from_utf16_lossy(&id[..end])
            });
        let _ = CloseHandle(handle);
        ok.then(|| (String::from_utf16_lossy(&path[..len as usize]), app_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(exe: &str, title: &str) -> AppWindow {
        AppWindow {
            hwnd: HWND::default(),
            exe: exe.into(),
            launch: String::new(),
            title: title.into(),
        }
    }

    #[test]
    fn matching_by_file_name_and_title() {
        let w = window("chrome.exe", "Inbox - Mail - Google Chrome");
        assert!(matches(&w, "chrome.exe", ""));
        assert!(matches(
            &w,
            r"C:\Program Files\Google\Chrome\Application\Chrome.EXE",
            ""
        ));
        assert!(matches(&w, "chrome.exe", " mail "));
        assert!(!matches(&w, "chrome.exe", "calendar"));
        assert!(!matches(&w, "msedge.exe", ""));
    }
}

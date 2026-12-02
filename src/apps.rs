//! Open app windows, and what identifies their app: the executable, and the Store app id.

use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, LPARAM, SIZE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAP, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, GetDIBits, GetObjectW,
};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY,
    SIIGBF_ICONONLY, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GW_OWNER, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW,
    GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, SW_SHOWNORMAL, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, HSTRING, Interface, PCWSTR, PWSTR, w};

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

/// The name people know an app by, from what starts it: a program's description, such as
/// "Visual Studio Code", or a Store app's name. The executable name when there is neither.
/// Store apps need COM on the calling thread.
pub fn display_name(launch: &str, exe: &str) -> String {
    let name = if launch.starts_with(STORE_APPS) {
        shell_item(launch).and_then(|item| unsafe {
            let text = item.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
            let name = text.to_string().ok();
            CoTaskMemFree(Some(text.0 as *const _));
            name
        })
    } else {
        description(launch)
    };
    name.map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| exe.to_string())
}

/// The app's icon at `size` pixels, as RGBA rows, not premultiplied. Needs COM on the calling
/// thread.
pub fn icon(launch: &str, size: i32) -> Option<(u32, u32, Vec<u8>)> {
    unsafe {
        let factory: IShellItemImageFactory = shell_item(launch)?.cast().ok()?;
        let bitmap = factory
            .GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY)
            .ok()?;
        let mut header = BITMAP::default();
        let read = GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut header).cast()),
        );
        let (w, h) = (header.bmWidth, header.bmHeight);
        let mut pixels = vec![0u8; (w.max(0) * h.max(0) * 4) as usize];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top row first
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let dc = CreateCompatibleDC(None);
        let rows = GetDIBits(
            dc,
            bitmap,
            0,
            h.max(0) as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        if read == 0 || rows == 0 || w <= 0 || h <= 0 {
            return None;
        }
        // Windows stores blue first.
        for p in pixels.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        straight_alpha(&mut pixels);
        Some((w as u32, h as u32, pixels))
    }
}

/// The shell gives premultiplied pixels, except for icons without transparency, whose alpha is
/// all zeros, and some old ones whose colors exceed their alpha. All come out straight and
/// visible.
fn straight_alpha(rgba: &mut [u8]) {
    let pixels = rgba.as_chunks_mut::<4>().0;
    if pixels.iter().all(|p| p[3] == 0) {
        pixels.iter_mut().for_each(|p| p[3] = 255);
    } else if pixels.iter().all(|p| p[..3].iter().all(|&c| c <= p[3])) {
        for p in pixels.iter_mut().filter(|p| p[3] > 0) {
            let a = u16::from(p[3]);
            for c in &mut p[..3] {
                *c = (u16::from(*c) * 255 / a) as u8;
            }
        }
    }
}

const STORE_APPS: &str = r"shell:AppsFolder\";

fn shell_item(target: &str) -> Option<IShellItem> {
    unsafe { SHCreateItemFromParsingName(&HSTRING::from(target), None).ok() }
}

/// The "File description" of a program's version information.
fn description(path: &str) -> Option<String> {
    unsafe {
        let path = HSTRING::from(path);
        let size = GetFileVersionInfoSizeW(&path, None);
        if size == 0 {
            return None;
        }
        // In u16, so that the values read from it are aligned.
        let mut data = vec![0u16; (size as usize).div_ceil(2)];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        // The file is any program the user runs: what it declares is checked against the block.
        let query = |key: &HSTRING, length_in_bytes: bool| -> Option<&[u16]> {
            let (mut ptr, mut len) = (std::ptr::null_mut(), 0u32);
            let found = VerQueryValueW(data.as_ptr().cast(), key, &mut ptr, &mut len).as_bool();
            if !found || ptr.is_null() {
                return None;
            }
            let start = (ptr as usize).checked_sub(data.as_ptr() as usize)? / 2;
            let room = data.len().checked_sub(start)?;
            let count = if length_in_bytes { len / 2 } else { len } as usize;
            (count > 0).then(|| &data[start..start + count.min(room)])
        };
        // The first language and code page the program declares. Its length is in bytes.
        let lang = query(&HSTRING::from(r"\VarFileInfo\Translation"), true)?;
        let key = format!(
            r"\StringFileInfo\{:04x}{:04x}\FileDescription",
            lang[0],
            lang.get(1)?
        );
        let text = query(&HSTRING::from(key), false)?;
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        Some(String::from_utf16_lossy(&text[..end]))
    }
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

/// Whether a window belongs to a process started from this same executable: any program can
/// give its windows ShojiScreens' class name or title.
pub fn is_ours(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    match (process(pid), std::env::current_exe()) {
        (Some((path, _)), Ok(exe)) => path.eq_ignore_ascii_case(&exe.to_string_lossy()),
        _ => false,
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
    fn apps_show_their_own_name_and_icon() {
        let _ = unsafe {
            windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
        };
        let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
        let explorer = format!(r"{windir}\explorer.exe");
        let name = display_name(&explorer, "explorer.exe");
        assert!(!name.is_empty() && name != "explorer.exe", "{name}");
        assert_eq!(display_name(r"C:\nowhere\gone.exe", "gone.exe"), "gone.exe");
        let (w, h, pixels) = icon(&explorer, 32).unwrap();
        assert!(w > 0 && h > 0 && pixels.len() == (w * h * 4) as usize);
        assert!(icon(r"C:\nowhere\gone.exe", 32).is_none());
    }

    #[test]
    fn icon_pixels_come_out_straight_and_visible() {
        let mut premultiplied = [100, 50, 0, 128, 0, 0, 0, 0];
        straight_alpha(&mut premultiplied);
        assert_eq!(premultiplied, [199, 99, 0, 128, 0, 0, 0, 0]);
        let mut opaque_without_alpha = [10, 20, 30, 0];
        straight_alpha(&mut opaque_without_alpha);
        assert_eq!(opaque_without_alpha, [10, 20, 30, 255]);
        let mut straight = [200, 10, 10, 100];
        straight_alpha(&mut straight);
        assert_eq!(straight, [200, 10, 10, 100]);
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

//! Checking GitHub for a newer release, and running its installer when the user asks.
//! Nothing here runs on its own: only the "Check for updates" button calls it.

use std::path::PathBuf;

use serde_json::Value;
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest,
};
use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{HSTRING, PCWSTR, w};

const LATEST: &str = "https://api.github.com/repos/Matthieu1999/ShojiScreens/releases/latest";

#[derive(Debug, PartialEq)]
pub enum Check {
    UpToDate,
    /// The repository has no published release yet.
    NoRelease,
    Available(Release),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The release page, with its notes.
    pub page: String,
    pub installer: Option<Installer>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Installer {
    pub name: String,
    pub url: String,
    /// Lowercase hex SHA-256 that GitHub computed for the uploaded file.
    pub sha256: Option<String>,
}

/// In debug builds, `SHOJISCREENS_UPDATE_URL` replaces the GitHub address, to test the whole
/// update path against a local server; it also allows plain `http` addresses. Published builds
/// ignore it, so that nothing can point their updates elsewhere.
fn test_url() -> Option<String> {
    cfg!(debug_assertions)
        .then(|| std::env::var("SHOJISCREENS_UPDATE_URL").ok())
        .flatten()
}

/// Far above the size of an installer: a server that sends more is not GitHub.
const MAX_ANSWER: usize = 64 << 20;

/// Addresses from GitHub's answer are opened or downloaded only over https.
fn allowed(url: &str) -> Result<(), String> {
    if url.starts_with("https://") || (test_url().is_some() && url.starts_with("http://")) {
        Ok(())
    } else {
        Err(format!("refused address: {url}"))
    }
}

/// Asks GitHub for the latest release.
pub fn check() -> Result<Check, String> {
    let url = test_url().unwrap_or_else(|| LATEST.into());
    let (status, body) = get(&url)?;
    match status {
        404 => Ok(Check::NoRelease),
        200 => {
            let json: Value = serde_json::from_slice(&body)
                .map_err(|e| format!("unexpected answer from GitHub: {e}"))?;
            Ok(compare(parse(&json)?, env!("CARGO_PKG_VERSION")))
        }
        _ => Err(format!("GitHub answered with status {status}")),
    }
}

/// Downloads the installer to the temporary folder, checks its digest, and returns its path.
pub fn download(installer: &Installer) -> Result<PathBuf, String> {
    allowed(&installer.url)?;
    let (status, bytes) = get(&installer.url)?;
    if status != 200 {
        return Err(format!("the download answered with status {status}"));
    }
    verify(&bytes, installer.sha256.as_deref())?;
    let path = std::env::temp_dir().join(&installer.name);
    std::fs::write(&path, bytes).map_err(|e| format!("cannot save the installer: {e}"))?;
    Ok(path)
}

/// Starts the installer with its usual wizard. It closes ShojiScreens itself before updating.
pub fn run(path: &std::path::Path) -> Result<(), String> {
    open(&HSTRING::from(path.as_os_str())).map_err(|_| "cannot start the installer".to_string())
}

/// Opens the release page, with its notes, in the browser.
pub fn open_page(release: &Release) -> Result<(), String> {
    allowed(&release.page)?;
    open(&HSTRING::from(release.page.as_str())).map_err(|_| "cannot open the release page".into())
}

fn open(target: &HSTRING) -> Result<(), ()> {
    let result = unsafe { ShellExecuteW(None, w!("open"), target, None, None, SW_SHOWNORMAL) };
    // ShellExecute reports success with a value above 32.
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err(())
    }
}

fn parse(json: &Value) -> Result<Release, String> {
    let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_string);
    let tag = text(json, "tag_name").ok_or("the release has no tag")?;
    let installer = json
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .find_map(|a| {
            let name = text(a, "name")?;
            // The name becomes a file name in the temporary folder: no folders in it.
            let ours = name.starts_with("ShojiScreens-Setup-")
                && name.ends_with(".exe")
                && !name.contains(['\\', '/', ':']);
            ours.then(|| Installer {
                url: text(a, "browser_download_url").unwrap_or_default(),
                sha256: text(a, "digest")
                    .and_then(|d| d.strip_prefix("sha256:").map(str::to_lowercase)),
                name,
            })
        })
        .filter(|i| !i.url.is_empty());
    Ok(Release {
        version: tag.trim_start_matches('v').to_string(),
        page: text(json, "html_url").unwrap_or_default(),
        installer,
    })
}

fn compare(release: Release, current: &str) -> Check {
    if newer(&release.version, current) {
        Check::Available(release)
    } else {
        Check::UpToDate
    }
}

/// Whether `a` is a later version than `b`, comparing major, minor and patch as numbers.
fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<u64> {
        v.split(['.', '-', '+'])
            .take(3)
            .map(|p| p.parse().unwrap_or(0))
            .collect()
    };
    parts(a) > parts(b)
}

/// `https://host[:port]/path` into its parts, for WinHTTP.
fn split_url(url: &str) -> Result<(bool, String, u16, String), String> {
    let bad = || format!("not a web address: {url}");
    let (scheme, rest) = url.split_once("://").ok_or_else(bad)?;
    let secure = match scheme {
        "https" => true,
        "http" => false,
        _ => return Err(bad()),
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| bad())?),
        None => (authority, if secure { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err(bad());
    }
    let path = if path.is_empty() { "/" } else { path };
    Ok((secure, host.to_string(), port, path.to_string()))
}

/// A GET request through WinHTTP, which uses the system proxy and follows redirects, as
/// GitHub's downloads need. Returns the status code and the body.
fn get(url: &str) -> Result<(u32, Vec<u8>), String> {
    let (secure, host, port, path) = split_url(url)?;
    let fail =
        |step: &str, e: windows::core::Error| format!("network error ({step}): {}", e.message());
    let agent = HSTRING::from(format!("ShojiScreens/{}", env!("CARGO_PKG_VERSION")));
    unsafe {
        let session = Handle(WinHttpOpen(
            &agent,
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ));
        let connect = Handle(WinHttpConnect(session.0, &HSTRING::from(host), port, 0));
        let flags = if secure {
            WINHTTP_FLAG_SECURE
        } else {
            WINHTTP_OPEN_REQUEST_FLAGS(0)
        };
        let request = Handle(WinHttpOpenRequest(
            connect.0,
            w!("GET"),
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ));
        if session.0.is_null() || connect.0.is_null() || request.0.is_null() {
            return Err(fail("open", windows::core::Error::from_thread()));
        }
        let headers: Vec<u16> = "Accept: application/vnd.github+json\r\n"
            .encode_utf16()
            .collect();
        WinHttpSendRequest(request.0, Some(&headers), None, 0, 0, 0)
            .map_err(|e| fail("send", e))?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(|e| fail("receive", e))?;
        let mut status = 0u32;
        let mut size = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .map_err(|e| fail("status", e))?;
        let mut body = Vec::new();
        let mut chunk = vec![0u8; 64 * 1024];
        loop {
            let mut read = 0u32;
            WinHttpReadData(
                request.0,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            )
            .map_err(|e| fail("read", e))?;
            if read == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..read as usize]);
            if body.len() > MAX_ANSWER {
                return Err("the answer is too large".into());
            }
        }
        Ok((status, body))
    }
}

/// Closes a WinHTTP handle when it goes out of scope.
struct Handle(*mut core::ffi::c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let _ = unsafe { WinHttpCloseHandle(self.0) };
        }
    }
}

/// An installer without a published digest is refused, as is one that does not match it.
fn verify(bytes: &[u8], expected: Option<&str>) -> Result<(), String> {
    let expected = expected.ok_or("the release does not publish the installer's digest")?;
    if sha256(bytes)? == expected {
        Ok(())
    } else {
        Err("the downloaded installer does not match its published digest".into())
    }
}

fn sha256(bytes: &[u8]) -> Result<String, String> {
    let mut digest = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    if status.is_err() {
        return Err("cannot compute the installer's digest".into());
    }
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("0.10.0", "0.9.3"));
        assert!(newer("1.0.0", "0.2.0"));
        assert!(!newer("0.2.0", "0.2.0"));
        assert!(!newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn a_release_gives_its_installer_and_digest() {
        let release = json!({
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/Matthieu1999/ShojiScreens/releases/tag/v1.2.0",
            "assets": [
                { "name": "notes.txt", "browser_download_url": "https://example.com/notes.txt" },
                {
                    "name": "ShojiScreens-Setup-1.2.0.exe",
                    "browser_download_url": "https://example.com/setup.exe",
                    "digest": "sha256:ABCDEF"
                }
            ]
        });
        let r = parse(&release).unwrap();
        assert_eq!(r.version, "1.2.0");
        let installer = r.installer.clone().unwrap();
        assert_eq!(installer.url, "https://example.com/setup.exe");
        assert_eq!(installer.sha256.as_deref(), Some("abcdef"));
        assert_eq!(compare(r.clone(), "1.1.0"), Check::Available(r.clone()));
        assert_eq!(compare(r, "1.2.0"), Check::UpToDate);
    }

    #[test]
    fn a_release_without_installer_or_tag() {
        let r = parse(&json!({ "tag_name": "v2.0.0", "assets": [] })).unwrap();
        assert!(r.installer.is_none());
        assert!(parse(&json!({ "assets": [] })).is_err());
        let sneaky = json!({ "tag_name": "v2.0.0", "assets": [{
            "name": "ShojiScreens-Setup-..\\..\\evil.exe",
            "browser_download_url": "https://example.com/evil.exe"
        }] });
        assert!(parse(&sneaky).unwrap().installer.is_none());
    }

    #[test]
    fn only_https_addresses_outside_tests() {
        if test_url().is_none() {
            assert!(allowed("https://github.com/x").is_ok());
            assert!(allowed("http://github.com/x").is_err());
            assert!(allowed("file:///C:/x.exe").is_err());
        }
    }

    #[test]
    fn urls_split_for_winhttp() {
        assert_eq!(
            split_url(LATEST).unwrap(),
            (
                true,
                "api.github.com".into(),
                443,
                "/repos/Matthieu1999/ShojiScreens/releases/latest".into()
            )
        );
        assert_eq!(
            split_url("http://127.0.0.1:8765/latest.json").unwrap(),
            (false, "127.0.0.1".into(), 8765, "/latest.json".into())
        );
        assert!(split_url("ftp://example.com/").is_err());
        assert!(split_url("https://").is_err());
    }

    #[test]
    fn an_installer_needs_a_matching_digest() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert!(verify(b"abc", Some(abc)).is_ok());
        assert!(verify(b"abd", Some(abc)).is_err());
        assert!(verify(b"abc", None).is_err(), "no digest, no install");
    }

    #[test]
    fn sha256_of_a_known_input() {
        assert_eq!(
            sha256(b"abc").unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

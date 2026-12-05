//! Checking GitHub for a newer release, and running its installer when the user asks.
//! Nothing here runs on its own: only the "Check for updates" button calls it.
//!
//! An installer runs only if it is signed with the project's release key, whose public half is
//! built into the app: whoever could change a release on GitHub still could not sign one.

use std::path::PathBuf;

use serde_json::Value;
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest,
};
use windows::Win32::Security::Cryptography::{
    BCRYPT_ECCPUBLIC_BLOB, BCRYPT_ECDSA_P256_ALG_HANDLE, BCRYPT_FLAGS, BCRYPT_KEY_HANDLE,
    BCRYPT_SHA256_ALG_HANDLE, BCryptDestroyKey, BCryptHash, BCryptImportKeyPair,
    BCryptVerifySignature,
};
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
    /// Its signature, published next to it as `<name>.sig`.
    pub signature: String,
}

/// The public release key: the X and Y of a point on the P-256 curve, in hexadecimal.
/// `scripts/new-release-key.ps1` writes it; `scripts/sign-release.ps1` signs with its other half.
const RELEASE_KEY: &str = include_str!("../installer/release-key.pub");

/// In debug builds, `SHOJISCREENS_UPDATE_URL` replaces the GitHub address, to test the whole
/// update path against a local server; it also allows plain `http` addresses. Published builds
/// ignore it, so that nothing can point their updates elsewhere.
fn test_url() -> Option<String> {
    cfg!(debug_assertions)
        .then(|| std::env::var("SHOJISCREENS_UPDATE_URL").ok())
        .flatten()
}

/// The key installers must be signed with. In debug builds, `SHOJISCREENS_UPDATE_KEY` replaces
/// it, to test the update path with a throwaway key.
fn release_key() -> Result<Vec<u8>, String> {
    let test = cfg!(debug_assertions)
        .then(|| std::env::var("SHOJISCREENS_UPDATE_KEY").ok())
        .flatten();
    from_hex(test.as_deref().unwrap_or(RELEASE_KEY).trim())
        .filter(|key| key.len() == 64)
        .ok_or_else(|| "the release key built into ShojiScreens is not valid".into())
}

fn from_hex(text: &str) -> Option<Vec<u8>> {
    if !text.is_ascii() || !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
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

/// Downloads the installer and its signature, checks the signature against the release key, and
/// saves the installer to the temporary folder. Returns its path.
pub fn download(installer: &Installer) -> Result<PathBuf, String> {
    allowed(&installer.url)?;
    allowed(&installer.signature)?;
    let fetch = |url: &str| match get(url)? {
        (200, bytes) => Ok(bytes),
        (status, _) => Err(format!("the download answered with status {status}")),
    };
    let bytes = fetch(&installer.url)?;
    let signature = fetch(&installer.signature)?;
    if !signed_by(&release_key()?, &bytes, &signature)? {
        return Err("the installer is not signed with the ShojiScreens release key".into());
    }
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

/// The invite to the OliMatthDev Discord server, where new versions are announced.
const DISCORD: &str = "https://discord.gg/UGNhaHZfGu";

/// Opens the Discord server's invite in the browser.
pub fn open_discord() -> Result<(), String> {
    open(&HSTRING::from(DISCORD)).map_err(|_| "cannot open the Discord invite".into())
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
    let assets = json
        .get("assets")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|a| Some((text(a, "name")?, text(a, "browser_download_url")?)))
        .collect::<Vec<_>>();
    let installer = assets
        .iter()
        .find(|(name, _)| {
            // The name becomes a file name in the temporary folder: no folders in it.
            name.starts_with("ShojiScreens-Setup-")
                && name.ends_with(".exe")
                && !name.contains(['\\', '/', ':'])
        })
        .and_then(|(name, url)| {
            // An installer without its signature cannot be installed from the app.
            let signature = assets.iter().find(|(n, _)| *n == format!("{name}.sig"))?;
            Some(Installer {
                name: name.clone(),
                url: url.clone(),
                signature: signature.1.clone(),
            })
        });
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

/// Whether `signature` is the ECDSA P-256 signature of the SHA-256 of `data` by `public_key`
/// (X then Y, 64 bytes). The signature is R then S, 64 bytes, as .NET and Windows write it.
fn signed_by(public_key: &[u8], data: &[u8], signature: &[u8]) -> Result<bool, String> {
    if public_key.len() != 64 || signature.len() != 64 {
        return Ok(false);
    }
    // A BCRYPT_ECCKEY_BLOB: the P-256 public key magic and the size of a coordinate, then X and Y.
    let mut blob = Vec::with_capacity(72);
    blob.extend_from_slice(&0x3153_4345u32.to_le_bytes());
    blob.extend_from_slice(&32u32.to_le_bytes());
    blob.extend_from_slice(public_key);
    let digest = sha256(data)?;
    unsafe {
        let mut key = BCRYPT_KEY_HANDLE::default();
        BCryptImportKeyPair(
            BCRYPT_ECDSA_P256_ALG_HANDLE,
            None,
            BCRYPT_ECCPUBLIC_BLOB,
            &mut key,
            &blob,
            0,
        )
        .ok()
        .map_err(|_| "the release key built into ShojiScreens is not valid".to_string())?;
        let valid = BCryptVerifySignature(key, None, &digest, signature, BCRYPT_FLAGS(0)).is_ok();
        let _ = BCryptDestroyKey(key);
        Ok(valid)
    }
}

fn sha256(bytes: &[u8]) -> Result<[u8; 32], String> {
    let mut digest = [0u8; 32];
    let status = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut digest) };
    if status.is_err() {
        return Err("cannot compute the installer's digest".into());
    }
    Ok(digest)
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
    fn a_release_gives_its_installer_and_signature() {
        let mut release = json!({
            "tag_name": "v1.2.0",
            "html_url": "https://github.com/Matthieu1999/ShojiScreens/releases/tag/v1.2.0",
            "assets": [
                { "name": "notes.txt", "browser_download_url": "https://example.com/notes.txt" },
                {
                    "name": "ShojiScreens-Setup-1.2.0.exe",
                    "browser_download_url": "https://example.com/setup.exe"
                },
                {
                    "name": "ShojiScreens-Setup-1.2.0.exe.sig",
                    "browser_download_url": "https://example.com/setup.exe.sig"
                }
            ]
        });
        let r = parse(&release).unwrap();
        assert_eq!(r.version, "1.2.0");
        let installer = r.installer.clone().unwrap();
        assert_eq!(installer.url, "https://example.com/setup.exe");
        assert_eq!(installer.signature, "https://example.com/setup.exe.sig");
        assert_eq!(compare(r.clone(), "1.1.0"), Check::Available(r.clone()));
        assert_eq!(compare(r, "1.2.0"), Check::UpToDate);

        release["assets"].as_array_mut().unwrap().pop();
        assert!(
            parse(&release).unwrap().installer.is_none(),
            "no signature, no installing from the app"
        );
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

    /// A key pair made by Windows, as the release key's private half would be.
    fn key_pair() -> (BCRYPT_KEY_HANDLE, Vec<u8>) {
        use windows::Win32::Security::Cryptography::{
            BCryptExportKey, BCryptFinalizeKeyPair, BCryptGenerateKeyPair,
        };
        unsafe {
            let mut key = BCRYPT_KEY_HANDLE::default();
            BCryptGenerateKeyPair(BCRYPT_ECDSA_P256_ALG_HANDLE, &mut key, 256, 0).unwrap();
            BCryptFinalizeKeyPair(key, 0).unwrap();
            let mut blob = [0u8; 72];
            let mut len = 0u32;
            BCryptExportKey(
                key,
                None,
                BCRYPT_ECCPUBLIC_BLOB,
                Some(&mut blob),
                &mut len,
                0,
            )
            .unwrap();
            assert_eq!(len, 72);
            (key, blob[8..].to_vec())
        }
    }

    fn sign(key: BCRYPT_KEY_HANDLE, data: &[u8]) -> Vec<u8> {
        use windows::Win32::Security::Cryptography::BCryptSignHash;
        let mut signature = [0u8; 64];
        let mut len = 0u32;
        unsafe {
            BCryptSignHash(
                key,
                None,
                &sha256(data).unwrap(),
                Some(&mut signature),
                &mut len,
                BCRYPT_FLAGS(0),
            )
            .unwrap();
        }
        signature[..len as usize].to_vec()
    }

    #[test]
    fn installers_must_be_signed_with_the_release_key() {
        let (key, public) = key_pair();
        let (other, other_public) = key_pair();
        let installer = b"ShojiScreens-Setup-9.9.9.exe";
        let signature = sign(key, installer);
        assert_eq!(signed_by(&public, installer, &signature), Ok(true));
        assert_eq!(signed_by(&public, b"something else", &signature), Ok(false));
        assert_eq!(signed_by(&other_public, installer, &signature), Ok(false));
        assert_eq!(
            signed_by(&public, installer, &sign(other, installer)),
            Ok(false)
        );
        assert_eq!(signed_by(&public, installer, &signature[..63]), Ok(false));
        unsafe {
            let _ = BCryptDestroyKey(key);
            let _ = BCryptDestroyKey(other);
        }
    }

    #[test]
    fn the_built_in_release_key_is_a_curve_point() {
        let key = from_hex(RELEASE_KEY.trim()).unwrap();
        assert_eq!(key.len(), 64);
        // Windows refuses a point that is not on the curve.
        assert!(signed_by(&key, b"", &[1; 64]).is_ok());
        assert_eq!(from_hex("0g"), None);
        assert_eq!(from_hex("abc"), None);
    }

    #[test]
    fn sha256_of_a_known_input() {
        assert_eq!(
            sha256(b"abc").unwrap().to_vec(),
            from_hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap()
        );
    }
}

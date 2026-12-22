//! File downloads using what every Windows already has (`curl.exe`, with the
//! system's own HTTP stack as a second attempt), so the tool needs no bundled
//! TLS library.

use crate::antivirus;
use crate::error::{io_ctx, Error, Result};
use sha2::{Digest, Sha256};
use std::ffi::c_void;
use std::fs;
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The BOIII client is an unofficial community program. It is never bundled
/// with this tool; it is fetched from the project's own release page.
pub const CLIENT_RELEASE_API: &str = "https://api.github.com/repos/Ezz-lol/boiii-free/releases/latest";
pub const CLIENT_DIRECT_URL: &str =
    "https://github.com/Ezz-lol/boiii-free/releases/latest/download/boiii.exe";
pub const CLIENT_PAGE: &str = "https://github.com/Ezz-lol/boiii-free/releases/latest";
pub const CLIENT_ASSET: &str = "boiii.exe";

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// A website that sends nothing for this long is given up.
const PATIENCE: Duration = Duration::from_secs(30);

#[link(name = "urlmon")]
extern "system" {
    fn URLDownloadToFileW(
        caller: *mut c_void,
        url: *const u16,
        file: *const u16,
        reserved: u32,
        callback: *mut c_void,
    ) -> i32;
}
#[link(name = "wininet")]
extern "system" {
    fn DeleteUrlCacheEntryW(url: *const u16) -> i32;
}

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(std::iter::once(0)).collect()
}

/// Windows' own download waits for ever when a website stops answering, so
/// it is left alone when the file has not grown for `patience`.
fn via_urlmon(url: &str, dest: &Path, patience: Duration) -> std::result::Result<(), String> {
    let (done, result) = channel();
    let (address, file) = (url.to_string(), dest.to_path_buf());
    std::thread::spawn(move || {
        let _ = done.send(urlmon(&address, &file));
    });
    let (mut size, mut since) = (0, Instant::now());
    loop {
        match result.recv_timeout(Duration::from_millis(100)) {
            Ok(result) => return result,
            Err(RecvTimeoutError::Disconnected) => return Err("Windows download failed".into()),
            Err(RecvTimeoutError::Timeout) => {}
        }
        let now = fs::metadata(dest).map_or(0, |m| m.len());
        if now != size {
            (size, since) = (now, Instant::now());
        }
        if since.elapsed() > patience {
            return Err("the website stopped answering".into());
        }
    }
}

fn urlmon(url: &str, dest: &Path) -> std::result::Result<(), String> {
    let wurl = wide(std::ffi::OsStr::new(url));
    let wdest = wide(dest.as_os_str());
    unsafe {
        // Avoid being handed an old copy from the system cache.
        DeleteUrlCacheEntryW(wurl.as_ptr());
        let hr =
            URLDownloadToFileW(std::ptr::null_mut(), wurl.as_ptr(), wdest.as_ptr(), 0, std::ptr::null_mut());
        if hr == 0 {
            Ok(())
        } else {
            Err(format!("Windows download failed (code 0x{:08X})", hr as u32))
        }
    }
}

fn via_curl(url: &str, dest: &Path, patience: Duration) -> std::result::Result<(), String> {
    let curl = crate::paths::system32()
        .map(|d| d.join("curl.exe"))
        .filter(|p| p.is_file())
        .ok_or("curl.exe not available")?;
    let seconds = patience.as_secs().max(1).to_string();
    // A secure address must not lead to one that is not.
    let kinds = if url.starts_with("https:") { "=https" } else { "=http,https" };
    let out = std::process::Command::new(curl)
        .args(["-L", "--fail", "--silent", "--show-error", "--user-agent", "BoiiiServerMaker"])
        .args(["--proto", kinds, "--connect-timeout", &seconds])
        .args(["--speed-limit", "1", "--speed-time", &seconds, "-o"])
        .arg(dest)
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!("curl: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }
}

/// Downloads `url` to `dest` (written to `<dest>.part` first, so a broken
/// download never leaves a half file under the real name).
pub fn download(url: &str, dest: &Path) -> Result<()> {
    download_within(url, dest, PATIENCE)
}

/// [`download`], giving up on a website that sends nothing for `patience`.
///
/// `curl.exe` comes with Windows and is asked first. Windows' own download is
/// the second attempt: it knows about the proxy some networks need.
pub fn download_within(url: &str, dest: &Path, patience: Duration) -> Result<()> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(Error::Other(format!("refusing to download from non-web address: {url}")));
    }
    if let Some(parent) = dest.parent() {
        io_ctx(fs::create_dir_all(parent), "create", parent)?;
    }
    let part = |attempt: &str| {
        let mut name = dest.as_os_str().to_owned();
        name.push(format!(".{attempt}part"));
        let part = PathBuf::from(name);
        let _ = fs::remove_file(&part);
        part
    };
    let mut got = part("");
    let mut result = via_curl(url, &got, patience);
    if let Err(first) = result {
        // Another name: the first attempt could still have its file open.
        let _ = fs::remove_file(&got);
        got = part("2.");
        result = via_urlmon(url, &got, patience).map_err(|second| format!("{first}; {second}"));
    }
    if result.is_ok() && !got.is_file() {
        result = Err("no file received".into());
    }
    if let Err(why) = result {
        let _ = fs::remove_file(&got);
        return Err(Error::Other(format!("could not download {url}: {why}. Check the internet connection.")));
    }
    let _ = fs::remove_file(dest);
    io_ctx(fs::rename(&got, dest), "move download to", dest)
}

/// Several files at once, over few connections: for many small files, starting
/// `curl.exe` for each of them would take longer than the download.
pub struct Batch<'a> {
    folder: &'a Path,
    secure: bool,
    config: String,
}

impl<'a> Batch<'a> {
    pub fn new(folder: &'a Path) -> Batch<'a> {
        Batch { folder, secure: true, config: String::new() }
    }

    /// `name`: where it goes in the folder, with `/` between folders, which
    /// must be there. Neither may contain quotes or backslashes.
    pub fn add(&mut self, url: &str, name: &str) {
        self.secure &= url.starts_with("https:");
        self.config += &format!("url = \"{url}\"\noutput = \"{name}\"\n");
    }

    /// Fetches what it can. What arrived is for the caller to check.
    pub fn run(self) {
        // An older `curl.exe` does not know the first way, and says so with 2.
        let several = ["--parallel", "--parallel-max", "8"];
        if !self.config.is_empty() && self.curl(&several) == Some(2) {
            self.curl(&[]);
        }
    }

    fn curl(&self, more: &[&str]) -> Option<i32> {
        let seconds = PATIENCE.as_secs().to_string();
        let mut curl = std::process::Command::new(crate::paths::system32()?.join("curl.exe"))
            .args(["-L", "--fail", "--silent", "--user-agent", "BoiiiServerMaker", "--retry", "2"])
            .args(["--proto", if self.secure { "=https" } else { "=http,https" }])
            .args(["--connect-timeout", &seconds, "--speed-limit", "1", "--speed-time", &seconds])
            .args(more)
            .args(["--config", "-"])
            // Names inside the folder: curl may not know every letter of its path.
            .current_dir(self.folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .ok()?;
        // Dropped at the end of the line: no more to come.
        let _ = curl.stdin.take()?.write_all(self.config.as_bytes());
        curl.wait().ok()?.code()
    }
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut f = io_ctx(fs::File::open(path), "open", path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = io_ctx(f.read(&mut buf), "read", path)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Download address and (if published) SHA-256 of the client in a GitHub
/// "latest release" answer.
pub fn client_asset_from_release(json: &str) -> Option<(String, Option<String>)> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    for asset in v.get("assets")?.as_array()? {
        if asset.get("name").and_then(|n| n.as_str()).map(|n| n.eq_ignore_ascii_case(CLIENT_ASSET))
            != Some(true)
        {
            continue;
        }
        let url = asset.get("browser_download_url")?.as_str()?.to_string();
        if !url.starts_with("https://github.com/") {
            return None;
        }
        let digest = asset
            .get("digest")
            .and_then(|d| d.as_str())
            .and_then(|d| d.strip_prefix("sha256:"))
            .map(|d| d.to_lowercase());
        return Some((url, digest));
    }
    None
}

/// True if the file starts like a Windows program and is not tiny.
pub fn looks_like_program(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 2];
    f.read_exact(&mut magic).is_ok()
        && &magic == b"MZ"
        && f.metadata().map(|m| m.len() > 512 * 1024).unwrap_or(false)
}

/// Downloads the BOIII client to `dest`, checking the published checksum
/// when the release lists one.
pub fn fetch_client(dest: &Path, work_dir: &Path, log: &dyn Fn(&str)) -> Result<()> {
    io_ctx(fs::create_dir_all(work_dir), "create", work_dir)?;
    let json_path = work_dir.join("boiii-release.json");
    let (url, digest) = match download(CLIENT_RELEASE_API, &json_path)
        .ok()
        .and_then(|_| fs::read_to_string(&json_path).ok())
        .and_then(|t| client_asset_from_release(&t))
    {
        Some(found) => found,
        None => {
            log("Release information not available; using the direct download address without a checksum.");
            (CLIENT_DIRECT_URL.to_string(), None)
        }
    };
    let _ = fs::remove_file(&json_path);

    log(&format!("Downloading the BOIII client from {url}"));
    let tmp = work_dir.join("boiii.exe.download");
    download(&url, &tmp).map_err(|e| match e {
        e @ Error::Blocked(_) => e,
        e => Error::NeedClient(format!(
            "{e} You can also download boiii.exe yourself from {CLIENT_PAGE} and put it in the server folder."
        )),
    })?;
    if let Err(e) = antivirus::let_through(&tmp) {
        let _ = fs::remove_file(&tmp);
        return Err(e);
    }

    let verdict = (|| {
        if !looks_like_program(&tmp) {
            return Err("the downloaded file is not a Windows program".to_string());
        }
        if let Some(want) = &digest {
            let got = sha256_file(&tmp).map_err(|e| e.to_string())?;
            if &got != want {
                return Err(format!("checksum mismatch (expected {want}, got {got})"));
            }
            log("Checksum matches the one published with the release.");
        }
        Ok(())
    })();
    if let Err(why) = verdict {
        let _ = fs::remove_file(&tmp);
        return Err(Error::NeedClient(format!("BOIII client download rejected: {why}.")));
    }
    if let Some(parent) = dest.parent() {
        io_ctx(fs::create_dir_all(parent), "create", parent)?;
    }
    crate::fsutil::copy_file(&tmp, dest, &mut |_| {})?;
    let _ = fs::remove_file(&tmp);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// Serves one fixed answer to every request on a local port.
    fn serve(status: &'static str, body: &'static [u8], hits: usize) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(hits) {
                let Ok(mut s) = stream else { continue };
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(body);
            }
        });
        port
    }

    #[test]
    fn downloads_from_a_local_web_server() {
        let tmp = tempfile::tempdir().unwrap();
        let port = serve("200 OK", b"file-content-123", 4);
        let dest = tmp.path().join("sub").join("out.bin");
        download(&format!("http://127.0.0.1:{port}/x.bin"), &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"file-content-123");
        assert!(!tmp.path().join("sub").join("out.bin.part").exists());
    }

    #[test]
    fn failed_download_leaves_nothing_behind() {
        let tmp = tempfile::tempdir().unwrap();
        let port = serve("404 Not Found", b"nope", 4);
        let dest = tmp.path().join("out.bin");
        assert!(download(&format!("http://127.0.0.1:{port}/missing"), &dest).is_err());
        assert!(!dest.exists());
        assert!(download("file:///C:/x", &dest).is_err());
    }

    #[test]
    fn a_website_that_stops_answering_is_given_up() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming().take(4) {
                let Ok(mut s) = stream else { continue };
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5000\r\n\r\nhalf");
                held.push(s);
            }
        });
        let tmp = tempfile::tempdir().unwrap();
        let dest = tmp.path().join("out.bin");
        let start = Instant::now();
        let url = format!("http://127.0.0.1:{port}/x");
        let error = download_within(&url, &dest, Duration::from_secs(1)).unwrap_err().to_string();
        assert!(start.elapsed() < Duration::from_secs(15), "{:?}", start.elapsed());
        assert!(error.contains("stopped answering"), "{error}");
        assert!(!dest.exists());
    }

    #[test]
    fn sha256_known_value() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("abc");
        fs::write(&p, b"abc").unwrap();
        assert_eq!(
            sha256_file(&p).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn reads_release_json() {
        let json = r#"{"tag_name":"v3.0.0","assets":[
            {"name":"other.zip","browser_download_url":"https://github.com/a/b/releases/download/v1/other.zip"},
            {"name":"boiii.exe","digest":"sha256:ABCDEF","browser_download_url":"https://github.com/Ezz-lol/boiii-free/releases/download/v3.0.0/boiii.exe"}]}"#;
        assert_eq!(
            client_asset_from_release(json),
            Some((
                "https://github.com/Ezz-lol/boiii-free/releases/download/v3.0.0/boiii.exe".into(),
                Some("abcdef".into())
            ))
        );
        assert_eq!(client_asset_from_release(r#"{"assets":[]}"#), None);
        assert_eq!(client_asset_from_release("rate limited"), None);
        let evil =
            r#"{"assets":[{"name":"boiii.exe","browser_download_url":"https://example.com/boiii.exe"}]}"#;
        assert_eq!(client_asset_from_release(evil), None, "only github.com downloads are accepted");
    }
}

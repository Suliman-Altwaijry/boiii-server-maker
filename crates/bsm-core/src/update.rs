//! Whether there is a newer version of this program. It asks GitHub for the
//! newest release, at most once a day, and only tells: getting it is for the
//! user to do.

use crate::download;
use crate::error::{Error, Result};
use crate::fsutil;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where this program is published, from `Cargo.toml`. Empty: nowhere.
const HOME: &str = env!("CARGO_PKG_REPOSITORY");
/// How to get from this version to the newer one.
pub const HOW: &str = "Run its installer over this one: your settings stay, and a server that is running goes \
    on. For the portable version, stop the server, close the window and unpack the new zip over the old files.";
/// Seconds between two questions.
const DAY: u64 = 24 * 60 * 60;
/// A website that sends nothing for this long is given up.
const PATIENCE: Duration = Duration::from_secs(10);

/// What GitHub said the last time.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// Seconds since 1970.
    asked: u64,
    version: String,
}

/// The page with the newest version. Always the one this program was built
/// for, whatever the answer says.
pub fn page() -> String {
    format!("{HOME}/releases/latest")
}

/// The address to ask. `BSM_RELEASES_ADDRESS` replaces it for trials.
fn address() -> Option<String> {
    if let Ok(other) = std::env::var("BSM_RELEASES_ADDRESS") {
        return Some(other);
    }
    let name = HOME.strip_prefix("https://github.com/")?;
    Some(format!("https://api.github.com/repos/{name}/releases/latest"))
}

/// `v0.52.0` as numbers. Anything else is not a version of this program.
fn numbers(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.trim().trim_start_matches('v').split('.').map(|part| part.parse().ok());
    let numbers = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(numbers)
}

pub fn is_newer(version: &str, than: &str) -> bool {
    matches!((numbers(version), numbers(than)), (Some(new), Some(old)) if new > old)
}

fn note(data_dir: &Path) -> PathBuf {
    data_dir.join("update.json")
}

fn load(data_dir: &Path) -> Known {
    let known = fsutil::read(&note(data_dir)).ok().and_then(|text| serde_json::from_slice(&text).ok());
    known.unwrap_or_default()
}

/// The newer version that was found earlier, if this program is still older.
pub fn known(data_dir: &Path) -> Option<String> {
    Some(load(data_dir).version).filter(|version| is_newer(version, crate::VERSION))
}

/// Whether the last answer is a day old. A clock that was set back counts too.
pub fn is_due(data_dir: &Path) -> bool {
    let asked = load(data_dir).asked;
    !(asked..asked.saturating_add(DAY)).contains(&now())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Asks now. Gives the newer version, or None if this is the newest.
pub fn look(data_dir: &Path) -> Result<Option<String>> {
    match address() {
        Some(address) => look_at(&address, data_dir),
        None => Err(Error::other("This copy does not know where new versions are published.")),
    }
}

fn look_at(address: &str, data_dir: &Path) -> Result<Option<String>> {
    #[derive(Deserialize)]
    struct Release {
        tag_name: String,
    }
    let answer = data_dir.join("tmp").join("newest-version.json");
    download::download_within(address, &answer, PATIENCE)?;
    let text = std::fs::read(&answer);
    let _ = std::fs::remove_file(&answer);
    let version = text
        .ok()
        .and_then(|text| serde_json::from_slice::<Release>(&text).ok())
        .and_then(|release| numbers(&release.tag_name))
        .map(|[major, minor, patch]| format!("{major}.{minor}.{patch}"))
        .ok_or_else(|| {
            Error::other(format!("GitHub did not say which version is the newest. See {}", page()))
        })?;
    let known = Known { asked: now(), version };
    fsutil::write_whole(&note(data_dir), &serde_json::to_string_pretty(&known)?)?;
    Ok(Some(known.version).filter(|version| is_newer(version, crate::VERSION)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    /// A website that gives this answer to everybody.
    fn website(status: &'static str, body: String) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/latest", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.read(&mut [0; 2048]);
                let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
                let _ = write!(stream, "{head}Connection: close\r\n\r\n{body}");
            }
        });
        address
    }

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(
            is_newer("v0.52.0", "0.51.0") && is_newer("0.100.0", "0.51.9") && is_newer("1.0.0", "0.51.0")
        );
        assert!(!is_newer("v0.51.0", "0.51.0") && !is_newer("0.9.0", "0.51.0"));
        for odd in ["", "v1", "0.52", "0.52.0-beta", "0.52.0.1", "nightly"] {
            assert!(!is_newer(odd, "0.51.0"), "{odd}");
        }
        assert!(numbers(crate::VERSION).is_some());
    }

    #[test]
    fn a_newer_version_is_told_once_a_day_and_remembered() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        assert!(is_due(data) && known(data).is_none());
        let newer = website("200 OK", r#"{"tag_name":"v999.0.1","html_url":"https://else.example/"}"#.into());
        assert_eq!(look_at(&newer, data).unwrap().as_deref(), Some("999.0.1"));
        assert_eq!(known(data).as_deref(), Some("999.0.1"));
        assert!(!is_due(data));
        assert!(!data.join("tmp/newest-version.json").exists());
        assert!(!page().contains("else.example"));

        // Yesterday's answer, and one from the future of a wrong clock.
        for asked in [now() - DAY, now() + DAY] {
            let known = Known { asked, version: "999.0.1".into() };
            std::fs::write(note(data), serde_json::to_string(&known).unwrap()).unwrap();
            assert!(is_due(data));
        }
        // After the update there is nothing to tell any more.
        let same = website("200 OK", format!(r#"{{"tag_name":"v{}"}}"#, crate::VERSION));
        assert_eq!(look_at(&same, data).unwrap(), None);
        assert_eq!(known(data), None);
    }

    #[test]
    fn an_answer_that_is_none_changes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        for (status, body) in
            [("404 Not Found", "{}"), ("200 OK", "<html>"), ("200 OK", r#"{"tag_name":"x"}"#)]
        {
            assert!(look_at(&website(status, body.into()), data).is_err(), "{status} {body}");
            assert!(is_due(data) && known(data).is_none(), "it is asked again later");
        }
    }
}

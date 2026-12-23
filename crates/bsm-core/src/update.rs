//! Whether there is a newer version of this program. It asks GitHub for the
//! newest release, at most once a day, and only tells. When the user says so,
//! it fetches the setup program of that release, checks it and runs it.

use crate::error::{io_ctx, Error, Result};
use crate::{antivirus, download, fsutil, install};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where this program is published, from `Cargo.toml`. Empty: nowhere.
const HOME: &str = env!("CARGO_PKG_REPOSITORY");
/// What a release calls the setup program.
const SETUP: &str = "BoiiiServerMakerSetup.exe";
/// What [`install`] does, for the user.
pub const WHAT_HAPPENS: &str =
    "The app closes for a moment and opens again as the new version. Your settings \
    stay, and a server that is running goes on.";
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
    /// The version of this program whose window was open the last time.
    ran: String,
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

fn store(data_dir: &Path, known: &Known) -> Result<()> {
    fsutil::write_whole(&note(data_dir), &serde_json::to_string_pretty(known)?)
}

/// Notes that this version runs. Gives the older one that ran before it, once.
pub fn has_come_from(data_dir: &Path) -> Option<String> {
    let known = load(data_dir);
    if known.ran == crate::VERSION {
        return None;
    }
    let before = known.ran.clone();
    let _ = store(data_dir, &Known { ran: crate::VERSION.into(), ..known });
    is_newer(crate::VERSION, &before).then_some(before)
}

/// The page that says what is new in this version.
pub fn page_of_this() -> String {
    format!("{HOME}/releases/tag/v{}", crate::VERSION)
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

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    /// `sha256:...`, worked out by GitHub.
    digest: Option<String>,
}

fn look_at(address: &str, data_dir: &Path) -> Result<Option<String>> {
    let (_, version) = ask(address, data_dir)?;
    let known = Known { asked: now(), version, ..load(data_dir) };
    store(data_dir, &known)?;
    Ok(Some(known.version).filter(|version| is_newer(version, crate::VERSION)))
}

/// The newest release and its version.
fn ask(address: &str, data_dir: &Path) -> Result<(Release, String)> {
    let answer = data_dir.join("tmp").join("newest-version.json");
    download::download_within(address, &answer, PATIENCE)?;
    let text = std::fs::read(&answer);
    let _ = std::fs::remove_file(&answer);
    text.ok()
        .and_then(|text| serde_json::from_slice::<Release>(&text).ok())
        .and_then(|release| {
            let [major, minor, patch] = numbers(&release.tag_name)?;
            Some((release, format!("{major}.{minor}.{patch}")))
        })
        .ok_or_else(|| {
            Error::other(format!("GitHub did not say which version is the newest. See {}", page()))
        })
}

/// Whether [`install`] can renew the copy in `dir`: the setup program has put
/// it there. A portable one is only a folder.
pub fn can_install(dir: &Path) -> bool {
    install::Copy::of_this_user().is_some_and(|copy| copy.is_in(dir))
}

/// Fetches the setup program of the newest version. Gives that version and
/// where the file is.
pub fn fetch(data_dir: &Path, log: &dyn Fn(&str)) -> Result<(String, PathBuf)> {
    let address =
        address().ok_or_else(|| Error::other("This copy does not know where new versions are published."))?;
    // In a trial, the files are where the answer is.
    let trial = std::env::var("BSM_RELEASES_ADDRESS").ok();
    let trial = trial.as_deref().and_then(|a| a.rsplit_once('/')).map(|(folder, _)| format!("{folder}/"));
    fetch_from(&address, &trial.unwrap_or_else(|| format!("{HOME}/releases/download/")), data_dir, log)
}

/// `files`: how the address of every file of a release begins. Nothing else is
/// run, whatever the answer says, and nothing without a matching checksum.
fn fetch_from(address: &str, files: &str, data_dir: &Path, log: &dyn Fn(&str)) -> Result<(String, PathBuf)> {
    let (release, version) = ask(address, data_dir)?;
    if !is_newer(&version, crate::VERSION) {
        return Err(Error::other(format!("Version {} is the newest.", crate::VERSION)));
    }
    let by_hand = |why: &str| Error::other(format!("{why} Get version {version} here instead: {}", page()));
    let setup = release.assets.iter().find(|asset| asset.name.eq_ignore_ascii_case(SETUP));
    let setup = setup.ok_or_else(|| by_hand("The release has no setup program."))?;
    let from = setup.browser_download_url.get(..files.len());
    if !from.is_some_and(|from| from.eq_ignore_ascii_case(files)) {
        return Err(by_hand("The setup program of the release is somewhere else than expected."));
    }
    let wanted = setup.digest.as_deref().and_then(|digest| digest.strip_prefix("sha256:"));
    let wanted = wanted.ok_or_else(|| by_hand("The release does not say how to check its setup program."))?;

    log(&format!("Downloading version {version}..."));
    let file = data_dir.join("tmp").join(SETUP);
    download::download(&setup.browser_download_url, &file)?;
    let checked = antivirus::let_through(&file).and_then(|()| {
        let is_right = download::sha256_file(&file)?.eq_ignore_ascii_case(wanted);
        if is_right && download::looks_like_program(&file) {
            Ok(())
        } else {
            Err(by_hand("The download is not what the release says it is, so it was deleted."))
        }
    });
    if let Err(e) = checked {
        let _ = std::fs::remove_file(&file);
        return Err(e);
    }
    log("The download is complete, and its checksum is right.");
    Ok((version, file))
}

/// A window that was closed by the setup program could not delete it.
pub fn tidy(data_dir: &Path) {
    let file = data_dir.join("tmp").join(SETUP);
    let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|when| when.elapsed().ok());
    // Not one that is being fetched or run.
    if age.is_some_and(|age| age > Duration::from_secs(60 * 60)) {
        let _ = std::fs::remove_file(file);
    }
}

/// Runs the setup program for the copy in `dir` and waits for it. It closes
/// the windows of this program and opens them again, so a window does not
/// live to see the end if all goes well.
pub fn install(setup: &Path, dir: &Path) -> Result<()> {
    let said = std::fs::metadata(install::silent_log()).map_or(0, |log| log.len());
    let ended = Command::new(setup).args(["--silent", "--dir"]).arg(dir).status();
    let _ = std::fs::remove_file(setup);
    if io_ctx(ended, "start", setup)?.success() {
        return Ok(());
    }
    let why = install::problem_since(said).unwrap_or_else(|| "The setup program did not say why.".into());
    Err(Error::other(format!("The new version could not be installed. {why}")))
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
    fn an_update_is_told_once() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(has_come_from(tmp.path()), None, "a new PC has nothing to compare with");
        let ran = |version: &str| {
            store(tmp.path(), &Known { asked: 7, ran: version.into(), ..Default::default() }).unwrap()
        };
        ran("0.9.0");
        assert_eq!(has_come_from(tmp.path()).as_deref(), Some("0.9.0"));
        assert_eq!(has_come_from(tmp.path()), None);
        assert_eq!(load(tmp.path()).asked, 7, "the rest of the note stays");
        ran("999.0.0");
        assert_eq!(has_come_from(tmp.path()), None, "somebody went back to an older one");
        assert_eq!(load(tmp.path()).ran, crate::VERSION);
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
            let known = Known { asked, version: "999.0.1".into(), ..Default::default() };
            std::fs::write(note(data), serde_json::to_string(&known).unwrap()).unwrap();
            assert!(is_due(data));
        }
        // After the update there is nothing to tell any more.
        let same = website("200 OK", format!(r#"{{"tag_name":"v{}"}}"#, crate::VERSION));
        assert_eq!(look_at(&same, data).unwrap(), None);
        assert_eq!(known(data), None);
    }

    /// A website with a release and its setup program.
    fn release(program: &'static [u8], digest: Option<String>, elsewhere: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let home = format!("http://{}", listener.local_addr().unwrap());
        let file =
            if elsewhere { "http://127.0.0.1:9/x.exe".into() } else { format!("{home}/files/{SETUP}") };
        let answer = serde_json::json!({
            "tag_name": "v999.0.1",
            "assets": [
                { "name": "SHA256SUMS.txt", "browser_download_url": file, "digest": null },
                { "name": SETUP, "browser_download_url": file, "digest": digest }
            ]
        });
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let mut asked = [0; 2048];
                let n = stream.read(&mut asked).unwrap_or(0);
                let is_file = String::from_utf8_lossy(&asked[..n]).contains("/files/");
                let body = if is_file { program.to_vec() } else { answer.to_string().into_bytes() };
                let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n", body.len());
                let _ = stream.write_all(b"Connection: close\r\n\r\n").and_then(|()| stream.write_all(&body));
            }
        });
        home
    }

    #[test]
    fn only_the_program_that_the_release_names_is_fetched() {
        let tmp = tempfile::tempdir().unwrap();
        let program: &'static [u8] = Vec::leak([b"MZ".to_vec(), vec![7; 600 * 1024]].concat());
        let there = tmp.path().join("program");
        std::fs::write(&there, program).unwrap();
        let right = Some(format!("sha256:{}", download::sha256_file(&there).unwrap().to_uppercase()));
        let get = |home: String| {
            fetch_from(&format!("{home}/latest"), &format!("{home}/files/"), tmp.path(), &|_| {})
        };
        let (version, file) = get(release(program, right.clone(), false)).unwrap();
        assert_eq!((version.as_str(), std::fs::read(&file).unwrap()), ("999.0.1", program.to_vec()));
        std::fs::remove_file(&file).unwrap();

        let wrong = Some(format!("sha256:{}", "0".repeat(64)));
        for (home, why) in [
            (release(program, wrong, false), "not what the release says"),
            (release(program, None, false), "how to check"),
            (release(program, right, true), "somewhere else"),
        ] {
            let error = get(home).unwrap_err().to_string();
            assert!(error.contains(why) && error.contains(&page()), "{error}");
            assert!(!file.exists(), "{why}");
        }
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

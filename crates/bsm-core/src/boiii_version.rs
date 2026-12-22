//! Whether BOIII itself has a newer version than the one the server runs.
//! BOIII looks for one only when it starts. Friends start theirs every day, a
//! server goes on for weeks, and BOIII does not let players and servers with
//! different protocols play together. So its list of files is asked now and
//! then, at the place where every BOIII asks at its start.

use crate::boiii_files;
use crate::error::Result;
use crate::fsutil;
use crate::server::Env;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Seconds between two looks.
const EVERY: u64 = 6 * 60 * 60;
/// The same when there was no answer.
const AFTER_FAILURE: u64 = 60 * 60;
const PATIENCE: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    /// Seconds since 1970, as the others.
    next: u64,
    /// Of the newest `boiii.exe`.
    sha1: String,
    /// When it was first seen in the list.
    since: u64,
}

fn note(data_dir: &Path) -> PathBuf {
    data_dir.join("boiii-version.json")
}

fn load(data_dir: &Path) -> Known {
    let known = fsutil::read(&note(data_dir)).ok().and_then(|text| fsutil::parse_json(&text).ok());
    known.unwrap_or_default()
}

fn save(data_dir: &Path, known: &Known) -> Result<()> {
    fsutil::write_whole(&note(data_dir), &serde_json::to_string_pretty(known)?)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// Asks in the background when it is time for that. What it finds is there for
/// the next look at the server.
pub fn ask_if_due(env: &Env) {
    static ASKING: AtomicBool = AtomicBool::new(false);
    let next = load(&env.data_dir).next;
    // A clock that was set back counts too.
    if (next.saturating_sub(EVERY)..next).contains(&now()) || ASKING.swap(true, Ordering::AcqRel) {
        return;
    }
    let data = env.data_dir.clone();
    std::thread::spawn(move || {
        let _ = crate::crash::contained(|| ask(&data));
        ASKING.store(false, Ordering::Release);
    });
}

fn ask(data_dir: &Path) -> Result<()> {
    let answer = boiii_files::newest_program(data_dir, PATIENCE);
    let known = load(data_dir).after(answer.as_deref().ok(), now());
    save(data_dir, &known)
}

impl Known {
    fn after(self, sha1: Option<&str>, now: u64) -> Known {
        match sha1 {
            None => Known { next: now + AFTER_FAILURE, ..self },
            Some(same) if same.eq_ignore_ascii_case(&self.sha1) => Known { next: now + EVERY, ..self },
            Some(new) => Known { next: now + EVERY, sha1: new.to_string(), since: now },
        }
    }

    /// `started`: a server that was started later and still is another version
    /// does not take the new one, for example because updates are switched off
    /// in BOIII. Another start would not help.
    fn is_newer(&self, program: &str, started: u64) -> bool {
        !self.sha1.is_empty() && started <= self.since && !program.eq_ignore_ascii_case(&self.sha1)
    }
}

/// Keeps in mind what the program of the running server is.
#[derive(Debug, Default)]
pub struct Watch {
    /// The newest version at the last look, and whether the server is older.
    last: Option<(Known, bool)>,
}

impl Watch {
    /// `started`: when the server was started, in seconds since 1970.
    pub fn is_outdated(&mut self, env: &Env, started: u64) -> bool {
        let known = load(&env.data_dir);
        if let Some((_, outdated)) = self.last.as_ref().filter(|(last, _)| *last == known) {
            return *outdated;
        }
        let program = boiii_files::sha1_of(&env.client_exe());
        let outdated = program.is_ok_and(|program| known.is_newer(&program, started));
        self.last = Some((known, outdated));
        outdated
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn a_server_that_was_started_before_the_new_version_is_outdated() {
        let tmp = tempfile::tempdir().unwrap();
        let env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        std::fs::create_dir_all(&env.server_dir).unwrap();
        std::fs::write(env.client_exe(), "one").unwrap();
        let one = boiii_files::sha1_of(&env.client_exe()).unwrap();
        let look = |started| Watch::default().is_outdated(&env, started);
        assert!(!look(100), "nothing is known yet");

        let first = Known::default().after(Some(&one.to_uppercase()), 1000);
        save(tmp.path(), &first).unwrap();
        assert!(!look(100), "it has the newest");
        // Asked again, and without an answer.
        let same = first.clone().after(Some(&one), 30_000).after(None, 60_000);
        assert_eq!((same.since, same.next), (1000, 60_000 + AFTER_FAILURE));

        let mut watch = Watch::default();
        assert!(!watch.is_outdated(&env, 100));
        save(tmp.path(), &same.after(Some("other"), 70_000)).unwrap();
        assert!(watch.is_outdated(&env, 100) && watch.is_outdated(&env, 100));
        assert!(!look(70_001), "it was started after that, and does not take it");
        // The new version is there.
        let two = Known { sha1: one, ..load(tmp.path()) };
        save(tmp.path(), &two).unwrap();
        assert!(!watch.is_outdated(&env, 100));
    }

    #[test]
    fn it_is_asked_only_now_and_then() {
        let tmp = tempfile::tempdir().unwrap();
        let env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        let known = Known { next: now() + 60, ..Default::default() };
        save(tmp.path(), &known).unwrap();
        ask_if_due(&env);
        assert_eq!(load(tmp.path()), known);
    }
}

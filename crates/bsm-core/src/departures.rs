//! Who left the server and why, from what BOIII writes about it. In the list of
//! players somebody is just gone; whether they wanted that is what the host
//! would like to know.

use crate::fsutil;
use crate::script_errors::without_colours;
use crate::server_log;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// So many are kept.
const MOST: usize = 20;
/// Seconds. After such a break nobody knows when a line was written.
const LATELY: u64 = 120;
/// More at once is not read.
const LONGEST: u64 = 4 * 1024 * 1024;
/// Seconds between two hints that somebody tries too often.
const QUIET: u64 = 300;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Departure {
    pub name: String,
    /// Empty in what an older version has written.
    #[serde(default)]
    pub id: String,
    /// None: they left by themselves.
    pub why: Option<String>,
    /// Seconds since 1970.
    pub when: u64,
}

impl Departure {
    pub fn explain(&self) -> String {
        match &self.why {
            None => format!("{} left the game.", self.name),
            Some(why) => format!("{} dropped out: {why}.", self.name),
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// BOIII takes nobody who tried more than five times in ten seconds.
pub const TOO_OFTEN: &str =
    "Somebody tries to join again and again, and BOIII does not listen to them for the \
                             moment. Ask them to wait ten seconds, and then to try once.";

/// `Client 'Moth' (110000112345678) disconnected: EXE_TIMEDOUT`
fn departure(line: &str, when: u64) -> Option<Departure> {
    let (who, why) = line.strip_prefix("Client '")?.split_once(") disconnected: ")?;
    let (name, id) = who.rsplit_once("' (")?;
    let is_id = !id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit());
    let id = id.to_lowercase();
    is_id.then(|| Departure { name: without_colours(name), id, why: reason(why.trim()), when })
}

fn reason(why: &str) -> Option<String> {
    let known = why.trim_start_matches("EXE_").to_ascii_uppercase();
    let words = match known.as_str() {
        "DISCONNECTED" | "PLAYERDISCONNECTED" | "NO REASON GIVEN" => return None,
        "TIMEDOUT" => "the connection to them was lost",
        "LOSTRELIABLECOMMANDS" => "their connection was too slow",
        "PLAYERKICKED" => "they were removed",
        _ => return Some(format!("BOIII says \"{}\"", without_colours(why).trim_end_matches('.'))),
    };
    Some(words.into())
}

/// Kept in a file: the window and the part in the background take turns, and the
/// next one goes on where the last one stopped.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Known {
    log: PathBuf,
    read_to: u64,
    /// When that was written down, in seconds since 1970.
    at: u64,
    /// The newest last.
    found: Vec<Departure>,
}

impl Known {
    fn file(data_dir: &Path) -> PathBuf {
        data_dir.join("departures.json")
    }

    fn load(data_dir: &Path) -> Known {
        let known = fsutil::read(&Known::file(data_dir)).ok();
        known.and_then(|text| fsutil::parse_json(&text).ok()).unwrap_or_default()
    }

    fn save(&mut self, data_dir: &Path, now: u64) {
        self.at = now;
        if let Ok(text) = serde_json::to_string(self) {
            let _ = fsutil::write_whole(&Known::file(data_dir), &text);
        }
    }

    /// Turns to this log. There is no time in its lines, so what was written
    /// while nobody looked is left out.
    fn turn_to(&mut self, log: &Path, now: u64) {
        let lately = |when: u64| now.saturating_sub(when) < LATELY;
        if self.log == log && lately(self.at) {
            return;
        }
        let new = server_log::started(log).is_some_and(lately);
        self.read_to = if new { 0 } else { fs::metadata(log).map_or(0, |file| file.len()) };
        self.log = log.to_path_buf();
    }
}

/// Follows what the running server writes.
#[derive(Debug, Default)]
pub struct Watch {
    known: Known,
    /// When it was said last that somebody tries too often.
    hinted: Option<u64>,
}

impl Watch {
    /// The newest last.
    pub fn found(&self) -> &[Departure] {
        &self.known.found
    }

    /// Returns what there is to say since the last look.
    pub fn look(&mut self, data_dir: &Path, log: &Path) -> Vec<String> {
        self.look_at(data_dir, log, now())
    }

    fn look_at(&mut self, data_dir: &Path, log: &Path, now: u64) -> Vec<String> {
        let mut changed = self.known.log != log;
        if changed {
            if self.known.log.as_os_str().is_empty() {
                self.known = Known::load(data_dir);
            }
            self.known.turn_to(log, now);
        }
        let text = self.new_lines().unwrap_or_default();
        let mut news = Vec::new();
        for line in text.lines() {
            if let Some(gone) = departure(line, now) {
                news.push(gone.explain());
                self.known.found.push(gone);
                changed = true;
            } else if line.starts_with("[Security] Rejected connection from rate-limited IP")
                && !self.hinted_within(QUIET, now)
            {
                self.hinted = Some(now);
                news.push(TOO_OFTEN.into());
            }
        }
        let found = &mut self.known.found;
        found.drain(..found.len().saturating_sub(MOST));
        if changed || now.abs_diff(self.known.at) >= LATELY / 2 {
            self.known.save(data_dir, now);
        }
        news
    }

    fn hinted_within(&self, seconds: u64, now: u64) -> bool {
        self.hinted.is_some_and(|last| now.abs_diff(last) < seconds)
    }

    /// Whether the hint about somebody who tries too often is still new.
    pub fn somebody_tries_too_often(&self) -> bool {
        self.hinted_within(60, now())
    }

    /// Only whole ones: the server may be writing the last one.
    fn new_lines(&mut self) -> std::io::Result<String> {
        let length = fs::metadata(&self.known.log)?.len();
        if length < self.known.read_to {
            self.known.read_to = length; // it was shortened, and all of it is known
        }
        if length == self.known.read_to {
            return Ok(String::new());
        }
        let mut file = fs::File::open(&self.known.log)?;
        file.seek(SeekFrom::Start(self.known.read_to))?;
        let mut bytes = Vec::new();
        file.take(LONGEST).read_to_end(&mut bytes)?;
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1);
        // A line without an end is no line of BOIII's.
        self.known.read_to +=
            if whole == 0 && bytes.len() as u64 == LONGEST { LONGEST } else { whole as u64 };
        Ok(String::from_utf8_lossy(&bytes[..whole]).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn says_why_somebody_left() {
        let explain = |line: &str| departure(line, 0).map(|gone| gone.explain());
        for (line, words) in [
            ("Client 'Nova' (110000112345678) disconnected: EXE_DISCONNECTED", "Nova left the game."),
            (
                "Client '^1Moth' (110000112345678) disconnected: EXE_TIMEDOUT",
                "Moth dropped out: the connection to them was lost.",
            ),
            (
                "Client 'O'Neil' (1)' (A0) disconnected: EXE_LOSTRELIABLECOMMANDS",
                "O'Neil' (1) dropped out: their connection was too slow.",
            ),
            (
                "Client 'Pixel' (A0) disconnected: Something new.",
                "Pixel dropped out: BOIII says \"Something new\".",
            ),
        ] {
            assert_eq!(explain(line).as_deref(), Some(words), "{line}");
        }
        let gone = departure("Client 'Pixel' (A0) disconnected: x", 0).unwrap();
        assert_eq!((gone.id.as_str(), gone.when), ("a0", 0));
        // As an older version wrote it.
        let old: Departure = serde_json::from_str(r#"{"name":"Nova","why":null,"when":7}"#).unwrap();
        assert_eq!((old.id.as_str(), old.when), ("", 7));
        for other in
            ["Nova: Client 'x' (1) disconnected: y", "Client 'x' disconnected: y", "Client 'x' (?) ..."]
        {
            assert_eq!(explain(other), None, "{other}");
        }
    }

    #[test]
    fn follows_the_log_from_one_watcher_to_the_next() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let (start, log) = (1_000_000, data.join("server-1000000.log"));
        let add = |path: &Path, text: &str| {
            fs::File::options()
                .create(true)
                .append(true)
                .open(path)
                .unwrap()
                .write_all(text.as_bytes())
                .unwrap()
        };
        let mut watch = Watch::default();
        assert!(watch.look_at(data, &log, start).is_empty(), "there is none yet");
        add(&log, "Loading\r\nClient 'Nova' (A1) disconnected: EXE_TIMEDOUT\r\nClient 'Moth' (A2) disco");
        assert_eq!(watch.look_at(data, &log, start + 5).len(), 1);
        assert!(watch.look_at(data, &log, start + 6).is_empty());
        add(&log, "nnected: EXE_DISCONNECTED\r\n");
        assert_eq!(watch.look_at(data, &log, start + 7), ["Moth left the game."]);

        let rejected = "[Security] Rejected connection from rate-limited IP\r\n";
        add(&log, &rejected.repeat(3));
        assert_eq!(watch.look_at(data, &log, start + 10), [TOO_OFTEN], "said once");
        add(&log, rejected);
        assert!(watch.look_at(data, &log, start + 200).is_empty(), "not again so soon");

        // The window takes over: nothing is said twice, and the times stay.
        add(&log, "Client 'Rook' (A3) disconnected: EXE_TIMEDOUT\r\n");
        let mut next = Watch::default();
        assert_eq!(next.look_at(data, &log, start + 210).len(), 1);
        let times: Vec<u64> = next.found().iter().map(|gone| gone.when - start).collect();
        assert_eq!(times, [5, 7, 210]);

        // It was shortened.
        fs::write(&log, "(older lines were removed)\r\n").unwrap();
        assert!(next.look_at(data, &log, start + 220).is_empty());
        add(&log, "Client 'Pixel' (A4) disconnected: EXE_TIMEDOUT\r\n");
        assert_eq!(next.look_at(data, &log, start + 221).len(), 1);

        // Nobody looked for an hour, so nobody knows when this was.
        add(&log, "Client 'Old' (A5) disconnected: EXE_TIMEDOUT\r\n");
        let mut later = Watch::default();
        assert!(later.look_at(data, &log, start + 4000).is_empty());
        assert_eq!(later.found().len(), 4);

        // The next server.
        let log = data.join("server-1004100.log");
        add(&log, &"Client 'New' (A6) disconnected: EXE_TIMEDOUT\r\n".repeat(30));
        assert_eq!(later.look_at(data, &log, start + 4110).len(), 30);
        assert_eq!(later.found().len(), MOST);
    }
}

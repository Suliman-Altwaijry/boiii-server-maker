//! What the server said, for the Log page and `bsm log`: the end of its log,
//! what is added to it, and the next log after a restart.

use crate::autopilot::clock_offset;
use crate::scores::date_text;
use crate::script_errors::strip_colours;
use std::fs;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// More than that is not read at once; what comes before it is left out.
const MOST: u64 = 256 * 1024;
/// The part that tells how the server started. It stays when the log of a
/// server that runs for weeks is shortened.
pub(crate) const BEGINNING: u64 = 256 * 1024;

/// The port that the server got. If another program takes the one it was told
/// to use while it starts, BOIII goes on with the next free one. None before
/// that is decided. Only the first line counts: players can write into the log
/// as well, but not before.
pub fn bound_port(log: &Path) -> Option<u16> {
    beginning(log)?.find_map(|line| line.trim().strip_prefix("[NET] Socket bound on port ")?.parse().ok())
}

/// What BOIII finds wrong with the set-up of a server when it starts, such as
/// a map or a file that is missing. Without the line about the port:
/// [`bound_port`] sees to that.
pub fn setup_warnings(log: &Path) -> Vec<String> {
    let mut warnings: Vec<String> = Vec::new();
    for line in beginning(log).into_iter().flatten() {
        let line = strip_colours(line.trim());
        let Some(warning) = line.strip_prefix("[WARNING] ") else { continue };
        if !warning.starts_with("Port ") && !warnings.iter().any(|known| known == warning) {
            warnings.push(warning.to_string());
        }
    }
    warnings
}

/// The first lines of a log.
fn beginning(log: &Path) -> Option<impl Iterator<Item = String>> {
    let start = BufReader::new(fs::File::open(log).ok()?.take(BEGINNING));
    let lines = start.split(b'\n').map_while(|line| line.ok());
    Some(lines.map(|line| String::from_utf8_lossy(&line).to_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Good,
    Warn,
    Bad,
    /// Not from the server: where its next start begins.
    Start,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub tone: Tone,
}

impl Line {
    /// The server marks a line with the colours of the game.
    fn of(raw: &str) -> Line {
        let raw = raw.trim_end();
        let words = raw.to_lowercase();
        let tone = match raw.trim_start().as_bytes() {
            [b'^', b'1', ..] => Tone::Bad,
            [b'^', b'2', ..] => Tone::Good,
            [b'^', b'3', ..] => Tone::Warn,
            _ if words.contains("error") || words.contains("crash") => Tone::Bad,
            _ if words.contains("warning") => Tone::Warn,
            _ => Tone::Plain,
        };
        Line { text: strip_colours(raw), tone }
    }
}

/// When the server started that wrote this log, in seconds since 1970.
pub(crate) fn started(log: &Path) -> Option<u64> {
    log.file_name()?.to_str()?.strip_prefix("server-")?.strip_suffix(".log")?.parse().ok()
}

/// The server's logs, the oldest first: `server-<seconds since 1970>.log`.
pub fn all(logs_dir: &Path) -> Vec<(u64, PathBuf)> {
    let entries = fs::read_dir(logs_dir).into_iter().flatten().flatten();
    let mut logs: Vec<(u64, PathBuf)> = entries
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| Some((started(&e.path())?, e.path())))
        .collect();
    logs.sort();
    logs
}

/// Reads along. It begins with the log before the newest one: after a crash
/// and a restart, that is the one with the reason.
#[derive(Debug, Default)]
pub struct Follower {
    /// When the server of the log that is read was started.
    started: Option<u64>,
    read_to: u64,
}

impl Follower {
    /// What was added since the last look.
    pub fn look(&mut self, logs_dir: &Path) -> Vec<Line> {
        let logs = all(logs_dir);
        let from = match self.started {
            Some(started) => logs.partition_point(|(other, _)| *other < started),
            None => logs.len().saturating_sub(2),
        };
        let mut lines = Vec::new();
        for (started, path) in &logs[from..] {
            if self.started != Some(*started) {
                (self.started, self.read_to) = (Some(*started), 0);
                lines
                    .push(Line { text: heading(*started, clock_offset(*started as i64)), tone: Tone::Start });
            }
            // One that cannot be read now is read at the next look.
            let text = self.new_text(path).unwrap_or_default();
            lines.extend(text.lines().map(Line::of));
        }
        lines
    }

    fn new_text(&mut self, log: &Path) -> std::io::Result<String> {
        let mut file = fs::File::open(log)?;
        let length = file.metadata()?.len();
        if length < self.read_to {
            self.read_to = length; // it was shortened, and all of it is known
        }
        let from = self.read_to.max(length.saturating_sub(MOST));
        file.seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        file.take(length - from).read_to_end(&mut bytes)?;
        let line_end = |b: &u8| *b == b'\n';
        // A line that is being written is read when all of it is there.
        let end = bytes.iter().rposition(line_end).map_or(0, |at| at + 1);
        let begin = match from == self.read_to {
            true => 0,
            false => bytes[..end].iter().position(line_end).map_or(end, |at| at + 1),
        };
        self.read_to = from + end as u64;
        Ok(String::from_utf8_lossy(&bytes[begin..end]).into_owned())
    }
}

/// `clock`: how many seconds this PC's clock is ahead of UTC.
fn heading(started: u64, clock: i64) -> String {
    let local = started.saturating_add_signed(clock);
    let (hour, minute) = (local / 3600 % 24, local / 60 % 60);
    format!("--- Server started {} {hour:02}:{minute:02} ---", date_text(local))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boiii_says_what_is_wrong_with_the_set_up() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("server-1.log");
        assert!(setup_warnings(&log).is_empty(), "no log yet");
        let map = "Map 'zm_gone' was not found. Stock maps need their DLC installed, custom maps go in x";
        let text = format!(
            "arguments\r\n[WARNING] Port 27017 is already in use, so ...\r\n^3[WARNING] {map}\r\n\
             [ Workshop ] WARNING: old\r\n[WARNING] {map}\r\n[WARNING] g_log is empty, so ...\r\n"
        );
        fs::write(&log, text).unwrap();
        assert_eq!(setup_warnings(&log), [map, "g_log is empty, so ..."]);
    }
    use std::io::Write;

    fn texts(lines: &[Line]) -> Vec<&str> {
        lines.iter().filter(|l| l.tone != Tone::Start).map(|l| l.text.as_str()).collect()
    }

    #[test]
    fn colours_become_tones() {
        let tone = |raw| Line::of(raw).tone;
        assert_eq!(
            Line::of("^1  File:    ^5custom_scripts/zm/hud.gsc\r"),
            Line { text: "  File:    custom_scripts/zm/hud.gsc".into(), tone: Tone::Bad }
        );
        assert_eq!(tone("^2Server is ready"), Tone::Good);
        assert_eq!(tone("^3check the spelling"), Tone::Warn);
        assert_eq!(tone("========== CRASH DETECTED =========="), Tone::Bad);
        assert_eq!(tone("  Error: no such file"), Tone::Bad);
        assert_eq!(tone("[WARNING] old version"), Tone::Warn);
        assert_eq!(tone("Loading map zm_zod"), Tone::Plain);
    }

    #[test]
    fn says_when_the_server_started() {
        assert_eq!(heading(1_797_917_274, 0), "--- Server started 2026-12-22 05:27 ---");
        assert_eq!(heading(1_797_917_274, -6 * 3600), "--- Server started 2026-12-21 23:27 ---");
    }

    #[test]
    fn follows_the_server_through_a_restart() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut follower = Follower::default();
        assert!(follower.look(dir).is_empty(), "no log yet");

        fs::write(dir.join("server-99.log"), "long ago\r\n").unwrap();
        fs::write(dir.join("server-100.log"), "it crashed\r\n").unwrap();
        fs::write(dir.join("notes.txt"), "not a log\r\n").unwrap();
        let path = dir.join("server-101.log");
        fs::write(&path, "one\r\ntwo\r\nhal").unwrap();
        let first = follower.look(dir);
        assert_eq!(texts(&first), ["it crashed", "one", "two"], "the one before, and no half line");
        assert_eq!(first.iter().filter(|l| l.tone == Tone::Start).count(), 2);
        assert!(follower.look(dir).is_empty(), "nothing new");

        let mut log = fs::File::options().append(true).open(&path).unwrap();
        log.write_all(b"f a line\r\n\r\nthree\r\n").unwrap();
        assert_eq!(texts(&follower.look(dir)), ["half a line", "", "three"]);

        // Its last words come together with the next server.
        log.write_all(b"the end\r\n").unwrap();
        fs::write(dir.join("server-102.log"), "again\r\n").unwrap();
        let next = follower.look(dir);
        assert_eq!(texts(&next), ["the end", "again"]);
        assert_eq!(next[1].tone, Tone::Start);

        // The log is shortened, or the old ones are deleted.
        fs::write(dir.join("server-102.log"), "\r\n").unwrap();
        assert!(follower.look(dir).is_empty());
        fs::remove_file(dir.join("server-102.log")).unwrap();
        assert!(follower.look(dir).is_empty());
    }

    #[test]
    fn a_long_log_is_read_from_near_its_end() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("server-1.log");
        let text: String = (0..60_000).map(|n| format!("line {n}\r\n")).collect();
        fs::write(&path, text).unwrap();
        let mut follower = Follower::default();
        let lines = follower.look(temp.path());
        let texts = texts(&lines);
        assert_eq!(texts.last(), Some(&"line 59999"));
        assert!(texts.len() > 10_000 && texts.len() < 30_000, "{}", texts.len());
        let first: usize = texts[0].strip_prefix("line ").unwrap().parse().unwrap();
        assert_eq!(first + texts.len(), 60_000, "no line is missing or cut in between");
        assert!(follower.look(temp.path()).is_empty());
    }
}

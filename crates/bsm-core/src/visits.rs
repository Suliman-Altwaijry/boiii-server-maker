//! Who played on the server, and when: for the host who does something else,
//! was away or slept. Kept in `<data>\visits.json`, on this PC only.

use crate::autopilot;
use crate::error::Result;
use crate::fsutil;
use crate::rcon::Player;
use crate::script_errors::strip_colours;
use crate::trusted;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Seconds. Whoever comes back within this time was hardly gone: their
/// connection broke, or the server changed the map. And after a break that
/// long, nobody knows what happened in it.
const BREAK: u64 = 600;
/// Seconds between two notes that somebody is still there.
const NOTE: u64 = 60;
/// Older ones are forgotten.
const MOST: usize = 100;
const OLDEST: u64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Visit {
    pub id: String,
    pub name: String,
    /// Seconds since 1970, as the others.
    pub from: u64,
    /// None: they are still there.
    pub to: Option<u64>,
}

impl Visit {
    /// `here now, since 21:07` or `today at 21:07, for 1 h 20 min`.
    pub fn when(&self) -> String {
        let from = autopilot::moment(self.from);
        match self.to {
            None => format!("here now, since {}", from.trim_start_matches("at ")),
            Some(to) => {
                let today = if from.starts_with("at ") { "today " } else { "" };
                let from = from.strip_prefix("on ").unwrap_or(&from);
                format!("{today}{from}, for {}", length(to.saturating_sub(self.from)))
            }
        }
    }
}

/// `under a minute`, `45 min` or `1 h 20 min`.
fn length(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, 0) => "under a minute".into(),
        (0, minutes) => format!("{minutes} min"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Book {
    /// When somebody looked last.
    at: u64,
    /// The newest last.
    visits: Vec<Visit>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("visits.json")
}

impl Book {
    fn load(data_dir: &Path, now: u64) -> Book {
        let book = fsutil::read(&file(data_dir)).ok().and_then(|text| fsutil::parse_json(&text).ok());
        let mut book: Book = book.unwrap_or_default();
        if now.abs_diff(book.at) >= BREAK {
            let at = book.at;
            book.visits.iter_mut().for_each(|visit| visit.to = visit.to.or(Some(at)));
        }
        book
    }

    fn save(&self, data_dir: &Path) {
        if let Ok(text) = serde_json::to_string(self) {
            let _ = fsutil::write_whole(&file(data_dir), &text);
        }
    }
}

/// Whether this can be the file with the visits.
pub(crate) fn check(bytes: &[u8]) -> Result<()> {
    fsutil::parse_json::<Book>(bytes)?;
    Ok(())
}

fn written(data_dir: &Path) -> Option<SystemTime> {
    file(data_dir).metadata().and_then(|file| file.modified()).ok()
}

/// All visits that are known, the newest first.
pub fn list(data_dir: &Path) -> Vec<Visit> {
    let mut visits = Book::load(data_dir, autopilot::now()).visits;
    visits.reverse();
    visits
}

/// Everybody who was here, each with their last visit. `visits` begins with the
/// newest, and so does this.
pub fn guests<'a>(visits: impl Iterator<Item = &'a Visit>) -> Vec<&'a Visit> {
    let mut all: Vec<&Visit> = Vec::new();
    for visit in visits {
        if !all.iter().any(|other| other.id == visit.id) {
            all.push(visit);
        }
    }
    all
}

/// Who is meant by a name or an id, among all who were here.
pub fn find(data_dir: &Path, text: &str) -> Result<Visit> {
    let visits = list(data_dir);
    let known = trusted::known(&[], visits.iter());
    let one = trusted::find(&known, text)?;
    // The list of banned players has the id as the server writes it.
    let same = |visit: &&Visit| trusted::is_same(&visit.id, &one.id);
    Ok(visits.iter().find(same).cloned().unwrap_or(Visit { id: one.id, name: one.name, ..Visit::default() }))
}

/// `Nova was the last one here and left at 21:07.`
pub fn last_one(visits: &[Visit]) -> Option<String> {
    let (left, name) = visits.iter().filter_map(|visit| Some((visit.to?, &visit.name))).max()?;
    Some(format!("{name} was the last one here and left {}.", autopilot::moment(left)))
}

/// Follows the list of players.
#[derive(Debug, Default)]
pub struct Visits {
    book: Option<Book>,
    /// When the file was written that the book is from.
    written: Option<SystemTime>,
    noted: u64,
    begun: bool,
    /// Somebody is there whose name is not known yet.
    pub unnamed: bool,
}

impl Visits {
    /// The newest last.
    pub fn all(&self) -> &[Visit] {
        self.book.as_ref().map_or(&[], |book| &book.visits)
    }

    /// `players`: None if nobody has asked, because their number is the same.
    /// Returns the names of those who have just come. At the first look
    /// nobody knows that of anybody.
    pub fn look(&mut self, data_dir: &Path, players: Option<&[Player]>, now: u64) -> Vec<String> {
        // Somebody has taken a backup back, for example.
        let written_now = written(data_dir);
        if written_now != self.written {
            (self.book, self.written) = (None, written_now);
        }
        let book = self.book.get_or_insert_with(|| Book::load(data_dir, now));
        let mut changed = false;
        let mut new = Vec::new();
        if let Some(players) = players {
            self.unnamed = false;
            for visit in book.visits.iter_mut().filter(|visit| visit.to.is_none()) {
                if !players.iter().any(|player| player.id == visit.id) {
                    visit.to = Some(book.at.max(visit.from));
                    changed = true;
                }
            }
            for player in players.iter().filter(|player| !player.is_bot()) {
                let name = strip_colours(player.name.trim());
                if name.is_empty() {
                    self.unnamed = true;
                    continue;
                }
                let last = book.visits.iter_mut().rev().find(|visit| visit.id == player.id);
                match last.filter(|visit| visit.to.is_none_or(|to| now.saturating_sub(to) < BREAK)) {
                    Some(visit) => {
                        changed |= visit.to.take().is_some() || visit.name != name;
                        visit.name = name;
                    }
                    None => {
                        book.visits.push(Visit {
                            id: player.id.clone(),
                            name: name.clone(),
                            from: now,
                            to: None,
                        });
                        changed = true;
                        if self.begun {
                            new.push(name);
                        }
                    }
                }
            }
            self.begun = true;
        }
        book.at = now;
        let here = book.visits.iter().any(|visit| visit.to.is_none());
        if changed || here && now.abs_diff(self.noted) >= NOTE {
            book.visits.retain(|visit| visit.to.is_none_or(|to| now.saturating_sub(to) < OLDEST));
            book.visits.drain(..book.visits.len().saturating_sub(MOST));
            book.save(data_dir);
            (self.noted, self.written) = (now, written(data_dir));
        }
        new
    }
}

/// `Nova`, `Nova and Moth`, `Nova, Moth and Rook`.
pub fn names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_800_000_000;

    fn player(id: &str, name: &str) -> Player {
        Player { slot: 0, id: id.into(), name: name.into(), ping: Some(40), from: None }
    }

    /// Name, from and to, counted from the start.
    fn shown(visits: &[Visit]) -> Vec<(&str, u64, Option<u64>)> {
        visits.iter().map(|v| (v.name.as_str(), v.from - START, v.to.map(|to| to - START))).collect()
    }

    #[test]
    fn what_somebody_else_wrote_is_not_written_over() {
        let tmp = tempfile::tempdir().unwrap();
        let mut visits = Visits::default();
        visits.look(tmp.path(), Some(&[player("a1", "Nova")]), START);
        visits.look(tmp.path(), Some(&[]), START + 5);
        let restored =
            Visit { id: "a9".into(), name: "Rook".into(), from: START - 9000, to: Some(START - 8000) };
        std::thread::sleep(std::time::Duration::from_millis(20));
        Book { at: START, visits: vec![restored] }.save(tmp.path());
        visits.look(tmp.path(), Some(&[player("a2", "Moth")]), START + 10);
        let names: Vec<_> = visits.all().iter().map(|visit| visit.name.as_str()).collect();
        assert_eq!(names, ["Rook", "Moth"]);
    }

    #[test]
    fn finds_somebody_who_has_left() {
        let tmp = tempfile::tempdir().unwrap();
        let mut visits = Visits::default();
        for (id, name) in [("011000010a2b3c4", "Rook"), ("11000010a2b3c5", "Moth")] {
            visits.look(tmp.path(), Some(&[player(id, name)]), autopilot::now());
        }
        let all = list(tmp.path());
        assert_eq!(guests(all.iter().chain(&all)).len(), 2, "each of them once");
        let rook = find(tmp.path(), "rook").unwrap();
        assert_eq!(
            (rook.id.as_str(), rook.name.as_str()),
            ("011000010a2b3c4", "Rook"),
            "as the server writes it"
        );
        assert!(find(tmp.path(), "Nova").unwrap_err().to_string().contains("in the last 30 days"));
    }

    #[test]
    fn says_who_is_new_and_nobody_twice() {
        let tmp = tempfile::tempdir().unwrap();
        let (nova, moth) = (player("a1", "^2Nova"), player("a2", "Moth"));
        let mut visits = Visits::default();
        let mut look =
            |players: Option<&[Player]>, after: u64| visits.look(tmp.path(), players, START + after);
        assert!(look(Some(std::slice::from_ref(&nova)), 0).is_empty(), "was there before");
        assert_eq!(look(Some(&[nova.clone(), moth.clone()]), 5), ["Moth"]);
        assert!(look(None, 10).is_empty());

        // The next map: all are gone for a minute.
        assert!(look(Some(&[]), 12).is_empty());
        assert!(look(Some(&[nova.clone(), moth]), 72).is_empty());
        assert!(look(None, 100).is_empty());
        // Moth goes, and Nova comes back another time.
        assert!(look(Some(std::slice::from_ref(&nova)), 102).is_empty());
        assert!(look(Some(&[]), 104).is_empty());
        assert_eq!(look(Some(&[nova]), 3600), ["Nova"]);
        assert_eq!(
            shown(visits.all()),
            [("Nova", 0, Some(102)), ("Moth", 5, Some(100)), ("Nova", 3600, None)]
        );
    }

    #[test]
    fn the_next_watcher_goes_on_and_a_long_break_ends_a_visit() {
        let tmp = tempfile::tempdir().unwrap();
        let players = [player("a1", "Nova")];
        Visits::default().look(tmp.path(), Some(&players), START);
        // The window takes over from the part in the background.
        let mut window = Visits::default();
        window.look(tmp.path(), Some(&players), START + 30);
        window.look(tmp.path(), None, START + 90);
        assert_eq!(shown(window.all()), [("Nova", 0, None)]);

        // This PC was off. Until when Nova stayed is known to the minute.
        let mut later = Visits::default();
        later.look(tmp.path(), Some(&[]), START + 9000);
        assert_eq!(shown(later.all()), [("Nova", 0, Some(90))]);

        // After a month nobody wants to know.
        later.look(tmp.path(), Some(&[player("a2", "Moth")]), START + 90 + OLDEST);
        assert_eq!(shown(later.all()), [("Moth", 90 + OLDEST, None)]);
    }

    #[test]
    fn waits_for_a_name_and_leaves_out_bots() {
        let tmp = tempfile::tempdir().unwrap();
        let mut visits = Visits::default();
        visits.look(tmp.path(), Some(&[]), START);
        let nameless = [player("a1", ""), player("bot1", "Bot")];
        assert!(visits.look(tmp.path(), Some(&nameless), START + 2).is_empty());
        assert!(visits.unnamed && visits.all().is_empty());
        assert_eq!(visits.look(tmp.path(), Some(&[player("a1", "Nova")]), START + 4), ["Nova"]);
        assert!(!visits.unnamed);
    }

    #[test]
    fn a_visit_and_several_names_in_words() {
        for (seconds, text) in [(59, "under a minute"), (2700, "45 min"), (4800, "1 h 20 min")] {
            assert_eq!(length(seconds), text);
        }
        let now = autopilot::now();
        let mut visit = Visit { from: now - 4800, to: Some(now), ..Visit::default() };
        assert!(visit.when().ends_with(", for 1 h 20 min"), "{}", visit.when());
        visit.to = None;
        assert!(visit.when().starts_with("here now, since "), "{}", visit.when());

        let left = |name: &str, to| Visit { name: name.into(), to, ..Visit::default() };
        let gone = [left("Nova", Some(now)), left("Moth", Some(now - 60)), left("Rook", None)];
        assert!(last_one(&gone).unwrap().starts_with("Nova was the last one here and left "));
        assert_eq!(last_one(&gone[2..]), None);

        let all = ["Nova", "Moth", "Rook"].map(String::from);
        assert_eq!(names(&all[..1]), "Nova");
        assert_eq!(names(&all[..2]), "Nova and Moth");
        assert_eq!(names(&all), "Nova, Moth and Rook");
    }
}

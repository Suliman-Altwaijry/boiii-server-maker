//! Workshop maps and mods, and BOIII itself, that exist in a newer version than
//! the one the server plays. Whoever has the newer one cannot join. Two things show it:
//! Steam replaced the files on this PC after the server was started, or BOIII
//! compared them with the Workshop and says that they are too old.

use crate::boiii_version;
use crate::content::{self, Item};
use crate::proc;
use crate::script_errors;
use crate::server::{self, Env, RunInfo};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Time between two looks at the files.
const OFTEN: Duration = Duration::from_secs(30);
/// Files that were written so long ago are not being replaced any more.
const SETTLED: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newer {
    pub title: String,
    /// Its number in the Workshop.
    pub id: String,
    /// The new files are on this PC: a restart of the server is enough.
    pub here: bool,
}

impl Newer {
    /// BOIII gets its new version itself when it starts.
    fn boiii() -> Newer {
        Newer { title: "BOIII".into(), id: String::new(), here: true }
    }

    pub fn is_boiii(&self) -> bool {
        self.id.is_empty()
    }

    pub fn explain(&self) -> String {
        let title = &self.title;
        if self.is_boiii() {
            "BOIII has a new version. Your friends get it when they start their game, the server when it is \
             restarted. Until then some may not be able to join."
                .into()
        } else if self.here {
            format!(
                "Steam has updated \"{title}\". Players with the new version cannot join until the server is \
                 restarted."
            )
        } else {
            format!(
                "\"{title}\" has a newer version in the Steam Workshop. Players who have it cannot join until \
                 Steam has updated it on this PC too."
            )
        }
    }
}

/// What BOIII says about the map and the mod of the server, as title and id:
/// `[ Workshop ] WARNING: 'Kowloon' (123) is older than the version on ...`
pub(crate) fn warned_about(output: &str) -> Vec<(String, String)> {
    let warning = |line: &str| {
        let (_, rest) = line.split_once("[ Workshop ] WARNING: '")?;
        let (item, _) = rest.split_once(") is older than ")?;
        let (title, id) = item.rsplit_once("' (")?;
        let is_id = !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
        is_id.then(|| (content::clean_title(title), id.to_string()))
    };
    output.lines().filter_map(warning).collect()
}

/// The files of an item: path, size and time.
type Files = Vec<(PathBuf, u64, SystemTime)>;

fn files(folder: &Path) -> Files {
    let mut found = Files::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            found.extend(files(&entry.path()));
        } else if let Ok(modified) = meta.modified() {
            // A file can be older than its arrival here.
            let time = meta.created().map_or(modified, |created| created.max(modified));
            found.push((entry.path(), meta.len(), time));
        }
    }
    found.sort();
    found
}

/// The part that has to be the same for everybody in a game.
fn zones(files: &Files) -> Files {
    let is_zone = |path: &Path| path.extension().is_some_and(|e| e.eq_ignore_ascii_case("ff"));
    files.iter().filter(|(path, ..)| is_zone(path)).cloned().collect()
}

/// An item of the running server.
#[derive(Debug)]
struct Played {
    item: Item,
    folder: PathBuf,
    first: Files,
    last: Files,
}

impl Played {
    fn new(server_dir: &Path, item: Item) -> Played {
        // BOIII can put a folder of its own in the place of our link.
        let link = content::server_link(server_dir, &item);
        let folder = if link.is_dir() { link } else { item.path.clone() };
        let first = files(&folder);
        Played { item, folder, last: Files::new(), first }
    }

    /// True once the files are others than at the start of the server and
    /// nobody is replacing them at the moment.
    fn was_replaced(&mut self, started: SystemTime, now: SystemTime) -> bool {
        let files = files(&self.folder);
        let zones = zones(&files);
        let newest = zones.iter().map(|(.., time)| *time).max();
        // A time that is still to come says nothing.
        let after_start = newest.is_some_and(|time| time > started && time <= now);
        let replaced = after_start || (!zones.is_empty() && zones != self::zones(&self.first));
        let latest = files.iter().map(|(.., time)| *time).max();
        let old = latest.and_then(|time| now.duration_since(time).ok()).is_some_and(|age| age >= SETTLED);
        let quiet = files == self.last || (self.last.is_empty() && old);
        self.last = files;
        replaced && quiet
    }
}

/// Follows the running server.
#[derive(Debug, Default)]
pub struct Watch {
    /// Process and creation time of the server that is looked at.
    run: Option<(u32, u64)>,
    played: Vec<Played>,
    boiii: boiii_version::Watch,
    looked: Option<Instant>,
    pub found: Vec<Newer>,
}

impl Watch {
    /// `warnings` is what BOIII said, see [`warned_about`]. Returns what was
    /// not known before.
    pub fn look(
        &mut self,
        env: &Env,
        run: &RunInfo,
        warnings: &[(String, String)],
        now: Instant,
    ) -> Vec<Newer> {
        let this = Some((run.pid, run.created));
        if self.run != this {
            let started_with = server::started_with(env).unwrap_or_else(|| env.settings.clone());
            let content = Env::discover(env.settings.clone()).content();
            let items = content.played_by(&started_with);
            let played = items.into_iter().map(|item| Played::new(&env.server_dir, item)).collect();
            *self = Watch { run: this, played, ..Watch::default() };
        }
        if self.looked.is_some_and(|last| now.saturating_duration_since(last) < OFTEN) {
            return Vec::new();
        }
        self.looked = Some(now);
        let created = proc::since_1970(run.created);
        let started = UNIX_EPOCH + Duration::from_secs(created);
        let mut found = Vec::new();
        if self.boiii.is_outdated(env, created) {
            found.push(Newer::boiii());
        }
        for played in &mut self.played {
            let here = played.was_replaced(started, SystemTime::now());
            if here || warnings.iter().any(|(_, id)| *id == played.item.id) {
                let (title, id) = (played.item.title.clone(), played.item.id.clone());
                found.push(Newer { title, id, here });
            }
        }
        // A map that was chosen in the console of the server.
        for (title, id) in warnings {
            if !self.played.iter().any(|p| p.item.id == *id) {
                found.push(Newer { title: title.clone(), id: id.clone(), here: false });
            }
        }
        let new = found.iter().filter(|newer| !self.found.contains(newer)).cloned().collect();
        self.found = found;
        new
    }

    /// Whether it is BOIII that a restart would bring up to date.
    pub fn boiii_waits(&self) -> bool {
        self.found.iter().any(Newer::is_boiii)
    }

    /// Whether a restart would help.
    pub fn waits_for_restart(&self) -> bool {
        self.found.iter().any(|newer| newer.here)
    }
}

/// One look at the running server, for `bsm status`.
pub fn now(env: &Env) -> Vec<Newer> {
    let Some(run) = server::load_run(env) else { return Vec::new() };
    let mut output = script_errors::Watch::default();
    output.look(&run.log);
    Watch::default().look(env, &run, &output.outdated, Instant::now())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Kind;
    use std::fs;

    #[test]
    fn reads_what_boiii_says_about_old_files() {
        let output = "\
Loading map zm_kowloon\r
[ Workshop ] WARNING: '^1Kowloon ('97)' (2912345678) is older than the version on the Steam Workshop. Players who download it can't join until the server is updated.\r
[ Workshop ] WARNING: 'No number' (usermaps) is older than the version on the Steam Workshop.\r
[ Workshop ] WARNING: something else\r\n";
        assert_eq!(warned_about(output), [("Kowloon ('97)".to_string(), "2912345678".to_string())]);
    }

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn write(path: &Path, text: &str, time: SystemTime) {
        fs::write(path, text).unwrap();
        fs::File::options().write(true).open(path).unwrap().set_modified(time).unwrap();
    }

    #[test]
    fn files_that_steam_replaced() {
        let t = tempfile::tempdir().unwrap();
        let folder = t.path().join("123");
        fs::create_dir_all(folder.join("zone")).unwrap();
        let (zone, note) = (folder.join("zone").join("zm_a.FF"), folder.join("workshop.json"));
        write(&zone, "old", at(1000));
        write(&note, "{}", at(1000));
        let item = Item {
            kind: Kind::WorkshopMap,
            id: "123".into(),
            name: "zm_a".into(),
            title: "A".into(),
            path: folder.clone(),
        };
        let mut played = Played::new(t.path(), item);
        // The files were made a moment ago, which is what counts.
        let made = SystemTime::now();
        let (before, later) = (made - Duration::from_secs(3600), made + Duration::from_secs(3600));
        let after = made + Duration::from_secs(5);
        assert!(!played.was_replaced(after, later), "the server was started after that");
        assert!(played.was_replaced(before, later), "it was started before that");
        // Only its description changed.
        write(&note, "{ }", at(2000));
        assert!(!played.was_replaced(after, later));
        // While Steam puts the new files there, it is too early.
        write(&zone, "new one", at(500));
        assert!(!played.was_replaced(after, later), "it changed since the last look");
        assert!(played.was_replaced(after, later), "older than the server, but another one");
        // Steam is taking it away.
        fs::remove_file(&zone).unwrap();
        assert!(!played.was_replaced(after, later));
        assert!(!played.was_replaced(after, later));
        // A clock that was wrong: no restart without end.
        write(&zone, "old", later + Duration::from_secs(9));
        let mut again = Played::new(t.path(), played.item.clone());
        for _ in 0..3 {
            assert!(!again.was_replaced(before, later));
        }
    }
}

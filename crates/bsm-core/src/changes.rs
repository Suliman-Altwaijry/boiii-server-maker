//! The last changes of the settings, so that a mistake can be undone: what was
//! changed, when, and how it was before. [`Settings::save`] notes them, so it
//! does not matter who has made them: a window, `bsm`, or a server that had to
//! move to another port.

use crate::fsutil;
use crate::hours;
use crate::rules::{Choice, BOX_CONTENTS, WEAPON_SETS};
use crate::settings::Settings;
use crate::week;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How many changes are kept.
const KEPT: usize = 30;

/// Who types a name changes it with every letter. In this time, in seconds,
/// all of that is one change.
const TOGETHER: u64 = 5 * 60;

/// These have settings of their own inside, noted one by one as `rules.welcome`.
const GROUPS: [&str; 2] = ["rules", "presets"];

/// Nothing that anybody wants back: used up by the next start, or a hint that
/// was read.
const NOT_NOTED: [&str; 2] = ["continue_save", "guide_done"];

/// What a person reads for a setting, in the words of the window.
const NAMES: [(&str, &str); 73] = [
    ("game_dir", "Folder of Black Ops III"),
    ("server_dir", "Folder of the server"),
    ("port", "UDP port"),
    ("map", "Map"),
    ("server_name", "Name of the server"),
    ("password", "Password"),
    ("max_players", "Room for players"),
    ("steam_user", "Steam login name"),
    ("mod_id", "Workshop mod"),
    ("menu", "Mod menu"),
    ("menu_only", "Mod menu only for chosen people"),
    ("menu_players", "Names that may open the mod menu"),
    ("trusted", "People who may open the mod menu"),
    ("god_all", "God mode"),
    ("ammo_all", "Infinite ammo"),
    ("start_points", "Starting points"),
    ("start_perks", "All perks"),
    ("instakill_all", "Insta-kill"),
    ("double_points", "Double points"),
    ("keep_perks", "Keep perks"),
    ("playit_address", "Tunnel address"),
    ("use_playit", "Tunnel address in invites"),
    ("rotation", "Map rotation"),
    ("port_forwarded", "I opened the port myself"),
    ("listed", "Show in BOIII's server list"),
    ("scoreboard", "Record finished games"),
    ("autosave", "Autosave every round"),
    ("discord_webhook", "Discord webhook"),
    ("discord_invite", "Show in Discord how to join"),
    ("discord_call", "Call the others in Discord"),
    ("look_for_updates", "Look for new versions"),
    ("tell_joins", "Tell me when somebody joins"),
    ("server_first", "The server goes first"),
    ("share_files", "Share the game's files"),
    ("daily_restart", "Restart every day"),
    ("restart_hour", "Hour of the daily restart"),
    ("week", "Presets of the week"),
    ("stop_when_empty", "Minutes without players until the server stops"),
    ("opening_hours", "Opening hours"),
    ("opens_at", "Opens at"),
    ("closes_at", "Closes at"),
    ("open_days", "Days on which it opens"),
    ("wake_pc", "Wake this PC for it"),
    ("event", "Event hours"),
    ("event_from", "Event begins at"),
    ("event_until", "Event ends at"),
    ("event_days", "Days of the event"),
    ("event_points", "Event with double points"),
    ("event_box", "Event with a mystery box for 10 points"),
    ("event_perks", "Event without a perk limit"),
    ("announcements", "Messages in the game"),
    ("announce_minutes", "Minutes between two messages"),
    ("script_mods", "Script mods"),
    ("phone", "Page for your phone"),
    ("phone_port", "Port of the page for the phone"),
    ("rules.weapon_set", "Weapon set"),
    ("rules.set_upgraded", "Weapon set Pack-a-Punched"),
    ("rules.box_contents", "Mystery box"),
    ("rules.box_upgraded", "Mystery box Pack-a-Punched"),
    ("rules.box_cheap", "Mystery box costs 10"),
    ("rules.box_stays", "Mystery box stays in place"),
    ("rules.no_perk_limit", "No perk limit"),
    ("rules.start_round", "Start in round"),
    ("rules.counter", "Zombie counter"),
    ("rules.join_at_once", "Join at once"),
    ("rules.catch_up", "Help late players"),
    ("rules.give_back", "Give back what players had"),
    ("rules.chat_commands", "Chat commands"),
    ("rules.map_vote", "Players vote for the next map"),
    ("rules.kick_vote", "Players can vote somebody out"),
    ("rules.fresh_game", "New game when everybody has left"),
    ("rules.afk_minutes", "Minutes until players who do nothing are removed"),
    ("rules.welcome", "Welcome text"),
];

/// What a person reads for the setting with this name.
pub(crate) fn title_of(setting: &str) -> &str {
    NAMES.iter().find(|(name, _)| *name == setting).map_or(setting, |(_, title)| title)
}

/// One setting that was changed. `Null` is a preset that is not there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Step {
    name: String,
    before: Value,
    after: Value,
}

/// What was changed at one time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    /// In seconds since 1970.
    pub when: u64,
    steps: Vec<Step>,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("settings-changes.json")
}

fn as_map(settings: &Settings) -> Map<String, Value> {
    match serde_json::to_value(settings) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

/// Every setting by its name, those of the [`GROUPS`] one by one.
fn flat(settings: &Settings) -> BTreeMap<String, Value> {
    let mut all = BTreeMap::new();
    for (name, value) in as_map(settings) {
        match value {
            Value::Object(group) if GROUPS.contains(&name.as_str()) => {
                all.extend(group.into_iter().map(|(inner, value)| (format!("{name}.{inner}"), value)));
            }
            value => drop(all.insert(name, value)),
        }
    }
    all
}

fn steps(before: &Settings, after: &Settings) -> Vec<Step> {
    let (mut before, mut after) = (flat(before), flat(after));
    let mut names: Vec<String> = before.keys().chain(after.keys()).cloned().collect();
    names.sort();
    names.dedup();
    names.retain(|name| !NOT_NOTED.contains(&name.as_str()));
    let mut take = |name: String| Step {
        before: before.remove(&name).unwrap_or_default(),
        after: after.remove(&name).unwrap_or_default(),
        name,
    };
    names.into_iter().map(&mut take).filter(|step| step.before != step.after).collect()
}

/// The names of the settings that differ.
pub(crate) fn titles(before: &Settings, after: &Settings) -> Vec<String> {
    steps(before, after).iter().map(|step| title_of(&step.name).to_string()).collect()
}

/// The last changes, the newest first.
pub fn list(data_dir: &Path) -> Vec<Change> {
    let mut all: Vec<Change> = fsutil::load_json(&file(data_dir));
    all.reverse();
    all
}

/// The settings change from `before` to `after` at the time `now`.
pub(crate) fn note(
    data_dir: &Path,
    before: &Settings,
    after: &Settings,
    now: u64,
) -> crate::error::Result<()> {
    let steps = steps(before, after);
    if steps.is_empty() {
        return Ok(());
    }
    let mut all: Vec<Change> = fsutil::load_json(&file(data_dir));
    match all.last_mut().filter(|last| last.goes_on_with(&steps, now)) {
        Some(last) => {
            last.when = now;
            for (old, new) in last.steps.iter_mut().zip(steps) {
                old.after = new.after;
            }
        }
        None => all.push(Change { when: now, steps }),
    }
    all.drain(..all.len().saturating_sub(KEPT));
    fsutil::write_whole(&file(data_dir), &serde_json::to_string(&all)?)
}

impl Change {
    /// None if nothing was changed that is worth a note.
    pub fn between(before: &Settings, after: &Settings) -> Option<Change> {
        let steps = steps(before, after);
        (!steps.is_empty()).then(|| Change { when: crate::autopilot::now(), steps })
    }

    /// The same settings a moment later. Back to where they were is a change
    /// of its own: that is how somebody undoes it.
    fn goes_on_with(&self, steps: &[Step], now: u64) -> bool {
        now.saturating_sub(self.when) < TOGETHER
            && self.steps.iter().map(|step| &step.name).eq(steps.iter().map(|step| &step.name))
            && self.steps.iter().zip(steps).any(|(old, new)| old.before != new.after)
    }

    /// True if everything is as it was before this change.
    pub fn is_undone(&self, settings: &Settings) -> bool {
        let now = flat(settings);
        self.steps.iter().all(|step| *now.get(&step.name).unwrap_or(&Value::Null) == step.before)
    }

    /// Sets back what was changed here. Everything else stays as it is now.
    /// Returns false if that makes no difference.
    pub fn undo(&self, settings: &mut Settings) -> bool {
        let mut map = as_map(settings);
        for step in &self.steps {
            let (place, name) = match step.name.split_once('.') {
                Some((group, name)) => (map.get_mut(group).and_then(Value::as_object_mut), name),
                None => (Some(&mut map), step.name.as_str()),
            };
            let Some(place) = place else { continue };
            if step.before.is_null() && step.name.contains('.') {
                place.remove(name);
            } else {
                place.insert(name.to_string(), step.before.clone());
            }
        }
        let Ok(mut back) = serde_json::from_value::<Settings>(Value::Object(map)) else { return false };
        // A rotation made since then would bring its own first map back.
        if self.touches("map") && !self.touches("rotation") {
            let map = back.map.clone();
            back.choose_map(&map);
        }
        back.sanitize();
        let differs = back != *settings;
        *settings = back;
        differs
    }

    pub fn touches(&self, name: &str) -> bool {
        self.steps.iter().any(|step| step.name == name)
    }

    /// One line for each setting. `title` knows the names of maps and mods.
    /// Passwords and the like are not shown.
    pub fn lines(&self, title: &dyn Fn(&str) -> String) -> Vec<String> {
        self.steps.iter().map(|step| step.line(title)).collect()
    }
}

impl Step {
    fn line(&self, title: &dyn Fn(&str) -> String) -> String {
        if let Some(preset) = self.name.strip_prefix("presets.") {
            let what = match (&self.before, &self.after) {
                (Value::Null, _) => "saved",
                (_, Value::Null) => "deleted",
                _ => "saved again",
            };
            return format!("Preset \"{preset}\": {what}");
        }
        let name = title_of(&self.name);
        let what = match (&self.before, &self.after) {
            (_, Value::Bool(on)) => if *on { "switched on" } else { "switched off" }.to_string(),
            (Value::Array(before), Value::Array(after)) if self.name != "week" => {
                let all = |list: &[Value]| -> Vec<String> {
                    let name = |entry: &Value| match entry.get("name").and_then(Value::as_str) {
                        Some("") => "somebody without a name".to_string(),
                        Some(person) => person.to_string(),
                        None => title(entry.as_str().unwrap_or_default()),
                    };
                    list.iter().map(name).collect()
                };
                difference(&all(before), &all(after))
            }
            (before, after)
                if ["password", "steam_user", "discord_webhook"].contains(&self.name.as_str()) =>
            {
                match (before.as_str(), after.as_str()) {
                    (Some(""), _) => "set",
                    (_, Some("")) => "removed",
                    _ => "changed",
                }
                .to_string()
            }
            (before, after) => format!("from {} to {}", self.text(before, title), self.text(after, title)),
        };
        format!("{name}: {what}")
    }

    fn text(&self, value: &Value, title: &dyn Fn(&str) -> String) -> String {
        let choice = |all: &[Choice], id: &str| {
            all.iter().find(|(name, ..)| *name == id).map_or(id, |(_, title, _)| title).to_string()
        };
        let number = value.as_u64().and_then(|n| u16::try_from(n).ok()).unwrap_or_default();
        match (self.name.as_str(), value) {
            ("rules.weapon_set", Value::String(id)) => choice(&WEAPON_SETS, id),
            ("rules.box_contents", Value::String(id)) => choice(&BOX_CONTENTS, id),
            ("game_dir" | "server_dir", Value::Null) => "automatic".into(),
            ("week", _) => match week::text(&serde_json::from_value(value.clone()).unwrap_or_default()) {
                text if text.is_empty() => "nothing".into(),
                text => text,
            },
            ("opens_at" | "closes_at" | "event_from" | "event_until", _) => hours::time_text(number),
            ("open_days" | "event_days", _) => match u8::try_from(number).unwrap_or_default() {
                0 => "none".into(),
                days => hours::days_text(days),
            },
            (_, Value::String(text)) if text.trim().is_empty() => "nothing".into(),
            ("map" | "mod_id", Value::String(name)) => title(name),
            (_, Value::String(text)) => format!("\"{}\"", short(text)),
            (_, value) => value.to_string(),
        }
    }
}

/// `added The Giant, took out Moon`.
fn difference(before: &[String], after: &[String]) -> String {
    let without = |list: &[String], other: &[String]| -> Vec<String> {
        list.iter().filter(|entry| !other.contains(entry)).cloned().collect()
    };
    let (new, gone) = (without(after, before), without(before, after));
    let part = |what: &str, names: Vec<String>| match names.as_slice() {
        [] => None,
        [a, b, c, _, ..] => Some(format!("{what} {a}, {b}, {c} and {} more", names.len() - 3)),
        names => Some(format!("{what} {}", names.join(", "))),
    };
    let parts: Vec<String> = [part("added", new), part("took out", gone)].into_iter().flatten().collect();
    if parts.is_empty() {
        "in another order".into()
    } else {
        parts.join(", ")
    }
}

/// The first line of a text, and not too much of it.
fn short(text: &str) -> String {
    const LONGEST: usize = 40;
    let line = text.trim().lines().next().unwrap_or_default().trim();
    let cut: String = line.chars().take(LONGEST).collect();
    if cut.len() < text.trim().len() {
        format!("{}...", cut.trim_end())
    } else {
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn title(name: &str) -> String {
        crate::content::official_title(name).unwrap_or(name).to_string()
    }

    /// Changes the settings one after another, as a window does it.
    struct Trial {
        data: tempfile::TempDir,
        settings: Settings,
    }

    impl Trial {
        fn new() -> Trial {
            Trial { data: tempfile::tempdir().unwrap(), settings: Settings::default() }
        }

        fn change(&mut self, now: u64, change: impl FnOnce(&mut Settings)) {
            let before = self.settings.clone();
            change(&mut self.settings);
            self.settings.sanitize();
            note(self.data.path(), &before, &self.settings, now).unwrap();
        }

        fn undo(&mut self, now: u64, number: usize) -> bool {
            let change = self.list().remove(number);
            let mut differs = false;
            self.change(now, |s| differs = change.undo(s));
            assert!(change.is_undone(&self.settings), "{change:?}");
            differs
        }

        fn list(&self) -> Vec<Change> {
            list(self.data.path())
        }

        fn lines(&self) -> Vec<String> {
            self.list().iter().map(|change| change.lines(&title).join("; ")).collect()
        }
    }

    #[test]
    fn every_setting_has_a_name() {
        let names: Vec<String> = flat(&Settings::default()).into_keys().collect();
        for name in &names {
            let known = NAMES.iter().any(|(known, _)| known == name);
            assert!(
                known != (NOT_NOTED.contains(&name.as_str()) || GROUPS.contains(&name.as_str())),
                "{name}"
            );
        }
        assert!(NAMES.iter().all(|(known, _)| names.iter().any(|name| name == known)));
    }

    #[test]
    fn a_mistake_can_be_undone_and_so_can_that() {
        let mut t = Trial::new();
        t.change(1000, |s| s.server_name = "Ali".into());
        t.change(1010, |s| s.server_name = "Ali's server".into());
        t.change(1020, |s| s.password = "very secret".into());
        t.change(2000, |s| s.rules.weapon_set = "smg".into());
        t.change(2001, |s| s.continue_save = "auto".into());
        assert_eq!(
            t.lines(),
            [
                "Weapon set: from Normal to Submachine guns",
                "Password: set",
                "Name of the server: from \"BOIII Zombies Server\" to \"Ali's server\""
            ]
        );
        assert!(t.undo(2010, 1));
        assert_eq!((t.settings.password.as_str(), t.settings.rules.weapon_set.as_str()), ("", "smg"));
        assert_eq!(t.settings.server_name, "Ali's server");
        // Undone at once: that is a change of its own too.
        assert_eq!(t.lines()[0], "Password: removed");
        assert!(t.undo(2020, 0));
        assert_eq!(t.settings.password, "very secret");
        assert_eq!(t.list().len(), 5);
        // What is already so again makes no difference.
        assert!(t.undo(2030, 0) && !t.undo(2040, 1));
    }

    #[test]
    fn presets_and_everything_they_set_come_back() {
        let mut t = Trial::new();
        t.change(1000, |s| s.god_all = true);
        let before = t.settings.clone();
        t.change(2000, |s| assert!(s.save_preset("a.b")));
        t.change(3000, |s| {
            s.apply_preset(&crate::settings::Preset { map: "zm_tomb".into(), ..Default::default() });
        });
        t.change(4000, |s| drop(s.presets.remove("a.b")));
        assert_eq!(
            t.lines()[..3],
            [
                "Preset \"a.b\": deleted",
                "God mode: switched off; Map: from Shadows of Evil to Origins",
                "Preset \"a.b\": saved"
            ]
        );
        assert!(t.undo(5000, 0));
        assert!(t.settings.presets["a.b"].god_all);
        assert!(t.undo(6000, 2));
        assert_eq!((t.settings.god_all, t.settings.map.as_str()), (true, "zm_zod"));
        assert!(t.undo(7000, 4), "the preset was not there before it was saved");
        assert_eq!(t.settings, before);
    }

    #[test]
    fn the_map_from_before_a_rotation_is_the_one_that_is_played() {
        let mut t = Trial::new();
        t.change(1000, |s| assert!(!s.choose_map("zm_tomb")));
        t.change(2000, |s| s.rotation = vec!["zm_tomb".into(), "zm_moon".into()]);
        t.change(3000, |s| s.rotation = vec!["zm_moon".into(), "zm_tomb".into()]);
        assert_eq!(
            t.lines(),
            [
                "Map: from Origins to Moon; Map rotation: in another order",
                "Map rotation: added Origins, Moon",
                "Map: from Shadows of Evil to Origins"
            ]
        );
        let first = t.settings.clone();
        assert!(t.undo(4000, 0));
        assert_eq!(t.settings.rotation, ["zm_tomb", "zm_moon"]);
        t.settings = first;
        assert!(t.undo(5000, 3));
        assert_eq!(t.settings.play_list(), ["zm_zod"]);
    }

    #[test]
    fn only_the_last_ones_are_kept_and_a_damaged_file_does_no_harm() {
        let mut t = Trial::new();
        for port in 1..=40 {
            t.change(port * 1000, |s| s.port = 20_000 + port as u16);
        }
        let all = t.list();
        assert_eq!((all.len(), all[0].when, all[29].when), (30, 40_000, 11_000));
        assert_eq!(t.lines()[0], "UDP port: from 20039 to 20040");
        std::fs::write(file(t.data.path()), "[{").unwrap();
        assert!(t.list().is_empty());
        t.change(50_000, |s| (s.opens_at, s.open_days) = (20 * 60, 0b11));
        assert_eq!(
            t.lines(),
            ["Days on which it opens: from every day to Mon, Tue; Opens at: from 18:00 to 20:00"]
        );
    }

    #[test]
    fn long_texts_are_cut() {
        assert_eq!(short(" Hello "), "Hello");
        assert_eq!(short("Hello\nFriday at 8"), "Hello...");
        assert_eq!(
            short(&"ab ".repeat(20)),
            format!("{}...", "ab ".repeat(14).trim_end().get(..40).unwrap())
        );
        let names = |n: usize| (1..=n).map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(difference(&names(1), &names(6)), "added 2, 3, 4 and 2 more");
        assert_eq!(difference(&names(2), &["1".into(), "9".into()]), "added 9, took out 2");
    }

    #[test]
    fn saving_the_settings_notes_it() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let mut settings = Settings::default();
        settings.save(data).unwrap();
        assert!(list(data).is_empty(), "there was nothing before");
        assert_eq!(Change::between(&settings, &Settings { guide_done: true, ..settings.clone() }), None);
        settings.port = 28_000;
        settings.save(data).unwrap();
        settings.save(data).unwrap();
        let all = list(data);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].lines(&title), ["UDP port: from 27017 to 28000"]);
        assert!(all[0].undo(&mut settings));
        assert_eq!(settings, Settings::default());
    }
}

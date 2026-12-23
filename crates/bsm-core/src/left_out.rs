//! Parts that the server goes without for now. A mistake in a script can end
//! the map or crash the game, and then nobody can join until the server starts
//! without that script. The part stays on in the settings, so that it can be
//! used again.
//!
//! The list has a file of its own: several programs save the settings, each
//! with what its own window shows.

use crate::error::{io_ctx, Result};
use crate::fsutil;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Something that brings scripts and that the server can go without.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Part {
    /// The menu script: also the start options, autosave and the scoreboard.
    Menu,
    Rules,
    /// Room for more than 4 players.
    Players,
    ScriptMod(String),
}

impl Part {
    /// `the script mod "Big heads"`
    pub fn name(&self) -> String {
        match self {
            Part::Menu => "the mod menu".into(),
            Part::Rules => "the game rules".into(),
            Part::Players => "the room for more than 4 players".into(),
            Part::ScriptMod(name) => format!("the script mod \"{name}\""),
        }
    }

    /// The part of this program that a script belongs to, by its path.
    pub fn of_own_script(file: &str) -> Option<Part> {
        let is = |name: &str| file.contains(&format!("/servermaker_{name}"));
        match () {
            _ if is("menu") => Some(Part::Menu),
            _ if is("rules") => Some(Part::Rules),
            _ if is("players") => Some(Part::Players),
            _ => None,
        }
    }

    /// Whether the settings ask for it.
    pub fn wanted(&self, settings: &Settings) -> bool {
        // An event begins while the server runs.
        let settings = &crate::event::at_its_height(settings);
        match self {
            Part::Menu => settings.any_script_option(),
            // With a menu, for the first rule that is switched on in a running
            // game (see `server::live`).
            Part::Rules => settings.menu || settings.rules.need_the_script(),
            Part::Players => settings.max_players > 4,
            Part::ScriptMod(name) => settings.script_mods.contains(name),
        }
    }
}

/// The parts that the server uses, if it goes without `out`.
pub fn in_use(out: &[LeftOut], settings: &Settings) -> Vec<Part> {
    let mods = settings.script_mods.iter().cloned().map(Part::ScriptMod);
    let all = [Part::Menu, Part::Rules, Part::Players].into_iter().chain(mods);
    all.filter(|part| part.wanted(settings) && !out.iter().any(|o| o.part == *part)).collect()
}

/// `the mod menu, the game rules`
pub fn names(parts: &[Part]) -> String {
    parts.iter().map(Part::name).collect::<Vec<_>>().join(", ")
}

/// Why something is left out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Cause {
    /// A mistake in it ended the map.
    #[default]
    Mistake,
    /// The game crashed while its script ran.
    Crash,
    /// The game kept crashing or freezing, and nobody knows why.
    Suspicion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeftOut {
    pub part: Part,
    /// The mistake or the crash: `hud.gsc, line 12: text`.
    pub why: String,
    #[serde(default)]
    pub cause: Cause,
    /// The version of this program that left it out.
    version: String,
}

impl LeftOut {
    /// The part, and what does not work without it.
    pub fn what(&self) -> String {
        let with =
            if self.part == Part::Menu { " (with start options, autosave and scoreboard)" } else { "" };
        self.part.name() + with
    }

    /// `what`: the parts that are left out for this reason.
    fn describe(&self, what: &str) -> String {
        let why = self.why.trim_end_matches('.');
        match self.cause {
            Cause::Mistake => {
                format!("Left out: {what}. A mistake in it ended the map ({why}). Everything else runs.")
            }
            Cause::Crash => {
                format!("Left out: {what}. The server crashed while it ran ({why}). Everything else runs.")
            }
            Cause::Suspicion => {
                format!("Left out: {what}. The server did not stay up, and this may be why ({why}).")
            }
        }
    }
}

/// All that is left out: a text for each reason.
pub fn describe(all: &[LeftOut]) -> Vec<String> {
    let mut reasons: Vec<(&LeftOut, Vec<String>)> = Vec::new();
    for out in all {
        let same = |(first, _): &&mut (&LeftOut, _)| first.cause == out.cause && first.why == out.why;
        match reasons.iter_mut().find(same) {
            Some((_, parts)) => parts.push(out.what()),
            None => reasons.push((out, vec![out.what()])),
        }
    }
    reasons.into_iter().map(|(first, parts)| first.describe(&parts.join(", "))).collect()
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("left-out.json")
}

/// A new version of this program may have mended its own scripts.
fn stored(data_dir: &Path) -> Vec<LeftOut> {
    let mut all: Vec<LeftOut> = fsutil::load_json(&file(data_dir));
    all.retain(|out| matches!(out.part, Part::ScriptMod(_)) || out.version == crate::VERSION);
    all
}

fn store(data_dir: &Path, all: &[LeftOut]) -> Result<()> {
    let file = file(data_dir);
    if !all.is_empty() {
        return fsutil::write_whole(&file, &serde_json::to_string_pretty(all)?);
    }
    match fs::remove_file(&file) {
        Err(e) if e.kind() != ErrorKind::NotFound => io_ctx(Err(e), "remove", &file),
        _ => Ok(()),
    }
}

/// What the settings ask for and the server goes without.
pub fn list(data_dir: &Path, settings: &Settings) -> Vec<LeftOut> {
    let mut all = stored(data_dir);
    all.retain(|out| out.part.wanted(settings));
    all
}

/// Returns false if it was left out before: then that is no way out.
pub fn add(data_dir: &Path, part: &Part, why: &str, cause: Cause) -> Result<bool> {
    let mut all = stored(data_dir);
    if all.iter().any(|out| out.part == *part) {
        return Ok(false);
    }
    all.push(LeftOut { part: part.clone(), why: why.into(), cause, version: crate::VERSION.into() });
    store(data_dir, &all).map(|()| true)
}

/// It crashes without them too: they are not to blame. Returns whether there
/// were any.
pub fn clear_of_suspicion(data_dir: &Path) -> Result<bool> {
    let before = stored(data_dir);
    let mut all = before.clone();
    all.retain(|out| out.cause != Cause::Suspicion);
    if all == before {
        return Ok(false);
    }
    store(data_dir, &all).map(|()| true)
}

/// Uses everything again, from the next start on.
pub fn use_all_again(data_dir: &Path) -> Result<()> {
    store(data_dir, &[])
}

/// The same for script mods that are new, gone or switched off.
pub fn forget_mods(data_dir: &Path, which: impl Fn(&str) -> bool) -> Result<()> {
    let before = stored(data_dir);
    let mut all = before.clone();
    all.retain(|out| !matches!(&out.part, Part::ScriptMod(name) if which(name)));
    if all == before {
        return Ok(());
    }
    store(data_dir, &all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_is_left_out_until_it_is_wanted_back() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut settings =
            Settings { script_mods: vec!["heads".into()], max_players: 8, menu: true, ..Settings::default() };
        settings.rules.counter = true;
        let heads = Part::ScriptMod("heads".into());
        assert!(list(dir, &settings).is_empty());
        for part in [&heads, &Part::Menu, &Part::Rules, &Part::Players] {
            assert!(in_use(&list(dir, &settings), &settings).contains(part));
            assert!(add(dir, part, "a.gsc, line 3: Oh.", Cause::Mistake).unwrap());
            assert!(!add(dir, part, "again", Cause::Crash).unwrap(), "that did not help");
        }
        assert!(in_use(&list(dir, &settings), &settings).is_empty());
        assert!(!clear_of_suspicion(dir).unwrap());
        let all = list(dir, &settings);
        assert_eq!(all.len(), 4);
        // The same reason: said once.
        assert_eq!(describe(&all).len(), 1);
        assert_eq!(
            describe(&all[..1])[0],
            "Left out: the script mod \"heads\". A mistake in it ended the map (a.gsc, line 3: Oh). \
             Everything else runs."
        );

        // Not asked for: nothing to say.
        settings.max_players = 4;
        settings.script_mods.clear();
        assert_eq!(list(dir, &settings).len(), 2);
        forget_mods(dir, |name| name == "other").unwrap();
        assert!(!add(dir, &heads, "", Cause::Mistake).unwrap());
        forget_mods(dir, |name| name == "heads").unwrap();
        assert!(add(dir, &heads, "", Cause::Mistake).unwrap(), "it was forgotten");

        // An update of this program gives its own scripts another chance.
        let text = fs::read_to_string(file(dir)).unwrap().replace(crate::VERSION, "0.0.1");
        fs::write(file(dir), text).unwrap();
        settings.script_mods = vec!["heads".into()];
        assert_eq!(list(dir, &settings).iter().map(|out| &out.part).collect::<Vec<_>>(), [&heads]);

        use_all_again(dir).unwrap();
        use_all_again(dir).unwrap();
        assert!(list(dir, &settings).is_empty() && !file(dir).exists());

        // Only suspected: gone again when it turns out that they are innocent.
        assert_eq!(names(&in_use(&[], &settings)), "the mod menu, the game rules, the script mod \"heads\"");
        add(dir, &heads, "heads.gsc: invalid memory access", Cause::Crash).unwrap();
        add(dir, &Part::Menu, "invalid memory access", Cause::Suspicion).unwrap();
        add(dir, &Part::Rules, "invalid memory access", Cause::Suspicion).unwrap();
        let said = describe(&list(dir, &settings));
        assert_eq!(said.len(), 2);
        assert!(said[0].contains("The server crashed while it ran (heads.gsc: invalid memory access)"));
        assert_eq!(
            said[1],
            "Left out: the mod menu (with start options, autosave and scoreboard), the game rules. The server \
             did not stay up, and this may be why (invalid memory access)."
        );
        assert!(clear_of_suspicion(dir).unwrap());
        assert_eq!(in_use(&list(dir, &settings), &settings), [Part::Menu, Part::Rules]);
    }

    #[test]
    fn a_list_of_an_older_version_can_be_read() {
        let tmp = tempfile::tempdir().unwrap();
        let old = format!(r#"[{{"part":"Rules","why":"x","version":"{}"}}]"#, crate::VERSION);
        fs::write(file(tmp.path()), old).unwrap();
        assert_eq!(stored(tmp.path())[0].cause, Cause::Mistake);
    }

    #[test]
    fn knows_its_own_scripts() {
        for (file, part) in [
            ("custom_scripts/zm/servermaker_menu.gsc", Some(Part::Menu)),
            ("custom_scripts/servermaker_players_temple.gsc", Some(Part::Players)),
            ("custom_scripts/zm/servermaker_rules.gsc", Some(Part::Rules)),
            ("custom_scripts/zm/servermaker_lobby.gsc", None),
            ("custom_scripts/zm/menu.gsc", None),
        ] {
            assert_eq!(Part::of_own_script(file), part, "{file}");
        }
    }
}

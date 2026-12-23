//! Everything that is the host's own in one file, for a new PC or after Windows
//! was installed again: the settings with their presets, the scores, the saved
//! games, the bans, who was here, and the script mods. The files of the game
//! and the server are not in it: Steam has them.

use crate::error::{io_ctx, Error, Result};
use crate::rcon::Banned;
use crate::server::{self, Env, State, CUSTOM_CFG_NAME};
use crate::settings::Settings;
use crate::{autopilot, fsutil, left_out, saves, scores, script_mods, servers, visits};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};
use zip::write::SimpleFileOptions;

/// Tells such a file from every other zip.
const LABEL: &str = "backup.json";
const APP: &str = "BoiiiServerMaker";
const README: &str = "This is a backup of Boiii Server Maker. Take it back on the Setup page (\"Restore a \
    backup\") or with: bsm restore FILE\r\n\r\nKeep it to yourself: the password of your server and the address \
    of your Discord webhook are in it.\r\n";

pub const KEEP_IT: &str =
    "Keep it somewhere else than on this PC, and to yourself: your server's password and the \
    address of your Discord webhook are in it.";

/// Besides the settings, from the data folder. The rest is about this PC, or
/// about the server as it runs now. The key for the phone's page is a secret
/// that costs nothing to make anew.
const DATA: [&str; 4] = ["banned.json", "scores.json", "visits.json", "discord.json"];

/// Nothing in it is as big, however long the server is there.
const MOST_BYTES: u64 = 64 * 1024 * 1024;
const MOST_FILES: usize = 20_000;

/// So many are kept of the state before a backup was taken back.
const KEPT: usize = 3;

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Label {
    app: String,
    version: String,
    /// Seconds since 1970, as the others.
    when: u64,
    /// When each game was saved, by its slot: a zip knows that less exactly.
    saved: BTreeMap<String, u64>,
}

/// What is in a backup.
#[derive(Debug, Default)]
pub struct Backup {
    label: Label,
    settings: Settings,
    data: BTreeMap<&'static str, Vec<u8>>,
    games: usize,
    bans: usize,
    saves: BTreeMap<String, Vec<u8>>,
    mods: BTreeMap<String, Vec<(PathBuf, Vec<u8>)>>,
    custom_cfg: Option<Vec<u8>>,
}

impl Backup {
    /// What is there now.
    fn of(env: &Env) -> Result<Backup> {
        let mut backup = Backup {
            label: Label {
                app: APP.into(),
                version: env!("CARGO_PKG_VERSION").into(),
                when: autopilot::now(),
                saved: BTreeMap::new(),
            },
            settings: Settings::load(&env.data_dir),
            ..Backup::default()
        };
        for name in DATA {
            if let Some(bytes) = read_if_there(&env.data_dir.join(name))? {
                // A damaged one would only be taken for a damaged backup.
                let _ = backup.take_data(name, bytes);
            }
        }
        for save in saves::list(&env.server_dir) {
            if let Some(bytes) = read_if_there(&saves::file(&env.server_dir, &save.slot))? {
                backup.label.saved.insert(save.slot.clone(), save.when);
                backup.saves.insert(save.slot, bytes);
            }
        }
        for found in script_mods::list(&env.data_dir) {
            let files = script_mods::files_of(&env.data_dir, &found.name)?;
            backup.mods.insert(found.name, files);
        }
        backup.custom_cfg = read_if_there(&env.zone_dir().join(CUSTOM_CFG_NAME))?;
        Ok(backup)
    }

    /// Only what can be read is taken.
    fn take_data(&mut self, name: &str, bytes: Vec<u8>) -> Result<()> {
        let name = DATA.into_iter().find(|known| *known == name).ok_or_else(|| Error::other("unknown"))?;
        match name {
            "banned.json" => self.bans = fsutil::parse_json::<Vec<Banned>>(&bytes)?.len(),
            "scores.json" => self.games = fsutil::parse_json::<Vec<scores::Game>>(&bytes)?.len(),
            "visits.json" => visits::check(&bytes)?,
            _ => drop(fsutil::parse_json::<Value>(&bytes)?),
        }
        self.data.insert(name, bytes);
        Ok(())
    }

    fn write(&self) -> Result<Vec<u8>> {
        let mut files: Vec<(String, Vec<u8>)> = vec![
            (LABEL.into(), serde_json::to_vec_pretty(&self.label)?),
            ("READ ME.txt".into(), README.into()),
            ("settings.json".into(), serde_json::to_vec_pretty(&self.settings)?),
        ];
        files.extend(self.data.iter().map(|(name, bytes)| (name.to_string(), bytes.clone())));
        files.extend(self.saves.iter().map(|(slot, bytes)| (format!("saves/{slot}.txt"), bytes.clone())));
        for (name, scripts) in &self.mods {
            let path = |rel: &Path| rel.to_string_lossy().replace('\\', "/");
            files.extend(
                scripts.iter().map(|(rel, b)| (format!("script-mods/{name}/{}", path(rel)), b.clone())),
            );
        }
        files.extend(self.custom_cfg.iter().map(|bytes| (CUSTOM_CFG_NAME.into(), bytes.clone())));
        let failed = |e: zip::result::ZipError| Error::Other(format!("The backup cannot be written: {e}"));
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(name.as_str(), SimpleFileOptions::default()).map_err(failed)?;
            zip.write_all(&bytes).map_err(|e| Error::Other(e.to_string()))?;
        }
        Ok(zip.finish().map_err(failed)?.into_inner())
    }

    /// Reads all of it, before anything is changed.
    pub fn read(file: &Path) -> Result<Backup> {
        let no_backup =
            || Error::Other(format!("{} is no backup of this app, or it is damaged.", file.display()));
        let mut zip =
            zip::ZipArchive::new(io_ctx(fs::File::open(file), "open", file)?).map_err(|_| no_backup())?;
        let mut backup = Backup::default();
        let (mut room, mut has_settings) = (MOST_BYTES, false);
        for i in 0..zip.len().min(MOST_FILES) {
            let entry = zip.by_index(i).map_err(|_| no_backup())?;
            let Some(rel) = entry.enclosed_name().filter(|_| !entry.is_dir()) else { continue };
            let mut bytes = Vec::new();
            entry.take(room + 1).read_to_end(&mut bytes).map_err(|_| no_backup())?;
            room = room.checked_sub(bytes.len() as u64).ok_or_else(no_backup)?;
            let parts: Option<Vec<&str>> = rel
                .components()
                .map(|part| match part {
                    Component::Normal(name) => name.to_str(),
                    _ => None,
                })
                .collect();
            match parts.unwrap_or_default().as_slice() {
                [LABEL] => backup.label = fsutil::parse_json(&bytes).map_err(|_| no_backup())?,
                ["settings.json"] => {
                    backup.settings = fsutil::parse_json(&bytes).map_err(|_| no_backup())?;
                    has_settings = true;
                }
                [CUSTOM_CFG_NAME] => backup.custom_cfg = Some(bytes),
                [name] if DATA.contains(name) => backup.take_data(name, bytes).map_err(|_| no_backup())?,
                ["saves", name] => {
                    let slot = name.strip_suffix(".txt").filter(|slot| saves::valid_slot(slot));
                    if let Some(slot) = slot.filter(|_| bytes.starts_with(saves::BEGINS_WITH.as_bytes())) {
                        backup.saves.insert(slot.to_string(), bytes);
                    }
                }
                ["script-mods", name, first, rest @ ..] if script_mods::valid_name(name) => {
                    let rel: PathBuf = std::iter::once(first).chain(rest).collect();
                    // Nothing but scripts, whoever made this file.
                    if script_mods::place_of(&rel).is_some() {
                        backup.mods.entry(name.to_string()).or_default().push((rel, bytes));
                    }
                }
                _ => {}
            }
        }
        if backup.label.app != APP || !has_settings {
            return Err(no_backup());
        }
        backup.settings.sanitize();
        Ok(backup)
    }

    pub fn when(&self) -> String {
        autopilot::moment(self.label.when)
    }

    /// `the settings, 3 presets, 12 games of the scoreboard and 1 ban`.
    pub fn describe(&self) -> String {
        let counted = |n: usize, one: &str, more: &str| match n {
            0 => None,
            1 => Some(format!("1 {one}")),
            n => Some(format!("{n} {more}")),
        };
        let parts = [
            Some("the settings".to_string()),
            counted(self.settings.presets.len(), "preset", "presets"),
            counted(self.games, "game of the scoreboard", "games of the scoreboard"),
            counted(self.saves.len(), "saved game", "saved games"),
            counted(self.mods.len(), "script mod", "script mods"),
            counted(self.bans, "ban", "bans"),
        ];
        visits::names(&parts.into_iter().flatten().collect::<Vec<_>>())
    }
}

fn read_if_there(path: &Path) -> Result<Option<Vec<u8>>> {
    match fsutil::read(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        read => io_ctx(read, "read", path).map(Some),
    }
}

/// `BoiiiServerMaker-backup-2026-12-23.zip`
pub fn file_name() -> String {
    format!("{APP}-backup-{}.zip", autopilot::day(autopilot::now()))
}

/// Writes a backup of all that is there. An older one is replaced only when
/// the new one is complete.
pub fn make(env: &Env, to: &Path) -> Result<Backup> {
    let backup = Backup::of(env)?;
    let bytes = backup.write()?;
    if let Some(folder) = to.parent() {
        io_ctx(fs::create_dir_all(folder), "create", folder)?;
    }
    let mut part = to.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = io_ctx(fs::write(&part, bytes), "write", &part)
        .and_then(|()| io_ctx(fs::rename(&part, to), "write", to));
    if written.is_err() {
        let _ = fs::remove_file(&part);
    }
    written.map(|()| backup)
}

/// Puts everything from the backup in its place. What is there now is kept in
/// a backup of its own, whose path is returned.
pub fn restore(env: &Env, backup: &Backup, log: &dyn Fn(&str)) -> Result<PathBuf> {
    if server::status(env).state != State::Stopped {
        return Err(Error::other("Stop the server first: it writes into the files that are replaced."));
    }
    let data = &env.data_dir;
    let folder = data.join("backups");
    let before = folder.join(format!("before-restore-{}.zip", autopilot::now()));
    make(env, &before)?;
    forget_old(&folder);
    log(&format!("What was there until now is kept in {}", before.display()));

    let now = Settings::load(data);
    let mut settings = backup.settings.clone();
    let there = |dir: &PathBuf| dir.is_dir();
    // On another PC they can be elsewhere: then they are looked for.
    settings.game_dir = settings.game_dir.filter(there).or(now.game_dir);
    settings.server_dir = settings.server_dir.filter(there).or(now.server_dir);
    // This PC's firewall has to be asked first.
    settings.phone = now.phone;
    settings.phone_port = now.phone_port;
    if servers::whose_port(data, settings.port).is_some() {
        settings.port = now.port;
    }

    put(env, backup, settings)?;
    log(&format!("Restored: {}.", backup.describe()));
    Ok(before)
}

/// For a further server on this PC: what the host has set up once, and not
/// what happened on the other server.
pub(crate) fn take_over(from: &Env, to: &Env, settings: Settings) -> Result<()> {
    let mut all = Backup::of(from)?;
    all.saves.clear();
    all.data.retain(|name, _| *name == "banned.json");
    put(to, &all, settings)
}

fn put(env: &Env, backup: &Backup, settings: Settings) -> Result<()> {
    let data = &env.data_dir;
    for (name, bytes) in &backup.data {
        fsutil::write_whole(&data.join(name), &String::from_utf8_lossy(bytes))?;
    }
    for (name, files) in &backup.mods {
        script_mods::store(data, name, files)?;
        left_out::forget_mods(data, |out| out == name.as_str())?;
    }
    // Where the server will be with these settings.
    let env = Env::new(settings.clone(), data.clone(), env.libraries.clone());
    if !backup.saves.is_empty() {
        let folder = saves::dir(&env.server_dir);
        io_ctx(fs::create_dir_all(&folder), "create", &folder)?;
    }
    for (slot, bytes) in &backup.saves {
        let path = saves::file(&env.server_dir, slot);
        io_ctx(fs::write(&path, bytes), "write", &path)?;
        if let Some(when) = backup.label.saved.get(slot).filter(|when| **when > 0) {
            // Without it, the save only seems to be a new one.
            let file = fs::File::options().write(true).open(&path);
            let _ = file.and_then(|file| file.set_modified(UNIX_EPOCH + Duration::from_secs(*when)));
        }
    }
    if let Some(bytes) = &backup.custom_cfg {
        let path = env.zone_dir().join(CUSTOM_CFG_NAME);
        io_ctx(fs::create_dir_all(env.zone_dir()), "create", &env.zone_dir())?;
        io_ctx(fs::write(&path, bytes), "write", &path)?;
    }
    // Last: whoever sees them changed finds everything else in its place.
    settings.save(data)
}

fn forget_old(folder: &Path) {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path());
    let is_ours = |path: &PathBuf| {
        path.file_name().is_some_and(|name| name.to_string_lossy().starts_with("before-restore-"))
    };
    let mut ours: Vec<PathBuf> = entries.filter(is_ours).collect();
    ours.sort();
    for old in ours.iter().take(ours.len().saturating_sub(KEPT)) {
        let _ = fs::remove_file(old);
    }
}

/// Scripts that somebody put into the server's folder by hand. They are not
/// in a backup.
pub fn left_behind(env: &Env) -> Option<String> {
    let files = script_mods::placed_by_hand(&env.server_dir);
    (!files.is_empty()).then(|| {
        format!(
            "Not in it, because you put it into the server's folder yourself: {}. Add it on the Mods page to \
             have it in the next one.",
            files.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rcon::{self, Player};

    const SAVE: &str = "BSMSAVE;1\nmap;zm_zod\nround;12\npower;1\nplayer;500;-;-;N\u{f6}va\n";

    fn pc(settings: Settings) -> (tempfile::TempDir, Env) {
        let tmp = tempfile::tempdir().unwrap();
        settings.save(&tmp.path().join("data")).unwrap();
        let env = Env::new(settings, tmp.path().join("data"), Vec::new());
        (tmp, env)
    }

    /// One that has been used for a while.
    fn old_pc() -> (tempfile::TempDir, Env) {
        let mut settings = Settings {
            server_name: "Friday".into(),
            password: "secret".into(),
            game_dir: Some("Z:\\gone\\Black Ops III".into()),
            phone: true,
            ..Settings::default()
        };
        assert!(settings.save_preset("Origins"));
        let (tmp, env) = pc(settings);
        let data = &env.data_dir;
        rcon::ban(data, &Player { slot: 1, id: "a1".into(), name: "Rex".into(), ping: None, from: None })
            .unwrap();
        fs::write(data.join("scores.json"), r#"[{"id": "5", "map": "zm_zod", "round": 9}]"#).unwrap();
        fs::write(data.join("phone-key.txt"), "0123").unwrap();
        fs::create_dir_all(saves::dir(&env.server_dir)).unwrap();
        fs::write(saves::file(&env.server_dir, "2"), SAVE).unwrap();
        let file = fs::File::options().write(true).open(saves::file(&env.server_dir, "2")).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_001)).unwrap();
        let script = tmp.path().join("hud.gsc");
        fs::write(&script, "init(){}").unwrap();
        script_mods::import(data, &script).unwrap();
        fs::create_dir_all(env.zone_dir()).unwrap();
        fs::write(env.zone_dir().join(CUSTOM_CFG_NAME), "set x \"1\"").unwrap();
        (tmp, env)
    }

    #[test]
    fn everything_is_on_the_new_pc() {
        let (tmp, old) = old_pc();
        let file = tmp.path().join("to").join(file_name());
        let made = make(&old, &file).unwrap();
        let all = "the settings, 1 preset, 1 game of the scoreboard, 1 saved game, 1 script mod and 1 ban";
        assert_eq!(made.describe(), all);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "nothing half is left");
        assert!(left_behind(&old).is_none());

        let (_new_tmp, new) = pc(Settings::default());
        let backup = Backup::read(&file).unwrap();
        assert_eq!(backup.describe(), all);
        let said = std::cell::RefCell::new(Vec::new());
        let before = restore(&new, &backup, &|line| said.borrow_mut().push(line.to_string())).unwrap();
        let settings = Settings::load(&new.data_dir);
        assert_eq!((settings.server_name.as_str(), settings.password.as_str()), ("Friday", "secret"));
        assert!(settings.presets.contains_key("Origins"));
        assert!(settings.game_dir.is_none() && !settings.phone, "that is about the old PC");
        assert_eq!(rcon::banned(&new.data_dir)[0].name, "Rex");
        assert_eq!(scores::load(&new.data_dir)[0].round, 9);
        let saved = saves::list(&new.server_dir);
        assert_eq!((saved[0].slot.as_str(), saved[0].round, saved[0].when), ("2", 12, 1_700_000_001));
        assert_eq!(script_mods::list(&new.data_dir)[0].name, "hud");
        assert_eq!(fs::read(new.zone_dir().join(CUSTOM_CFG_NAME)).unwrap(), b"set x \"1\"");
        assert!(!new.data_dir.join("phone-key.txt").exists());
        assert_eq!(said.borrow().len(), 2);

        // And back to how it was.
        restore(&new, &Backup::read(&before).unwrap(), &|_| {}).unwrap();
        assert_eq!(Settings::load(&new.data_dir), Settings { ..Settings::default() });
        let folder = new.data_dir.join("backups");
        for n in 1..9 {
            fs::write(folder.join(format!("before-restore-100000000{n}.zip")), "x").unwrap();
        }
        let before = restore(&new, &backup, &|_| {}).unwrap();
        assert!(before.is_file() && fs::read_dir(folder).unwrap().count() == KEPT);
    }

    fn zip_of(files: &[(&str, &str)]) -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in files {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        let file = tmp.path().join("x.zip");
        fs::write(&file, zip.finish().unwrap().into_inner()).unwrap();
        (tmp, file)
    }

    #[test]
    fn what_is_no_backup_changes_nothing() {
        let label = (LABEL, r#"{"app": "BoiiiServerMaker", "when": 5}"#);
        let settings = ("settings.json", r#"{"port": 28000}"#);
        for files in [
            &[("hud.gsc", "init(){}")][..],
            &[settings],
            &[label],
            &[label, ("settings.json", "{\"port\": ")],
            &[label, settings, ("scores.json", "[{\"id\": ")],
        ] {
            let (_tmp, file) = zip_of(files);
            let why = Backup::read(&file).unwrap_err().to_string();
            assert!(why.contains("is no backup of this app"), "{why}");
        }
        let (_tmp, file) = zip_of(&[label, settings]);
        assert_eq!(Backup::read(&file).unwrap().describe(), "the settings");
        fs::write(&file, "no zip").unwrap();
        assert!(Backup::read(&file).is_err());
        assert!(Backup::read(&file.with_extension("not")).is_err());
    }

    #[test]
    fn a_backup_from_a_stranger_stays_in_its_places() {
        let (_tmp, file) = zip_of(&[
            (LABEL, r#"{"app": "BoiiiServerMaker"}"#),
            ("settings.json", "{}"),
            ("../../evil.gsc", "x"),
            ("caretaker.lock", "x"),
            ("saves/../../save.txt", SAVE),
            ("saves/9.txt", SAVE),
            ("saves/1.txt", "MZ"),
            ("script-mods/../a.gsc", "x"),
            ("script-mods/good/custom_scripts/zm/a.gsc", "init(){}"),
            ("script-mods/good/run.exe", "MZ"),
        ]);
        let backup = Backup::read(&file).unwrap();
        assert_eq!(backup.describe(), "the settings and 1 script mod");
        let (tmp, env) = pc(Settings::default());
        restore(&env, &backup, &|_| {}).unwrap();
        let files = script_mods::files_of(&env.data_dir, "good").unwrap();
        assert_eq!(files.len(), 1, "no program: {files:?}");
        assert!(!tmp.path().join("evil.gsc").exists() && !env.data_dir.join("caretaker.lock").exists());
    }
}

//! Script mods: server-side `.gsc` files that BOIII compiles and runs.
//!
//! Unlike a Workshop mod, of which the game loads only one and which every
//! player must have, any number of script mods run together and players need
//! nothing. Each one is kept in a folder of its own below
//! `<data>\script-mods`; the ones that are switched on are put into the
//! server's `boiii` folder at every start and taken out again when they are
//! switched off. Files somebody put there by hand are never touched.

use crate::error::{io_ctx, Error, Result};
use crate::left_out::{self, Part};
use crate::server::{self, Env};
use crate::settings::Settings;
use crate::{fsutil, paths, plain_path};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// More than that is no collection of scripts, or a damaged archive.
const MAX_FILES: usize = 300;
const MAX_FILE: u64 = 4 * 1024 * 1024;

/// Which files of the server folder are ours, and from which mod.
const PLACED_REL: &str = r"boiii\servermaker_script_mods.json";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptMod {
    pub name: String,
    pub folder: PathBuf,
    /// Its files, as paths below the server's `boiii` folder with `/`.
    pub files: Vec<String>,
    /// Functions and scripts of the game that it takes the place of.
    pub changes: Vec<String>,
    /// Other files that its scripts ask for: which script, and which file.
    pub needs: Vec<(String, String)>,
}

pub fn library(data_dir: &Path) -> PathBuf {
    data_dir.join("script-mods")
}

/// Names are folder names, and are shown as they are.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 60
        && !name.starts_with([' ', '.'])
        && !name.ends_with([' ', '.'])
        && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '_' | '-' | '.' | '(' | ')'))
}

/// All script mods of the library, by name.
pub fn list(data_dir: &Path) -> Vec<ScriptMod> {
    let mut mods: Vec<ScriptMod> = fs::read_dir(library(data_dir))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| read(&entry.path()))
        .collect();
    mods.sort_by_key(|m| m.name.to_lowercase());
    mods
}

fn read(folder: &Path) -> Option<ScriptMod> {
    let name = folder.file_name()?.to_str()?.to_string();
    if !valid_name(&name) {
        return None;
    }
    let mut files = Vec::new();
    let mut changes = Vec::new();
    let mut needs = Vec::new();
    for path in files_below(folder) {
        let Some(rel) = place_of(path.strip_prefix(folder).ok()?) else { continue };
        if rel.starts_with("scripts/") {
            changes.push(rel.clone());
        }
        if let Ok(bytes) = fs::read(&path) {
            let source = without_comments(&String::from_utf8_lossy(&bytes));
            changes.extend(replaced_functions(&source));
            needs.extend(needed_files(&source).into_iter().map(|file| (rel.clone(), file)));
        }
        files.push(rel);
    }
    files.sort();
    changes.sort();
    changes.dedup();
    needs.sort();
    needs.dedup();
    (!files.is_empty()).then(|| ScriptMod { name, folder: folder.to_path_buf(), files, changes, needs })
}

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut open = vec![folder.to_path_buf()];
    while let Some(dir) = open.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            // Not through links: they could lead anywhere, or round in a circle.
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => open.push(entry.path()),
                Ok(kind) if kind.is_file() => found.push(entry.path()),
                _ => {}
            }
            if found.len() > MAX_FILES * 4 {
                return found;
            }
        }
    }
    found
}

/// BOIII ends at the start when it finds a file with a name that it cannot read.
fn in_plain_letters(name: &str) -> String {
    if plain_path::readable(name) {
        return name.into();
    }
    let letter = |c: char| if c.is_ascii() { c.to_string() } else { format!("u{:x}", c as u32) };
    name.chars().map(letter).collect()
}

/// Files in BOIII's script folders with a name that it cannot read. They were
/// put there by hand.
pub fn unreadable(env: &Env) -> Vec<PathBuf> {
    let roots = [env.server_dir.join("boiii"), env.boiii_dir.join("data")];
    let folders = roots.iter().flat_map(|root| ["scripts", "custom_scripts"].map(|tree| root.join(tree)));
    let names = folders.flat_map(|folder| {
        files_below(&folder)
            .into_iter()
            .filter(move |path| path.strip_prefix(&folder).is_ok_and(|p| !plain_path::readable(p)))
    });
    names.collect()
}

/// Where a file of a script mod belongs below the `boiii` folder; None for
/// files that are no scripts for Zombies. Downloads come in every shape: a
/// single script, a folder of them, or a whole `boiii` folder. A name that
/// BOIII cannot read is written in letters that it can.
pub(crate) fn place_of(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?.to_lowercase();
    if !matches!(extension.as_str(), "gsc" | "csc" | "gsh") {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => parts.push(in_plain_letters(name.to_str()?)),
            Component::CurDir => {}
            // Never out of the folder.
            _ => return None,
        }
    }
    let lower: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
    let rest = if let Some(at) = lower.iter().position(|p| p == "custom_scripts") {
        parts[at + 1..].to_vec()
    } else if let Some(at) = lower
        .windows(2)
        .position(|w| w[0] == "scripts" && matches!(w[1].as_str(), "zm" | "shared" | "codescripts"))
    {
        // Takes the place of a script of the game.
        return Some(format!("scripts/{}", parts[at + 1..].join("/")));
    } else {
        let mut rest = vec!["zm".to_string()];
        rest.extend(parts);
        rest
    };
    // Scripts for the other two game modes.
    if rest.len() > 1 && matches!(rest[0].to_lowercase().as_str(), "mp" | "cp") {
        return None;
    }
    // Ours are written by this program itself.
    if rest.last()?.to_lowercase().starts_with("servermaker_") {
        return None;
    }
    Some(format!("custom_scripts/{}", rest.join("/")))
}

/// The source with its lines, but without what the game does not read.
fn without_comments(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let mut rest = source.chars().peekable();
    let mut quoted = false;
    while let Some(c) = rest.next() {
        match (c, rest.peek()) {
            ('"', _) => quoted = !quoted,
            // A quote that is no end, in a text.
            ('\\', Some('"')) if quoted => {
                out.push(c);
                out.extend(rest.next());
                continue;
            }
            // A text ends with its line at the latest.
            ('\n', _) => quoted = false,
            ('/', Some('/')) if !quoted => {
                while rest.next_if(|c| *c != '\n').is_some() {}
                continue;
            }
            ('/', Some('*')) if !quoted => {
                rest.next();
                let mut before = ' ';
                for c in rest.by_ref() {
                    if c == '\n' {
                        out.push(c);
                    }
                    if (before, c) == ('*', '/') {
                        break;
                    }
                    before = c;
                }
                continue;
            }
            _ => {}
        }
        out.push(c);
    }
    out
}

/// The game functions a script takes the place of, with BOIII's `replacefunc`
/// or `detour`.
fn replaced_functions(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in source.to_lowercase().lines() {
        if let Some(detour) = line.trim().strip_prefix("detour ") {
            found.extend(function_name(detour.split('(').next().unwrap_or("")));
        }
        for call in line.split("replacefunc(").skip(1) {
            found.extend(function_name(call.split(',').next().unwrap_or("")));
        }
    }
    found
}

/// One name for a function, however a script writes it: `zm_utility::foo` for
/// `&zm_utility::foo` and `scripts\zm\_zm_utility::foo`.
fn function_name(written: &str) -> Option<String> {
    let known = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '/' | '\\');
    let (place, function) = written.trim().trim_start_matches(['&', '@']).trim().rsplit_once("::")?;
    if place.is_empty() || function.is_empty() || !place.chars().chain(function.chars()).all(known) {
        return None;
    }
    // Scripts of the game are called like their namespace, plus some letters.
    let space = place.rsplit(['/', '\\']).next().unwrap_or(place).trim_start_matches('_');
    Some(format!("{}::{function}", space.strip_suffix("_shared").unwrap_or(space)))
}

/// Files that BOIII looks for when it reads a script. Not the scripts of the
/// game: which of them there are depends on the map.
fn needed_files(source: &str) -> Vec<String> {
    let path = |rest: &str| rest.trim().trim_end_matches([';', ' ', '\t']).replace('\\', "/");
    let mut found = Vec::new();
    for line in source.lines().map(str::trim) {
        if let Some(rest) = line.strip_prefix("#insert") {
            found.push(path(rest));
        } else if let Some(rest) = line.strip_prefix("#using") {
            let script = path(rest);
            if script.to_lowercase().starts_with("custom_scripts/") {
                found.push(format!("{script}.gsc"));
            }
        }
    }
    found.retain(|file| !file.is_empty());
    found
}

/// What a script mod asks for and nobody brings: not itself, no other one
/// that is on, and not BOIII's own folders.
pub fn missing(m: &ScriptMod, mods: &[ScriptMod], settings: &Settings, server_dir: &Path) -> Vec<String> {
    let there = |rel: &str| {
        let on = |other: &&ScriptMod| other.name == m.name || settings.script_mods.contains(&other.name);
        let brought = mods.iter().filter(on).any(|m| m.files.iter().any(|f| f.eq_ignore_ascii_case(rel)));
        let data = paths::local_app_data().join("boiii").join("data");
        brought || server_dir.join("boiii").join(rel).is_file() || data.join(rel).is_file()
    };
    let mut found = Vec::new();
    for (script, file) in &m.needs {
        // From the script's own folder upwards.
        let mut places = vec![file.clone(), format!("scripts/{file}")];
        places.extend(script.match_indices('/').map(|(at, _)| format!("{}/{file}", &script[..at])));
        if !places.iter().any(|place| there(place)) {
            let script = script.rsplit('/').next().unwrap_or(script);
            found.push(format!(
                "{script} needs the file {file}, which is not there. It belongs into this mod's folder, \
                 at the same place."
            ));
        }
    }
    found
}

/// What two of the script mods that are on do to the same thing, or one of
/// them and a script of this program. They run together all the same, but
/// only one of the two changes can work.
pub fn conflicts(mods: &[ScriptMod], settings: &Settings) -> Vec<String> {
    let mut owner: BTreeMap<String, &str> = BTreeMap::new();
    let mut found = Vec::new();
    for own in server::own_scripts(settings).into_iter().filter(|own| own.wanted) {
        let players = own.rel.contains("servermaker_players");
        let name = if players { "Room for more than 4 players (Host page)" } else { own.name };
        for function in replaced_functions(&without_comments(own.text)) {
            owner.insert(function, name);
        }
    }
    for m in mods.iter().filter(|m| settings.script_mods.contains(&m.name)) {
        let mut things: Vec<String> = m.files.iter().chain(&m.changes).map(|t| t.to_lowercase()).collect();
        things.sort();
        things.dedup();
        for thing in things {
            match owner.get(&thing) {
                Some(first) => {
                    found.push(format!("{first} and {} both change {thing}. Only one of them works.", m.name))
                }
                None => {
                    owner.insert(thing, &m.name);
                }
            }
        }
    }
    found
}

/// Takes a script, a folder or a zip archive into the library and returns its
/// name there. The same name again replaces it, so that is how one is updated.
pub fn import(data_dir: &Path, source: &Path) -> Result<String> {
    let files = if source.is_dir() {
        let mut files = Vec::new();
        for path in files_below(source) {
            let size = io_ctx(fs::metadata(&path), "read", &path)?.len();
            let rel = path.strip_prefix(source).unwrap_or(&path).to_path_buf();
            if place_of(&rel).is_some() {
                check_size(&rel, size)?;
                files.push((rel, io_ctx(fs::read(&path), "read", &path)?));
            }
        }
        files
    } else if source.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        scripts_of_zip(source)?
    } else {
        let name = PathBuf::from(source.file_name().unwrap_or_default());
        check_size(&name, io_ctx(fs::metadata(source), "read", source)?.len())?;
        vec![(name, io_ctx(fs::read(source), "read", source)?)]
    };
    let name = store(data_dir, &name_for(source), &files)?;
    // Another version of it gets another chance.
    left_out::forget_mods(data_dir, |out| out == name)?;
    Ok(name)
}

/// The scripts of a mod, with their paths in its folder.
pub(crate) fn files_of(data_dir: &Path, name: &str) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let folder = library(data_dir).join(name);
    let rel = |path: &Path| path.strip_prefix(&folder).ok().map(Path::to_path_buf);
    let scripts = files_below(&folder).into_iter().filter_map(|path| Some((rel(&path)?, path)));
    let scripts = scripts.filter(|(rel, _)| place_of(rel).is_some());
    scripts.map(|(rel, path)| Ok((rel, io_ctx(fs::read(&path), "read", &path)?))).collect()
}

fn check_size(rel: &Path, size: u64) -> Result<()> {
    if size > MAX_FILE {
        return Err(Error::Other(format!("{} is too big to be a script.", rel.display())));
    }
    Ok(())
}

fn scripts_of_zip(source: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let broken = |e: zip::result::ZipError| Error::Other(format!("{}: {e}", source.display()));
    let mut archive =
        zip::ZipArchive::new(io_ctx(fs::File::open(source), "open", source)?).map_err(broken)?;
    let mut files = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(broken)?;
        let Some(rel) = entry.enclosed_name() else { continue };
        if entry.is_dir() || place_of(&rel).is_none() {
            continue;
        }
        let mut bytes = Vec::new();
        // The size an archive names may be wrong: count what really comes.
        io_ctx(entry.take(MAX_FILE + 1).read_to_end(&mut bytes), "read", source)?;
        check_size(&rel, bytes.len() as u64)?;
        files.push((rel, bytes));
        if files.len() > MAX_FILES {
            break;
        }
    }
    Ok(files)
}

fn name_for(source: &Path) -> String {
    let stem = if source.is_dir() { source.file_name() } else { source.file_stem() };
    let clean: String = stem
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '(' | ')') { c } else { ' ' })
        .take(60)
        .collect();
    let clean = clean.trim_matches([' ', '.']).to_string();
    if valid_name(&clean) {
        clean
    } else {
        "script mod".into()
    }
}

pub(crate) fn store(data_dir: &Path, name: &str, files: &[(PathBuf, Vec<u8>)]) -> Result<String> {
    if files.is_empty() {
        return Err(Error::Other(
            "There is no script for Zombies in it. Script mods are .gsc files; mods from the Steam \
             Workshop are chosen on the Host page."
                .into(),
        ));
    }
    if files.len() > MAX_FILES {
        return Err(Error::Other(format!("More than {MAX_FILES} files: that is no script mod.")));
    }
    let folder = library(data_dir).join(name);
    let new = library(data_dir).join(format!(".{name}.new"));
    let _ = fs::remove_dir_all(&new);
    for (rel, bytes) in files {
        let Some(place) = place_of(rel) else { continue };
        let to = new.join(place);
        if let Some(parent) = to.parent() {
            io_ctx(fs::create_dir_all(parent), "create", parent)?;
        }
        io_ctx(fs::write(&to, bytes), "write", &to)?;
    }
    if folder.exists() {
        io_ctx(fs::remove_dir_all(&folder), "replace", &folder)?;
    }
    io_ctx(fs::rename(&new, &folder), "create", &folder)?;
    Ok(name.to_string())
}

/// Takes one out of the library.
pub fn remove(data_dir: &Path, name: &str) -> Result<()> {
    if !valid_name(name) {
        return Err(Error::Other("This is not the name of a script mod.".into()));
    }
    let folder = library(data_dir).join(name);
    if folder.is_dir() {
        io_ctx(fs::remove_dir_all(&folder), "remove", &folder)?;
    }
    Ok(())
}

/// Scripts in the server folder that neither this program nor a script mod
/// put there. They always run.
pub fn placed_by_hand(server_dir: &Path) -> Vec<String> {
    let ours: BTreeMap<String, String> = fsutil::load_json(&server_dir.join(PLACED_REL));
    let folder = server_dir.join("boiii").join("custom_scripts");
    let mut found: Vec<String> = files_below(&folder)
        .iter()
        .filter_map(|path| place_of(&Path::new("custom_scripts").join(path.strip_prefix(&folder).ok()?)))
        .filter(|rel| !ours.contains_key(rel))
        .collect();
    found.sort();
    found
}

/// The script mod that a file in the server folder came from.
pub fn owner(server_dir: &Path, rel: &str) -> Option<String> {
    let ours: BTreeMap<String, String> = fsutil::load_json(&server_dir.join(PLACED_REL));
    let exact = ours.iter().find(|(file, _)| file.eq_ignore_ascii_case(rel));
    let found = exact.or_else(|| ours.iter().find(|(file, _)| without_map(file).eq_ignore_ascii_case(rel)));
    found.map(|(_, name)| name.clone())
}

/// BOIII leaves the folder of a single map out of a script's name:
/// `custom_scripts/zm_zod/a.gsc` runs as `custom_scripts/a.gsc`.
fn without_map(file: &str) -> String {
    let parts: Vec<&str> = file.split('/').collect();
    let is_map = |at: usize| parts.len() > at + 1 && parts[at].to_lowercase().starts_with("zm_");
    let skip = match parts.get(1) {
        Some(_) if is_map(1) => 2,
        Some(zm) if zm.eq_ignore_ascii_case("zm") && is_map(2) => 3,
        _ => return file.into(),
    };
    format!("{}/{}", parts[0], parts[skip..].join("/"))
}

/// Puts the script mods that are on into the server folder and takes out the
/// ones that are not on any more.
pub fn install(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    let left_out = left_out::list(&env.data_dir, &env.settings);
    let mut on = env.settings.script_mods.clone();
    on.retain(|name| !left_out.iter().any(|out| out.part == Part::ScriptMod(name.clone())));
    let list_file = env.server_dir.join(PLACED_REL);
    let before: BTreeMap<String, String> = fsutil::load_json(&list_file);
    if on.is_empty() && before.is_empty() {
        return Ok(());
    }
    let library = list(&env.data_dir);
    for name in on.iter().filter(|name| !library.iter().any(|m| m.name == **name)) {
        log(&format!("The script mod \"{name}\" is not in the library any more; going on without it."));
    }
    let boiii = env.server_dir.join("boiii");
    let mut placed: BTreeMap<String, String> = BTreeMap::new();
    for m in library.iter().filter(|m| on.contains(&m.name)) {
        for path in files_below(&m.folder) {
            let Some(rel) = path.strip_prefix(&m.folder).ok().and_then(place_of) else { continue };
            let to = boiii.join(&rel);
            if let Some((_, first)) = placed.iter().find(|(r, _)| r.eq_ignore_ascii_case(&rel)) {
                log(&format!("{first} and {} both bring {rel}; the one of {first} is used.", m.name));
                continue;
            }
            if to.exists() && !before.contains_key(&rel) {
                log(&format!(
                    "{} was put there by hand and stays; {} runs without its own.",
                    to.display(),
                    m.name
                ));
                continue;
            }
            if let Some(parent) = to.parent() {
                io_ctx(fs::create_dir_all(parent), "create", parent)?;
            }
            io_ctx(fs::copy(&path, &to), "write", &to)?;
            placed.insert(rel, m.name.clone());
        }
        log(&format!("Script mod in place: {}", m.name));
        for file in missing(m, &library, &env.settings, &env.server_dir) {
            log(&format!("WARNING: {}: {file}", m.name));
        }
    }
    for rel in before.keys().filter(|rel| !placed.contains_key(*rel)) {
        // The list lies in a folder anybody can write to.
        let Some(rel) = place_of(Path::new(rel)) else { continue };
        let path = boiii.join(rel);
        if path.exists() {
            io_ctx(fs::remove_file(&path), "remove", &path)?;
        }
        remove_empty_folders(path.parent(), &boiii);
    }
    if placed.is_empty() {
        let _ = fs::remove_file(&list_file);
        return Ok(());
    }
    fsutil::write_whole(&list_file, &serde_json::to_string_pretty(&placed)?)
}

fn remove_empty_folders(mut folder: Option<&Path>, below: &Path) {
    while let Some(dir) = folder.filter(|dir| *dir != below && dir.starts_with(below)) {
        // Fails as soon as something is left in it.
        if fs::remove_dir(dir).is_err() {
            return;
        }
        folder = dir.parent();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::Write;

    fn write(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn every_shape_of_download_finds_its_place() {
        for (from, to) in [
            ("god.gsc", Some("custom_scripts/zm/god.gsc")),
            ("pack/util/a.gsc", Some("custom_scripts/zm/pack/util/a.gsc")),
            ("Server/boiii/custom_scripts/zm/a.gsc", Some("custom_scripts/zm/a.gsc")),
            ("custom_scripts/zm_zod/a.gsc", Some("custom_scripts/zm_zod/a.gsc")),
            ("boiii/custom_scripts/both.gsc", Some("custom_scripts/both.gsc")),
            ("data/scripts/zm/_zm_perks.gsc", Some("scripts/zm/_zm_perks.gsc")),
            ("scripts/mine.gsc", Some("custom_scripts/zm/scripts/mine.gsc")),
            ("custom_scripts/mp/a.gsc", None),
            ("readme.txt", None),
            ("run.exe", None),
            ("../../a.gsc", None),
            ("custom_scripts/zm/servermaker_menu.gsc", None),
        ] {
            assert_eq!(place_of(Path::new(from)).as_deref(), to, "{from}");
        }
    }

    #[test]
    fn a_script_with_a_name_that_boiii_cannot_read_gets_another() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, server) = (tmp.path().join("data"), tmp.path().join("server"));
        let source = tmp.path().join("🎮 pack.gsc");
        write(&source, "init() {}");
        let name = import(&data, &source).unwrap();
        let mut env = Env::new(Settings::default(), data.clone(), Vec::new());
        (env.server_dir, env.boiii_dir) = (server.clone(), tmp.path().join("boiii"));
        env.settings.script_mods = vec![name];
        install(&env, &|_| {}).unwrap();
        let folder = server.join("boiii").join("custom_scripts").join("zm");
        let names: Vec<String> =
            fs::read_dir(&folder).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert!(names.len() == 1 && names.iter().all(plain_path::readable), "{names:?}");
        assert!(unreadable(&env).is_empty());

        // By hand it goes past that.
        for root in [&server.join("boiii"), &env.boiii_dir.join("data")] {
            write(&root.join("custom_scripts").join("🎮.gsc"), "");
        }
        let expected = if plain_path::readable("🎮") { 0 } else { 2 };
        assert_eq!(unreadable(&env).len(), expected);
    }

    #[test]
    fn script_mods_run_together_and_leave_again() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        let server = tmp.path().join("server");
        let boiii = server.join("boiii");

        // One script, a folder and a zip.
        let one = tmp.path().join("Better box!.gsc");
        write(&one, "autoexec function main()\n{\n    replacefunc(&zm_magicbox::box, &mine);\n}\n");
        assert_eq!(import(&data, &one).unwrap(), "Better box");
        let folder = tmp.path().join("hud pack");
        write(
            &folder.join("custom_scripts").join("zm").join("hud").join("a.gsc"),
            "// replacefunc(&a::b, &c);\n",
        );
        write(&folder.join("readme.md"), "hello");
        assert_eq!(import(&data, &folder).unwrap(), "hud pack");
        let archive = tmp.path().join("box2.zip");
        let mut w = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
        w.start_file("box2/custom_scripts/zm/box2.gsc", zip::write::SimpleFileOptions::default()).unwrap();
        w.write_all(b"  replacefunc( &ZM_magicbox::box , ::other);").unwrap();
        w.finish().unwrap();
        assert_eq!(import(&data, &archive).unwrap(), "box2");

        let mods = list(&data);
        assert_eq!(
            mods.iter().map(|m| m.name.as_str()).collect::<Vec<_>>(),
            ["Better box", "box2", "hud pack"]
        );
        assert_eq!(mods[0].changes, ["zm_magicbox::box"]);
        assert!(mods[2].changes.is_empty(), "a comment changes nothing");
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let on = |list: &[&str]| Settings { script_mods: names(list), ..Settings::default() };
        assert!(conflicts(&mods, &on(&["Better box", "hud pack"])).is_empty());
        let both = conflicts(&mods, &on(&["Better box", "box2"]));
        assert_eq!(both, ["Better box and box2 both change zm_magicbox::box. Only one of them works."]);

        // All of them at once; a file put there by hand is left alone.
        write(&boiii.join("custom_scripts").join("zm").join("box2.gsc"), "mine");
        let mut env = Env::new(
            Settings {
                server_dir: Some(server.clone()),
                script_mods: names(&["Better box", "box2", "gone", "hud pack"]),
                ..Settings::default()
            },
            data.clone(),
            Vec::new(),
        );
        let lines = RefCell::new(Vec::new());
        let log = |l: &str| lines.borrow_mut().push(l.to_string());
        install(&env, &log).unwrap();
        let zm = boiii.join("custom_scripts").join("zm");
        assert!(zm.join("Better box!.gsc").is_file() && zm.join("hud").join("a.gsc").is_file());
        assert_eq!(fs::read_to_string(zm.join("box2.gsc")).unwrap(), "mine");
        assert_eq!(placed_by_hand(&server), ["custom_scripts/zm/box2.gsc"]);
        assert_eq!(owner(&server, "custom_scripts/zm/hud/A.gsc").as_deref(), Some("hud pack"));
        assert_eq!(owner(&server, "custom_scripts/zm/box2.gsc"), None);
        assert!(lines.borrow().iter().any(|l| l.contains("\"gone\"")), "{:?}", lines.borrow());

        // Switched off: only what we put there goes away, empty folders too.
        env.settings.script_mods = names(&["Better box"]);
        install(&env, &|_| {}).unwrap();
        assert!(zm.join("Better box!.gsc").is_file() && !zm.join("hud").exists());
        env.settings.script_mods.clear();
        install(&env, &|_| {}).unwrap();
        assert!(!zm.join("Better box!.gsc").exists() && zm.join("box2.gsc").is_file());
        assert!(!server.join(PLACED_REL).exists());

        // The same name again is an update, and removing takes it away.
        write(&one, "// newer");
        import(&data, &one).unwrap();
        assert!(list(&data)[0].changes.is_empty());
        remove(&data, "Better box").unwrap();
        assert_eq!(list(&data).len(), 2);
        assert!(remove(&data, r"..\data").is_err());
    }

    #[test]
    fn finds_what_a_script_changes_and_needs() {
        let source = r#"
            #using scripts\zm\_zm_score;
            #using custom_scripts\zm\pack\_utils ;
            #insert scripts\shared\shared.gsh;
            // detour scripts\zm\_zm::one()
            /* replacefunc(&zm::two, &x);
               #insert gone.gsh; */ replacefunc( & zm_score::Three , &x);
            say("http://a.b /* no comment", "\"//"); replacefunc(@scripts/shared/flag_shared::four, &x);
              detour scripts\zm\_zm_utility::five(a, b)
            detour_not(x::y); replacefunc(level.six, &x); replacefunc(&::seven, &x);
        "#;
        let source = without_comments(source);
        assert_eq!(source.lines().count(), 11, "errors name lines");
        assert_eq!(replaced_functions(&source), ["zm_score::three", "flag::four", "zm_utility::five"]);
        assert_eq!(needed_files(&source), ["custom_scripts/zm/pack/_utils.gsc", "scripts/shared/shared.gsh"]);
        assert!(without_comments("a /* never closed").starts_with("a "));
    }

    #[test]
    fn says_what_is_missing_and_what_clashes_with_this_program() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, server) = (tmp.path().join("data"), tmp.path().join("server"));
        let zm = |name: &str| tmp.path().join(name).join("custom_scripts").join("zm");
        write(
            &zm("pack").join("a.gsc"),
            "#insert scripts\\zm\\x.gsh;\n#insert pack.gsh;\n#using custom_scripts\\zm\\util;\n\
             detour scripts\\zm\\_zm::player_too_many_players_check()\n{\n}\n",
        );
        write(&zm("pack").join("pack.gsh"), "#define A 1\n");
        write(&zm("tools").join("util.gsc"), "\n");
        import(&data, &tmp.path().join("pack")).unwrap();
        import(&data, &tmp.path().join("tools")).unwrap();
        let mods = list(&data);
        let mut settings = Settings { script_mods: vec!["pack".into()], ..Settings::default() };
        let asked = |settings: &Settings| missing(&mods[0], &mods, settings, &server);

        // Its own file is found beside it. The other mod is there, but off.
        assert_eq!(asked(&settings).len(), 2);
        settings.script_mods.push("tools".into());
        let left = asked(&settings);
        assert_eq!(left.len(), 1);
        assert!(left[0].starts_with("a.gsc needs the file scripts/zm/x.gsh"), "{left:?}");
        write(&server.join(r"boiii\scripts\zm\x.gsh"), "");
        assert!(asked(&settings).is_empty());

        settings.max_players = 4;
        assert!(conflicts(&mods, &settings).is_empty());
        settings.max_players = 8;
        let both = conflicts(&mods, &settings);
        assert_eq!(both.len(), 1);
        assert!(
            both[0].contains("4 players (Host page) and pack both change zm::player_too_many"),
            "{both:?}"
        );
    }

    #[test]
    fn something_else_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let text = tmp.path().join("notes.txt");
        fs::write(&text, "hello").unwrap();
        assert!(import(tmp.path(), &text).is_err());
        let big = tmp.path().join("big.gsc");
        fs::File::create(&big).unwrap().set_len(MAX_FILE + 1).unwrap();
        assert!(import(tmp.path(), &big).unwrap_err().to_string().contains("too big"));
        assert!(list(tmp.path()).is_empty());
        for bad in ["", ".hidden", "a/b", "a\\b", "..", "x:y", "end."] {
            assert!(!valid_name(bad), "{bad}");
        }
    }
}

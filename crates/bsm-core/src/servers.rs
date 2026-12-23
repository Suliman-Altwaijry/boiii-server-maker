//! More than one server on this PC, for example one with mods and one without.
//! Each further one has a name, and a folder below the data folder of the first
//! with everything in it that the first has: settings, server files, logs,
//! scores. Which one this program is for stands in its environment, so whatever
//! it starts is for the same one.

use crate::backup;
use crate::error::{io_ctx, Error, Result};
use crate::fsutil::{self, size_text};
use crate::server::{self, Env, State};
use crate::settings::Settings;
use crate::{autopilot, autostart, background, paths, proc};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// `bsm --server NAME …`, and the same for the window.
pub const OPTION: &str = "--server";
pub const VARIABLE: &str = "BSM_SERVER";
const FOLDER: &str = "servers";
const MOST_LETTERS: usize = 24;

/// The arguments without [`OPTION`], once [`choose_from_arguments`] has run.
static ARGUMENTS: OnceLock<Vec<String>> = OnceLock::new();

/// The server this program is for. None: the first one, which has no name.
pub fn current() -> Option<String> {
    std::env::var(VARIABLE).ok().filter(|name| is_name(name))
}

/// A text about this server, where it could be about another one.
pub fn named(text: &str) -> String {
    match current() {
        Some(name) => format!("{name}: {text}"),
        None => text.to_string(),
    }
}

/// What stands on top of the window of a server.
pub fn window_title(name: Option<&str>) -> String {
    let app = format!("{} {}", crate::APP_TITLE, crate::VERSION);
    name.map_or(app.clone(), |name| format!("{name} - {app}"))
}

/// Shows the window of a server: the one that is open, or a new one.
/// `program` is the window's own.
pub fn open_window(program: &Path, name: Option<&str>) -> Result<()> {
    if crate::tray::show_window(&window_title(name)) {
        return Ok(());
    }
    let mut window = std::process::Command::new(program);
    window.args([OPTION, name.unwrap_or(FIRST)]);
    proc::keep_std_handles_private();
    io_ctx(window.spawn(), "start", program).map(drop)
}

/// Whether a folder can be called that, on every PC and in every command.
pub(crate) fn is_name(name: &str) -> bool {
    let letters = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_');
    let device = |name: &str| {
        let name = name.to_lowercase();
        let numbered = |of: &str| name.strip_prefix(of).is_some_and(|n| n.len() == 1 && n != "0");
        matches!(name.as_str(), "con" | "prn" | "aux" | "nul") || numbered("com") || numbered("lpt")
    };
    (1..=MOST_LETTERS).contains(&name.chars().count())
        && name.chars().all(letters)
        && name.trim() == name
        && !name.starts_with('-')
        && !device(name)
}

fn folder(first: &Path, name: &str) -> PathBuf {
    first.join(FOLDER).join(name)
}

/// Data folder of the server this program is for, if it is not the first one.
pub(crate) fn data_dir_below(first: &Path) -> Option<PathBuf> {
    current().map(|name| folder(first, &name))
}

/// The name of the server with this data folder. None for the first.
pub fn name_of(data_dir: &Path) -> Option<String> {
    let all = data_dir.parent().filter(|all| all.file_name() == Some(OsStr::new(FOLDER)))?;
    let below_the_first = paths::norm(all) == paths::norm(&paths::first_data_dir().join(FOLDER));
    let name = data_dir.file_name()?.to_str()?;
    (below_the_first && is_name(name)).then(|| name.to_string())
}

/// Names of the further servers.
pub fn names(first: &Path) -> Vec<String> {
    let entries = fs::read_dir(first.join(FOLDER)).into_iter().flatten().flatten();
    let is_server = |name: &String| is_name(name) && Settings::file(&folder(first, name)).is_file();
    let mut names: Vec<String> =
        entries.filter_map(|entry| entry.file_name().into_string().ok()).filter(is_server).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

/// Data folders of all servers, the first one first.
pub fn data_dirs(first: &Path) -> Vec<PathBuf> {
    let further = names(first).into_iter().map(|name| folder(first, &name));
    std::iter::once(first.to_path_buf()).chain(further).collect()
}

/// Data folder of the first server, whichever one this is.
pub(crate) fn first_of(data_dir: &Path) -> PathBuf {
    match name_of(data_dir) {
        Some(_) => paths::first_data_dir(),
        None => data_dir.to_path_buf(),
    }
}

/// The other servers of this PC.
fn others(data_dir: &Path) -> impl Iterator<Item = Env> {
    others_of(&first_of(data_dir), data_dir)
}

fn others_of(first: &Path, data_dir: &Path) -> impl Iterator<Item = Env> {
    let this = paths::norm(data_dir);
    let others = data_dirs(first).into_iter().filter(move |dir| paths::norm(dir) != this);
    others.map(|dir| Env::new(Settings::load(&dir), dir, Vec::new()))
}

/// All further servers, if this is the first one, with their names.
pub(crate) fn further(env: &Env) -> Vec<(String, Env)> {
    names(&env.data_dir).into_iter().map(|name| (name.clone(), further_one(env, &name))).collect()
}

/// One of them, which need not be there yet.
pub(crate) fn further_one(first: &Env, name: &str) -> Env {
    let data = folder(&first.data_dir, name);
    Env::new(Settings::load(&data), data, first.libraries.clone())
}

/// The first of these that no other server has, or else the next one.
pub(crate) fn own_port(first: &Path, data_dir: &Path, wanted: &[u16], of: fn(&Settings) -> u16) -> u16 {
    let taken: Vec<u16> = others_of(first, data_dir).map(|other| of(&other.settings)).collect();
    let next = wanted[0]..=u16::MAX;
    wanted.iter().copied().chain(next).find(|port| !taken.contains(port)).unwrap_or(wanted[0])
}

/// Longer than a start takes, also when BOIII gets a new version of itself.
const START_TIME: Duration = Duration::from_secs(330);

/// The servers of a PC start one after the other, for as long as this is held.
/// At its start BOIII brings the files up to date that all of them use, with
/// nothing that keeps two from writing the same one; and it takes its port
/// only some seconds later, so until then that looks free.
pub(crate) fn turn_to_start(data_dir: &Path, log: &dyn Fn(&str)) -> Option<fs::File> {
    let waits = || log("Another server of this PC is starting. This one waits until that is done.");
    fsutil::open_in_turn(&first_of(data_dir).join("start.lock"), START_TIME, &waits)
}

/// Their game ports, whether they run or not.
pub fn ports_of_others(data_dir: &Path) -> Vec<u16> {
    others(data_dir).map(|other| other.settings.port).collect()
}

/// Which of the others has this port, such as `the server "Modded"`.
pub(crate) fn whose_port(data_dir: &Path, port: u16) -> Option<String> {
    others(data_dir).find(|other| other.settings.port == port).map(|other| in_words(&other.data_dir))
}

pub(crate) fn in_words(data_dir: &Path) -> String {
    name_of(data_dir).map_or("the first server".into(), |name| format!("the server \"{name}\""))
}

/// What to say before one more server is started on a PC that has not enough
/// memory for it: it will need about as much as those that run already.
pub fn too_little_memory(env: &Env) -> Option<String> {
    if server::status(env).state != State::Stopped {
        return None;
    }
    let uses = |other: Env| Some((in_words(&other.data_dir), proc::memory(server::status(&other).pid?)?));
    let running: Vec<(String, u64)> = others(&env.data_dir).filter_map(uses).collect();
    little_memory(&running, proc::free_memory()?.0 << 20)
}

fn little_memory(running: &[(String, u64)], free: u64) -> Option<String> {
    let (biggest, used) = running.iter().max_by_key(|(_, used)| *used)?;
    (free < *used).then(|| {
        format!(
            "Little memory: {biggest} uses {}, and only {} are free. With one more server, Windows has to use the \
             much slower disk instead, and both may lag. Close other programs, or stop the other server first.",
            size_text(*used),
            size_text(free)
        )
    })
}

/// Takes [`OPTION`] out of the arguments, and makes this program the one for
/// that server. Belongs at the start, before there are other threads.
pub fn choose_from_arguments() -> Result<()> {
    let (rest, name) = split(std::env::args().skip(1).collect())?;
    let _ = ARGUMENTS.set(rest);
    let Some(name) = name else { return Ok(()) };
    std::env::set_var(VARIABLE, find(&paths::first_data_dir(), &name)?.unwrap_or_default());
    Ok(())
}

/// The arguments of this program without its name and [`OPTION`].
pub fn arguments() -> Vec<String> {
    ARGUMENTS.get().cloned().unwrap_or_else(|| std::env::args().skip(1).collect())
}

fn split(arguments: Vec<String>) -> Result<(Vec<String>, Option<String>)> {
    let (mut rest, mut name) = (Vec::new(), None);
    let mut all = arguments.into_iter();
    while let Some(argument) = all.next() {
        if argument == OPTION {
            let none = || Error::other("--server needs the name of a server (see: bsm servers)");
            name = Some(all.next().ok_or_else(none)?);
        } else {
            rest.push(argument);
        }
    }
    Ok((rest, name))
}

/// The name as its folder has it, whatever case it was typed in. None for the
/// first server.
pub fn find(first: &Path, name: &str) -> Result<Option<String>> {
    if name.is_empty() || name == FIRST {
        return Ok(None);
    }
    let found = names(first).into_iter().find(|known| known.to_lowercase() == name.to_lowercase());
    match found {
        Some(name) => Ok(Some(name)),
        None => Err(Error::Other(format!(
            "There is no server \"{name}\". \"bsm servers\" shows those there are."
        ))),
    }
}

/// What the first one is called where a name is needed.
pub const FIRST: &str = "first";

/// One of the servers of this PC.
#[derive(Debug, Clone, PartialEq)]
pub struct Known {
    /// None for the first one.
    pub name: Option<String>,
    pub data_dir: PathBuf,
    /// What players see.
    pub title: String,
    pub port: u16,
    pub map: String,
    pub state: State,
}

/// All servers, the first one first.
pub fn list(first: &Path) -> Vec<Known> {
    let look = |name: Option<String>| {
        let data_dir = name.as_ref().map_or(first.to_path_buf(), |name| folder(first, name));
        let env = Env::new(Settings::load(&data_dir), data_dir, Vec::new());
        let status = server::status(&env);
        Known {
            name,
            title: env.settings.server_name.clone(),
            port: status.port,
            map: status.info.get("mapname").unwrap_or(&env.settings.map).clone(),
            state: status.state,
            data_dir: env.data_dir,
        }
    };
    std::iter::once(None).chain(names(first).into_iter().map(Some)).map(look).collect()
}

/// Adds one that begins with the settings, bans and script mods of `like`. It
/// has a port of its own, and is not on Discord or on the phone yet.
pub fn add(first: &Path, name: &str, like: &Env) -> Result<PathBuf> {
    let name = name.trim();
    if !is_name(name) || name.to_lowercase() == FIRST {
        return Err(Error::Other(format!(
            "A server cannot be called \"{name}\". Use up to {MOST_LETTERS} letters and numbers."
        )));
    }
    let new = folder(first, name);
    if new.exists() {
        return Err(Error::Other(format!("There is a server \"{name}\" already.")));
    }
    let others: Vec<Settings> = data_dirs(first).iter().map(|dir| Settings::load(dir)).collect();
    let above = |port: fn(&Settings) -> u16, begin: u16| {
        let taken: Vec<u16> = others.iter().flat_map(|s| [s.port, s.phone_port]).collect();
        let highest = others.iter().map(port).max().unwrap_or(begin);
        (highest..=u16::MAX).chain(1024..highest).find(|port| !taken.contains(port)).unwrap_or(begin)
    };
    let mut settings = Settings::load(&like.data_dir);
    settings.server_name = name.to_string();
    settings.port = above(|s| s.port, 27017);
    settings.phone_port = above(|s| s.phone_port, crate::phone::PORT);
    settings.server_dir = None;
    settings.phone = false;
    // These lead to the port of the other one.
    settings.playit_address.clear();
    settings.use_playit = false;
    settings.port_forwarded = false;
    // Two servers would take turns with one message there.
    settings.discord_webhook.clear();
    settings.continue_save.clear();
    let env = Env::new(settings.clone(), new.clone(), like.libraries.clone());
    let made = backup::take_over(like, &env, settings);
    if made.is_err() {
        // A server that is only half there would be shown as one.
        let _ = fs::remove_dir_all(&new);
    }
    made.map(|()| new)
}

/// Removes one with everything in its folder. Its settings, scores and saved
/// games are kept in a backup, whose path is returned.
pub fn remove(first: &Path, name: &str, log: &dyn Fn(&str)) -> Result<PathBuf> {
    let name = find(first, name)?
        .ok_or_else(|| Error::other("The first server cannot be removed: the others are in its folder."))?;
    let kept = remove_folder(first, &name, log)?;
    autostart::forget(&name);
    log(&format!("The server \"{name}\" is removed."));
    Ok(kept)
}

fn remove_folder(first: &Path, name: &str, log: &dyn Fn(&str)) -> Result<PathBuf> {
    let gone = folder(first, name);
    let env = Env::new(Settings::load(&gone), gone.clone(), Vec::new());
    if server::status(&env).state != State::Stopped {
        return Err(Error::Other(format!("The server \"{name}\" is running. Stop it first.")));
    }
    // The part in the background stays for a moment after the server.
    background::relieve(&gone);
    if !soon(|| !background::is_looked_after(&gone)) {
        return Err(Error::Other(format!("The window of the server \"{name}\" is open. Close it first.")));
    }
    let kept = first.join("backups").join(format!("server {name} {}.zip", autopilot::now()));
    backup::make(&env, &kept)?;
    log(&format!("Its settings, scores and saved games are kept in {}", kept.display()));
    log(&format!("To get it back: add a server with the name {name}, and restore that backup there."));
    // Not half of it: this fails while anything in there is still in use.
    let going = first.join(FOLDER).join(format!("{name}.removed-{}", autopilot::now()));
    if !soon(|| fs::rename(&gone, &going).is_ok()) {
        return Err(Error::Other(format!(
            "A file in {} is still in use, so nothing was removed. Close what uses it and try again.",
            gone.display()
        )));
    }
    // Linked folders are only unlinked, and shared files stay with the game.
    if let Err(e) = fs::remove_dir_all(&going) {
        log(&format!("Not everything could be deleted: {} ({e})", going.display()));
    }
    Ok(kept)
}

fn soon(done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if done() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Server files that another server on this PC has already, for one that would
/// have to download them.
pub(crate) fn files_of_the_first(data_dir: &Path) -> Option<PathBuf> {
    name_of(data_dir)?;
    let first = paths::first_data_dir();
    let settings = Settings::load(&first);
    let folder = settings.server_dir.unwrap_or_else(|| server::default_server_dir(&first));
    let all_there = !folder.parent().is_some_and(crate::steamcmd::stopped_early);
    (crate::steam::is_server_dir(&folder) && all_there).then_some(folder)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rcon::{self, Player};

    #[test]
    fn names_are_fit_for_folders() {
        for good in ["Modded", "Friday night", "No-mods_2", "Zürich", "com", "zombies"] {
            assert!(is_name(good), "{good}");
        }
        for bad in
            ["", " x", "x ", "a/b", r"a\b", "..", "a.b", "NUL", "com1", "-x", "\"", "a%b", &"x".repeat(25)]
        {
            assert!(!is_name(bad), "{bad}");
        }
    }

    #[test]
    fn one_more_server_needs_about_as_much_memory_as_the_last() {
        const GB: u64 = 1 << 30;
        assert_eq!(little_memory(&[], 1), None, "nothing to go by");
        let running =
            [("the first server".to_string(), 2 * GB), ("the server \"Modded\"".to_string(), 3 * GB)];
        assert_eq!(little_memory(&running, 3 * GB), None);
        let told = little_memory(&running, 2 * GB).unwrap();
        assert!(told.contains("\"Modded\" uses 3.0 GB") && told.contains("only 2.0 GB"), "{told}");
    }

    #[test]
    fn a_port_belongs_to_one_server_even_while_that_is_stopped() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("data");
        let env = Env::new(Settings::default(), first.clone(), Vec::new());
        add(&first, "Modded", &env).unwrap();
        assert_eq!(ports_of_others(&first), [27018]);
        assert!(whose_port(&first, 27018).is_some() && whose_port(&first, 27017).is_none());

        // The game has the port of this one: the next is not Modded's.
        let held = std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let port = held.local_addr().unwrap().port();
        let next = crate::net::next_free_port(port, &[]).unwrap();
        assert_ne!(crate::net::next_free_port(port, &[next]).unwrap(), next);
    }

    #[test]
    fn the_option_is_taken_out_of_the_arguments() {
        let split = |line: &str| split(line.split(' ').map(String::from).collect());
        assert_eq!(
            split("start --wait 9").unwrap(),
            (vec!["start".into(), "--wait".into(), "9".into()], None)
        );
        assert_eq!(split("--server Modded start").unwrap(), (vec!["start".into()], Some("Modded".into())));
        assert_eq!(split("stop --server Modded").unwrap(), (vec!["stop".into()], Some("Modded".into())));
        assert!(split("stop --server").is_err());
    }

    #[test]
    fn a_further_server_begins_like_the_first_and_goes_its_own_way() {
        let tmp = tempfile::tempdir().unwrap();
        let first = tmp.path().join("data");
        let settings = Settings {
            password: "brains".into(),
            port_forwarded: true,
            phone: true,
            playit_address: "a.example:1".into(),
            discord_webhook: "https://discord.com/api/webhooks/1/abc".into(),
            script_mods: vec!["hello".into()],
            ..Settings::default()
        };
        settings.save(&first).unwrap();
        crate::script_mods::store(&first, "hello", &[("hello.gsc".into(), b"#namespace x;".to_vec())])
            .unwrap();
        rcon::ban(&first, &Player { slot: 1, id: "ab".into(), name: "Moth".into(), ping: None, from: None })
            .unwrap();
        let env = Env::new(settings, first.clone(), Vec::new());

        let modded = add(&first, " Modded ", &env).unwrap();
        assert_eq!(modded, first.join("servers").join("Modded"));
        let new = Settings::load(&modded);
        assert_eq!((new.server_name.as_str(), new.password.as_str()), ("Modded", "brains"));
        assert_eq!((new.port, new.phone_port), (27018, 27081));
        assert!(!new.phone && !new.port_forwarded && new.playit_address.is_empty());
        assert!(new.discord_webhook.is_empty());
        assert_eq!(crate::script_mods::list(&modded).len(), 1);
        assert_eq!(rcon::banned(&modded).len(), 1);
        assert!(crate::scores::load(&modded).is_empty());

        assert!(add(&first, "modded", &env).unwrap_err().to_string().contains("already"));
        assert!(add(&first, "..", &env).is_err() && add(&first, "First", &env).is_err());
        add(&first, "Another", &env).unwrap();
        assert_eq!(names(&first), ["Another", "Modded"]);
        assert_eq!(Settings::load(&folder(&first, "Another")).port, 27019);
        assert_eq!(find(&first, "MODDED").unwrap().as_deref(), Some("Modded"));
        assert_eq!(find(&first, "first").unwrap(), None);
        assert!(find(&first, "nobody").is_err());

        // What is linked or shared stays where it comes from.
        let game = tmp.path().join("game");
        fs::create_dir_all(&game).unwrap();
        fs::write(game.join("map.ff"), "map").unwrap();
        crate::fsutil::make_junction(&game, &modded.join("server").join("usermaps")).unwrap();
        fs::hard_link(game.join("map.ff"), modded.join("server").join("map.ff")).unwrap();
        let kept = remove_folder(&first, "Modded", &|_| {}).unwrap();
        assert!(!modded.exists() && backup::Backup::read(&kept).is_ok());
        assert_eq!(fs::read_to_string(game.join("map.ff")).unwrap(), "map");
        let known = list(&first);
        assert_eq!(known.iter().map(|s| s.name.as_deref()).collect::<Vec<_>>(), [None, Some("Another")]);
        assert_eq!((known[1].port, known[1].state), (27019, State::Stopped));
        assert!(remove(&first, "first", &|_| {}).is_err());
        assert!(Settings::file(&first).is_file());
    }
}

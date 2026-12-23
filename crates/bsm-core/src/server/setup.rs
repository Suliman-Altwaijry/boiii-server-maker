//! Setup: server files, the BOIII client, Zombies files, workshop content
//! and the config, in that order. Every step is skipped when already done.

use super::*;
use crate::fsutil::{Put, Way};

#[derive(Debug, Clone, Copy)]
pub struct SetupOptions {
    /// Download `boiii.exe` when no copy is found on this PC.
    pub download_client: bool,
    /// Compare the content of the game files with their source (the Steam
    /// server install and the game) and copy damaged ones again. Slower: it
    /// reads every file. Without it only missing files and wrong sizes are
    /// noticed.
    pub repair: bool,
}

impl Default for SetupOptions {
    fn default() -> Self {
        SetupOptions { download_client: true, repair: false }
    }
}

/// What belongs to one server of this PC, and not to the next one that gets
/// its files from there: scripts, saved games, logs, configs, its own BOIII.
pub(super) fn is_of_one_server(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    let ours = name.starts_with("servermaker_") || name.starts_with("boiii") && name != CLIENT_EXE;
    ours || name == "minidumps" || name.ends_with(".log")
}

/// Files whose content never changes after install, so a difference from
/// the source means damage. Logs, player data and `boiii.exe` (which updates
/// itself) are not in this group.
pub(super) fn is_static_game_file(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name == CLIENT_EXE {
        return false;
    }
    matches!(
        path.extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref(),
        Some("ff" | "fd" | "xpak" | "exe" | "dll" | "bmp")
    )
}

/// Game files in the server folder that are plainly damaged (they start with
/// zero bytes, as after a power loss during or right after a copy). A quick
/// look at the files this start needs; `Repair` does the full comparison.
pub fn damaged_files(env: &Env, map_file: Option<&Path>) -> Vec<PathBuf> {
    let zone = env.zone_dir();
    let mut candidates: Vec<PathBuf> = ZM_REQUIRED.iter().map(|f| zone.join(f)).collect();
    candidates.push(env.server_dir.join(SERVER_EXE));
    candidates.push(env.client_exe());
    if let Some(m) = map_file {
        candidates.push(m.to_path_buf());
    }
    candidates.into_iter().filter(|p| fsutil::looks_zeroed(p)).collect()
}

/// Where the `.ff` of the selected map is read from by the server.
pub fn map_file(env: &Env, sel: &Selection) -> PathBuf {
    match sel.map.kind {
        content::Kind::OfficialMap => env.zone_dir().join(format!("{}.ff", sel.map.name)),
        _ => sel.map.path.join(format!("{}.ff", sel.map.name)),
    }
}

/// Says in the log how far a long copy is, every few seconds.
struct Progress<'a> {
    log: &'a dyn Fn(&str),
    /// Bytes to copy; 0 if that is not known.
    total: u64,
    copied: u64,
    files: u64,
    last: Instant,
}

impl<'a> Progress<'a> {
    fn new(total: u64, log: &'a dyn Fn(&str)) -> Progress<'a> {
        Progress { log, total, copied: 0, files: 0, last: Instant::now() }
    }

    fn step(&mut self, file: &Path, bytes: u64) {
        self.copied += bytes;
        self.files += u64::from(bytes == 0);
        if self.last.elapsed() < Duration::from_secs(3) {
            return;
        }
        self.last = Instant::now();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let how_far = match self.total {
            0 => format!("{} files", self.files),
            total => format!("{} of {}", size_text(self.copied.min(total)), size_text(total)),
        };
        (self.log)(&format!("  ... {how_far}, now {name}"));
    }
}

/// The Zombies files of the game, as (in the game, in the server folder).
fn zombies_files(env: &Env) -> Vec<(PathBuf, PathBuf)> {
    let Some(game_zone) = env.game_dir.as_ref().map(|g| g.join("zone")) else { return Vec::new() };
    let names = list_zm_files(&game_zone);
    names.iter().map(|n| (game_zone.join(n), env.zone_dir().join(n))).collect()
}

/// `sample` is one of the files that come: whether Windows can share it with
/// the server folder is tried.
fn way_for<'a>(env: &Env, opts: SetupOptions, sample: Option<&Path>) -> Way<'a> {
    let can = || sample.is_some_and(|file| fsutil::can_share(file, &env.server_dir));
    Way {
        repair: opts.repair,
        share: env.settings.share_files && can(),
        fixed: &is_static_game_file,
        without: &|_| false,
    }
}

fn zombies_way<'a>(env: &Env, opts: SetupOptions) -> Way<'a> {
    way_for(env, opts, zombies_files(env).first().map(|(from, _)| from.as_path()))
}

fn zombies_bytes_missing(env: &Env, way: Way) -> u64 {
    zombies_files(env).iter().map(|(from, to)| fsutil::bytes_missing(from, to, way)).sum()
}

/// Room that "Repair files" would free: files of the game that are here twice,
/// from before this program could share them. Nothing if it is not worth it.
pub fn room_to_free(env: &Env) -> u64 {
    const WORTH_IT: u64 = 500 * 1024 * 1024;
    if !env.settings.share_files || !env.has_server_files() {
        return 0;
    }
    let steam = env.steam_server_dir.as_ref().filter(|dir| norm(dir) != norm(&env.server_dir));
    let of_server =
        steam.map_or(0, |dir| fsutil::tree_bytes_copied(dir, &env.server_dir, &is_static_game_file));
    let of_game: u64 = zombies_files(env).iter().map(|(from, to)| fsutil::bytes_copied(from, to)).sum();
    // Each source can be on another drive.
    let shares = |bytes: u64, way: Way| if bytes > 0 && way.share { bytes } else { 0 };
    let program = steam.map(|dir| dir.join(SERVER_EXE));
    let room = shares(of_server, way_for(env, SetupOptions::default(), program.as_deref()))
        + shares(of_game, zombies_way(env, SetupOptions::default()));
    if room >= WORTH_IT {
        room
    } else {
        0
    }
}

/// Says so before a copy that would fill the drive.
pub(crate) fn need_room(folder: &Path, needed: u64, free: Option<u64>) -> Result<()> {
    /// Windows itself and the server's logs need some too.
    const RESERVE: u64 = 500 * 1024 * 1024;
    match free {
        Some(free) if needed > 0 && free < needed + RESERVE => Err(Error::Other(format!(
            "There is not enough room on the drive of the server folder ({}): {} are needed and {} are free. \
             Make room there, or choose a server folder on another drive, then try again.",
            folder.display(),
            size_text(needed + RESERVE),
            size_text(free)
        ))),
        _ => Ok(()),
    }
}

fn files(n: u64, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// After a repair: what is shared cannot be compared with its source.
fn say_who_shares(freed: u64, way: Way, with: &str, log: &dyn Fn(&str)) {
    if freed > 0 {
        log(&format!("  {} freed: these files are shared with {with} now.", size_text(freed)));
    }
    if way.share {
        log(&format!(
            "  The server uses the files of {with} itself. Steam can check its own: Properties > Installed Files > \
             Verify."
        ));
    }
}

/// Step 1: the dedicated server files.
pub fn ensure_server_files(env: &Env, opts: SetupOptions, log: &dyn Fn(&str)) -> Result<()> {
    if let Some(g) = &env.game_dir {
        if norm(g) == norm(&env.server_dir) {
            return Err(Error::Other("The server folder must not be the Black Ops III game folder.".into()));
        }
    }
    if env.has_server_files() && !opts.repair {
        log(&format!("Server files present: {}", env.server_dir.display()));
        return Ok(());
    }
    let Some(src) = &env.steam_server_dir else {
        log("Repair: the Steam install of the dedicated server is not on this PC, so the server's own files cannot be compared with it. The Zombies files are still compared with the game.");
        return Ok(());
    };
    if norm(src) == norm(&env.server_dir) {
        return Ok(());
    }
    let repairing = opts.repair && env.has_server_files();
    let source = env.source_name();
    if repairing {
        log(&format!("Repair: comparing the server's game files with {source} at {} (this reads every file and can take a few minutes)...", src.display()));
    } else {
        log(&format!("Getting the server files from {source}: {}", src.display()));
        log("Linked folders (workshop content, sounds) are linked again, not duplicated.");
    }
    let mut way = way_for(env, SetupOptions { repair: repairing, ..opts }, Some(&src.join(SERVER_EXE)));
    if env.has_files_of_the_first() {
        way.without = &is_of_one_server;
    }
    let server_bytes = fsutil::tree_bytes_missing(src, &env.server_dir, way);
    let needed = server_bytes + zombies_bytes_missing(env, zombies_way(env, opts));
    need_room(&env.server_dir, needed, fsutil::free_space(&env.server_dir))?;
    let mut progress = Progress::new(if repairing { 0 } else { server_bytes }, log);
    let stats = fsutil::copy_tree(src, &env.server_dir, way, &mut |p, bytes| progress.step(p, bytes))?;
    for w in &stats.warnings {
        log(&format!("  note: {w}"));
    }
    if repairing {
        log(&format!(
            "Repair: {} replaced, {} put back.",
            files(stats.files_repaired, "damaged file"),
            files(stats.files_added, "missing file")
        ));
        say_who_shares(stats.bytes_freed, way, source, log);
    } else {
        log(&format!(
            "Copied {} ({}), {} shared with {source} ({}, no copies needed), {} already there, {} linked folders.",
            files(stats.files_copied, "file"),
            size_text(stats.bytes_copied),
            stats.files_shared,
            size_text(stats.bytes_shared),
            stats.files_skipped,
            stats.junctions_created
        ));
    }
    if let Some(root) = env.server_dir.parent() {
        crate::steamcmd::forget_download(root);
    }
    if !env.has_server_files() {
        return Err(Error::Other(format!(
            "{SERVER_EXE} is still missing in {} after the copy.",
            env.server_dir.display()
        )));
    }
    Ok(())
}

/// Step 2: `boiii.exe` inside the server folder. It is always started from
/// there by its full path, never through PATH (a stray copy in System32 would
/// otherwise win).
pub fn ensure_client(env: &Env, opts: SetupOptions, log: &dyn Fn(&str)) -> Result<()> {
    let dest = env.client_exe();
    end_broken_update(env, log);
    if dest.is_file() {
        if !fsutil::looks_zeroed(&dest) {
            log(&format!("BOIII client present: {}", dest.display()));
            note_client(env);
            return Ok(());
        }
        // Zero-filled: it can never start, so replace it.
        log("The BOIII client in the server folder is damaged; replacing it.");
        io_ctx(fs::remove_file(&dest), "remove", &dest)?;
    }
    // A scanner that took it away once does so again, a moment after it is back.
    let taken = client_is_gone(env);
    let patience = if taken { SCANNER } else { Duration::ZERO };
    if taken {
        log("boiii.exe was in the server folder and is gone. An antivirus program may have removed it.");
    }
    if let Some(src) = client_source(env).filter(|p| !fsutil::looks_zeroed(p)) {
        log(&format!("Copying the BOIII client from {}", src.display()));
        fsutil::copy_file(&src, &dest, &mut |_| {})?;
        antivirus::stays(&dest, patience)?;
        note_client(env);
        return Ok(());
    }
    if !opts.download_client {
        return Err(Error::NeedClient(format!(
            "boiii.exe was not found. Download it from {} and put it in {}.",
            crate::download::CLIENT_PAGE,
            env.server_dir.display()
        )));
    }
    crate::download::fetch_client(&dest, &env.data_dir.join("tmp"), log)?;
    log(&format!("BOIII client saved to {}", dest.display()));
    antivirus::stays(&dest, patience)?;
    note_client(env);
    Ok(())
}

/// How long a scanner gets to take the program away again.
const SCANNER: Duration = Duration::from_secs(4);

/// Holds the path of `boiii.exe` once it was in the server folder.
fn client_note(env: &Env) -> PathBuf {
    env.data_dir.join("boiii-was-here.txt")
}

/// Only helps to say later what went wrong, so an error is no reason to stop.
pub(super) fn note_client(env: &Env) {
    let (note, exe) = (client_note(env), env.client_exe().display().to_string());
    if !fs::read_to_string(&note).is_ok_and(|before| before == exe) {
        let _ = fs::create_dir_all(&env.data_dir).map(|()| fsutil::write_whole(&note, &exe));
    }
}

/// `boiii.exe` was in the server folder, which is still there without it.
pub(super) fn client_is_gone(env: &Env) -> bool {
    let exe = env.client_exe();
    let was_here = fs::read_to_string(client_note(env)).is_ok_and(|note| note == exe.display().to_string());
    was_here && env.has_server_files() && !exe.exists() && !outdated_exe(env).exists()
}

/// Step 3: Zombies fast files (`*zm_*.ff`, `*zm_*.fd`) from the user's own
/// game install, plus a link to the game's sound folder.
pub fn copy_zombies_files(env: &Env, opts: SetupOptions, log: &dyn Fn(&str)) -> Result<()> {
    let zone = env.zone_dir();
    io_ctx(fs::create_dir_all(&zone), "create", &zone)?;
    match &env.game_dir {
        Some(game) => {
            let game_zone = game.join("zone");
            let files = zombies_files(env);
            if files.is_empty() {
                log(&format!(
                    "No Zombies files in {}. Is the Zombies content installed in Steam?",
                    game_zone.display()
                ));
            }
            let way = zombies_way(env, opts);
            let missing = zombies_bytes_missing(env, way);
            need_room(&zone, missing, fsutil::free_space(&zone))?;
            if missing > 0 && env.settings.share_files && !way.share {
                log("The server folder is on another drive than the game, so the files are copied.");
            }
            let mut progress = Progress::new(missing, log);
            let (mut copied, mut shared, mut freed) = ((0u64, 0u64), (0u64, 0u64), 0u64);
            for (from, to) in &files {
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                let len = fs::metadata(from).map(|m| m.len()).unwrap_or(0);
                let present = to.is_file();
                // A file that starts with zeros is damaged whatever its size says.
                let right = fsutil::is_copy(from, to, opts.repair || (present && fsutil::looks_zeroed(to)));
                let put = fsutil::put_file(from, to, right, way, &mut |n| progress.step(from, n))?;
                let done = match put {
                    Put::Nothing => continue,
                    Put::Shared => &mut shared,
                    Put::Copied => &mut copied,
                };
                (done.0, done.1) = (done.0 + 1, done.1 + len);
                if present && !right {
                    log(&format!("  replaced damaged {name} ({})", size_text(len)));
                } else if put == Put::Copied {
                    log(&format!("  copied {name} ({})", size_text(len)));
                } else if right {
                    freed += len;
                }
            }
            let with_the_game = match shared {
                (0, _) => String::new(),
                (n, bytes) => format!("{n} shared with it ({}, no copies needed), ", size_text(bytes)),
            };
            log(&format!(
                "Zombies files: {} found in the game, {with_the_game}{} copied ({}).",
                files.len(),
                copied.0,
                size_text(copied.1)
            ));
            if opts.repair {
                say_who_shares(freed, way, "the game", log);
            }

            let snd_src = game_zone.join("snd");
            let snd_dst = zone.join("snd");
            // A link left pointing at a game folder that was moved is made again.
            if snd_src.is_dir() && fsutil::remove_dangling_link(&snd_dst).unwrap_or(false) {
                log("Replacing the broken link to the game's sound folder.");
            }
            if snd_src.is_dir() && fs::symlink_metadata(&snd_dst).is_err() {
                match fsutil::make_junction(&snd_src, &snd_dst) {
                    Ok(()) => log("Linked the game's sound folder into the server."),
                    Err(e) => {
                        log(&format!("  note: could not link the sound folder ({e}). The server still runs."))
                    }
                }
            }
        }
        None => log("Black Ops III was not found, so no Zombies files were copied."),
    }
    let missing = missing_required(&zone);
    if !missing.is_empty() {
        return Err(Error::Other(format!(
            "Zombies files missing in the server folder: {}. Verify the Black Ops III files in Steam (Properties > \
             Installed Files) and make sure Zombies is installed.",
            missing.join(", ")
        )));
    }
    Ok(())
}

/// Finds the chosen map and mod and links all workshop content into the
/// server folder.
pub fn prepare_content(env: &Env, log: &dyn Fn(&str)) -> Result<Selection> {
    let found = env.content();
    let linked = content::link_workshop(&env.server_dir, &found, log);
    if linked > 0 {
        log(&format!(
            "Linked {linked} workshop item{} into the server folder (nothing copied).",
            if linked == 1 { "" } else { "s" }
        ));
    }
    let mut sel = content::select_list(&found, &env.settings.play_list(), &env.settings.mod_id)?;
    for name in &sel.missing {
        log(&format!("The map {name} of the rotation is not on this PC any more, so it is left out."));
    }
    if let Some(name) = env.first_map.as_deref().filter(|name| *name != sel.map.name && !tool_rotates(&sel)) {
        // The players may have voted for a map that is in no rotation. If there
        // is one, it comes after that map.
        let official = |m: &&content::Item| m.kind == content::Kind::OfficialMap;
        if !sel.begin_with(name) && official(&&sel.map) {
            if let Some(map) = found.map(name).filter(official) {
                let rotation: Vec<_> = sel.all_maps().filter(|_| !sel.more.is_empty()).cloned().collect();
                (sel.map, sel.more) = (map.clone(), rotation);
            }
        }
    }
    if !sel.more.is_empty() {
        log(&format!(
            "Rotation: {}",
            sel.all_maps().map(|m| m.name.as_str()).collect::<Vec<_>>().join(" > ")
        ));
    }
    if tool_rotates(&sel) {
        // The game crashes when it changes away from a workshop map, so the
        // server is given one map at a time and restarted for the next.
        let all: Vec<content::Item> = sel.all_maps().cloned().collect();
        let index = rotation_index(env) % all.len();
        log(&format!("Map {} of {} in the rotation. This program restarts the server on the next map when a game ends.", index + 1, all.len()));
        sel = Selection {
            map: all[index].clone(),
            mod_item: sel.mod_item,
            more: Vec::new(),
            missing: Vec::new(),
        };
    }
    log(&format!(
        "Map: {}{}",
        sel.map.label(),
        sel.mod_item.as_ref().map(|m| format!("   Mod: {}", m.label())).unwrap_or_default()
    ));
    Ok(sel)
}

/// Step 4: write the config files. Returns the password of the server's
/// remote console: the one from the user's own config, or a new one.
pub fn write_config(env: &Env, sel: &Selection, log: &dyn Fn(&str)) -> Result<String> {
    let zone = env.zone_dir();
    let own = fs::read(zone.join(CUSTOM_CFG_NAME)).unwrap_or_default();
    let console_password = match crate::rcon::password_in(&String::from_utf8_lossy(&own)) {
        Some(own) => own,
        None => crate::rcon::new_password()?,
    };
    let mut settings = crate::event::as_played(&env.settings, crate::hours::Clock::now());
    if config::is_out(&left_out::list(&env.data_dir, &settings), &Part::Players) {
        // Without the script, the game has room for no more.
        settings.max_players = 4;
    }
    let text = config_text(&settings, sel, &console_password, crate::public::is_announced(env))?
        + &vote::config_lines(&env.content(), &settings);
    io_ctx(fs::create_dir_all(&zone), "create", &zone)?;
    let path = env.cfg_path();
    io_ctx(fs::write(&path, text), "write", &path)?;
    let custom = zone.join(CUSTOM_CFG_NAME);
    if !custom.exists() || wiped_text(&custom) {
        io_ctx(
            fs::write(&custom, "// Your own server settings. Boiii Server Maker never overwrites this file.\n// Example:  set scr_firstGumFree \"0\"\n"),
            "write",
            &custom,
        )?;
    }
    log(&format!(
        "Config written: {} (map {}, port {})",
        path.display(),
        env.settings.map,
        env.settings.port
    ));
    Ok(console_password)
}

pub(super) fn damaged_error(damaged: &[PathBuf]) -> Error {
    Error::Other(format!(
        "These files in the server folder are damaged (empty content, usually after a power cut or a full disk): {}. \
         Use \"Repair files\" (command line: bsm setup --repair). If that does not help, or for a workshop map, let Steam verify the files.",
        damaged.iter().map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).collect::<Vec<_>>().join(", ")
    ))
}

/// True if a small text file this tool wrote has been wiped (contains zero bytes).
pub(super) fn wiped_text(path: &Path) -> bool {
    fs::read(path).map(|b| b.contains(&0)).unwrap_or(false)
}

/// Runs all setup steps. Safe to run again at any time: finished steps are
/// detected and skipped.
pub fn run_setup(env: &Env, opts: SetupOptions, log: &dyn Fn(&str)) -> Result<()> {
    log(&format!("Server folder: {}", env.server_dir.display()));
    if opts.repair && status(env).state != State::Stopped {
        return Err(Error::Other(
            "Stop the server first, then repair: files in use cannot be replaced safely.".into(),
        ));
    }
    // Before anything is copied: that can take minutes.
    files_at_hand(env)?;
    ensure_server_files(env, opts, log)?;
    ensure_client(env, opts, log)?;
    copy_zombies_files(env, opts, log)?;
    let sel = prepare_content(env, log)?;
    let damaged = damaged_files(env, Some(&map_file(env, &sel)));
    if !damaged.is_empty() {
        return Err(damaged_error(&damaged));
    }
    install_scripts(env, log)?;
    write_config(env, &sel, log)?;
    if opts.download_client {
        let _turn = boiii_files::missing(&env.boiii_dir).then(|| servers::turn_to_start(&env.data_dir, log));
        // The next start tries again, and cannot go on without.
        if let Err(e) = fetch_boiii_files(env, log) {
            log(&format!("Note: {e}"));
        }
    }
    match room_to_free(env) {
        0 => {}
        room => log(&format!(
            "{} can be freed: the server has copies of the game's files. \"Repair files\" (bsm setup --repair) \
             lets both use the same ones.",
            size_text(room)
        )),
    }
    log("Setup complete.");
    Ok(())
}

pub(super) fn fetch_boiii_files(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    boiii_files::fetch_if_missing(&env.boiii_dir, &env.data_dir.join("tmp"), log)
}

/// Unpacks a BOIII data archive (such as `boiii-server-files.zip`) into
/// `%LOCALAPPDATA%\boiii`, for PCs where BOIII cannot download it itself.
pub fn import_boiii_data(zip_path: &Path, boiii_dir: &Path, work_dir: &Path) -> Result<u64> {
    let tmp = work_dir.join("boiii-data-import");
    if tmp.exists() {
        io_ctx(fs::remove_dir_all(&tmp), "clear", &tmp)?;
    }
    fsutil::extract_zip_file(zip_path, &tmp)?;
    let root = if tmp.join("boiii").join("data").is_dir() {
        tmp.join("boiii")
    } else if tmp.join("data").is_dir() {
        tmp.clone()
    } else {
        let _ = fs::remove_dir_all(&tmp);
        return Err(Error::Other("This archive does not contain a BOIII \"data\" folder.".into()));
    };
    let stats = fsutil::copy_tree(&root, boiii_dir, Way::COPY, &mut |_, _| {})?;
    let _ = fs::remove_dir_all(&tmp);
    Ok(stats.files_copied)
}

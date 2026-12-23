//! Starting, watching and stopping the server process.

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunInfo {
    pub pid: u32,
    pub created: u64,
    pub exe: PathBuf,
    pub port: u16,
    /// The map that is played (see [`note_map`]).
    pub map: String,
    pub log: PathBuf,
    /// Password of the remote console. Empty: started by an older version.
    #[serde(default)]
    pub console_password: String,
    /// It tells BOIII's server list about itself. Older versions always did.
    #[serde(default = "yes")]
    pub announced: bool,
    /// What it knows about who may open the mod menu, as in its config. Empty:
    /// it has none, or an older version started it, whose script would not listen.
    #[serde(default)]
    pub menu: Vec<String>,
    /// What of it takes changes over without a restart.
    #[serde(default)]
    pub listens: live::Listens,
    /// The round of the saved game it goes on from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
    /// It was started because the one before it crashed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mended: Option<Mended>,
    /// It goes on for one that crashed, or whose game was over: when the first
    /// of them was started, like `created`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<u64>,
}

impl RunInfo {
    /// When the server came up, in seconds since 1970, whatever crashes there
    /// have been since.
    pub fn came_up(&self) -> u64 {
        proc::since_1970(self.since.unwrap_or(self.created))
    }

    /// The same start of the server, whatever was noted since.
    pub(super) fn is(&self, other: &RunInfo) -> bool {
        (self.pid, self.created) == (other.pid, other.created)
    }
}

fn yes() -> bool {
    true
}

/// A server that had crashed runs again, but its players have been dropped.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Mended {
    /// It was still there, and did not answer any more.
    pub frozen: bool,
    /// When it was started again, in seconds since 1970.
    pub at: u64,
    /// How often that has happened since somebody last read about it.
    pub times: u32,
    /// The round its players go on from. None: they begin a new game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub round: Option<u32>,
}

impl Mended {
    pub fn explain(&self) -> String {
        let what = if self.frozen { "did not answer any more" } else { "stopped unexpectedly" };
        let at = autopilot::moment(self.at);
        let then = match self.round {
            Some(round) => format!("Its players have to join again, and go on from round {round}."),
            None => "Its players have to join again, for a new game.".into(),
        };
        match self.times {
            0 | 1 => format!("The server {what} and was started again {at}. {then}"),
            times => format!(
                "The server crashed {times} times and was started again each time, last {at}. {then} If that \
                 goes on, try it without the script mods, or with another map."
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stopped,
    /// Process is running but does not answer queries yet (loading the map).
    Starting,
    Running,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Stopped => "stopped",
            State::Starting => "starting",
            State::Running => "running",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Status {
    pub state: State,
    pub pid: Option<u32>,
    pub port: u16,
    /// Started by this tool (false: a server from the same folder started some other way).
    pub managed: bool,
    pub info: BTreeMap<String, String>,
    pub log: Option<PathBuf>,
    /// The mistake in a script, the crash or the error of the game that ended the map.
    /// Nobody can join until the server starts again.
    pub stopped_by: Option<Culprit>,
    /// While no map is up, and when the server is gone without having been
    /// stopped: what BOIII finds wrong with the set-up.
    pub warnings: Vec<String>,
}

/// How a map ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    /// A mistake in a script.
    Mistake,
    /// The game crashed while the script ran. That need not be its fault.
    Crash,
    /// The game gave up by itself. `files`: one of its files is missing or
    /// damaged. Otherwise the map and the scripts are too much for it.
    GameError { files: bool },
}

/// What ended the map, and the part that brings the script it happened in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Culprit {
    /// Without a known script, the file is empty.
    pub error: ScriptError,
    /// None for a script of the game, or one put there by hand.
    pub part: Option<Part>,
    pub how: How,
    /// BOIII's own report of the crash.
    pub report: Option<PathBuf>,
}

impl Culprit {
    pub fn new(env: &Env, error: ScriptError) -> Culprit {
        let script_mod = script_mods::owner(&env.server_dir, &error.file).map(Part::ScriptMod);
        let part = script_mod.or_else(|| Part::of_own_script(&error.file));
        Culprit { error, part, how: How::Mistake, report: None }
    }

    fn of_crash(env: &Env, crash: GameCrash) -> Culprit {
        let file = crash.script.unwrap_or_default();
        let error = ScriptError { file, line: 0, text: crash.what, stops: true };
        Culprit { how: How::Crash, report: crash.report, ..Culprit::new(env, error) }
    }

    fn of_game_error(env: &Env, GameError { what, files }: GameError) -> Culprit {
        let error = ScriptError { file: String::new(), line: 0, text: what, stops: true };
        Culprit { how: How::GameError { files }, ..Culprit::new(env, error) }
    }

    /// Nobody knows which script it was, so any of the extras can be the
    /// reason, or none.
    pub fn can_be_any(&self) -> bool {
        self.part.is_none() && self.can_repeat_without_the_part()
    }

    /// Also without the part that was named, if there is one.
    pub(super) fn can_repeat_without_the_part(&self) -> bool {
        matches!(self.how, How::Crash | How::GameError { files: false })
    }

    /// What happened, as a sentence.
    pub fn explain(&self) -> String {
        let what = self.error.describe();
        match (self.how, self.error.file.is_empty()) {
            (How::Mistake, _) => format!("A mistake in {} ended the map: {what}", self.whose()),
            (How::Crash, true) => format!("The server crashed: {what}"),
            (How::Crash, false) => format!("The server crashed while {} was running: {what}", self.whose()),
            (How::GameError { .. }, _) => format!("The game ended the map: {what}"),
        }
    }

    /// What the server can go without, so that this does not happen again.
    /// Without a name for the crash, it could be any of the extras.
    /// `out` is left out already.
    pub fn way_out(&self, out: &[LeftOut], settings: &Settings) -> Vec<Part> {
        match &self.part {
            Some(part) => Some(part.clone()).filter(|part| part.wanted(settings)).into_iter().collect(),
            None if self.can_be_any() => left_out::in_use(out, settings),
            None => Vec::new(),
        }
    }

    /// Why that is left out then.
    pub fn cause(&self) -> Cause {
        match (self.how, &self.part) {
            (How::Mistake, _) => Cause::Mistake,
            (_, Some(_)) => Cause::Crash,
            (_, None) => Cause::Suspicion,
        }
    }

    /// `the script mod "Big heads"`
    pub fn whose(&self) -> String {
        match &self.part {
            Some(part @ Part::ScriptMod(_)) => part.name(),
            Some(own) => format!("this program's script for {} (please report it)", own.name()),
            None if self.error.file.contains("/servermaker_") => {
                "a script of this program (please report it)".into()
            }
            None if self.error.file.contains("custom_scripts/") => "a script in the server folder".into(),
            None => "a script of the game or of the map".into(),
        }
    }
}

/// A map that takes longer than this to load may never come up.
pub const LONG_LOADING: Duration = Duration::from_secs(3 * 60);

impl Status {
    /// Why there may never be a map, although no error has ended it. `waited`:
    /// how long it has been loading.
    pub fn trouble(&self, waited: Duration) -> Option<String> {
        if self.state != State::Starting || self.stopped_by.is_some() {
            return None;
        }
        let long = (waited >= LONG_LOADING)
            .then(|| format!("The map is not loaded after {} minutes.", waited.as_secs() / 60));
        match (long, self.boiii_warns()) {
            (Some(long), None) => Some(format!(
                "{long} A large Workshop map can need that on a slow PC. If nothing changes: restart the \
                 server, repair the files, or try another map."
            )),
            (Some(long), Some(warns)) => Some(format!("{long} {warns}")),
            (None, warns) => warns,
        }
    }

    /// That the server is gone although nobody stopped it, when no error says
    /// why. `loading`: no map had come up yet.
    pub fn closed(&self, loading: bool) -> Option<String> {
        if self.state != State::Stopped || self.stopped_by.is_some() || self.log.is_none() {
            return None;
        }
        let when = if loading { " while it was loading the map" } else { "" };
        let why = self.boiii_warns().unwrap_or_else(|| "Its log has the last lines.".into());
        Some(format!("The server closed by itself{when}. {why}"))
    }

    fn boiii_warns(&self) -> Option<String> {
        let first = self.warnings.first()?;
        let more = match self.warnings.len() - 1 {
            0 => String::new(),
            n => format!(" ({n} more in the log.)"),
        };
        Some(format!("BOIII warns: {first}{more}"))
    }

    pub fn summary(&self) -> String {
        if let Some(culprit) = &self.stopped_by {
            let state = if culprit.how == How::Crash { "CRASHED" } else { "NO MAP" };
            return format!("Server: {state}, nobody can join. {}", culprit.explain());
        }
        match self.state {
            State::Stopped => "Server: stopped".to_string(),
            State::Starting => format!(
                "Server: starting on UDP port {} (process {}), loading the map...",
                self.port,
                self.pid.unwrap_or(0)
            ),
            State::Running => {
                let g = |k: &str| self.info.get(k).cloned().unwrap_or_else(|| "?".into());
                format!(
                    "Server: RUNNING on UDP port {} (process {}) - map {}, players {}/{}",
                    self.port,
                    self.pid.unwrap_or(0),
                    g("mapname"),
                    g("clients"),
                    g("sv_maxclients")
                )
            }
        }
    }
}

/// Exact command line of the server (everything after the program name).
pub fn launch_arguments(settings: &Settings, sel: &Selection) -> String {
    // A server also where the game itself is in the folder; no window, and no
    // window for its console.
    let mut switches = String::from("-dedicated -headless -noconsole");
    if settings.tunnel_address().is_some() {
        // All players come from the address of the tunnel, and BOIII takes no
        // more than five of an address in ten seconds.
        switches += " -noratelimit";
    }
    if sel.all_maps().any(|map| map.kind == content::Kind::WorkshopMap) {
        // Some maps repeat every change on the screen without end. Players who
        // are still loading cannot take that, and are thrown out.
        switches += " -mitigatepacketspam";
    }
    let (fs_game, port) = (sel.fs_game(), settings.port);
    format!("{switches} +set fs_game \"{fs_game}\" +set net_port \"{port}\" +set logfile 2 +exec {CFG_NAME}")
}

/// What the last start noted down. [`stop`] removes it; a crash does not.
pub fn load_run(env: &Env) -> Option<RunInfo> {
    let run: RunInfo = serde_json::from_slice(&fsutil::read(&env.run_file()).ok()?).ok()?;
    // The game may have taken the port while the server was still starting.
    let port = server_log::bound_port(&run.log).unwrap_or(run.port);
    Some(RunInfo { port, ..run })
}

/// Only for whoever has its turn ([`one_at_a_time`]): written a moment after
/// a stop, it would make the server look crashed.
pub(super) fn save_run(env: &Env, run: &RunInfo) -> Result<()> {
    fsutil::write_whole(&env.run_file(), &serde_json::to_string_pretty(run)?)
}

/// Notes who may open the mod menu now. In the config, too: see [`note_announced`].
pub(crate) fn note_menu(env: &Env, told: &[String], wanted: &[String]) -> Result<()> {
    let _one = one_at_a_time(env);
    if let Some(run) = load_run(env).filter(|run| run.menu == told) {
        save_run(env, &RunInfo { menu: wanted.to_vec(), ..run })?;
        let path = env.cfg_path();
        let config = io_ctx(fs::read_to_string(&path), "read", &path)?;
        let config = config.replacen(&told.join("\n"), &wanted.join("\n"), 1);
        io_ctx(fs::write(&path, config), "write", &path)?;
    }
    Ok(())
}

/// The user has read that the server had crashed.
pub fn mended_is_read(env: &Env) -> Result<()> {
    let _one = one_at_a_time(env);
    match load_run(env).filter(|run| run.mended.is_some()) {
        Some(run) => save_run(env, &RunInfo { mended: None, ..run }),
        None => Ok(()),
    }
}

/// Notes what the running server was told about BOIII's server list, also in
/// its config: after an update of itself, BOIII reads that again.
pub(crate) fn note_announced(env: &Env, announced: bool) -> Result<()> {
    let _one = one_at_a_time(env);
    if let Some(run) = load_run(env).filter(|run| run.announced != announced) {
        save_run(env, &RunInfo { announced, ..run })?;
        let path = env.cfg_path();
        let config = io_ctx(fs::read_to_string(&path), "read", &path)?;
        let config = config.replacen(&announced_line(!announced), &announced_line(announced), 1);
        io_ctx(fs::write(&path, config), "write", &path)?;
    }
    Ok(())
}

pub(super) fn managed_process(run: &RunInfo) -> Option<proc::ProcInfo> {
    // Not by its path: while BOIII updates itself, that is another one.
    let same = proc::info(run.pid).filter(|p| p.created == run.created);
    // Afterwards it goes on as a new process, with the same arguments.
    same.or_else(|| proc::started_by(run.pid, run.created, &run.exe))
}

/// Name of the running program while BOIII puts a new one in its place.
pub(super) fn outdated_exe(env: &Env) -> PathBuf {
    env.client_exe().with_extension("exe.old")
}

/// Puts BOIII's program back that was stopped in the middle of an update of
/// itself: until the new one is there, it only exists under another name.
pub(super) fn end_broken_update(env: &Env, log: &dyn Fn(&str)) {
    let (exe, outdated) = (env.client_exe(), outdated_exe(env));
    if !exe.exists() && outdated.is_file() && processes(env).is_empty() && fs::rename(&outdated, &exe).is_ok()
    {
        log("BOIII was stopped while it updated itself: using the version before.");
    }
}

/// Every running server of this server folder, however it was started.
fn processes(env: &Env) -> Vec<proc::ProcInfo> {
    let (exe, outdated) = (env.client_exe(), outdated_exe(env));
    let running = proc::pids_by_name(CLIENT_EXE).into_iter().filter_map(proc::info);
    running.filter(|p| proc::same_file(&p.exe, &exe) || proc::same_file(&p.exe, &outdated)).collect()
}

pub(super) fn started_file(env: &Env) -> PathBuf {
    env.data_dir.join("started-with.json")
}

/// The settings the last start used, as far as a server reads them.
pub fn started_with(env: &Env) -> Option<Settings> {
    let path = started_file(env);
    path.is_file().then(|| fsutil::load_json(&path))
}

/// The remote console of the running server.
pub fn console(env: &Env) -> Result<Rcon> {
    let run = load_run(env).filter(|run| managed_process(run).is_some());
    let run =
        run.ok_or_else(|| Error::other("The server is not running, or was not started by this program."))?;
    if run.console_password.is_empty() {
        return Err(Error::other("The server was started by an older version. Restart it once."));
    }
    Ok(Rcon::new(run.port, run.console_password))
}

/// Asks the server of this PC on this port. The game answers the same
/// question, and says that it is no server.
pub(super) fn ask(port: u16, patience: Duration) -> Option<BTreeMap<String, String>> {
    let info = net::query(Ipv4Addr::LOCALHOST.into(), port, patience)?;
    info.get("dedicated").is_none_or(|yes| yes != "0").then_some(info)
}

/// Whether the server is running, and on which port.
pub fn status(env: &Env) -> Status {
    let run = load_run(env);
    let (pid, managed) = match run.as_ref().and_then(managed_process) {
        Some(p) => (Some(p.pid), true),
        None => (processes(env).first().map(|p| p.pid), false),
    };
    let port = run.as_ref().map(|r| r.port).unwrap_or(env.settings.port);
    let log = run.as_ref().map(|r| r.log.clone());
    let answer = pid.and_then(|_| ask(port, Duration::from_millis(700)));
    if let Some(info) = answer.filter(map_is_up) {
        return Status {
            state: State::Running,
            pid,
            port,
            managed,
            info,
            log,
            stopped_by: None,
            warnings: Vec::new(),
        };
    }
    let mistake = log.as_deref().and_then(script_errors::what_stopped_the_map);
    let crash = || Some(Culprit::of_crash(env, game_crash::find(log.as_deref()?, pid.is_none())?));
    let game_error = || Some(Culprit::of_game_error(env, game_error::find(log.as_deref()?, pid.is_none())?));
    let stopped_by = mistake.map(|error| Culprit::new(env, error)).or_else(crash).or_else(game_error);
    let (state, port) = match pid {
        Some(_) => (State::Starting, port),
        None => (State::Stopped, env.settings.port),
    };
    let warnings = match &log {
        // There is no log of a server that was stopped on purpose.
        Some(log) => server_log::setup_warnings(log),
        None => Vec::new(),
    };
    Status { state, pid, port, managed, info: BTreeMap::new(), log, stopped_by, warnings }
}

/// Whether players can join. The server answers a little before the first map
/// is loaded, and goes on answering after an error has ended a map.
pub(super) fn map_is_up(info: &BTreeMap<String, String>) -> bool {
    let is = |key: &str, value: &str| info.get(key).is_some_and(|v| v == value);
    // The place behind the menus counts as a map.
    let map = info.get("mapname").is_some_and(|map| !map.is_empty() && map != "core_frontend");
    let empty = info.get("clients").is_none_or(|n| n == "0");
    // Only a server that says so has none: older ones may not know the word.
    map && !(is("sv_running", "0") && empty)
}

/// Server output logs kept in the logs folder; older ones are deleted at a start.
pub const KEEP_SERVER_LOGS: usize = 30;

/// Deletes all but the newest `keep` server logs (`server-<seconds>.log`).
/// Nothing else in the folder is touched.
pub(super) fn prune_server_logs(dir: &Path, keep: usize) {
    let logs = crate::server_log::all(dir);
    let excess = logs.len().saturating_sub(keep);
    for (_, path) in logs.into_iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}

/// BOIII begins a new file for its plugins at every start of a server.
fn remove_plugin_logs(server_dir: &Path) {
    for entry in fs::read_dir(server_dir.join("boiii_players")).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_lowercase();
        if name.starts_with("plugins-server-") && name.ends_with(".log") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Size from which a log is shortened.
pub(super) const BIG_LOG: u64 = 50 * 1024 * 1024;

/// The game adds to its own logs for ever. Large ones are put aside while the
/// server is down; the one put aside before is deleted.
pub(super) fn put_big_logs_aside(env: &Env, big: u64) {
    if env.settings.scoreboard {
        let _ = crate::scores::import(&env.server_dir, &env.data_dir);
    }
    let folder = crate::scores::log_file(&env.server_dir);
    let entries = folder.parent().and_then(|f| fs::read_dir(f).ok());
    for path in entries.into_iter().flatten().flatten().map(|e| e.path()) {
        let is_log = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("log"));
        if is_log && fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() > big) {
            let _ = fs::rename(&path, path.with_extension("log.old"));
        }
    }
}

/// The last lines of a text file.
pub fn log_tail(path: &Path, lines: usize) -> String {
    let text = fsutil::read_end(path, 1024 * 1024).unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    all[all.len().saturating_sub(lines)..].join("\r\n")
}

/// Starting and stopping never overlap, also not between a window and `bsm`.
/// A stop during a start waits for it, so no server is left running that was
/// just stopped.
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

pub(super) fn one_at_a_time(env: &Env) -> fsutil::Alone {
    fsutil::one_at_a_time(&ONE_AT_A_TIME, &env.data_dir.join("server.lock"))
}

/// Starts the server and returns once the process is up. The map then takes
/// a while to load; poll [`status`] until it reports `Running`.
pub fn start(env: &Env, log: &dyn Fn(&str)) -> Result<RunInfo> {
    let _one = one_at_a_time(env);
    let now = status(env);
    if now.state == State::Stopped || now.stopped_by.is_some() {
        begin_with_the_first(env);
    }
    start_now(env, log)
}

/// Starts the server again after a crash, or when it is still there but frozen.
/// `run` is the one found in that state: returns false, and does nothing, if
/// somebody stopped or started a server in the meantime.
///
/// With autosave on, the players go on from the last round the crashed game
/// saved. Not when this is tried `again`: that may be what crashes it. Then
/// the next map of a rotation gets its turn too.
pub fn restart_crashed(env: &Env, run: &RunInfo, again: bool, log: &dyn Fn(&str)) -> Result<bool> {
    let _one = one_at_a_time(env);
    if !load_run(env).is_some_and(|now| now.is(run)) || status(env).state == State::Running {
        return Ok(false);
    }
    restart_now(env, run, again, log)
}

/// Notes that the server which runs now took the place of the one that had
/// crashed, or was `frozen`.
pub(crate) fn note_mended(env: &Env, crashed: &RunInfo, frozen: bool) -> Result<()> {
    let _one = one_at_a_time(env);
    match load_run(env).filter(|run| !run.is(crashed)) {
        Some(run) => {
            let times = crashed.mended.map_or(0, |mended| mended.times).saturating_add(1);
            let mended = Some(Mended { frozen, at: autopilot::now(), times, round: run.round });
            save_run(env, &RunInfo { mended, ..run })
        }
        None => Ok(()),
    }
}

/// Notes that the server which runs now goes on for the one `before`: it
/// closes when that one would have. Without the note it only stays open.
pub(super) fn goes_on_for(env: &Env, before: &RunInfo) {
    if let Some(run) = load_run(env).filter(|run| !run.is(before)) {
        let since = Some(before.since.unwrap_or(before.created));
        let _ = save_run(env, &RunInfo { since, ..run });
    }
}

/// Notes that the server has gone to another map, by its rotation or a vote.
pub(crate) fn note_map(env: &Env, map: &str) -> Result<()> {
    if !valid_map(map) {
        return Ok(()); // It would be tried again and again.
    }
    let _one = one_at_a_time(env);
    match load_run(env).filter(|run| run.map != map) {
        Some(run) => save_run(env, &RunInfo { map: map.into(), ..run }),
        None => Ok(()),
    }
}

/// The map to begin with after a crash on `map`: the same one, or when this is
/// tried `again`, the one after it in the rotation. None: what the settings
/// say, because it was changed there since the start.
pub(super) fn map_after_crash(map: &str, again: bool, now: &Settings, started: &Settings) -> Option<String> {
    let maps = now.at_start().play_list();
    if !now.continue_save.is_empty() || maps != started.at_start().play_list() {
        return None;
    }
    if !again {
        return Some(map.into());
    }
    let at = maps.iter().position(|m| m == map)?;
    Some(maps[(at + 1) % maps.len()].clone())
}

/// For when a mistake in a script or a crash ended the map, as seen in
/// `status`: starts the server again without the part that brings this script.
/// Returns false, and does nothing, if there is no such part or if it is left
/// out already.
pub fn restart_without_culprit(env: &Env, status: &Status, log: &dyn Fn(&str)) -> Result<bool> {
    let Some(culprit) = &status.stopped_by else { return Ok(false) };
    let _one = one_at_a_time(env);
    let Some(run) = load_run(env).filter(|run| Some(&run.log) == status.log.as_ref()) else {
        return Ok(true); // Somebody else was faster, or has stopped it.
    };
    let Some(part) = &culprit.part else { return Ok(false) };
    if !left_out::add(&env.data_dir, part, &culprit.error.describe(), culprit.cause())? {
        return Ok(false);
    }
    let what = if culprit.how == How::Crash { "The server crashed" } else { "A mistake ended the map" };
    log(&format!("--- {what}: starting again without {} ---", part.name()));
    restart_now(env, &run, false, log)
}

/// For a server that keeps crashing or freezing when nobody knows why: starts it
/// again without anything that brings scripts. Returns false, and does
/// nothing, if there is nothing left to go without.
pub fn restart_without_extras(env: &Env, status: &Status, log: &dyn Fn(&str)) -> Result<bool> {
    let _one = one_at_a_time(env);
    let Some(run) = load_run(env).filter(|run| Some(&run.log) == status.log.as_ref()) else {
        return Ok(true); // Somebody else was faster, or has stopped it.
    };
    let parts = left_out::in_use(&left_out::list(&env.data_dir, &env.settings), &env.settings);
    if parts.is_empty() {
        return Ok(false);
    }
    let why = match &status.stopped_by {
        Some(culprit) => culprit.error.describe(),
        None if status.state == State::Stopped => "it ended without a word".into(),
        None => "it stopped answering".into(),
    };
    for part in &parts {
        left_out::add(&env.data_dir, part, &why, Cause::Suspicion)?;
    }
    log(&format!("--- The server does not stay up: trying it without {} ---", left_out::names(&parts)));
    restart_now(env, &run, false, log)
}

/// After [`restart_without_extras`], when it crashes all the same: the next
/// start uses them again.
pub fn extras_are_innocent(env: &Env, log: &dyn Fn(&str)) {
    if left_out::clear_of_suspicion(&env.data_dir).unwrap_or(false) {
        log("It does not stay up without the extras either, so they are not the reason, and the next start uses them again. Try another map, or \"Repair files\".");
    }
}

/// Then no saved game can be loaded either.
pub(super) fn menu_is_out(env: &Env) -> bool {
    config::is_out(&left_out::list(&env.data_dir, &env.settings), &Part::Menu)
}

fn restart_now(env: &Env, run: &RunInfo, again: bool, log: &dyn Fn(&str)) -> Result<bool> {
    if let Some(old) = managed_process(run) {
        if !proc::terminate(old.pid) {
            return Err(Error::Other(format!("The old server (process {}) could not be ended.", old.pid)));
        }
        log(&format!("Ended the old server process {}.", old.pid));
    }
    let rotation = tool_rotation(env)?;
    if let Some(maps) = &rotation {
        find_place(env, maps, &run.map, again, log);
        if again {
            log("Going on with the next map of the rotation.");
            start_next_map(env, maps.len(), log)?;
            goes_on_for(env, run);
            return Ok(true);
        }
    }
    let mut env = env.clone();
    env.first_map =
        started_with(&env).and_then(|started| map_after_crash(&run.map, again, &env.settings, &started));
    if !again && env.settings.continue_save.is_empty() && !menu_is_out(&env) {
        let map = match &rotation {
            Some(maps) => maps.get(rotation_index(&env) % maps.len()).cloned(),
            None => env.first_map.clone().or_else(|| env.settings.at_start().play_list().into_iter().next()),
        };
        if let Some(save) = autosave_of_this_game(&env, &map.unwrap_or_default()) {
            env.settings.continue_save = save.slot;
        }
    }
    start_now(&env, log)?;
    goes_on_for(&env, run);
    Ok(true)
}

/// How long a new server is watched before others look after it.
const FIRST_SECONDS: Duration = Duration::from_secs(10);
/// How long BOIII may take to fetch a new version of itself (8 MB).
const UPDATE_TIME: Duration = Duration::from_secs(300);

/// How long a server that has just ended may keep its port.
const LEAVING: Duration = Duration::from_secs(2);

/// Uses the next free port when another program (often the game) has the
/// chosen one, and remembers it. What leads to one port only, a tunnel or a
/// router set up by hand, would be cut off by that: then it says what to do.
pub(super) fn use_free_port(env: &Env, log: &dyn Fn(&str)) -> Result<Env> {
    let mut env = env.clone();
    let wanted = env.settings.port;
    let deadline = Instant::now() + LEAVING;
    while !net::port_free(wanted) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    let anothers = servers::whose_port(&env.data_dir, wanted);
    if net::port_free(wanted) {
        if let Some(other) = anothers {
            log(&format!(
                "Port {wanted} is the one of {other}, too. If both are to run, give one of them another port: \
                 whoever starts second has to move, and its invite changes."
            ));
        }
        return Ok(env);
    }
    let user = net::port_user(wanted);
    let user = anothers.filter(|_| user.as_ref().is_none_or(|program| program == CLIENT_EXE)).or(user);
    let by = user.map(|user| format!(" by {user}")).unwrap_or_default();
    let taken = format!("UDP port {wanted} is already in use on this PC{by}");
    if let Some(what) = env.settings.leads_to_the_port() {
        return Err(Error::Other(format!(
            "{taken}, and {what} leads to this port. Close that program, then start the server. The game can be \
             opened after that: it takes another port."
        )));
    }
    let free = net::next_free_port(wanted.saturating_add(1), &servers::ports_of_others(&env.data_dir))
        .ok_or_else(|| Error::Other(format!("{taken}, and no other port is free.")))?;
    log(&format!("{taken}: the server uses {free} from now on. It is in the invite."));
    env.settings.port = free;
    let mut saved = Settings::load(&env.data_dir);
    saved.port = free;
    saved.save(&env.data_dir)?;
    Ok(env)
}

pub(super) fn start_now(env: &Env, log: &dyn Fn(&str)) -> Result<RunInfo> {
    let current = status(env);
    if current.stopped_by.is_some() && current.state != State::Stopped {
        // Nobody can be on it: a mistake in a script has ended the map.
        stop_now(env, log)?;
    } else if current.state != State::Stopped {
        return Err(Error::Other(format!(
            "The server is already running (process {}). Stop it first.",
            current.pid.unwrap_or(0)
        )));
    }
    let _turn = servers::turn_to_start(&env.data_dir, log);
    end_broken_update(env, log);
    if client_is_gone(env) {
        return Err(antivirus::gone(&env.client_exe()));
    }
    if !env.has_server_files() || !env.client_exe().is_file() {
        files_at_hand(env)?;
        return Err(Error::NeedFiles(Step::Setup));
    }
    note_client(env);
    let env = &use_free_port(env, log)?;
    if let Some(little) = servers::too_little_memory(env) {
        log(&little);
    }
    // Map, mod and menu options may have changed since setup.
    let sel = prepare_content(env, log)?;
    // A damaged map file makes the server sit at "loading" for ever; say so instead.
    let damaged = damaged_files(env, Some(&map_file(env, &sel)));
    if !damaged.is_empty() {
        return Err(damaged_error(&damaged));
    }
    install_scripts(env, log)?;
    if let Some(script) = script_mods::unreadable(env).first() {
        return Err(Error::Other(format!(
            "BOIII cannot read all letters in the name of this script, and would end at the start:\r\n{}\r\nGive \
             it a name with plain letters (a to z), then start the server again.",
            script.display()
        )));
    }
    let announced = crate::public::is_announced(env);
    // An event may begin in the meantime: then the server hears of it.
    let started_with = env.settings.at_start();
    let console_password = write_config(env, &sel, log)?;
    let port = env.settings.port;
    // Without them it only says so and ends.
    fetch_boiii_files(env, log)?;
    io_ctx(fs::create_dir_all(env.logs_dir()), "create", &env.logs_dir())?;
    // Room for the new log: the newest ones stay for looking back.
    prune_server_logs(&env.logs_dir(), KEEP_SERVER_LOGS - 1);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let log_path = env.logs_dir().join(format!("server-{stamp}.log"));
    let exe = env.client_exe();

    put_big_logs_aside(env, BIG_LOG);
    remove_plugin_logs(&env.server_dir);
    crate::game_crash::remove_old_reports(log);
    // Games already in the log are over; only new ones change the rotation's map.
    remember_last_game(env)?;
    let _ = vote::take_answer(env);
    same_game_again(env);
    let arguments = launch_arguments(&env.settings, &sel);
    log(&format!("Starting: \"{}\" {arguments}", exe.display()));
    let start = || output::start_server(env, &exe, &arguments, &log_path, log);
    let mut server = start()?;

    // Watch the first seconds, and longer while BOIII updates itself. After that
    // the process we started exits and a new one goes on. It would have a
    // console window of its own, so it is started once more from here.
    let began = Instant::now();
    let (mut updating, mut updated, mut last_news) = (false, false, began);
    while last_news.elapsed() < FIRST_SECONDS && began.elapsed() < UPDATE_TIME {
        std::thread::sleep(Duration::from_millis(500));
        // It has another name until the new version is there.
        let no_program = !exe.is_file();
        if no_program {
            if !updating {
                log("BOIII is updating itself. This can take a few minutes.");
            }
            (updating, last_news) = (true, Instant::now());
        }
        if !server.has_ended() {
            if !no_program && ask(port, Duration::from_millis(200)).is_some() {
                break;
            }
            continue;
        }
        let replacements = processes(env);
        if let (Some(next), true) = (replacements.first(), updated) {
            // Once more from here did not help: then that one it is.
            server = output::Started::new(next.pid, None);
            break;
        }
        if replacements.is_empty() {
            if client_is_gone(env) {
                return Err(antivirus::gone(&exe));
            }
            let error = server.last_words();
            let error = error.map(|code| format!(" Windows error 0x{code:08X}.")).unwrap_or_default();
            let tail = log_tail(&log_path, 15);
            let why = game_error::find(&log_path, true).map(|e| format!(" {}", e.what)).unwrap_or_default();
            return Err(Error::Other(format!(
                "boiii.exe exited right after starting.{why}{error}{}\r\nFull log: {}",
                if tail.is_empty() { String::new() } else { format!("\r\nLast output:\r\n{tail}") },
                log_path.display()
            )));
        }
        log("BOIII has updated itself: starting the new version.");
        for p in replacements {
            proc::terminate(p.pid);
        }
        server = start()?;
        (updated, last_news) = (true, Instant::now());
    }
    let pid = server.pid;

    let info = proc::info(pid)
        .ok_or_else(|| Error::Other("The server process disappeared right after starting.".into()))?;
    if env.settings.server_first {
        // Who looks after it does the same, for a change or a new process.
        proc::go_first(pid, true);
    }
    let listens = live::Listens::at_start(env);
    let run = RunInfo {
        pid,
        created: info.created,
        exe: exe.clone(),
        port,
        map: sel.map.name.clone(),
        log: log_path,
        console_password,
        announced,
        menu: if listens.menu || listens.rules {
            crate::trusted::config_lines(&env.settings)?
        } else {
            Vec::new()
        },
        listens,
        round: saved_round(env),
        mended: None,
        since: None,
    };
    save_run(env, &run)?;
    let run = load_run(env).unwrap_or(run);
    let port = run.port;
    // Only for the hint that a change waits for a restart.
    let _ = fsutil::write_whole(&started_file(env), &serde_json::to_string_pretty(&started_with)?);
    log(&format!("Server process {pid} started on UDP port {port}. Loading the map can take a minute."));
    if !env.settings.continue_save.is_empty() && menu_is_out(env) {
        log("The saved game is not loaded: that takes the mod menu's script, which is left out.");
    } else if !env.settings.continue_save.is_empty() {
        let slot = crate::saves::slot_name(&env.settings.continue_save);
        log(&format!("Continuing from the saved game \"{slot}\" once the first player is in."));
        let mut saved = Settings::load(&env.data_dir);
        saved.continue_save.clear();
        let _ = saved.save(&env.data_dir);
    }
    Ok(run)
}

/// How long a big map may take on a slow PC.
pub const LOADING_TIME: Duration = Duration::from_secs(120);

/// Polls until the map is up, the process dies, a mistake in a script ends the
/// map, or time runs out.
pub fn wait_until_running(env: &Env, timeout: Duration) -> Status {
    let deadline = Instant::now() + timeout;
    loop {
        let st = status(env);
        if st.state != State::Starting || st.stopped_by.is_some() || Instant::now() >= deadline {
            return st;
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

/// The same for when nobody may be at the PC: what ends the map is left out,
/// and the server starts again without it. If that is no way out, the status
/// says what ended the map.
pub fn wait_and_mend(env: &Env, timeout: Duration, log: &dyn Fn(&str)) -> Result<Status> {
    let mut without_extras = false;
    loop {
        let status = wait_until_running(env, timeout);
        if restart_without_culprit(env, &status, log)? {
            continue;
        }
        // Gone without a word, or a crash that names nobody.
        let crashed = match &status.stopped_by {
            Some(culprit) => culprit.can_repeat_without_the_part(),
            None => status.state == State::Stopped && load_run(env).is_some(),
        };
        if crashed && without_extras {
            extras_are_innocent(env, log);
        } else if crashed && restart_without_extras(env, &status, log)? {
            without_extras = true;
            continue;
        }
        return Ok(status);
    }
}

/// Stops the server and starts it again. If it does not start, whoever looks
/// after it tries again, as after a crash.
pub fn restart(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    let _one = one_at_a_time(env);
    let before = load_run(env);
    stop_now(env, log)?;
    begin_with_the_first(env);
    let started = start_now(env, log);
    if let (Err(_), Some(before)) = (&started, &before) {
        save_run(env, before)?;
    }
    started.map(drop)
}

/// Stops the server. Only processes started from this server folder's
/// `boiii.exe` are touched. Returns how many were stopped.
pub fn stop(env: &Env, log: &dyn Fn(&str)) -> Result<u32> {
    let _one = one_at_a_time(env);
    begin_with_the_first(env);
    stop_now(env, log)
}

/// After a restart of Windows: the server that ran before is gone, and is not
/// to be started again.
pub(crate) fn forget(env: &Env) {
    let _one = one_at_a_time(env);
    if load_run(env).is_some_and(|run| managed_process(&run).is_none()) {
        let _ = fs::remove_file(env.run_file());
    }
}

pub(super) fn stop_now(env: &Env, log: &dyn Fn(&str)) -> Result<u32> {
    let mut pids: Vec<u32> = Vec::new();
    if let Some(p) = load_run(env).as_ref().and_then(managed_process) {
        pids.push(p.pid);
    }
    for p in processes(env) {
        if !pids.contains(&p.pid) {
            pids.push(p.pid);
        }
    }
    let mut stopped = 0;
    for pid in &pids {
        if proc::terminate(*pid) {
            stopped += 1;
            log(&format!("Stopped server process {pid}."));
        } else {
            log(&format!("Could not stop process {pid}."));
        }
    }
    let _ = fs::remove_file(env.run_file());
    if pids.is_empty() {
        log("The server was not running.");
    } else if stopped as usize != pids.len() {
        return Err(Error::Other("Not every server process could be stopped.".into()));
    }
    Ok(stopped)
}

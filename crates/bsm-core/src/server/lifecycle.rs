//! Starting, watching and stopping the server process.

use super::*;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RunInfo {
    pub pid: u32,
    pub created: u64,
    pub exe: PathBuf,
    pub port: u16,
    pub map: String,
    pub log: PathBuf,
    /// Password of the remote console. Empty: started by an older version.
    #[serde(default)]
    pub console_password: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Stopped,
    /// Process is running but does not answer queries yet (loading the map).
    Starting,
    Running,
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
    /// The mistake in a script that ended the map. Nobody can join until the
    /// server starts again.
    pub stopped_by: Option<Culprit>,
}

/// A mistake in a script, and the part that brings this script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Culprit {
    pub error: ScriptError,
    /// None for a script of the game, or one put there by hand.
    pub part: Option<Part>,
}

impl Culprit {
    pub fn new(env: &Env, error: ScriptError) -> Culprit {
        let script_mod = script_mods::owner(&env.server_dir, &error.file).map(Part::ScriptMod);
        let part = script_mod.or_else(|| Part::of_own_script(&error.file));
        Culprit { error, part }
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

impl Status {
    pub fn summary(&self) -> String {
        if let Some(culprit) = &self.stopped_by {
            let (whose, what) = (culprit.whose(), culprit.error.describe());
            return format!("Server: NO MAP, nobody can join. A mistake in {whose} ended it: {what}");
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
pub fn launch_arguments(port: u16, fs_game: &str) -> String {
    format!("-headless +set fs_game \"{fs_game}\" +set net_port \"{port}\" +set logfile 2 +exec {CFG_NAME}")
}

/// What the last start noted down. [`stop`] removes it; a crash does not.
pub fn load_run(env: &Env) -> Option<RunInfo> {
    serde_json::from_slice(&fsutil::read(&env.run_file()).ok()?).ok()
}

pub(super) fn save_run(env: &Env, run: &RunInfo) -> Result<()> {
    fsutil::write_whole(&env.run_file(), &serde_json::to_string_pretty(run)?)
}

pub(super) fn managed_process(run: &RunInfo) -> Option<proc::ProcInfo> {
    proc::info(run.pid).filter(|p| p.created == run.created && proc::same_file(&p.exe, &run.exe))
}

fn started_file(env: &Env) -> PathBuf {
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

/// Whether the server is running, and on which port.
pub fn status(env: &Env) -> Status {
    let run = load_run(env);
    let (pid, managed) = match run.as_ref().and_then(managed_process) {
        Some(p) => (Some(p.pid), true),
        None => (proc::running_from(&env.client_exe()).first().map(|p| p.pid), false),
    };
    let port = run.as_ref().map(|r| r.port).unwrap_or(env.settings.port);
    let log = run.as_ref().map(|r| r.log.clone());
    let answer = pid.and_then(|_| net::query(Ipv4Addr::LOCALHOST.into(), port, Duration::from_millis(700)));
    if let Some(info) = answer.filter(map_is_up) {
        return Status { state: State::Running, pid, port, managed, info, log, stopped_by: None };
    }
    let mistake = log.as_deref().and_then(script_errors::what_stopped_the_map);
    let stopped_by = mistake.map(|error| Culprit::new(env, error));
    let (state, port) = match pid {
        Some(_) => (State::Starting, port),
        None => (State::Stopped, env.settings.port),
    };
    Status { state, pid, port, managed, info: BTreeMap::new(), log, stopped_by }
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

pub(super) fn spawn_server(env: &Env, fs_game: &str, log_path: &Path) -> Result<std::process::Child> {
    let exe = env.client_exe();
    // For appending, so that the file can be shortened while the server runs.
    let out = fs::File::options().create(true).append(true).open(log_path);
    let out = io_ctx(out, "create", log_path)?;
    let err = io_ctx(out.try_clone(), "create", log_path)?;
    proc::keep_std_handles_private();
    let child = std::process::Command::new(&exe) // full path on purpose
        .raw_arg(launch_arguments(env.settings.port, fs_game))
        .current_dir(&env.server_dir)
        .stdin(std::process::Stdio::null())
        .stdout(out)
        .stderr(err)
        .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
        .spawn();
    io_ctx(child, "start", &exe)
}

/// Server output logs kept in the logs folder; older ones are deleted at a start.
pub const KEEP_SERVER_LOGS: usize = 30;

/// Deletes all but the newest `keep` server logs (`server-<seconds>.log`).
/// Nothing else in the folder is touched.
pub(super) fn prune_server_logs(dir: &Path, keep: usize) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    let mut logs: Vec<(u64, PathBuf)> = rd
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let stamp = name.strip_prefix("server-")?.strip_suffix(".log")?.parse().ok()?;
            Some((stamp, e.path()))
        })
        .collect();
    logs.sort();
    let excess = logs.len().saturating_sub(keep);
    for (_, path) in logs.into_iter().take(excess) {
        let _ = fs::remove_file(path);
    }
}

/// Size from which a log is shortened.
const BIG_LOG: u64 = 50 * 1024 * 1024;

/// Shortens the output log of a server that has been running for long.
pub fn keep_log_small(env: &Env) {
    let Some(run) = load_run(env) else { return };
    if fs::metadata(&run.log).is_ok_and(|m| m.len() > BIG_LOG) {
        let _ = fsutil::keep_end(&run.log, BIG_LOG / 10);
    }
}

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

/// Longer than a start takes. After that the other one hangs: go on without it.
const OTHERS_TURN: Duration = Duration::from_secs(60);

pub(super) struct Turn {
    _file: Option<fs::File>,
    _here: MutexGuard<'static, ()>,
}

pub(super) fn one_at_a_time(env: &Env) -> Turn {
    let here = ONE_AT_A_TIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let deadline = Instant::now() + OTHERS_TURN;
    let file = loop {
        match fsutil::open_alone(&env.data_dir.join("server.lock")) {
            Ok(file) => break Some(file),
            Err(e) if fsutil::in_use(&e) && Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(_) => break None,
        }
    };
    Turn { _file: file, _here: here }
}

/// Starts the server and returns once the process is up. The map then takes
/// a while to load; poll [`status`] until it reports `Running`.
pub fn start(env: &Env, log: &dyn Fn(&str)) -> Result<RunInfo> {
    let _one = one_at_a_time(env);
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
    if load_run(env).as_ref() != Some(run) || status(env).state == State::Running {
        return Ok(false);
    }
    restart_now(env, run, again, log)
}

/// For when a mistake in a script ended the map, as seen in `status`: starts
/// the server again without the part that brings this script. Returns false,
/// and does nothing, if there is no such part or if it is left out already.
pub fn restart_without_culprit(env: &Env, status: &Status, log: &dyn Fn(&str)) -> Result<bool> {
    let Some(culprit) = &status.stopped_by else { return Ok(false) };
    let _one = one_at_a_time(env);
    let Some(run) = load_run(env).filter(|run| Some(&run.log) == status.log.as_ref()) else {
        return Ok(true); // Somebody else was faster, or has stopped it.
    };
    let Some(part) = &culprit.part else { return Ok(false) };
    if !left_out::add(&env.data_dir, part, &culprit.error.describe())? {
        return Ok(false);
    }
    log(&format!("--- A mistake ended the map: starting again without {} ---", part.name()));
    restart_now(env, &run, false, log)
}

/// Then no saved game can be loaded either.
fn menu_is_out(env: &Env) -> bool {
    config::is_out(&left_out::list(&env.data_dir, &env.settings), &Part::Menu)
}

fn restart_now(env: &Env, run: &RunInfo, again: bool, log: &dyn Fn(&str)) -> Result<bool> {
    if let Some(old) = managed_process(run) {
        if !proc::terminate(old.pid) {
            return Err(Error::Other(format!("The old server (process {}) could not be ended.", old.pid)));
        }
        log(&format!("Ended the old server process {}.", old.pid));
    }
    if again {
        if let Some(maps) = rotation_length(env)? {
            log("Going on with the next map of the rotation.");
            return start_next_map(env, maps, log).map(|()| true);
        }
    }
    let mut env = env.clone();
    if !again && env.settings.continue_save.is_empty() && !menu_is_out(&env) {
        if let Some(save) = autosave_of_this_game(&env) {
            env.settings.continue_save = save.slot;
        }
    }
    start_now(&env, log).map(|_| true)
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
    if !env.has_server_files() || !env.client_exe().is_file() {
        return Err(Error::Other("The server is not set up yet. Run Setup first.".into()));
    }
    // Map, mod and menu options may have changed since setup.
    let sel = prepare_content(env, log)?;
    // A damaged map file makes the server sit at "loading" for ever; say so instead.
    let damaged = damaged_files(env, Some(&map_file(env, &sel)));
    if !damaged.is_empty() {
        return Err(damaged_error(&damaged));
    }
    install_scripts(env, log)?;
    let console_password = write_config(env, &sel, log)?;
    let fs_game = sel.fs_game();
    let port = env.settings.port;
    if !net::port_free(port) {
        let hint = net::next_free_port(port.saturating_add(1))
            .map(|p| format!(" Port {p} is free."))
            .unwrap_or_default();
        return Err(Error::Other(format!(
            "UDP port {port} is already in use on this PC (a game client or another server?). Choose another port.{hint}"
        )));
    }
    io_ctx(fs::create_dir_all(env.logs_dir()), "create", &env.logs_dir())?;
    // Room for the new log: the newest ones stay for looking back.
    prune_server_logs(&env.logs_dir(), KEEP_SERVER_LOGS - 1);
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let log_path = env.logs_dir().join(format!("server-{stamp}.log"));
    let exe = env.client_exe();

    put_big_logs_aside(env, BIG_LOG);
    // Games already in the log are over; only new ones change the rotation's map.
    remember_last_game(env)?;
    log(&format!("Starting: \"{}\" {}", exe.display(), launch_arguments(port, &fs_game)));
    let mut child = spawn_server(env, &fs_game, &log_path)?;
    let mut pid = child.id();

    // Watch the first seconds. BOIII may update itself: the process we started
    // then exits and a replacement runs without our arguments. Stop that one
    // and start again so the settings apply.
    let mut relaunched = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(500));
        match child.try_wait() {
            Ok(None) => {
                if net::query(Ipv4Addr::LOCALHOST.into(), port, Duration::from_millis(200)).is_some() {
                    break;
                }
            }
            _ => {
                let replacements = proc::running_from(&exe);
                if !replacements.is_empty() && !relaunched {
                    log("BOIII updated itself and restarted; starting the server again with its settings.");
                    for p in replacements {
                        proc::terminate(p.pid);
                    }
                    relaunched = true;
                    child = spawn_server(env, &fs_game, &log_path)?;
                    pid = child.id();
                    continue;
                }
                if replacements.is_empty() {
                    let tail = log_tail(&log_path, 15);
                    return Err(Error::Other(format!(
                        "boiii.exe exited right after starting.{}\r\nFull log: {}",
                        if tail.is_empty() { String::new() } else { format!("\r\nLast output:\r\n{tail}") },
                        log_path.display()
                    )));
                }
                break;
            }
        }
    }

    let info = proc::info(pid)
        .ok_or_else(|| Error::Other("The server process disappeared right after starting.".into()))?;
    let run = RunInfo {
        pid,
        created: info.created,
        exe: exe.clone(),
        port,
        map: env.settings.map.clone(),
        log: log_path,
        console_password,
    };
    save_run(env, &run)?;
    // Only for the hint that a change waits for a restart.
    let _ = fsutil::write_whole(&started_file(env), &serde_json::to_string_pretty(&env.settings.at_start())?);
    log(&format!("Server process {pid} started on UDP port {port}. Loading the map can take a minute."));
    if !env.settings.continue_save.is_empty() && menu_is_out(env) {
        log("The saved game is not loaded: that takes the mod menu's script, which is left out.");
    } else if !env.settings.continue_save.is_empty() {
        log(&format!(
            "Continuing from saved game slot {} once the first player is in.",
            env.settings.continue_save
        ));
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
    loop {
        let status = wait_until_running(env, timeout);
        if status.stopped_by.is_none() || !restart_without_culprit(env, &status, log)? {
            return Ok(status);
        }
    }
}

/// Stops the server and starts it again. If it does not start, whoever looks
/// after it tries again, as after a crash.
pub fn restart(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    let _one = one_at_a_time(env);
    let before = load_run(env);
    stop_now(env, log)?;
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
    stop_now(env, log)
}

pub(super) fn stop_now(env: &Env, log: &dyn Fn(&str)) -> Result<u32> {
    let mut pids: Vec<u32> = Vec::new();
    if let Some(p) = load_run(env).as_ref().and_then(managed_process) {
        pids.push(p.pid);
    }
    for p in proc::running_from(&env.client_exe()) {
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

//! Slow work on worker threads, and the messages they send back to the window.
//!
//! The window never blocks: a job runs on its own thread with a copy of the
//! settings and reports through [`Message`]s, which [`App::handle_messages`]
//! applies at the start of the next frame.

use crate::actions::ask;
use crate::shell::{call_for_attention, mention, open_url};
use crate::{App, Dialog, Discovery, Tab, Vitals};
use bsm_core::background::TakeOver;
use bsm_core::caretaker::{self, Caretaker, Players};
use bsm_core::departures::Departure;
use bsm_core::icon::needs_the_host;
use bsm_core::left_out::{self, LeftOut};
use bsm_core::netcheck::Level;
use bsm_core::newer::Newer;
use bsm_core::next_step::{Look, Step};
use bsm_core::phone::{self, Reach};
use bsm_core::public::{self, Opening};
use bsm_core::script_errors::ScriptError;
use bsm_core::server::live::{self, Running};
use bsm_core::server::{self, Env, Mended, Seen, State, Status};
use bsm_core::server_log::{self, Line, Tone};
use bsm_core::servers::{self, Known};
use bsm_core::settings::Settings;
use bsm_core::tray;
use bsm_core::tunnel::{self, Found};
use bsm_core::visits::{self, Visit};
use bsm_core::{
    antivirus, changes, crash, lag, net, paths, proc, rcon, reached, room, saves, scores, script_mods,
    sent_invite, update, Error, APP_TITLE,
};
use eframe::egui;
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

/// What a job returns; an error is shown to the user in a dialog.
pub type JobResult = Result<(), Error>;

/// What a worker thread can tell the window.
pub enum Message {
    /// A line (or several) for the Log tab.
    Log(String),
    /// What the server wrote.
    ServerLog(Vec<Line>),
    /// What the server answered to a command.
    Answer(String),
    /// The servers of this PC, if there is more than one.
    Servers(Vec<Known>),
    /// Another one was added: its window opens.
    ServerAdded(String),
    /// A fresh look at the PC finished.
    Discovered(Discovery),
    /// The status poller's latest view of the server.
    Status(Status),
    /// The server was opened to the internet, or closed again.
    Public(Option<Opening>),
    /// When somebody was last seen who came in over the internet.
    Reached(Option<u64>),
    /// Whether the server answers through the tunnel.
    Tunnel(Option<Found>),
    /// Whether "Go public" found no way in.
    NoWayIn(bool),
    /// Who is in the game, or why that cannot be told.
    Players(Players),
    /// Memory and age of the server process.
    Vitals(Option<Vitals>),
    /// What the running server was started with.
    Runs(Option<Box<Running>>),
    /// What the server goes without, because it ended the map.
    LeftOut(Vec<LeftOut>),
    /// The address in the invite that the user copied, if the server is not
    /// there any more.
    OldInvite(Option<String>),
    OldPassword(bool),
    Strangers(bool),
    /// Whether the Windows Firewall keeps everybody else out.
    KeptOut(bool),
    /// Whether the page for the phone can be reached.
    PhonePage(Reach),
    /// The page for the phone may be opened: it is let through the firewall.
    PhoneMayCome,
    /// The newer version of this program, if there is one.
    Update(Option<String>),
    /// Maps and mods of the running server that have a newer version.
    Newer(Vec<Newer>),
    /// Who played here and when, the newest last.
    Visits(Vec<Visit>),
    /// These players have just joined.
    Joined(String),
    /// Who left the server, and whether somebody tries to join too often.
    Departures(Vec<Departure>, bool),
    /// The server crashed and was started again.
    Mended(Option<Mended>),
    /// Mistakes in the scripts of the running server.
    ScriptErrors(Vec<(ScriptError, Option<String>)>),
    /// This PC joined or left a network.
    Addresses(Vec<net::Addr>),
    /// steamcmd has fetched the server files.
    FilesCame,
    /// How far Steam is now with what is missing, and how far it was before.
    Steam(Look, Option<Look>),
    /// A job failed; shown as a dialog and logged.
    Error(String),
    /// A notice with a title, shown as a dialog.
    Info(String, String),
    /// A question; the worker waits for the answer on `reply`.
    AskYesNo {
        title: String,
        text: String,
        yes: &'static str,
        no: &'static str,
        reply: Sender<bool>,
    },
    /// Put this text on the clipboard.
    Clipboard(String),
    /// Results of the network check.
    NetFindings(Vec<(Level, String)>),
    /// Why it lags, asked for or noticed.
    LagFindings(lag::Found),
    /// A map picture was made (or could not be): map name and file.
    Picture(String, Option<PathBuf>),
    /// The scoreboard changed because a game finished.
    Scores(Vec<scores::Game>),
    /// The list of saved games changed.
    Saves(Vec<saves::Save>),
    /// A backup was taken back.
    Restored,
    /// The settings file is not what it was: this window wrote it, or somebody else.
    SettingsFile,
    /// What is wrong with it, if it cannot be read.
    Damage(Option<String>),
    /// What to say about a drive that is nearly full.
    Room(Option<String>),
    /// Switch to this tab.
    GoTo(Tab),
    /// The running job is over.
    Done,
    /// Close the window; the server is stopped.
    Close,
}

/// Looks at the PC: what is installed, what is missing, which maps and mods exist.
pub fn scan_pc(settings: Settings) -> Discovery {
    let env = Env::discover(settings);
    let checks = server::checks(&env);
    let content = env.content();
    let (steam, next) = Step::first(&env, &checks);
    Discovery {
        checks,
        maps: content.maps,
        mods: content.mods,
        script_mods: script_mods::list(&env.data_dir),
        by_hand: script_mods::placed_by_hand(&env.server_dir),
        server_dir: env.server_dir.clone(),
        game_dir: env.game_dir.clone(),
        room_to_free: server::room_to_free(&env),
        ready: next.is_none(),
        next,
        steam,
    }
}

/// What the look at Steam needs to know while files are missing.
#[derive(Clone)]
pub struct Wanted {
    /// The game's folder, if there is one.
    game_dir: Option<PathBuf>,
}

/// The Log tab keeps at most this many lines.
const MAX_LOG_LINES: usize = 3000;

/// Keeps memory bounded on servers that run for days.
fn shorten<T>(log: &mut Vec<T>) {
    if log.len() > MAX_LOG_LINES {
        log.drain(..log.len() - MAX_LOG_LINES * 2 / 3);
    }
}

impl App {
    /// Takes over what others have written into the settings file: `bsm` in a
    /// terminal, a second window, or the server when it moves to another port.
    /// Otherwise the next change here would undo it.
    pub(crate) fn follow_file(&mut self) {
        let Some(now) = Settings::read(&paths::data_dir()).filter(|now| *now != self.on_disk) else { return };
        let before = std::mem::replace(&mut self.on_disk, now.clone());
        let saved = self.saved.clone();
        self.settings.take_over(&saved, &before, &now);
        self.saved.take_over(&saved, &before, &now);
        self.changes = changes::list(&paths::data_dir());
        // Those two are changed by a start of the server.
        let started = Settings { port: now.port, continue_save: now.continue_save.clone(), ..before };
        if started != now {
            self.log.push("The settings were changed outside this window, and are used here too.".into());
            self.look_again = true;
        }
    }

    /// Keeps the status header, saved games and scoreboard up to date for as
    /// long as the window is open.
    pub(crate) fn start_status_poller(&self, ctx: egui::Context) {
        let tx = self.tx.clone();
        let mut last_saves: Option<Vec<saves::Save>> = None;
        let mut last_open: Option<Opening> = None;
        let (mut last_old_invite, mut last_old_password, mut last_strangers) = (None, false, false);
        let mut last_addresses = self.addresses.clone();
        let mut care = Caretaker::default();
        let mut take_over = TakeOver::default();
        let mut last_players: Option<Players> = None;
        let mut game_log = scores::Follower::default();
        let mut last_vitals: Option<Vitals> = None;
        let mut last_start: Option<Running> = None;
        let mut last_left_out = Vec::new();
        let mut last_errors = 0;
        let mut last_newer = Vec::new();
        let mut last_mended = None;
        let mut last_file = None;
        let (mut last_damage, mut told_damage) = (None, None);
        let (mut last_little, mut last_reached, mut last_tunnel) = (None, None, None);
        let mut last_phone = Reach::Off;
        let mut last_left = (Vec::new(), false);
        let mut last_lag = None;
        let mut last_visits = Vec::new();
        let players_visible = self.players_visible.clone();
        let (icon, window) = (self.icon.clone(), self.window as isize);
        let mut look = move || {
            let data = paths::data_dir();
            let env = Env::new(Settings::load(&data), data, Vec::new());
            let status = server::status(&env);
            if tx.send(Message::Status(status.clone())).is_err() {
                return false; // the window is gone
            }
            let addresses = net::addresses();
            if addresses != last_addresses {
                let _ = tx.send(Message::Addresses(addresses.clone()));
                last_addresses = addresses;
            }
            let open = public::current(&env);
            if open != last_open {
                let _ = tx.send(Message::Public(open.clone()));
                last_open = open.clone();
            }
            let reached = open.as_ref().and_then(|open| reached::last(&env.data_dir, open));
            if reached != last_reached {
                let _ = tx.send(Message::Reached(reached));
                last_reached = reached;
            }
            let tunnel = tunnel::known(&env).filter(|_| status.state != server::State::Stopped);
            if tunnel != last_tunnel {
                let _ = tx.send(Message::Tunnel(tunnel.clone()));
                last_tunnel = tunnel;
            }
            let old_invite = match &open {
                Some(open) => sent_invite::outdated(&env, Some(open)),
                None if status.state == server::State::Stopped => None,
                None => sent_invite::outdated_at_home(&env, status.port, &last_addresses),
            };
            if old_invite != last_old_invite {
                let _ = tx.send(Message::OldInvite(old_invite.clone()));
                last_old_invite = old_invite;
            }
            let running = status.managed && status.state != server::State::Stopped;
            let old_password = running && sent_invite::has_old_password(&env);
            if old_password != last_old_password {
                let _ = tx.send(Message::OldPassword(old_password));
                last_old_password = old_password;
            }
            let strangers = running && public::strangers_can_cheat(&env);
            if strangers != last_strangers {
                let _ = tx.send(Message::Strangers(strangers));
                last_strangers = strangers;
            }
            let errors = RefCell::new(Vec::new());
            let log = |line: &str| {
                if let Some(error) = needs_the_host(line) {
                    errors.borrow_mut().push(error.to_string());
                }
                let _ = tx.send(Message::Log(line.to_string()));
            };
            take_over.look(&mut care, &env.data_dir, &log);
            let players =
                care.look(&env, &status, open.as_ref(), players_visible.load(Ordering::Relaxed), &log);
            if let Some(players) = players.filter(|p| last_players.as_ref() != Some(p)) {
                let _ = tx.send(Message::Players(players.clone()));
                last_players = Some(players);
            }

            if *care.phone() != last_phone {
                last_phone = care.phone().clone();
                let _ = tx.send(Message::PhonePage(last_phone.clone()));
            }

            let file = Settings::read(&env.data_dir);
            if file.is_some() && file != last_file {
                let _ = tx.send(Message::SettingsFile);
                last_file = file;
            }
            // Not at the first look: it may be written just now.
            let damage = Settings::damage(&env.data_dir);
            if damage == last_damage && damage != told_damage {
                let _ = tx.send(Message::Damage(damage.clone()));
                told_damage = damage.clone();
            }
            last_damage = damage;
            let little = room::little(&env).filter(|_| env.has_server_files());
            if little != last_little {
                let _ = tx.send(Message::Room(little.clone()));
                last_little = little;
            }

            let vitals = status.pid.filter(|_| status.managed).and_then(proc::info).and_then(|process| {
                let started = proc::since_1970(process.created);
                proc::memory(process.pid).map(|memory| Vitals { memory, started })
            });
            if vitals != last_vitals {
                let _ = tx.send(Message::Vitals(vitals));
                last_vitals = vitals;
            }
            let start = vitals.and_then(|_| live::running(&env));
            if start != last_start {
                let _ = tx.send(Message::Runs(start.clone().map(Box::new)));
                last_start = start;
            }
            let left_out = left_out::list(&env.data_dir, &env.settings);
            if left_out != last_left_out {
                let _ = tx.send(Message::LeftOut(left_out.clone()));
                last_left_out = left_out;
            }
            if care.newer_versions() != last_newer {
                last_newer = care.newer_versions().to_vec();
                let _ = tx.send(Message::Newer(last_newer.clone()));
            }
            if care.visits() != last_visits {
                last_visits = care.visits().to_vec();
                let _ = tx.send(Message::Visits(last_visits.clone()));
            }
            let joined = care.take_arrivals();
            if !joined.is_empty() {
                let _ = tx.send(Message::Joined(visits::names(&joined)));
            }
            // One in charge is enough: a second window has no icon.
            let mut icon = icon.lock().unwrap_or_else(|e| e.into_inner());
            let runs = status.state != State::Stopped || icon.is_there();
            if runs && care.in_charge(&env.data_dir) && server::load_run(&env).is_some() {
                let seen = tray::is_in_front(window);
                if icon.look(&env, &status, &joined, &errors.take(), seen) {
                    mention(window as _);
                }
            } else {
                icon.hide();
            }
            drop(icon);
            if care.lag() != last_lag.as_ref() {
                last_lag = care.lag().cloned();
                last_lag.iter().for_each(|found| drop(tx.send(Message::LagFindings(found.clone()))));
            }
            let left = (care.departures().found().to_vec(), care.departures().somebody_tries_too_often());
            if left != last_left {
                let _ = tx.send(Message::Departures(left.0.clone(), left.1));
                last_left = left;
            }
            // Also by the part in the background, before this window was opened.
            let mended = server::load_run(&env).and_then(|run| run.mended);
            if mended != last_mended {
                let _ = tx.send(Message::Mended(mended));
                last_mended = mended;
            }
            let errors = care.script_errors();
            if errors.len() != last_errors {
                let owner = |e: &ScriptError| script_mods::owner(&env.server_dir, &e.file);
                let errors = errors.iter().map(|e| (e.clone(), owner(e))).collect();
                let _ = tx.send(Message::ScriptErrors(errors));
                last_errors = care.script_errors().len();
            }

            // Saved games are written by the game; show new ones as they appear.
            let saves = saves::list(&env.server_dir);
            if last_saves.as_ref() != Some(&saves) {
                let _ = tx.send(Message::Saves(saves.clone()));
                last_saves = Some(saves);
            }

            // Finished games the server wrote to its log go onto the scoreboard,
            // if it is switched on.
            if env.settings.scoreboard && game_log.import(&env.server_dir, &env.data_dir).unwrap_or(0) > 0 {
                let _ = tx.send(Message::Scores(scores::best(scores::load(&env.data_dir))));
            }

            ctx.request_repaint();
            true
        };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let log = |line: &str| drop(tx.send(Message::Log(line.to_string())));
            caretaker::keep_looking(log, &mut look);
        });
    }

    /// Looks whether the Windows Firewall keeps friends out of the running
    /// server, for somebody who is about to invite them. While it does, it looks
    /// again: Windows asks about the server too, and may get its answer late.
    pub(crate) fn look_at_firewall(&self, ctx: &egui::Context) {
        let tunnel = self.settings.tunnel_address().is_some();
        if !self.running() || tunnel || self.firewall_looked_at.swap(true, Ordering::Relaxed) {
            return;
        }
        let (tx, ctx, looked_at) = (self.tx.clone(), ctx.clone(), self.firewall_looked_at.clone());
        std::thread::spawn(move || {
            let mut told = None;
            for _ in 0..10 {
                let data = paths::data_dir();
                let env = Env::new(Settings::load(&data), data, Vec::new());
                let runs = server::status(&env).state != server::State::Stopped;
                let kept_out = runs && public::is_kept_from_players(&env);
                // Told once: "Not now" stays until the next look.
                if told.replace(kept_out) != Some(kept_out) {
                    let _ = tx.send(Message::KeptOut(kept_out));
                    ctx.request_repaint();
                }
                if !kept_out {
                    break;
                }
                std::thread::sleep(Duration::from_secs(30));
            }
            looked_at.store(false, Ordering::Relaxed);
        });
    }

    /// Looks once a day whether there is a newer version of this program.
    pub(crate) fn start_update_look(&self, ctx: egui::Context) {
        let tx = self.tx.clone();
        std::thread::spawn(move || loop {
            let data = paths::data_dir();
            update::tidy(&data);
            let found = crash::contained(|| {
                let wanted = Settings::load(&data).look_for_updates && update::is_due(&data);
                wanted.then(|| update::look(&data).ok()).flatten()
            });
            // Without an answer (no internet, perhaps) it is asked again later.
            if let Ok(Some(version)) = found {
                if tx.send(Message::Update(version)).is_err() {
                    return; // the window is gone
                }
                ctx.request_repaint();
            }
            std::thread::sleep(Duration::from_secs(60 * 60));
        });
    }

    /// While files are missing: looks whether Steam has them now.
    pub(crate) fn start_steam_look(&self, ctx: egui::Context) {
        let (tx, waiting) = (self.tx.clone(), self.waiting.clone());
        std::thread::spawn(move || {
            let mut before = None;
            loop {
                std::thread::sleep(Duration::from_secs(3));
                let wanted = waiting.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let Some(Wanted { game_dir }) = wanted else {
                    before = None;
                    continue;
                };
                let Ok(now) = crash::contained(|| Look::now(game_dir.as_deref())) else { continue };
                if before == Some(now) {
                    continue;
                }
                if tx.send(Message::Steam(now, before.replace(now))).is_err() {
                    return; // the window is gone
                }
                ctx.request_repaint();
            }
        });
    }

    /// How the other servers of this PC are, while there are any.
    pub(crate) fn start_servers_look(&self, ctx: egui::Context) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let first = paths::first_data_dir();
            let mut before = Vec::new();
            loop {
                let only_one = servers::names(&first).is_empty();
                let looked = || if only_one { Vec::new() } else { servers::list(&first) };
                if let Some(now) = crash::contained(looked).ok().filter(|now| *now != before) {
                    before.clone_from(&now);
                    if tx.send(Message::Servers(now)).is_err() {
                        return; // the window is gone
                    }
                    ctx.request_repaint();
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
    }

    fn files_have_come(&mut self) {
        call_for_attention(self.window);
        // Somebody who read that the files are missing, and went to Steam, has
        // left that notice open.
        if self.dialog.as_ref().is_some_and(|dialog| dialog.reply.is_none()) {
            self.dialog = None;
        }
        self.files_came = true;
    }

    /// Reads what the server writes, while the Log page shows it.
    pub(crate) fn start_server_log(&self, ctx: egui::Context) {
        let (tx, visible) = (self.tx.clone(), self.server_log_visible.clone());
        std::thread::spawn(move || {
            let logs = Env::new(Settings::default(), paths::data_dir(), Vec::new()).logs_dir();
            let mut follower = server_log::Follower::default();
            loop {
                std::thread::sleep(Duration::from_millis(250));
                if !visible.load(Ordering::Relaxed) {
                    continue;
                }
                let lines = crash::contained(|| follower.look(&logs)).unwrap_or_default();
                if lines.is_empty() {
                    continue;
                }
                if tx.send(Message::ServerLog(lines)).is_err() {
                    return; // the window is gone
                }
                ctx.request_repaint();
            }
        });
    }

    /// Runs `job` on a worker thread with the current settings, then looks at the PC again.
    ///
    /// The job gets the environment, a function that writes a line to the Log
    /// tab, and the channel for any other [`Message`]. Only one job runs at a
    /// time; while one is busy this does nothing.
    pub(crate) fn run_job<F>(&mut self, ctx: &egui::Context, title: &str, job: F)
    where
        F: FnOnce(&Env, &dyn Fn(&str), &Sender<Message>) -> JobResult + Send + 'static,
    {
        if self.busy.is_some() {
            return;
        }
        self.follow_file();
        self.look_again = false; // that comes at the end of every job
        let mut settings = self.settings.clone();
        settings.sanitize();
        if let Err(e) = server::validate_settings(&settings) {
            self.dialog = Some(Dialog::notice("Check the settings", e.to_string()));
            return;
        }
        // One that cannot be read stays until there is something new to save.
        let data = paths::data_dir();
        if settings != self.on_disk || !Settings::file(&data).is_file() {
            if let Err(e) = settings.save(&data) {
                self.dialog = Some(Dialog::notice(APP_TITLE, e.to_string()));
                return;
            }
        }
        self.on_disk = settings.clone();
        self.saved = settings.clone();
        self.changes = changes::list(&data);
        self.busy = Some(title.to_string());
        self.log.push(format!("--- {title} ---"));
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let env = Env::discover(settings.clone());
            let log_tx = tx.clone();
            let log_ctx = ctx.clone();
            let log = move |line: &str| {
                let _ = log_tx.send(Message::Log(line.to_string()));
                log_ctx.request_repaint();
            };
            match crash::contained(|| job(&env, &log, &tx)).and_then(|result| result) {
                Err(Error::Blocked(why)) => {
                    log(&format!("ERROR: {why}"));
                    if ask(&tx, &ctx, antivirus::TITLE, why.replace("\r\n", "\n"), "Open Windows Security") {
                        open_url(antivirus::HISTORY);
                    }
                }
                Err(e) => drop(tx.send(Message::Error(e.to_string()))),
                Ok(()) => {}
            }
            if let Ok(found) = crash::contained(|| scan_pc(settings)) {
                let _ = tx.send(Message::Discovered(found));
            }
            let _ = tx.send(Message::Done);
            ctx.request_repaint();
        });
    }

    /// Looks at the PC again (the checklist, maps and mods).
    pub(crate) fn refresh(&mut self, ctx: &egui::Context) {
        self.run_job(ctx, "Checking this PC", |_, _, _| Ok(()));
    }

    /// Applies everything the worker threads sent since the last frame.
    pub(crate) fn handle_messages(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Message::Log(line) => {
                    for l in line.replace("\r\n", "\n").split('\n') {
                        self.log.push(l.to_string());
                    }
                    shorten(&mut self.log);
                }
                Message::ServerLog(lines) => {
                    self.server_log.extend(lines);
                    shorten(&mut self.server_log);
                }
                Message::Answer(text) => {
                    let _ = self.tx.send(Message::Log(text.clone()));
                    let tone = if text.starts_with("ERROR") { Tone::Bad } else { Tone::Plain };
                    self.server_log.extend(text.lines().map(|l| Line { text: l.to_string(), tone }));
                }
                Message::Discovered(discovery) => {
                    // First look: send a PC that is not set up yet to the Setup page.
                    if !self.discovered && !discovery.ready {
                        self.tab = Tab::Setup;
                    }
                    self.discovered = true;
                    self.files_came &= !discovery.ready;
                    *self.waiting.lock().unwrap_or_else(|e| e.into_inner()) =
                        (!discovery.ready).then(|| Wanted { game_dir: discovery.game_dir.clone() });
                    self.discovery = discovery;
                }
                Message::Status(status) => {
                    self.seen = Seen::next(self.seen, &status, Instant::now());
                    let known = self.status.as_ref().and_then(|s| s.stopped_by.as_ref());
                    // What was found is about the server and the map as they were. One
                    // that lags may seem to load for a moment.
                    let of = |s: &Status| (s.pid, s.info.get("mapname").cloned());
                    if status.state == State::Stopped
                        || status.state == State::Running && self.lag_of != Some(of(&status))
                    {
                        self.lag_findings = None;
                        self.lag_of = (status.state == State::Running).then(|| of(&status));
                    }
                    let ended = status.stopped_by.is_some() && status.stopped_by.as_ref() != known;
                    if self.last_state != Some(status.state) || ended {
                        if self.last_state.is_some() || ended {
                            self.log.push(status.summary());
                        }
                        let report = status.stopped_by.as_ref().and_then(|c| c.report.as_ref());
                        if let Some(report) = report.filter(|_| ended) {
                            self.log.push(format!("BOIII's report about it: {}", report.display()));
                        }
                        self.last_state = Some(status.state);
                    }
                    self.status = Some(status);
                }
                Message::Public(open) => self.public = open,
                Message::Reached(when) => self.reached = when,
                Message::Tunnel(found) => self.tunnel = found,
                Message::NoWayIn(none) => self.no_way_in = none,
                Message::OldInvite(address) => self.old_invite = address,
                Message::OldPassword(old) => self.old_password = old,
                Message::Strangers(strangers) => self.strangers = strangers,
                Message::KeptOut(kept_out) => self.kept_out = kept_out,
                Message::PhonePage(reach) => self.phone_page = reach,
                Message::PhoneMayCome => {
                    self.settings.phone = true;
                    self.show_phone_code();
                }
                Message::Vitals(vitals) => self.vitals = vitals,
                Message::Runs(running) => self.runs = running.map(|r| *r),
                Message::LeftOut(left_out) => self.left_out = left_out,
                Message::Newer(newer) => self.newer = newer,
                Message::Visits(visits) => self.visits = visits,
                Message::Joined(names) => self.toast(format!("{names} joined the game")),
                Message::Departures(left, too_often) => (self.departures, self.too_often) = (left, too_often),
                Message::Mended(mended) => {
                    if mended.is_some() {
                        call_for_attention(self.window);
                    }
                    self.mended = mended;
                }
                Message::Update(version) => self.update = version,
                Message::ScriptErrors(errors) => {
                    if errors.len() > self.script_errors.len() {
                        self.toast("A script has a mistake. The Mods page says which one");
                    }
                    self.script_errors = errors;
                }
                Message::Servers(servers) => self.servers = servers,
                Message::ServerAdded(name) => {
                    self.new_server.clear();
                    self.open_server(Some(&name));
                }
                Message::Addresses(addresses) => {
                    self.addresses = addresses;
                    if self.phone_code.is_some() {
                        self.phone_code = phone::code(&paths::data_dir()).ok();
                    }
                }
                Message::Players(Ok(players)) => (self.players, self.players_error) = (players, None),
                Message::Players(Err(why)) => (self.players, self.players_error) = (Vec::new(), Some(why)),
                Message::Error(e) => {
                    self.log.push(format!("ERROR: {e}"));
                    call_for_attention(self.window);
                    self.dialog = Some(Dialog::notice("That did not work", e));
                }
                Message::Info(title, text) => {
                    call_for_attention(self.window);
                    self.dialog = Some(Dialog::notice(title, text));
                }
                Message::AskYesNo { title, text, yes, no, reply } => {
                    call_for_attention(self.window);
                    self.dialog =
                        Some(Dialog { title, text, yes, no: Some(no), cancel: false, reply: Some(reply) });
                }
                Message::FilesCame => self.files_have_come(),
                Message::Steam(now, before) => {
                    if now.has_come(before) {
                        self.files_have_come();
                    }
                    if now.game_has_come(before) {
                        self.toast("Steam has finished installing Black Ops III");
                    }
                    // The next step and the checklist say how far it is.
                    if now != self.discovery.steam {
                        self.refresh(ctx);
                    }
                }
                Message::Clipboard(text) => ctx.copy_text(text),
                Message::NetFindings(findings) => {
                    self.net_findings = Some(findings);
                    self.net_check_running = false;
                }
                Message::LagFindings(findings) => self.lag_findings = Some(findings),
                Message::Picture(name, path) => {
                    self.pictures.insert(name, path);
                }
                Message::Saves(saves) => self.saves = saves,
                Message::Scores(games) => {
                    self.scores = games;
                    self.toast("A finished game was added to the scoreboard");
                }
                Message::Restored => {
                    let data = paths::data_dir();
                    self.banned = rcon::banned(&data);
                    self.scores = scores::best(scores::load(&data));
                }
                Message::SettingsFile => self.follow_file(),
                Message::Damage(damage) => self.damage = damage,
                Message::Room(little) => self.little_room = little,
                Message::GoTo(tab) => self.tab = tab,
                Message::Close => {
                    self.close_anyway = true;
                    self.leave_the_opening_hours();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                Message::Done => {
                    // The server start uses up "continue from save".
                    self.follow_file();
                    self.busy = None;
                    self.net_check_running = false;
                    self.lag_check_running = false;
                }
            }
        }
    }
}

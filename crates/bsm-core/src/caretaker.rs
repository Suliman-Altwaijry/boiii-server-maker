//! Looks after a running server for as long as a window or `bsm watch` is
//! open, or its part in the background runs: starts it again after a crash, keeps the PC awake for its players and
//! the router's port open while it is public, changes the map of a rotation
//! the game cannot change itself, keeps banned players out, shows the state on
//! Discord, does what the Automation page promises, and gets the server the new
//! version of its Workshop map when Steam has it.

use crate::autopilot::{self, Autopilot, Seen, Step};
use crate::discord::{Discord, Notice};
use crate::hours::{self, Clock, Look, Opener, Wanted};
use crate::left_out::Part;
use crate::newer::{self, Newer};
use crate::phone::{self, Phone, Start};
use crate::public::{self, Opening};
use crate::rcon::{self, Player};
use crate::renewal::Renewal;
use crate::script_errors::{ScriptError, Watch};
use crate::server::{self, Culprit, Env, How, RunInfo, State, Status};
use crate::settings::Settings;
use crate::visits::{Visit, Visits};
use crate::{
    boiii_version, content, crash, departures, event, fsutil, lag, lag_watch, net, proc, reached, records,
    room, trusted, tunnel, vpn, week,
};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Time between two looks at the server.
const INTERVAL: Duration = Duration::from_secs(2);

/// Calls `look` every two seconds until it returns false. A mistake in this
/// program is reported and does not end it: a public server is not left alone.
pub fn keep_looking(log: impl Fn(&str), look: impl FnMut() -> bool) {
    looking(INTERVAL, log, look);
}

fn looking(interval: Duration, log: impl Fn(&str), mut look: impl FnMut() -> bool) {
    let mut last = String::new();
    loop {
        match crash::contained(&mut look) {
            Ok(true) => {}
            Ok(false) => return,
            // The same one can come every two seconds: say it once.
            Err(e) if e.to_string() == last => {}
            Err(e) => {
                last = e.to_string();
                log(&format!("ERROR: {last}"));
            }
        }
        std::thread::sleep(interval);
    }
}

/// Process id and creation time of a server.
type Id = (u32, u64);

fn id(run: &RunInfo) -> Id {
    (run.pid, run.created)
}

/// How often the player list is read while somebody wants it, and after the
/// server did not answer.
const PLAYERS_INTERVAL: Duration = Duration::from_secs(5);
const PLAYERS_RETRY: Duration = Duration::from_secs(30);

/// Time between two tries to tell the server about BOIII's server list.
const LIST_RETRY: Duration = Duration::from_secs(30);

/// Time the players get to see the end-of-game screen before the map changes.
const GAME_OVER_PAUSE: Duration = Duration::from_secs(8);

/// Who is in the game, or why that cannot be told.
pub type Players = Result<Vec<Player>, String>;

#[derive(Default)]
pub struct Caretaker {
    /// Keeps the PC awake as long as the server runs, whoever may come.
    stays_up: bool,
    /// Held open by the one in charge.
    lock: Option<File>,
    watchdog: Watchdog,
    awake: bool,
    /// The process whose place among the others was set last, and to what.
    first: Option<(u32, bool)>,
    renewal: Renewal,
    vpn: vpn::Watch,
    tunnel: tunnel::Watch,
    /// The last try to change whether BOIII's server list is told.
    list_tried: Option<Instant>,
    /// The same for who may open the mod menu.
    menu_tried: Option<Instant>,
    /// The same for an event that has begun or ended.
    event_tried: Option<Instant>,
    /// Strangers could cheat at the last look.
    strangers: bool,
    players: PlayerWatch,
    pilot: Autopilot,
    opener: Opener,
    discord: Discord,
    /// Windows is shutting down.
    ending: bool,
    /// The players at the last look, for Discord.
    names: Vec<String>,
    /// The map being played and its title.
    title: (String, String),
    scripts: Watch,
    versions: newer::Watch,
    departures: departures::Watch,
    visits: Visits,
    room: room::Watch,
    records: records::Watch,
    lag: lag_watch::Watch,
    phone: Phone,
    /// Who joined since somebody asked.
    arrived: Vec<String>,
    /// The list of players could not be read when somebody had come.
    ask_again: bool,
    /// What was wrong with the settings file at the last look, and whether that was said.
    damage: Option<(String, bool)>,
    /// Parts that ended the map once and were given another chance, and when.
    warned: Vec<(Part, Instant)>,
}

/// How long a part is remembered after that.
const DAY: Duration = Duration::from_secs(24 * 3600);

impl Caretaker {
    /// For somebody who asked for nothing else: the PC stays awake as long as
    /// the server runs.
    pub fn that_stays_up() -> Self {
        Caretaker { stays_up: true, ..Default::default() }
    }

    /// Only one looks after a server, even with two windows open. When that
    /// one is closed, the next one takes over. Windows lets go of the file by
    /// itself if the program crashes.
    pub fn in_charge(&mut self, data_dir: &Path) -> bool {
        if self.lock.is_none() {
            self.lock = fsutil::open_alone(&Self::lock_file(data_dir)).ok();
        }
        self.lock.is_some()
    }

    pub(crate) fn lock_file(data_dir: &Path) -> PathBuf {
        data_dir.join("caretaker.lock")
    }

    /// Looks at the server once and does what is needed; that can take a
    /// while. Returns the players when they were looked up: `want_players`
    /// asks for that.
    pub fn look(
        &mut self,
        env: &Env,
        status: &Status,
        open: Option<&Opening>,
        want_players: bool,
        log: &dyn Fn(&str),
    ) -> Option<Players> {
        if !self.in_charge(&env.data_dir) {
            self.phone.close();
            return self.players.look(env, status, want_players, None);
        }
        let told = self.phone.told.clone();
        let log = &move |line: &str| {
            told.hear(line);
            log(line);
        };
        if self.waits_for_the_end(proc::windows_is_ending(), log) {
            return None;
        }
        self.look_at_the_settings(&env.data_dir, log);
        let want_players = self.phone.look(env, status, self.opener.was_public(), log) || want_players;
        let from_afar = self.phone.start();
        if from_afar == Some(Start::Done) {
            self.opener.started_from_afar(&env.data_dir);
        }
        let run = server::load_run(env);
        let awake = self.needs_the_pc_awake(env, status, open, run.as_ref());
        if awake != self.awake {
            proc::keep_awake(awake);
            self.awake = awake;
        }
        self.let_it_go_first(env, status);
        if let (State::Running, Some(run), Some(map)) = (status.state, &run, status.info.get("mapname")) {
            if run.map != *map {
                // Without the note, a crash would lead back to the first map.
                let _ = server::note_map(env, map);
            }
        }
        let (cared_for, started) = (self.watchdog.cares_for(run.as_ref()), run.is_some());
        let server = run.as_ref().map(id);
        if self.repair(env, status, open, run, log) {
            return None;
        }
        // Until it is known how the start went, a server that is not public
        // yet would count as one that nobody wants public.
        if from_afar.is_none() && self.open(env, status, open, cared_for, started, log) {
            return None;
        }
        self.keep_port_open(env, status, open, log);
        if let Some(news) = self.tunnel.look(env, status, Instant::now()) {
            log(&news);
        }
        self.keep_the_list_right(env, status, log);
        self.keep_the_menu_right(env, status, log);
        self.keep_the_event_right(env, status, log);
        self.look_for_records(env, status, server, log);
        if let Some(news) = server::voted_out(env) {
            log(&format!("--- {news} ---"));
        }
        self.look_for_strangers(env, status, log);
        self.look_for_script_errors(env, log);
        self.look_for_newer_versions(env, status, log);
        self.see_who_left(env, log);
        if status.state != State::Stopped {
            if let Some(little) = self.room.look(env, Instant::now()) {
                log(&format!("ERROR: {little}"));
            }
        }
        // A finished game moves a rotation with workshop maps on.
        if server::game_ended(env) {
            next_map(env, log);
            return None;
        }
        if self.steer(env, status, log) {
            return None;
        }
        let shown = !env.settings.discord_webhook.is_empty();
        // Who has come? The server is asked only when their number changes.
        let changed = count_players(status) != self.players.count || self.ask_again;
        let pings = self.lag.wants_players(Instant::now());
        let players = self.players.look(env, status, want_players || shown || changed || pings, Some(log));
        let known = players.as_ref().and_then(|players| players.as_deref().ok());
        if self.lag.look(env, status, known, Instant::now(), log) {
            self.phone.show_lag(self.lag.found());
        }
        let new = self.visits.look(&env.data_dir, known, autopilot::now());
        let here = known.map_or(0, |players| players.iter().filter(|p| !p.is_bot()).count());
        // Nobody was there before.
        if shown && env.settings.discord_call && !new.is_empty() && new.len() == here {
            self.discord.call(&new);
        }
        for name in new {
            log(&format!("{name} joined the game."));
            self.arrived.push(name);
        }
        if let (Some(open), Some(players)) = (open, known) {
            if reached::look(&env.data_dir, open, players, autopilot::now()) {
                log("It works: somebody has come in over the internet, so your other friends can join too.");
            }
        }
        if let Some(players) = &players {
            self.phone.show(players);
            self.ask_again = players.is_err() || self.visits.unnamed;
        }
        if let Some(Ok(players)) = &players {
            self.names = players.iter().map(|p| p.name.clone()).collect();
        }
        if shown {
            let map = status.info.get("mapname").cloned().unwrap_or_default();
            if self.title.0 != map {
                let title = title_of(env, &map);
                self.title = (map, title);
            }
            let mut notice = notice(env, status, open, &self.names, &self.title.1);
            if env.settings.scoreboard {
                notice.last_game = self.records.last();
                notice.record = self.records.on(&self.title.0).filter(|_| notice.online);
            }
            notice.cut_off = notice.online && tunnel::trouble(env, status.port).is_some();
            self.discord.show(&env.data_dir, &env.settings.discord_webhook, notice, Instant::now(), log);
        }
        players
    }

    /// While the host plays on this PC, the game can fill the processor. Then
    /// the server would wait for its turn, and all players would lag.
    fn let_it_go_first(&mut self, env: &Env, status: &Status) {
        let server = status.pid.filter(|_| status.managed).map(|pid| (pid, env.settings.server_first));
        // Also for one that has updated itself, or runs since before.
        if server.is_some_and(|(pid, first)| self.first != server && !proc::go_first(pid, first)) {
            return; // It was just ending, for example. Tried again.
        }
        self.first = server;
    }

    /// Says when somebody has damaged the settings file. Not at the first look:
    /// it may be written just now.
    fn look_at_the_settings(&mut self, data_dir: &Path, log: &dyn Fn(&str)) {
        let before = self.damage.take();
        self.damage = Settings::damage(data_dir).map(|damage| match before {
            Some((known, told)) if known == damage => {
                if !told {
                    log(&format!("ERROR: {damage}"));
                }
                (damage, true)
            }
            _ => (damage, false),
        });
    }

    /// Starts the server at its opening time. Returns true if it did.
    fn open(
        &mut self,
        env: &Env,
        status: &Status,
        public: Option<&Opening>,
        cared_for: bool,
        started: bool,
        log: &dyn Fn(&str),
    ) -> bool {
        let network = net::default_local_ip().is_some();
        let (settings, state) = (&env.settings, status.state);
        let seen = Look { settings, state, public: public.is_some(), cared_for, started, network };
        match self.opener.look(&env.data_dir, &seen, Clock::now(), Instant::now()) {
            Wanted::Nothing => false,
            Wanted::Open => {
                // A PC that woke up for this goes back to sleep after two minutes.
                proc::keep_awake(true);
                self.awake = true;
                log("--- Opening time: starting the server ---");
                let env = Env::discover(week::at_opening(env, Clock::now(), log));
                let worked = server::start(&env, log);
                self.opener.opened(&env.data_dir, worked.is_ok(), Clock::now(), Instant::now());
                if let Err(e) = worked {
                    log(&format!("ERROR: the server did not open. {e}"));
                    if !self.opener.has_given_up() {
                        log("It is tried again in five minutes.");
                    }
                }
                true
            }
            Wanted::Publish => {
                log("--- It was public the last time: opening it to the internet ---");
                let env = Env::discover(env.settings.clone());
                match public::go_unattended(&env, log) {
                    Ok(true) => {}
                    Ok(false) => {
                        self.opener.needs_the_host(&env.data_dir);
                        log(
                            "ERROR: the server is open for your own network only. Going public has something to \
                             ask you: press \"Go public\" in the window.",
                        );
                    }
                    Err(e) => {
                        log(&format!("ERROR: {e}"));
                        if self.opener.goes_on_trying() {
                            log("It is tried again in five minutes.");
                        }
                    }
                }
                true
            }
        }
    }

    /// Whether players would lose their game, or find nobody at home, if this
    /// PC went to sleep by itself now.
    fn needs_the_pc_awake(
        &self,
        env: &Env,
        status: &Status,
        open: Option<&Opening>,
        run: Option<&RunInfo>,
    ) -> bool {
        let given_up = run.is_some() && self.watchdog.given_up == run.map(id);
        // Friends on the internet can come at any time.
        let expected = self.stays_up
            || open.is_some()
            || env.settings.tunnel_address().is_some()
            || hours::is_open(&env.settings, Clock::now());
        match status.state {
            State::Running => expected || count_players(status) > 0,
            _ if given_up => false,
            // The next map loads, and says nothing about its players yet.
            State::Starting => expected || self.awake,
            // It crashed, and is started again in a moment.
            State::Stopped => self.awake && run.is_some(),
        }
    }

    /// Whether the page for the phone can be reached.
    pub fn phone(&self) -> &phone::Reach {
        self.phone.reach()
    }

    /// What was found the last time that it lagged.
    pub fn lag(&self) -> Option<&lag::Found> {
        self.lag.found()
    }

    /// The names of those who joined since the last call.
    pub fn take_arrivals(&mut self) -> Vec<String> {
        std::mem::take(&mut self.arrived)
    }

    /// Who played here and when, the newest last.
    pub fn visits(&self) -> &[Visit] {
        self.visits.all()
    }

    /// Who left the server, the newest last.
    pub fn departures(&self) -> &departures::Watch {
        &self.departures
    }

    fn see_who_left(&mut self, env: &Env, log: &dyn Fn(&str)) {
        if let Some(run) = server::load_run(env) {
            self.departures.look(&env.data_dir, &run.log).iter().for_each(|line| log(line));
        }
    }

    /// Mistakes in the scripts of the running server.
    pub fn script_errors(&self) -> &[ScriptError] {
        &self.scripts.found
    }

    fn look_for_script_errors(&mut self, env: &Env, log: &dyn Fn(&str)) {
        let Some(run) = server::load_run(env) else { return };
        for error in self.scripts.look(&run.log) {
            let culprit = Culprit::new(env, error);
            let end = if culprit.error.stops { ", which ended the map" } else { "" };
            log(&format!("ERROR in {}{end}: {}", culprit.whose(), culprit.error.describe()));
        }
    }

    /// BOIII's server list hears of a server exactly while it is public, and the
    /// switch for that takes effect without a restart.
    fn keep_the_list_right(&mut self, env: &Env, status: &Status, log: &dyn Fn(&str)) {
        let run = server::load_run(env).filter(|_| status.managed && status.state == State::Running);
        let wanted = public::is_announced(env);
        if run.is_none_or(|run| run.announced == wanted) {
            self.list_tried = None;
            return;
        }
        let now = Instant::now();
        if self.list_tried.is_some_and(|tried| now.saturating_duration_since(tried) < LIST_RETRY) {
            return;
        }
        self.list_tried = Some(now);
        if public::announce(env).is_ok() {
            log(if wanted {
                "BOIII's server list shows the server in a moment."
            } else {
                "BOIII's server list is not told about the server any more, and forgets it after a while."
            });
        }
    }

    /// Whom the host trusts counts at once, without a restart: for the mod
    /// menu, and for the vote against a player.
    fn keep_the_menu_right(&mut self, env: &Env, status: &Status, log: &dyn Fn(&str)) {
        let running = status.managed && status.state == State::Running;
        if !running || trusted::news(env).is_none() {
            self.menu_tried = None;
            return;
        }
        let now = Instant::now();
        if self.menu_tried.is_some_and(|tried| now.saturating_duration_since(tried) < LIST_RETRY) {
            return;
        }
        self.menu_tried = Some(now);
        if trusted::tell(env).is_ok_and(|told| told) {
            log(&if env.settings.menu {
                format!("Who can open the mod menu in the game now: {}.", trusted::who(&env.settings))
            } else {
                "The server knows your changed list of trusted people now. Nobody can vote them out.".into()
            });
        }
    }

    /// An event begins and ends in the running game.
    fn keep_the_event_right(&mut self, env: &Env, status: &Status, log: &dyn Fn(&str)) {
        let (s, clock) = (&env.settings, Clock::now());
        let runs = server::live::running(env).filter(|_| status.managed && status.state == State::Running);
        let ends = event::ends(s, clock);
        if runs.is_none_or(|runs| !runs.listens.server || runs.settings.event == ends.is_some()) {
            self.event_tried = None;
            return;
        }
        let (now, tried) = (Instant::now(), self.event_tried);
        if tried.is_some_and(|tried| now.saturating_duration_since(tried) < LIST_RETRY) {
            return;
        }
        self.event_tried = Some(now);
        let missing = match server::live::follow_the_event(env) {
            Ok(missing) => missing,
            Err(e) => {
                if tried.is_none() {
                    log(&format!("The running server was not told about the event yet: {e}"));
                }
                return;
            }
        };
        let text = match ends {
            Some(ends) => {
                log(&format!("--- The event begins: {} ---", event::gifts(s)));
                format!("Event: {} for everybody, {}!", event::gifts(s), event::time_left(ends, clock))
            }
            None => {
                log("--- The event is over ---");
                "The event is over. Thanks for playing!".to_string()
            }
        };
        if !missing.is_empty() {
            log(&format!(
                "ERROR: the event has begun without this: {}. The server was started before that was chosen: \
                 restart it.",
                missing.join(", ")
            ));
        } else if count_players(status) > 0 {
            if let Err(e) = server::console(env).and_then(|console| console.say(&text)) {
                log(&format!("The players were not told about it: {e}"));
            }
        }
    }

    /// Says how a game went that has just ended, and tells the running server
    /// which round is to beat.
    fn look_for_records(&mut self, env: &Env, status: &Status, server: Option<Id>, log: &dyn Fn(&str)) {
        if !env.settings.scoreboard {
            return;
        }
        if let Some(news) = self.records.look(&env.data_dir, |map| title_of(env, map)) {
            log(&format!("--- {news} ---"));
        }
        let running = status.managed && status.state == State::Running;
        let (Some(id), Some(map)) = (server.filter(|_| running), status.info.get("mapname")) else { return };
        let now = Instant::now();
        if self.records.tried.is_some_and(|tried| now.saturating_duration_since(tried) < LIST_RETRY) {
            return;
        }
        let Some(command) = self.records.news_for(id, map) else { return };
        self.records.tried = Some(now);
        if server::console(env).and_then(|console| console.send(&command)).is_ok() {
            self.records.has_told(id, map);
        }
    }

    /// A setting that was changed since can open the mod menu to strangers.
    fn look_for_strangers(&mut self, env: &Env, status: &Status, log: &dyn Fn(&str)) {
        if !status.managed || status.state != State::Running {
            return; // said once, not after every map
        }
        let now = public::strangers_can_cheat(env);
        if now && !self.strangers {
            log(&format!(
                "ERROR: {} Set a password, or choose who may open it.",
                public::STRANGERS_CAN_CHEAT
            ));
        }
        self.strangers = now;
    }

    /// Maps and mods of the running server that have a newer version.
    pub fn newer_versions(&self) -> &[Newer] {
        &self.versions.found
    }

    fn look_for_newer_versions(&mut self, env: &Env, status: &Status, log: &dyn Fn(&str)) {
        // While a map loads it does not answer, and that is no new server.
        if status.state == State::Starting {
            return;
        }
        let run = server::load_run(env).filter(|_| status.managed && status.state == State::Running);
        let Some(run) = run else {
            self.versions = newer::Watch::default();
            return;
        };
        boiii_version::ask_if_due(env);
        for newer in self.versions.look(env, &run, &self.scripts.outdated, Instant::now()) {
            log(&newer.explain());
        }
    }

    /// Restarts, stops and messages by the clock. Returns true if what was
    /// seen of the server is out of date now.
    fn steer(&mut self, env: &Env, status: &Status, log: &dyn Fn(&str)) -> bool {
        let run = server::load_run(env);
        let seen = Seen {
            running: status.state == State::Running,
            players: count_players(status),
            outdated: self.versions.waits_for_restart(),
            started: run.as_ref().map_or(0, |run| proc::since_1970(run.created)),
            // Not known: then it does not close by itself.
            came_up: run.as_ref().map_or(u64::MAX, RunInfo::came_up),
            time: SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()),
            offset: autopilot::clock_offset,
        };
        let done = match self.pilot.look(&env.settings, &seen, Instant::now()) {
            None => return false,
            Some(Step::Say(text)) => {
                let said = server::console(env).and_then(|console| console.say(&text));
                if let Err(e) = said {
                    log(&format!("The timed message was not sent: {e}"));
                }
                return false;
            }
            Some(step @ (Step::Restart | Step::Renew)) => {
                log(match step {
                    Step::Renew if self.versions.boiii_waits() => {
                        "--- Nobody is playing: starting the server with the new version of BOIII ---"
                    }
                    Step::Renew => {
                        "--- Nobody is playing: starting the server with the new version of its map ---"
                    }
                    _ => "--- Daily restart: nobody is playing ---",
                });
                let settings = match step {
                    Step::Restart => week::at_restart(env, Clock::now(), log),
                    _ => env.settings.clone(),
                };
                let done = server::restart(&Env::discover(settings), log);
                if done.is_err() {
                    self.watchdog.restart_failed(Instant::now());
                }
                done
            }
            Some(Step::Close) => {
                log("--- Closing time: nobody is playing, so the server stops ---");
                public::stop(env, log).map(drop)
            }
            Some(Step::Stop) => {
                log(&format!(
                    "--- Nobody has played for {} minutes: stopping the server ---",
                    env.settings.stop_when_empty
                ));
                public::stop(env, log).map(drop)
            }
        };
        if let Err(e) = done {
            log(&format!("ERROR: {e}"));
        }
        true
    }

    /// Windows ends the server before the PC goes off, which is no crash. One
    /// more start now would leave the players' last round behind: they go on
    /// only from a save that is newer than the server. If somebody stops the
    /// shutdown, the care goes on.
    fn waits_for_the_end(&mut self, ending: bool, log: &dyn Fn(&str)) -> bool {
        if ending && !self.ending {
            log("--- Windows is shutting down ---");
        }
        self.ending = ending;
        ending
    }

    /// Starts a crashed or frozen server again. Returns true if it did
    /// something, so that what was seen of the server is out of date.
    fn repair(
        &mut self,
        env: &Env,
        status: &Status,
        open: Option<&Opening>,
        run: Option<RunInfo>,
        log: &dyn Fn(&str),
    ) -> bool {
        // It answers, but there is no map any more: as good as stopped.
        let ended = status.stopped_by.is_some();
        let state = if ended { State::Stopped } else { status.state };
        if ended && status.state != State::Stopped {
            self.watchdog.runs_on(run.as_ref());
        }
        match (self.watchdog.look(run.as_ref(), state, Instant::now()), &run) {
            (Care::Nothing, _) | (Care::Restart { .. }, None) => false,
            (Care::Restart { again, frozen }, Some(run)) => {
                let env = Env::discover(env.settings.clone());
                let culprit = status.stopped_by.as_ref();
                if let Some(culprit) = culprit.filter(|c| c.how == How::Crash) {
                    log(&culprit.explain());
                    if let Some(report) = &culprit.report {
                        log(&format!("BOIII's report about it: {}", report.display()));
                    }
                }
                // What only shows after a while gets a second chance.
                if again || !self.watchdog.answered || self.was_warned(culprit) {
                    match server::restart_without_culprit(&env, status, log) {
                        Ok(false) => {}
                        Ok(true) => {
                            // One part less, so this is no try that failed.
                            self.watchdog.restarts.pop();
                            return true;
                        }
                        Err(e) => {
                            log(&format!("ERROR: {e}"));
                            return true;
                        }
                    }
                }
                log(match culprit.map(|c| c.how) {
                    Some(How::Mistake) => {
                        "--- A mistake in a script ended the map: starting the server again ---"
                    }
                    Some(How::GameError { .. }) => {
                        "--- The game ended the map: starting the server again ---"
                    }
                    _ if frozen => "--- The server has not answered for minutes: starting it again ---",
                    _ => "--- The server stopped unexpectedly: starting it again ---",
                });
                match server::restart_crashed(&env, run, again, log) {
                    // Only a word for the user: the server runs without it too.
                    Ok(true) => drop(server::note_mended(&env, run, frozen)),
                    Ok(false) => {}
                    Err(e) => log(&format!("ERROR: {e}")),
                }
                true
            }
            (Care::GiveUp, _) => {
                // Going without the extras cannot help then.
                let known = status
                    .stopped_by
                    .as_ref()
                    .filter(|c| matches!(c.how, How::Mistake | How::GameError { files: true }));
                if known.is_none() && run.is_some() {
                    let env = Env::discover(env.settings.clone());
                    match server::restart_without_extras(&env, status, log) {
                        Ok(false) => server::extras_are_innocent(&env, log),
                        tried => {
                            if let Err(e) = tried {
                                log(&format!("ERROR: {e}"));
                            }
                            self.watchdog.last_try(Instant::now());
                            return true;
                        }
                    }
                }
                log(&match known {
                    Some(Culprit { how: How::GameError { .. }, error, .. }) => format!(
                        "ERROR: the game ends the map every time, so the server is not started again. {}",
                        error.text
                    ),
                    Some(culprit) => format!(
                        "ERROR: a mistake in {} ends the map every time, so the server is not started again.",
                        culprit.whose()
                    ),
                    None => "ERROR: the server keeps crashing, so it is not started again.".into(),
                });
                if open.is_some() {
                    log("It is closed to the internet.");
                    public::close(env, log);
                }
                true
            }
        }
    }

    /// Whether this part ended the map before, in the last day. From now on it
    /// did.
    fn was_warned(&mut self, culprit: Option<&Culprit>) -> bool {
        let Some(part) = culprit.and_then(|c| c.part.as_ref()) else { return false };
        self.warned.retain(|(_, at)| at.elapsed() < DAY);
        let known = self.warned.iter().any(|(warned, _)| warned == part);
        self.warned.push((part.clone(), Instant::now()));
        known
    }

    fn keep_port_open(&mut self, env: &Env, status: &Status, open: Option<&Opening>, log: &dyn Fn(&str)) {
        let here = net::default_local_ip();
        let direct =
            open.filter(|_| status.state != State::Stopped && env.settings.tunnel_address().is_none());
        if let Some(news) = self.vpn.look(direct, here, net::vpn_in_the_way) {
            log(&news);
        }
        let Some(open) = open else {
            self.renewal = Renewal::default();
            return;
        };
        if status.state == State::Stopped {
            return;
        }
        if !self.renewal.is_due(open, status.port, here, Instant::now()) {
            return;
        }
        let answer = public::keep_open(env, log);
        if let Some(news) = self.renewal.asked(status.port, here, Instant::now(), answer) {
            log(&news);
        }
    }
}

pub fn count_players(status: &Status) -> u32 {
    let number = |key: &str| status.info.get(key).and_then(|n| n.parse::<u32>().ok()).unwrap_or(0);
    number("clients").max(number("bots"))
}

/// So many can be on it. What was changed since its start does not count.
pub fn places(status: &Status, s: &Settings) -> u32 {
    status.info.get("sv_maxclients").and_then(|n| n.parse().ok()).unwrap_or(s.max_players.into())
}

/// Looks through all maps on the PC, so not to be asked each time.
fn title_of(env: &Env, map: &str) -> String {
    let maps = Env::discover(env.settings.clone()).content().maps;
    maps.into_iter().find(|m| m.name == map).map_or(map.to_string(), |m| m.title)
}

/// What Discord shows of the server.
fn notice(env: &Env, status: &Status, open: Option<&Opening>, names: &[String], map: &str) -> Notice {
    let s = &server::live::met(env);
    if status.state != State::Running {
        let opens = hours::next_opening(s, Clock::now()).filter(|_| status.state == State::Stopped);
        return Notice { server: s.server_name.clone(), opens, ..Notice::default() };
    }
    let players = count_players(status);
    // Only an address that others can reach helps anybody there.
    let address = s.tunnel_address().or(open.map(|open| open.address.as_str()));
    Notice {
        online: true,
        server: s.server_name.clone(),
        map: map.to_string(),
        players,
        room: places(status, s),
        names: if players == 0 { Vec::new() } else { names.to_vec() },
        opens: None,
        event: event::shown(&env.settings, Clock::now()),
        join: address.filter(|_| s.discord_invite).map(|address| net::connect_to(address, &s.password)),
        cut_off: false,
        record: None,
        last_game: None,
    }
}

/// A rotation with workshop maps is switched by this program rather than the
/// game (see [`server::tool_rotates`]): restart the server on the next map.
fn next_map(env: &Env, log: &dyn Fn(&str)) {
    let env = Env::discover(env.settings.clone());
    let selection = content::select_list(&env.content(), &env.settings.play_list(), &env.settings.mod_id);
    let tool_rotates = selection.map(|s| server::tool_rotates(&s)).unwrap_or(false);
    if !tool_rotates || server::status(&env).state == State::Stopped {
        return;
    }
    std::thread::sleep(GAME_OVER_PAUSE);
    log("--- Game over: changing to the next map of the rotation ---");
    if let Err(e) = server::next_map(&env, log) {
        log(&format!("ERROR: {e}"));
    }
}

/// Reads the player list when somebody wants to know, and removes the banned.
#[derive(Default)]
struct PlayerWatch {
    next: Option<Instant>,
    /// Players the server counted at the last look.
    count: u32,
}

impl PlayerWatch {
    /// `keep_out`: remove banned players, and say so there.
    fn look(
        &mut self,
        env: &Env,
        status: &Status,
        wanted: bool,
        keep_out: Option<&dyn Fn(&str)>,
    ) -> Option<Players> {
        let count = count_players(status);
        if status.state != State::Running || count == 0 {
            *self = PlayerWatch::default();
            return Some(Ok(Vec::new()));
        }
        let banned = if keep_out.is_some() { rcon::banned(&env.data_dir) } else { Vec::new() };
        let due = count != self.count || self.next.is_none_or(|next| Instant::now() >= next);
        if !due || !(wanted || !banned.is_empty()) {
            return None;
        }
        self.count = count;
        let console = server::console(env);
        let found = console.as_ref().map_err(|e| e.to_string());
        let players = found.and_then(|c| c.players().map_err(|e| e.to_string()));
        if let (Some(log), Ok(console), Ok(players)) = (keep_out, &console, &players) {
            for player in players.iter().filter(|p| banned.iter().any(|b| trusted::is_same(&b.id, &p.id))) {
                match console.kick(player) {
                    Ok(()) => log(&format!("{} is banned and was removed.", player.name)),
                    Err(e) => log(&format!("{} is banned: {e}", player.name)),
                }
            }
        }
        self.next = Some(Instant::now() + if players.is_ok() { PLAYERS_INTERVAL } else { PLAYERS_RETRY });
        Some(players)
    }
}

/// Notices when a server crashes or freezes, so that it can be started
/// again.
#[derive(Debug, Default)]
struct Watchdog {
    /// The server seen running.
    seen: Option<Id>,
    /// A restart was asked for and no server has been seen since. The new one
    /// may be gone before anybody looks.
    restarting: bool,
    looks_down: usize,
    /// It has answered since it was started.
    answered: bool,
    /// How long the server has been there without answering.
    silent: Duration,
    last_look: Option<Instant>,
    restarts: Vec<Instant>,
    /// The server at which it gave up.
    given_up: Option<Id>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Care {
    Nothing,
    /// The server is gone and nobody stopped it, or it is `frozen`: start it
    /// again. `again` if that was tried a moment ago.
    Restart {
        again: bool,
        frozen: bool,
    },
    /// It keeps crashing; restarting does not help.
    GiveUp,
}

impl Watchdog {
    /// Looks at a stopped server in a row before the first restart, the second
    /// and the third. At least two: a stop on purpose is between the first and
    /// the second. More later on, so that whatever was in the way can pass.
    const LOOKS: [usize; 3] = [2, 5, 15];
    const WITHIN: Duration = Duration::from_secs(15 * 60);
    /// Silence after which a server counts as frozen: when it has answered
    /// before (a map change takes a minute or so), and while it loads its
    /// first map.
    const SILENT: Duration = Duration::from_secs(5 * 60);
    const SILENT_AT_START: Duration = Duration::from_secs(15 * 60);
    /// The most that counts between two looks. When a PC wakes up, its server
    /// was asleep, not frozen.
    const LONGEST_STEP: Duration = Duration::from_secs(10);

    /// It crashed, and [`Watchdog::look`] starts it again now or after a few
    /// more looks.
    fn cares_for(&self, run: Option<&RunInfo>) -> bool {
        let id = run.map(id);
        id.is_some() && id != self.given_up && (id == self.seen || self.restarting)
    }

    /// Somebody else has just stopped the server to start it again, and it did
    /// not start.
    fn restart_failed(&mut self, now: Instant) {
        *self = Watchdog { restarting: true, restarts: vec![now], ..Watchdog::default() };
    }

    /// Started in the last way that is left. If that crashes too, it is over.
    fn last_try(&mut self, now: Instant) {
        *self = Watchdog { restarting: true, restarts: vec![now; Self::LOOKS.len()], ..Watchdog::default() };
    }

    /// The server is there without a map. That needs care, also when nobody
    /// saw how it came to that, but not once more after giving up.
    fn runs_on(&mut self, run: Option<&RunInfo>) {
        let id = run.map(id);
        if id != self.given_up && id != self.seen {
            (self.seen, self.answered) = (id, false);
        }
    }

    /// `run` is what the last start noted down; stopping the server on
    /// purpose removes it. Only a server that this window saw running is
    /// started again, so opening the program after a reboot starts nothing.
    fn look(&mut self, run: Option<&RunInfo>, state: State, now: Instant) -> Care {
        let id = run.map(id);
        let since = now.saturating_duration_since(self.last_look.replace(now).unwrap_or(now));
        if id.is_none() && state != State::Stopped {
            // Not started by this program, or the note could not be read just now.
            return Care::Nothing;
        }
        if id.is_none() || state != State::Stopped {
            if self.seen != id || state == State::Running {
                self.answered = state == State::Running;
                self.silent = Duration::ZERO;
            }
            self.seen = id;
            self.restarting = false;
            self.looks_down = 0;
        } else if self.seen != id && !self.restarting {
            return Care::Nothing;
        }
        self.restarts.retain(|t| now.saturating_duration_since(*t) < Self::WITHIN);
        let tried = self.restarts.len();
        let frozen = state == State::Starting;
        let needed = match (id, state) {
            (None, _) | (_, State::Running) => false,
            (_, State::Stopped) => {
                self.looks_down += 1;
                self.looks_down >= Self::LOOKS.get(tried).copied().unwrap_or(2)
            }
            (_, State::Starting) => {
                self.silent += since.min(Self::LONGEST_STEP);
                self.silent >= if self.answered { Self::SILENT } else { Self::SILENT_AT_START }
            }
        };
        if !needed {
            return Care::Nothing;
        }
        (self.looks_down, self.silent) = (0, Duration::ZERO);
        if tried >= Self::LOOKS.len() {
            *self = Watchdog { given_up: id, ..Watchdog::default() };
            return Care::GiveUp;
        }
        self.restarts.push(now);
        self.restarting = true;
        Care::Restart { again: tried > 0, frozen }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn a_mistake_does_not_end_the_looking() {
        let said = std::cell::RefCell::new(Vec::new());
        let mut looks = 0;
        looking(
            Duration::ZERO,
            |line| said.borrow_mut().push(line.to_string()),
            || {
                looks += 1;
                assert!(![2, 3].contains(&looks), "a mistake");
                looks < 5
            },
        );
        assert_eq!((looks, said.borrow().len()), (5, 1));
        assert!(said.borrow()[0].contains("a mistake"));
    }

    #[test]
    fn nothing_is_started_while_windows_shuts_down() {
        let said = std::cell::RefCell::new(0);
        let log = |_: &str| *said.borrow_mut() += 1;
        let mut care = Caretaker::default();
        let looks = [false, true, true, false, true].map(|ending| care.waits_for_the_end(ending, &log));
        assert_eq!(looks, [false, true, true, false, true]);
        assert_eq!(said.into_inner(), 2, "once for each time");
    }

    #[test]
    fn the_pc_sleeps_only_when_nobody_needs_it() {
        let env = |s: Settings| Env::new(s, PathBuf::from("data"), Vec::new());
        let home = env(Settings::default());
        let tunnel = env(Settings {
            use_playit: true,
            playit_address: "a.gl.at.ply.gg:1234".into(),
            ..Default::default()
        });
        let status = |state: State, players: u32| Status {
            state,
            pid: Some(1),
            port: 27017,
            managed: true,
            info: [("clients".to_string(), players.to_string())].into(),
            log: None,
            stopped_by: None,
            warnings: Vec::new(),
        };
        let open = Opening { address: "203.0.113.7:27017".into(), port: 27017, mapping: None, vpn: false };
        let run = run(1);
        let mut care = Caretaker::default();
        let look = |care: &mut Caretaker, env: &Env, state, players, open, run| {
            care.awake = care.needs_the_pc_awake(env, &status(state, players), open, run);
            care.awake
        };
        use State::*;
        assert!(!look(&mut care, &home, Starting, 0, None, Some(&run)));
        assert!(!look(&mut care, &home, Running, 0, None, Some(&run)), "nobody plays");
        assert!(look(&mut care, &home, Running, 1, None, Some(&run)));
        assert!(look(&mut care, &home, Starting, 0, None, Some(&run)), "the next map loads");
        assert!(look(&mut care, &home, Stopped, 0, None, Some(&run)), "it crashed");
        assert!(!look(&mut care, &home, Stopped, 0, None, None), "stopped on purpose");
        assert!(!look(&mut care, &home, Stopped, 0, None, Some(&run)), "since the PC was switched off");

        assert!(look(&mut care, &home, Running, 0, Some(&open), Some(&run)), "public");
        assert!(look(&mut care, &tunnel, Running, 0, None, Some(&run)));
        care.watchdog.given_up = Some(id(&run));
        assert!(!look(&mut care, &tunnel, Starting, 0, None, Some(&run)), "it has no map any more");

        let mut watch = Caretaker::that_stays_up();
        assert!(look(&mut watch, &home, Running, 0, None, Some(&run)));
    }

    fn run(pid: u32) -> RunInfo {
        RunInfo {
            pid,
            created: 1,
            exe: PathBuf::new(),
            port: 27017,
            map: String::new(),
            log: PathBuf::new(),
            console_password: String::new(),
            announced: false,
            menu: Vec::new(),
            listens: Default::default(),
            round: None,
            mended: None,
            since: None,
        }
    }

    #[test]
    fn a_part_gets_one_more_chance_a_day() {
        let culprit = |part: Option<&str>| Culprit {
            error: ScriptError { file: String::new(), line: 0, text: String::new(), stops: true },
            part: part.map(|name| Part::ScriptMod(name.into())),
            how: How::Crash,
            report: None,
        };
        let mut care = Caretaker::default();
        assert!(!care.was_warned(None) && !care.was_warned(Some(&culprit(None))));
        assert!(!care.was_warned(Some(&culprit(Some("a")))) && !care.was_warned(Some(&culprit(Some("b")))));
        assert!(care.was_warned(Some(&culprit(Some("a")))));
    }

    #[test]
    fn only_one_is_in_charge_and_the_next_takes_over() {
        let tmp = tempfile::tempdir().unwrap();
        let (mut first, mut second) = (Caretaker::default(), Caretaker::default());
        assert!(first.in_charge(tmp.path()) && !second.in_charge(tmp.path()));
        assert!(first.in_charge(tmp.path()), "stays in charge");
        drop(first);
        assert!(second.in_charge(tmp.path()));
        assert!(!Caretaker::default().in_charge(&tmp.path().join("missing")));
    }

    #[test]
    fn a_crash_is_told_from_a_stop() {
        let start = Instant::now();
        let mut dog = Watchdog::default();
        // Left over from before a reboot: never seen running by this window.
        for _ in 0..3 {
            assert_eq!(dog.look(Some(&run(1)), State::Stopped, start), Care::Nothing);
        }

        // Stopped on purpose: the process goes first, then the note.
        dog.look(Some(&run(2)), State::Running, start);
        assert_eq!(dog.look(Some(&run(2)), State::Stopped, start), Care::Nothing);
        assert_eq!(dog.look(None, State::Stopped, start), Care::Nothing);

        // Looks until something is to be done; gives the number of looks too.
        let wait = |dog: &mut Watchdog, pid: u32, now: Instant| {
            (1..100).find_map(|n| match dog.look(Some(&run(pid)), State::Stopped, now) {
                Care::Nothing => None,
                care => Some((n, care)),
            })
        };
        // Crashes: started again three times, each time a little later. Then it gives up.
        dog.look(Some(&run(3)), State::Starting, start);
        assert_eq!(wait(&mut dog, 3, start), Some((2, Care::Restart { again: false, frozen: false })));
        // The start itself failed: the note is still the old one.
        assert_eq!(wait(&mut dog, 3, start), Some((5, Care::Restart { again: true, frozen: false })));
        // It started, and was gone before anybody looked.
        assert_eq!(wait(&mut dog, 4, start), Some((15, Care::Restart { again: true, frozen: false })));
        dog.look(Some(&run(5)), State::Running, start);
        assert_eq!(wait(&mut dog, 5, start), Some((2, Care::GiveUp)));
        assert_eq!(wait(&mut dog, 5, start), None, "that was the last word");

        // Alive without a map, and that before anybody looked. The last word
        // stays the last one.
        dog.runs_on(Some(&run(5)));
        assert_eq!(wait(&mut dog, 5, start), None);
        dog.runs_on(Some(&run(9)));
        assert_eq!(wait(&mut dog, 9, start), Some((2, Care::Restart { again: false, frozen: false })));
        dog = Watchdog::default();

        // Given one last way to run: a single crash ends that.
        dog.last_try(start);
        dog.look(Some(&run(10)), State::Running, start);
        assert_eq!(wait(&mut dog, 10, start), Some((2, Care::GiveUp)));
        // It ran for long enough: all chances again.
        dog.last_try(start);
        let later = start + Watchdog::WITHIN;
        dog.look(Some(&run(11)), State::Running, later);
        assert_eq!(wait(&mut dog, 11, later), Some((2, Care::Restart { again: false, frozen: false })));
        dog = Watchdog::default();

        // Stopped by the user while a restart was due.
        dog.look(Some(&run(6)), State::Running, start);
        assert_eq!(wait(&mut dog, 6, start), Some((2, Care::Restart { again: false, frozen: false })));
        assert_eq!(dog.look(None, State::Stopped, start), Care::Nothing);
        assert_eq!(wait(&mut dog, 6, start), None);

        // The daily restart did not get it going: tried again, a little later.
        let mut dog = Watchdog::default();
        dog.restart_failed(start);
        assert_eq!(wait(&mut dog, 7, start), Some((5, Care::Restart { again: true, frozen: false })));

        // Frozen after it had answered. Loading a map is no reason yet.
        let mut dog = Watchdog::default();
        let frozen_after = |dog: &mut Watchdog, run: Option<&RunInfo>, step: u64| {
            let mut now = start;
            dog.look(run, State::Starting, now);
            for _ in 0..1000 {
                now += Duration::from_secs(step);
                match dog.look(run, State::Starting, now) {
                    Care::Nothing => {}
                    care => return (care, now - start),
                }
            }
            (Care::Nothing, Duration::ZERO)
        };
        let frozen = Care::Restart { again: false, frozen: true };
        dog.look(Some(&run(8)), State::Running, start);
        assert_eq!(frozen_after(&mut dog, Some(&run(8)), 3), (frozen, Watchdog::SILENT));
        // A first map may take longer.
        let mut dog = Watchdog::default();
        assert_eq!(frozen_after(&mut dog, Some(&run(9)), 3), (frozen, Watchdog::SILENT_AT_START));
        // The PC sleeps for an hour between two looks: 30 looks, not one.
        let mut dog = Watchdog::default();
        dog.look(Some(&run(8)), State::Running, start);
        assert_eq!(frozen_after(&mut dog, Some(&run(8)), 3600).1, Duration::from_secs(30 * 3600));
        // The next map is up in time: counts from zero.
        let mut dog = Watchdog::default();
        dog.look(Some(&run(8)), State::Running, start);
        for minute in 0..60 {
            for second in (0..60).step_by(5) {
                let state = if minute % 4 == 0 { State::Running } else { State::Starting };
                let at = start + Duration::from_secs(minute * 60 + second);
                assert_eq!(dog.look(Some(&run(8)), state, at), Care::Nothing);
            }
        }
        // The note cannot be read for a moment: no reason to forget anything.
        let mut dog = Watchdog::default();
        dog.look(Some(&run(8)), State::Running, start);
        dog.look(None, State::Starting, start);
        assert_eq!(frozen_after(&mut dog, Some(&run(8)), 3), (frozen, Watchdog::SILENT));
        // Not started by this program: left alone.
        assert_eq!(frozen_after(&mut Watchdog::default(), None, 3).0, Care::Nothing);

        // A crash long after the last one starts counting again.
        let mut dog = Watchdog { restarts: vec![start; 2], ..Default::default() };
        let later = start + Watchdog::WITHIN * 2;
        dog.look(Some(&run(7)), State::Running, later);
        assert_eq!(wait(&mut dog, 7, later), Some((2, Care::Restart { again: false, frozen: false })));
    }
}

//! `BoiiiServerMaker.exe`: the main window.
//!
//! Drawn with egui, so it looks the same on every PC. If the graphics
//! driver cannot run it, the classic window (`BoiiiServerMakerClassic.exe`)
//! is started instead.
//!
//! How the pieces fit together:
//!
//! * [`App`] (this file) holds all window state and is drawn once per frame.
//! * `pages/` draws the sidebar, the status header and one module per tab.
//!   Drawing never does slow work: buttons only push an [`actions::Action`].
//! * `actions.rs` carries those actions out after the frame is drawn.
//! * `background.rs` runs slow work (setup, start, network checks) on worker
//!   threads, which report back through [`background::Message`]s.
#![windows_subsystem = "windows"]

mod actions;
mod background;
mod icons;
mod overlay;
mod pages;
mod shell;
mod theme;
mod thumbs;
mod widgets;

use actions::Action;
use background::{Message, Wanted};
use bsm_core::changes::{self, Change};
use bsm_core::content::{Item, Needed};
use bsm_core::departures::Departure;
use bsm_core::icon::ServerIcon;
use bsm_core::joining::Reach;
use bsm_core::left_out::LeftOut;
use bsm_core::netcheck::Level;
use bsm_core::newer::Newer;
use bsm_core::next_step::{Look, Step};
use bsm_core::phone::Reach as PhoneReach;
use bsm_core::public::Opening;
use bsm_core::rcon::{self, Banned, Player};
use bsm_core::saves::Save;
use bsm_core::scores::{self, Game};
use bsm_core::script_errors::ScriptError;
use bsm_core::script_mods::ScriptMod;
use bsm_core::server::live::Running;
use bsm_core::server::{self, Check, Mended, Seen, State, Status};
use bsm_core::server_log::Line;
use bsm_core::servers::Known;
use bsm_core::settings::Settings;
use bsm_core::tunnel::Found;
use bsm_core::visits::Visit;
use bsm_core::{
    autostart, content, crash, install, lag, net, paths, reached, sent_invite, servers, tray, update,
    APP_TITLE, VERSION,
};
use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
use eframe::{egui, egui_wgpu, wgpu};
use pages::Picker;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use theme::{apply_style, BG, WARN};
use widgets::keyboard;
use widgets::{focus_what_is_there, icon_label};
use windows_sys::Win32::Foundation::HWND;

/// The icon at the top left; the window's own one is in the .exe (`build.rs`).
const ICON_PNG: &[u8] = include_bytes!("../../../../assets/branding/icon.png");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Host,
    Rules,
    Mods,
    Cheats,
    Friends,
    Automation,
    Scores,
    Setup,
    Log,
}

/// What a fresh look at the PC found.
#[derive(Default, Clone)]
struct Discovery {
    checks: Vec<Check>,
    maps: Vec<Item>,
    mods: Vec<Item>,
    script_mods: Vec<ScriptMod>,
    /// Scripts somebody put into the server folder by hand.
    by_hand: Vec<String>,
    server_dir: PathBuf,
    game_dir: Option<PathBuf>,
    /// Bytes that "Repair files" would free.
    room_to_free: u64,
    /// Server files, client and Zombies files are in place.
    ready: bool,
    /// What to do first if they are not.
    next: Option<Step>,
    /// How far Steam is with what a server needs.
    steam: Look,
}

impl Discovery {
    /// The display title of a map ("Shadows of Evil" for `zm_zod`), or the
    /// internal name of a Workshop map that is not installed.
    fn map_title(&self, name: &str) -> String {
        match self.maps.iter().find(|m| m.name == name) {
            Some(map) => map.title.clone(),
            None => content::official_title(name).unwrap_or(name).to_string(),
        }
    }
}

/// A short note at the bottom of the window. It goes away by itself.
struct Toast {
    text: String,
    since: Instant,
    undo: Option<Change>,
}

/// What the running server process uses.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Vitals {
    /// In bytes.
    memory: u64,
    /// Seconds since 1970.
    started: u64,
}

/// Jobs that change something, by their title.
fn must_finish(job: &str) -> bool {
    const JOBS: [&str; 8] = [
        "Go public",
        "Close to the internet",
        "Start server",
        "Stop server",
        "Restart server",
        "Start with Windows",
        "Setup",
        "Repair files",
    ];
    JOBS.contains(&job)
}

/// A question or notice shown over the window.
struct Dialog {
    title: String,
    text: String,
    yes: &'static str,
    no: Option<&'static str>,
    /// Neither of the two is possible too. Without that, Esc says no.
    cancel: bool,
    reply: Option<Sender<bool>>,
}

/// What the user is asked before the window closes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Closing {
    /// A job would stop halfway. Yes: close all the same.
    Halfway,
    /// The server is running. Yes: it goes on. No: stop it first.
    Server,
}

/// For [`App::queued`], not for `--do`.
const STOP_AND_CLOSE: &str = "stop and close";

impl Dialog {
    fn before_closing(job: &str) -> Self {
        Dialog {
            title: "Close now?".into(),
            text: format!("\"{job}\" is not finished yet. If you close the window now, it stops halfway."),
            yes: "Close anyway",
            no: Some("Keep it open"),
            cancel: false,
            reply: None,
        }
    }

    fn about_the_server(public: bool) -> Self {
        let port = if public { ", keeps the router's port open" } else { "" };
        Dialog {
            title: "The server is still running".into(),
            text: format!(
                "It can go on without this window. The program then looks after it in the background: it \
                 starts the server again after a crash{port} and does what the Automation page says.\n\nAn \
                 icon near the clock shows that it runs. Click it to open this program again; its menu \
                 (right-click) can stop the server."
            ),
            yes: "Keep it running",
            no: Some("Stop the server"),
            cancel: true,
            reply: None,
        }
    }

    /// A message with a single OK button.
    fn notice(title: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into().replace("\r\n", "\n");
        Dialog { title: title.into(), text, yes: "OK", no: None, cancel: false, reply: None }
    }
}

struct App {
    /// This window, for Windows itself.
    window: HWND,
    /// Settings as edited in the window.
    settings: Settings,
    /// `settings` as they were when they were last saved; compared with them to autosave.
    saved: Settings,
    /// What the settings file had in it when this window last wrote or read it.
    on_disk: Settings,
    /// The last changes of them, the newest first.
    changes: Vec<Change>,
    phone_page: PhoneReach,
    /// The QR code for the phone and the link in it, when they are to be seen.
    phone_code: Option<(Vec<Vec<bool>>, String)>,
    /// It was just asked for, so the page scrolls to it.
    find_phone_code: bool,
    /// Show more than the first few.
    all_changes: bool,
    /// What is wrong with the settings file, if it cannot be read.
    damage: Option<String>,
    /// A drive that the server writes to is nearly full.
    little_room: Option<String>,
    /// The settings were changed elsewhere, so the maps and mods may be others.
    look_again: bool,
    /// Why the edited settings cannot be saved yet, shown under the page.
    settings_error: Option<String>,

    tab: Tab,
    discovery: Discovery,
    /// Set once the first look at the PC has come back.
    discovered: bool,
    status: Option<Status>,
    /// How players on the internet reach the server, while it is public.
    public: Option<Opening>,
    /// This PC's addresses, kept up to date by the status poller.
    addresses: Vec<net::Addr>,
    /// Who is in the game, or why that cannot be told.
    players: Vec<Player>,
    players_error: Option<String>,
    banned: Vec<Banned>,
    vitals: Option<Vitals>,
    /// The server that this window saw last, until it is stopped on purpose.
    seen: Option<Seen>,
    /// What the running server read when it was started.
    runs: Option<Running>,
    /// Mistakes in game scripts, with the script mod they belong to.
    script_errors: Vec<(ScriptError, Option<String>)>,
    /// Parts that the server goes without, because they ended the map.
    left_out: Vec<LeftOut>,
    /// Maps and mods of the running server that have a newer version.
    newer: Vec<Newer>,
    /// Near the clock, while the server runs.
    icon: Arc<Mutex<ServerIcon>>,
    /// Who played here and when, the newest last.
    visits: Vec<Visit>,
    /// Who left the server, the newest last.
    departures: Vec<Departure>,
    /// Somebody tries to join so often that BOIII does not listen.
    too_often: bool,
    /// The server crashed and was started again, until the user has read it.
    mended: Option<Mended>,
    /// The version before the last update, until the user has read about it.
    updated_from: Option<String>,
    /// The address that friends have, when the server is at another one now.
    old_invite: Option<String>,
    /// When somebody was last seen who came in over the internet.
    reached: Option<u64>,
    /// Whether the server answers through the tunnel, if somebody looked lately.
    tunnel: Option<Found>,
    /// "Go public" found no way in, so a tunnel is the next thing to try.
    no_way_in: bool,
    /// The invite that friends have holds a password that was changed since.
    old_password: bool,
    /// Strangers can join and open the mod menu.
    strangers: bool,
    /// The Windows Firewall keeps everybody else out, as far as that was looked at.
    kept_out: bool,
    /// A look at the firewall is going on.
    firewall_looked_at: Arc<AtomicBool>,
    /// A newer version of this program.
    update: Option<String>,
    /// The setup program has installed this copy, and can put a newer one in
    /// its place.
    installed: bool,
    /// What had the keyboard's focus before a dialog came up.
    focus: Option<egui::Id>,
    /// The message being typed for the players.
    message: String,
    /// Windows opens this window at sign-in.
    starts_with_windows: bool,
    /// Windows shows no notifications of any program.
    notifications_off: bool,
    /// Tells the status poller that the player list is on screen.
    players_visible: Arc<AtomicBool>,
    /// Last server state seen, so state changes can be written to the log.
    last_state: Option<State>,
    log: Vec<String>,
    /// Title of the job running on a worker thread, if any.
    busy: Option<String>,
    /// Answer to "keep it open?" when closed in the middle of a job.
    closing: Option<(Closing, Receiver<bool>)>,
    close_anyway: bool,

    /// Worker threads send their results here.
    tx: Sender<Message>,
    rx: Receiver<Message>,
    dialog: Option<Dialog>,
    toast: Option<Toast>,

    net_findings: Option<Vec<(Level, String)>>,
    net_check_running: bool,
    lag_findings: Option<lag::Found>,
    /// The server and the map that they are about.
    lag_of: Option<(Option<u32>, Option<String>)>,
    lag_check_running: bool,
    /// Map name -> picture file (`None` while there is none, or none yet).
    pictures: HashMap<String, Option<PathBuf>>,
    /// The map gallery, while it is open, and what is searched in it.
    picker: Option<Picker>,
    map_search: String,
    preset_name: String,
    /// All servers of this PC, if there is more than this one.
    servers: Vec<Known>,
    /// Name for another one.
    new_server: String,
    scores: Vec<Game>,
    scores_shown: pages::Scores,
    log_search: String,
    /// What the server said, and whether the Log page shows that (1) or what
    /// this program did (0).
    server_log: Vec<Line>,
    log_view: usize,
    server_log_visible: Arc<AtomicBool>,
    /// The command being typed for the server, and the ones before.
    console_line: String,
    console_history: Vec<String>,
    console_at: usize,
    saves: Vec<Save>,
    /// Actions named on the command line (`--do start`), carried out once the window is ready.
    queued: Vec<String>,
    /// Tells the watcher that the server files are not on this PC yet.
    waiting: Arc<Mutex<Option<Wanted>>>,
    /// Some have come since: time to go on when there is nothing more to get.
    files_came: bool,
    /// What the server files were needed for: Go public, and not Start server.
    wants_public: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_style(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let data = paths::data_dir();
        let settings = Settings::load(&data);
        let (tx, rx) = channel();
        // BSM_START_TAB opens a given page first (used for screenshots and support).
        let tab = match std::env::var("BSM_START_TAB").unwrap_or_default().to_lowercase().as_str() {
            "rules" => Tab::Rules,
            "mods" => Tab::Mods,
            "cheats" => Tab::Cheats,
            "automation" => Tab::Automation,
            "friends" => Tab::Friends,
            "setup" => Tab::Setup,
            "scores" => Tab::Scores,
            "log" => Tab::Log,
            _ => Tab::Host,
        };
        let window = match cc.window_handle().map(|handle| handle.as_raw()) {
            Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as HWND,
            _ => std::ptr::null_mut(),
        };
        bsm_core::window_icon::set(window as isize);
        let exe = std::env::current_exe().unwrap_or_default();
        let mut log = vec![format!("{APP_TITLE} {VERSION} - data folder: {}", data.display())];
        if autostart::follow(&exe, &data) {
            log.push(
                "This program was moved. \"Start with Windows\" opens it from its new folder now.".into(),
            );
        }
        let handle = window as isize;
        let show_window = move || {
            tray::bring_to_front(handle);
            Ok(())
        };
        let to_log: Sender<Message> = tx.clone();
        let note = move |line: &str| drop(to_log.send(Message::Log(line.into())));
        let mut app = App {
            window,
            icon: Arc::new(Mutex::new(ServerIcon::new(&data, show_window, note))),
            on_disk: settings.clone(),
            changes: changes::list(&data),
            phone_page: PhoneReach::Off,
            phone_code: None,
            find_phone_code: false,
            all_changes: false,
            damage: None,
            little_room: None,
            look_again: false,
            saved: settings.clone(),
            settings,
            tab,
            discovery: Discovery::default(),
            discovered: false,
            status: None,
            public: None,
            addresses: net::addresses(),
            players: Vec::new(),
            players_error: None,
            banned: rcon::banned(&data),
            vitals: None,
            seen: None,
            runs: None,
            script_errors: Vec::new(),
            newer: Vec::new(),
            visits: Vec::new(),
            departures: Vec::new(),
            too_often: false,
            mended: None,
            updated_from: update::has_come_from(&paths::data_dir()),
            old_invite: None,
            reached: None,
            tunnel: None,
            no_way_in: false,
            old_password: false,
            strangers: false,
            kept_out: false,
            firewall_looked_at: Arc::default(),
            update: update::known(&data),
            installed: update::can_install(&paths::exe_dir()),
            left_out: Vec::new(),
            focus: None,
            message: String::new(),
            starts_with_windows: false,
            notifications_off: false,
            players_visible: Arc::default(),
            last_state: None,
            log,
            busy: None,
            closing: None,
            close_anyway: false,
            tx,
            rx,
            dialog: None,
            toast: None,
            net_findings: None,
            net_check_running: false,
            lag_findings: None,
            lag_of: None,
            lag_check_running: false,
            pictures: HashMap::new(),
            picker: None,
            map_search: String::new(),
            preset_name: String::new(),
            servers: Vec::new(),
            new_server: String::new(),
            settings_error: None,
            scores: scores::best(scores::load(&data)),
            scores_shown: pages::Scores::default(),
            log_search: String::new(),
            server_log: Vec::new(),
            log_view: 0,
            server_log_visible: Arc::default(),
            console_line: String::new(),
            console_history: Vec::new(),
            console_at: 0,
            saves: Vec::new(),
            queued: {
                let args: Vec<String> = std::env::args().collect();
                args.windows(2).filter(|w| w[0] == "--do").map(|w| w[1].to_lowercase()).collect()
            },
            waiting: Arc::default(),
            files_came: false,
            wants_public: false,
        };
        app.look_at_startup();
        app.start_status_poller(cc.egui_ctx.clone());
        app.start_server_log(cc.egui_ctx.clone());
        app.start_update_look(cc.egui_ctx.clone());
        app.start_steam_look(cc.egui_ctx.clone());
        app.start_servers_look(cc.egui_ctx.clone());
        app.refresh(&cc.egui_ctx);
        app
    }

    fn running(&self) -> bool {
        self.status.as_ref().map(|s| s.state != State::Stopped).unwrap_or(false)
    }

    fn server_port(&self) -> u16 {
        self.status
            .as_ref()
            .filter(|s| s.state != State::Stopped)
            .map(|s| s.port)
            .unwrap_or(self.settings.port)
    }

    /// The way in for players on the internet, while the server runs.
    fn open_to_internet(&self) -> Option<&Opening> {
        self.public.as_ref().filter(|_| self.running())
    }

    /// The settings as somebody who joins now meets them.
    fn met(&self) -> Settings {
        match self.runs.as_ref().filter(|_| self.running()) {
            Some(runs) => runs.met(&self.settings),
            None => self.settings.clone(),
        }
    }

    fn needed_by_players(&self) -> Needed {
        content::needed(&self.discovery.maps, &self.discovery.mods, &self.met())
    }

    /// The command a friend pastes into the game console.
    fn invite(&self) -> String {
        let port = self.server_port();
        let password = self.met().password;
        let public = self.open_to_internet().map(|o| o.address.as_str());
        if let Some(address) = self.settings.tunnel_address().or(public) {
            return net::connect_to(address, &password);
        }
        let ip =
            net::preferred(&self.addresses).map(|a| a.ip.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        net::connect_command(&ip, port, &password)
    }

    fn reach(&self) -> Reach {
        Reach::of(&self.settings, self.running(), self.open_to_internet().is_some())
    }

    /// That the way to the server is open, if it is known.
    fn proof(&self) -> Option<String> {
        let tunnel = self.tunnel.as_ref().filter(|found| found.works());
        tunnel.map(|found| found.describe(self.server_port())).or(self.reached.map(reached::proof))
    }

    /// Who cannot use that command.
    fn limit_of_invite(&self) -> Option<&'static str> {
        if self.settings.tunnel_address().is_some() || self.open_to_internet().is_some() {
            return None;
        }
        net::limit_of_invite(net::preferred(&self.addresses)?.kind)
    }

    /// It can be switched off in Windows too.
    fn look_at_startup(&mut self) {
        self.starts_with_windows = std::env::current_exe().is_ok_and(|exe| autostart::is_on(&exe));
    }

    /// The invite is on the clipboard, on its way to the friends.
    fn invite_was_copied(&mut self, ctx: &egui::Context) {
        let (data, password) = (paths::data_dir(), self.met().password);
        if self.settings.tunnel_address().is_some() {
            sent_invite::note_password(&data, &password);
        } else if let Some(open) = self.open_to_internet() {
            sent_invite::note(&data, &open.address, &password);
        } else if let Some(here) = net::preferred(&self.addresses) {
            sent_invite::note_at_home(&data, here, self.server_port(), &password);
        }
        self.old_invite = None;
        self.old_password = false;
        self.look_at_firewall(ctx);
    }

    /// Some jobs should not end halfway, such as opening the router's port, and
    /// a running server should not lose its care by accident.
    fn ask_before_closing(&mut self, ctx: &egui::Context) {
        match self.closing.as_ref().map(|(what, answer)| (*what, answer.try_recv())) {
            Some((_, Ok(true))) => return self.leave(ctx),
            Some((Closing::Server, Ok(false))) => {
                self.closing = None;
                self.queued.insert(0, STOP_AND_CLOSE.into());
            }
            Some((_, Err(TryRecvError::Empty))) | None => {}
            Some(_) => self.closing = None,
        }
        if self.close_anyway || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        // A job that waits for an answer is not in the middle of anything.
        let waits = self.dialog.is_some() && self.closing.is_none();
        let job = self.busy.clone().filter(|job| must_finish(job) && !waits);
        let (what, question) = if let Some(job) = job {
            (Closing::Halfway, Dialog::before_closing(&job))
        } else if self.has_own_server() && !install::is_closing_windows() {
            (Closing::Server, Dialog::about_the_server(self.open_to_internet().is_some()))
        } else {
            return self.leave_the_opening_hours();
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        if self.closing.is_none() {
            let (reply, answer) = channel();
            self.dialog = Some(Dialog { reply: Some(reply), ..question });
            self.closing = Some((what, answer));
        }
    }

    /// A server that this program started is running.
    fn has_own_server(&self) -> bool {
        self.status.as_ref().is_some_and(|s| s.managed && s.state != State::Stopped)
    }

    /// Closes the window. A running server is looked after without it.
    fn leave(&mut self, ctx: &egui::Context) {
        self.closing = None;
        self.close_anyway = true;
        if self.has_own_server() {
            if let Err(e) = bsm_core::background::start(&paths::exe_dir(), &paths::data_dir()) {
                let text = format!(
                    "{e}\n\nThe server runs on, but nobody looks after it then. If that is all right, close \
                     the window again."
                );
                self.dialog = Some(Dialog::notice("That did not work", text));
                return;
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// The window closes while the server is stopped: somebody has to be there
    /// at the opening time, or for the phone.
    pub(crate) fn leave_the_opening_hours(&self) {
        if bsm_core::background::waits(&self.on_disk) && !install::is_closing_windows() {
            let _ = bsm_core::background::start(&paths::exe_dir(), &paths::data_dir());
        }
    }

    /// After a dialog or the gallery: back to where the keyboard was.
    fn focus_again(&self, ctx: &egui::Context) {
        if let Some(widget) = self.focus {
            ctx.memory_mut(|m| m.request_focus(widget));
        }
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast { text: text.into(), since: Instant::now(), undo: None });
    }

    /// For what is quickly pressed by mistake: with a button that sets it back.
    /// The settings were `before`.
    fn toast_with_undo(&mut self, text: impl Into<String>, before: &Settings) {
        self.toast(text);
        if let Some(toast) = &mut self.toast {
            toast.undo = Change::between(before, &self.settings);
        }
    }

    /// Files dropped on the window become script mods.
    fn take_dropped_files(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        let files: Vec<PathBuf> = dropped.into_iter().filter_map(|file| file.path).collect();
        if !files.is_empty() && self.dialog.is_none() {
            actions.push(Action::AddScriptMods(files));
        }
    }

    /// Saves the settings shortly after they change, when they are valid.
    fn autosave(&mut self) {
        if self.settings == self.saved || self.busy.is_some() {
            return;
        }
        let mut s = self.settings.clone();
        s.sanitize();
        match server::validate_settings(&s) {
            Ok(()) => {
                self.settings_error = None;
                self.follow_file();
                let mut s = self.settings.clone();
                s.sanitize();
                if s.save(&paths::data_dir()).is_ok() {
                    self.on_disk = s;
                    self.saved = self.settings.clone();
                    self.changes = changes::list(&paths::data_dir());
                }
            }
            Err(e) => self.settings_error = Some(e.to_string()),
        }
    }

    /// `BoiiiServerMaker.exe --do start` (also public, stop, resume, setup, netcheck, favorite, report),
    /// for shortcuts and scripts. Runs one queued action whenever the window is idle.
    fn run_queued_action(&mut self, ctx: &egui::Context) {
        let idle = self.discovered && self.busy.is_none() && self.dialog.is_none();
        if idle && self.files_came && self.discovery.next == Some(Step::Setup) {
            self.files_came = false;
            if !self.running() {
                self.perform(ctx, Action::GoOn);
                return;
            }
        }
        if !idle || self.queued.is_empty() {
            return;
        }
        let action = match self.queued.remove(0).as_str() {
            "start" => Action::Start,
            "public" => Action::GoPublic,
            "stop" => Action::Stop,
            STOP_AND_CLOSE => Action::StopAndClose,
            autostart::ACTION | autostart::IN_THE_WINDOW => Action::Resume,
            "setup" => Action::Setup,
            "netcheck" => Action::NetCheck,
            "lag" => Action::LagCheck,
            "favorite" => Action::Favorite,
            "report" => Action::Report,
            _ => return,
        };
        self.perform(ctx, action);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_messages(ctx);
        self.ask_before_closing(ctx);
        self.players_visible.store(self.tab == Tab::Host, Ordering::Relaxed);
        self.server_log_visible.store(self.tab == Tab::Log && self.log_view == 1, Ordering::Relaxed);
        let mut actions = Vec::new();
        self.take_dropped_files(ctx, &mut actions);
        self.shortcuts(ctx);
        if self.dialog.is_none() && self.picker.is_none() {
            self.focus = ctx.memory(|m| m.focused());
        }

        self.sidebar(ctx, &mut actions);
        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG).inner_margin(egui::Margin::same(16.0)))
            .show(ctx, |ui| {
                ui.add_enabled_ui(self.dialog.is_none() && self.picker.is_none(), |ui| {
                    self.header(ui, ctx, &mut actions);
                    ui.add_space(12.0);
                    self.restart_notice(ui, &mut actions);
                    if let Some(e) = &self.settings_error {
                        icon_label(ui, icons::WARNING, &format!("Not saved yet: {e}"), 14.5, WARN);
                    }
                    // Each page keeps its own place.
                    let area = egui::ScrollArea::vertical().id_salt(self.tab as usize);
                    let page = area.auto_shrink([false, false]).show(ui, |ui| {
                        match self.tab {
                            Tab::Host => self.host_page(ui, ctx, &mut actions),
                            Tab::Rules => self.rules_page(ui),
                            Tab::Mods => self.mods_page(ui, &mut actions),
                            Tab::Cheats => self.cheats_page(ui, &mut actions),
                            Tab::Friends => self.friends_page(ui, &mut actions),
                            Tab::Automation => self.automation_page(ui, &mut actions),
                            Tab::Scores => self.scores_page(ui, &mut actions),
                            Tab::Setup => self.setup_page(ui, &mut actions),
                            Tab::Log => self.log_page(ui, &mut actions),
                        }
                        keyboard(ui);
                    });
                    // egui's Tab key stops here when the page is longer than the window.
                    let words = "The page. Page Up and Page Down scroll it.";
                    ctx.accesskit_node_builder(page.id.with("area"), |node| node.set_name(words));
                });
            });
        self.map_gallery(ctx);
        self.draw_overlays(ctx, &mut actions);

        for action in actions {
            self.perform(ctx, action);
        }
        self.run_queued_action(ctx);
        focus_what_is_there(ctx);
        if bsm_core::router::is_trial() {
            ctx.output_mut(|out| out.copied_text.clear());
        }
        self.autosave();
        if self.look_again && self.busy.is_none() && self.settings_error.is_none() {
            self.refresh(ctx);
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.icon.lock().unwrap_or_else(|e| e.into_inner()).close();
        if self.settings == self.saved {
            return;
        }
        self.follow_file();
        let mut s = self.settings.clone();
        s.sanitize();
        if server::validate_settings(&s).is_ok() {
            let _ = s.save(&paths::data_dir());
        }
    }
}

/// Starts the classic window when this one cannot be shown.
fn fall_back_to_classic() {
    let classic = paths::exe_dir().join("BoiiiServerMakerClassic.exe");
    if classic.is_file() {
        let _ = std::process::Command::new(classic).spawn();
    }
}

/// The ways to draw the window, in the order in which they are tried.
///
/// DirectX 12 is part of Windows, so it also works with a basic display driver
/// and over Remote Desktop. It takes the graphics card that uses the least
/// power: the other one is free for a game on the same PC.
fn ways_to_draw() -> [(&'static str, eframe::Renderer, egui_wgpu::WgpuConfiguration); 3] {
    // Without this, hundreds of megabytes are set aside, as for a game.
    let small = || {
        let usual = egui_wgpu::WgpuConfiguration::default();
        let describe = usual.device_descriptor.clone();
        let memory_hints = wgpu::MemoryHints::MemoryUsage;
        egui_wgpu::WgpuConfiguration {
            device_descriptor: Arc::new(move |card| wgpu::DeviceDescriptor {
                memory_hints: memory_hints.clone(),
                ..describe(card)
            }),
            ..usual
        }
    };
    let directx = egui_wgpu::WgpuConfiguration {
        supported_backends: wgpu::Backends::DX12,
        power_preference: wgpu::PowerPreference::LowPower,
        ..small()
    };
    let vulkan = egui_wgpu::WgpuConfiguration { supported_backends: wgpu::Backends::VULKAN, ..small() };
    [
        ("DirectX 12", eframe::Renderer::Wgpu, directx),
        ("Vulkan", eframe::Renderer::Wgpu, vulkan),
        ("OpenGL", eframe::Renderer::Glow, small()),
    ]
}

fn main() {
    server::keep_output_if_asked();
    if let Err(e) = servers::choose_from_arguments() {
        let notice = rfd::MessageDialog::new().set_level(rfd::MessageLevel::Error).set_title(APP_TITLE);
        notice.set_description(e.to_string()).show();
        return;
    }
    if std::env::args().any(|a| a == "--classic") {
        fall_back_to_classic();
        return;
    }
    crash::write_down(paths::data_dir());
    // Windows has started: the server comes back without a window.
    let to_resume = servers::arguments() == ["--do", autostart::ACTION];
    if to_resume && bsm_core::background::resume(&paths::exe_dir(), &paths::data_dir()).is_ok() {
        return;
    }
    // If none of the ways to draw it works, the classic window opens.
    let mut errors: Vec<String> = Vec::new();
    for (way, renderer, wgpu_options) in ways_to_draw() {
        let viewport = egui::ViewportBuilder::default()
            .with_title(servers::window_title(servers::current().as_deref()))
            .with_inner_size([1120.0, 800.0])
            .with_min_inner_size([940.0, 620.0])
            .with_drag_and_drop(true)
            .with_icon(egui::IconData::default()); // none of egui's: see `window_icon`
        let options = eframe::NativeOptions { renderer, wgpu_options, viewport, ..Default::default() };
        // A mistake while it is open brings it back too: the server may need it.
        let before = errors.last().cloned();
        let create: eframe::AppCreator = Box::new(move |cc| {
            let mut app = App::new(cc);
            if let Some(why) = before {
                app.log.push(format!("ERROR: this window was opened again. {why}"));
                app.queued.clear(); // `--do` was for the first one
            }
            Ok(Box::new(app))
        });
        match crash::contained(|| eframe::run_native(APP_TITLE, options, create)) {
            Ok(Ok(())) => return,
            Ok(Err(e)) => errors.push(format!("{way}: {e}")),
            Err(e) => errors.push(format!("{way}: {e}")),
        }
    }
    // Keep the reason, so a support question can be answered.
    let _ = std::fs::write(
        paths::data_dir().join("window-error.txt"),
        format!(
            "The main window could not be shown.\r\n{}\r\nThe classic window was started instead.\r\n",
            errors.join("\r\n")
        ),
    );
    fall_back_to_classic();
}

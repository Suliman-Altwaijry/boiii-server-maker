//! What the buttons do. Pages push an [`Action`] while drawing; [`App::perform`]
//! carries it out once the frame is finished.
//!
//! Quick actions run right here. Slow ones are handed to [`App::run_job`] as a
//! job function, which runs on a worker thread.

use crate::background::{JobResult, Message};
use crate::shell::{open_in_explorer, open_url};
use crate::{App, Dialog, Tab};
use bsm_core::backup::{self, Backup};
use bsm_core::changes::Change;
use bsm_core::content::Content;
use bsm_core::firewall::Answer;
use bsm_core::left_out::{self, Cause, Part};
use bsm_core::next_step::files_at_hand;
use bsm_core::rcon::{self, Player};
use bsm_core::server::{self, Env, SetupOptions, State};
use bsm_core::server_log::{Line, Tone};
use bsm_core::{
    autopilot, autostart, discord, game, joining, lag, net, netcheck, paths, phone, presets, public, report,
    saves, script_mods, servers, steam, steamcmd, update, Error,
};
use eframe::egui;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};

const REPORT_COPIED: &str = "The report is on the clipboard. Paste it into your bug report or message.\n\n\
    Passwords, account names, your Windows user name, internet addresses and player ids were taken out, and \
    the names of all players that this PC remembers. Read it all the same before you post it.";

const FILES_HERE: &str = "Everything that was missing is on this PC now. Go on?\n\n\
    The first start puts the files in place, which can take a few minutes.";

const THE_WAY: &str =
    "The Setup page shows how, one step after the other. Leave this window open: it notices \
    when a step is done, and asks you to go on when everything is here.";

const NO_STEAM: &str = "\"Install through Steam\" needs the Steam program, and it was not found on this PC. \
    Install it from store.steampowered.com, or use \"Download with steamcmd\" below: that works without it.";

const FRIENDS_CAN_GET_IN: &str = "The Windows Firewall lets players reach the server now.";

const PHONE_KEPT_OUT: &str =
    "Windows did not get your permission, so its firewall keeps your phone out, and the page stays closed.";

const NOT_LET_IN: &str = "Windows did not get your permission, so its firewall still keeps your friends out.";

/// Steam's app id of "Call of Duty: Black Ops III - Unranked Dedicated Server".
const SERVER_APP_ID: u32 = 545990;

/// Things the user asked for during a frame, carried out after drawing.
pub enum Action {
    // Server
    Start,
    /// Start if needed, and open the server to the internet.
    GoPublic,
    /// The server files have come: offer to go on with what needed them.
    GoOn,
    /// Close it to the internet again; the server keeps running.
    GoPrivate,
    Stop,
    /// Tell the running server about the settings that need no restart.
    UseNow,
    TestServer,
    Restart,
    /// The same without these parts, and why: what happened to the map.
    RestartWithout(Vec<Part>, String, Cause),
    /// Stops the server and closes the window.
    StopAndClose,
    /// The user has read that the server was started again.
    MendedRead,
    /// Save every round, so that the next crash does not cost the game.
    Autosave,
    /// Uses again what was left out.
    UseAgain,
    /// Windows was started: start the server the way it was.
    Resume,
    /// Open this window at sign-in, or no longer.
    StartWithWindows(bool),
    Kick(Player),
    /// Kick, now and whenever they come back.
    Ban(Player),
    /// Somebody who has left already, by id and name.
    BanGuest(String, String),
    /// Take somebody (by id) off the ban list.
    Unban(String),
    /// A message to everybody in the game.
    Say(String),
    /// A command for the server's console.
    Console(String),
    /// Think of a server password.
    NewPassword,
    Play,
    Setup,
    Repair,
    Refresh,

    // Friends
    CopyInvite,
    /// The invite with all that a new player needs.
    CopyMessage,
    Favorite,
    /// Let players through the Windows Firewall.
    LetFriendsIn,
    /// The user does not want that now.
    LeaveFirewall,
    /// Give the running server a password at once.
    LockStrangersOut,
    LetStrangersCheat,
    /// Write the settings again over a file that cannot be read.
    MendSettings,
    NetCheck,
    /// Look for the reason why the game lags.
    LagCheck,
    /// Put what a helper needs to know on the clipboard.
    Report,
    /// Put text on the clipboard; the label names it in the toast ("Log copied").
    Copy(String, &'static str),

    // Server files and folders
    SteamInstall,
    Steamcmd,
    PickServerDir,
    PickGameDir,
    AutoDirs,
    /// Everything that is the user's own, in one file.
    SaveBackup,
    RestoreBackup,
    /// Show the window of another server of this PC. None: the first one.
    OpenServer(Option<String>),
    AddServer,
    RemoveServer(String),
    /// Set back one of the last changes of the settings.
    Undo(Change),
    Open(PathBuf),
    OpenUrl(String),
    /// Asks now whether there is a newer version of this program.
    LookForUpdate,
    /// Fetch the newest version and install it, or show its page.
    GetUpdate,
    /// The notice after an update has been read; with its page or without.
    UpdateRead(bool),
    /// The page of a Workshop item, by its id.
    OpenWorkshop(String),
    GoTo(Tab),

    // Script mods
    PickScriptFiles,
    PickScriptFolder,
    AddScriptMods(Vec<PathBuf>),
    RemoveScriptMod(String),

    // Automation
    CheckDiscord,
    /// Open the page for the phone; Windows may ask about its firewall.
    OpenPhonePage,
    ShowPhoneCode,
    /// Shut out every phone that has the old link.
    NewPhoneLink,

    // Presets and saved games
    SavePreset,
    LoadPreset(String),
    CopyPreset(String),
    DeletePreset(String),
    ContinueSave(String),
    DeleteSave(String),
}

impl App {
    pub(crate) fn open_server(&mut self, name: Option<&str>) {
        let opened = std::env::current_exe()
            .map_err(Error::from)
            .and_then(|program| servers::open_window(&program, name));
        if let Err(e) = opened {
            self.dialog = Some(Dialog::notice("The window does not open", e.to_string()));
        }
    }

    fn kick(&mut self, ctx: &egui::Context, player: Player) {
        self.run_job(ctx, "Remove a player", move |env, log, _| {
            server::console(env)?.kick(&player)?;
            log(&format!("{} was removed from the game.", player.name));
            Ok(())
        });
    }

    pub(crate) fn perform(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Start => {
                self.wants_public = false;
                let wake = ctx.clone();
                self.run_job(ctx, "Start server", move |env, log, tx| start_job(env, log, tx, &wake));
            }
            Action::Stop => self.run_job(ctx, "Stop server", |env, log, _| public::stop(env, log).map(drop)),
            Action::StopAndClose => self.run_job(ctx, "Stop server", |env, log, tx| {
                public::stop(env, log)?;
                let _ = tx.send(Message::Close);
                Ok(())
            }),
            Action::UseNow => self.run_job(ctx, "Use the changes in the running game", |env, log, _| {
                server::live::use_now(env, log).map(drop)
            }),
            Action::LockStrangersOut => {
                if self.settings.password.is_empty() {
                    match rcon::easy_password() {
                        Ok(password) => self.settings.password = password,
                        Err(e) => return self.toast(e.to_string()),
                    }
                }
                self.run_job(ctx, "Set a password", |env, log, _| server::live::use_password(env, log));
            }
            Action::LetStrangersCheat => {
                self.strangers = false;
                self.run_job(ctx, "Leave the mod menu open", |env, _, _| public::let_strangers_cheat(env));
            }
            Action::TestServer => self.run_job(ctx, "Test the running server", |env, log, tx| {
                let text = netcheck::format_findings(&server::probe::test_now(env, log)?);
                log(&text);
                let _ = tx.send(Message::Info("Test of the running server".into(), text));
                Ok(())
            }),
            Action::Restart => self.run_job(ctx, "Restart server", |env, log, _| public::restart(env, log)),
            Action::RestartWithout(parts, why, cause) => {
                for part in parts {
                    let done = match &part {
                        // Its mistake does not go away by itself.
                        Part::ScriptMod(name) if cause == Cause::Mistake => {
                            self.settings.script_mods.retain(|n| n != name);
                            self.toast(format!("{name} is switched off"));
                            Ok(true)
                        }
                        part => left_out::add(&paths::data_dir(), part, &why, cause),
                    };
                    if let Err(e) = done {
                        self.dialog = Some(Dialog::notice("That did not work", e.to_string()));
                        return;
                    }
                }
                self.perform(ctx, Action::Restart);
            }
            Action::MendedRead => {
                self.mended = None;
                let env = Env::new(self.settings.clone(), paths::data_dir(), Vec::new());
                std::thread::spawn(move || drop(server::mended_is_read(&env)));
            }
            Action::Autosave => self.settings.autosave = true,
            Action::UseAgain => match left_out::use_all_again(&paths::data_dir()) {
                Ok(()) if !self.running() => self.left_out.clear(),
                Ok(()) => self.perform(ctx, Action::Restart),
                Err(e) => self.dialog = Some(Dialog::notice("That did not work", e.to_string())),
            },
            Action::Resume => {
                self.run_job(ctx, "Start with Windows", |env, log, _| autostart::resume(env, &|| false, log))
            }
            Action::StartWithWindows(on) => {
                let changed =
                    std::env::current_exe().map_err(Error::from).and_then(|exe| autostart::set(&exe, on));
                match changed {
                    Ok(()) => self.starts_with_windows = on,
                    Err(e) => self.dialog = Some(Dialog::notice("Start with Windows", e.to_string())),
                }
            }
            Action::GoOn => {
                let (public, wake) = (self.wants_public, ctx.clone());
                let title = if public { "Go public" } else { "Start server" };
                self.run_job(ctx, title, move |env, log, tx| {
                    if !ask(tx, &wake, "Everything is here", FILES_HERE.into(), title) {
                        log(&format!(
                            "Everything that was missing is on this PC. \"{title}\" goes on from there."
                        ));
                        return Ok(());
                    }
                    if public {
                        go_public_job(env, log, tx, &wake)
                    } else {
                        start_job(env, log, tx, &wake)
                    }
                });
            }
            Action::GoPublic => {
                self.wants_public = true;
                let wake = ctx.clone();
                self.run_job(ctx, "Go public", move |env, log, tx| go_public_job(env, log, tx, &wake));
            }
            Action::GoPrivate => self.run_job(ctx, "Close to the internet", |env, log, tx| {
                if let Some(still_open) = public::make_private(env, log) {
                    log(&still_open);
                    let _ = tx.send(Message::Info("Still open".into(), still_open));
                }
                Ok(())
            }),
            Action::Kick(player) => self.kick(ctx, player),
            Action::Ban(player) => match rcon::ban(&paths::data_dir(), &player) {
                Ok(()) => {
                    self.banned = rcon::banned(&paths::data_dir());
                    self.kick(ctx, player);
                }
                Err(e) => self.dialog = Some(Dialog::notice("Ban", e.to_string())),
            },
            Action::BanGuest(id, name) => match rcon::ban_id(&paths::data_dir(), &id, &name) {
                Ok(()) => {
                    self.banned = rcon::banned(&paths::data_dir());
                    self.toast(format!("{name} is banned, and removed each time they join"));
                }
                Err(e) => self.dialog = Some(Dialog::notice("Ban", e.to_string())),
            },
            Action::Unban(id) => match rcon::unban(&paths::data_dir(), &id) {
                Ok(()) => self.banned = rcon::banned(&paths::data_dir()),
                Err(e) => self.dialog = Some(Dialog::notice("Allow again", e.to_string())),
            },
            Action::Say(text) => self.run_job(ctx, "Message to the players", move |env, log, _| {
                server::console(env)?.say(&text)?;
                log(&format!("Sent: {}", rcon::clean_message(&text)));
                Ok(())
            }),
            Action::Console(line) => self.console_command(ctx, line),
            Action::NewPassword => match rcon::easy_password() {
                Ok(password) => self.settings.password = password,
                Err(e) => self.toast(e.to_string()),
            },
            Action::Setup => self.run_job(ctx, "Setup", |env, log, tx| setup_job(env, log, tx, false)),
            Action::Repair => self.run_job(ctx, "Repair files", |env, log, tx| setup_job(env, log, tx, true)),
            Action::Refresh => self.refresh(ctx),
            Action::Play => {
                let wake = ctx.clone();
                self.run_job(ctx, "Play", move |env, log, tx| play_job(env, log, tx, &wake));
            }

            Action::CopyInvite => {
                let invite = self.invite();
                ctx.copy_text(invite.clone());
                self.log.push(format!("Copied: {invite}"));
                match self.limit_of_invite() {
                    Some(limit) => self.toast(format!("Invite copied. {limit}")),
                    None => self
                        .toast("Invite copied. Friends paste it into the game's console: the key under Esc."),
                }
                self.invite_was_copied(ctx);
            }
            Action::CopyMessage => {
                let s = &self.met();
                let map = self.discovery.map_title(&s.map);
                let needed = self.needed_by_players();
                let listed = joining::is_listed(s, self.reach());
                ctx.copy_text(net::message_for_friends(s, &map, &self.invite(), &needed, listed));
                match self.limit_of_invite() {
                    Some(limit) => self.toast(format!("Message copied. {limit}")),
                    None => self.toast("Message copied. Paste it into your chat."),
                }
                self.invite_was_copied(ctx);
            }
            Action::Favorite => self.add_favorite(),
            Action::LeaveFirewall => self.kept_out = false,
            Action::MendSettings => match self.on_disk.save(&paths::data_dir()) {
                Ok(()) => self.damage = None,
                Err(e) => self.dialog = Some(Dialog::notice("That did not work", e.to_string())),
            },
            Action::LetFriendsIn => self.run_job(ctx, "Let friends in", |env, log, tx| {
                let (title, text) = match public::let_players_in(env, log)? {
                    Answer::Added => {
                        let _ = tx.send(Message::KeptOut(false));
                        ("Friends can get in", FRIENDS_CAN_GET_IN)
                    }
                    Answer::Declined => ("Nothing was changed", NOT_LET_IN),
                };
                log(text);
                let _ = tx.send(Message::Info(title.into(), text.into()));
                Ok(())
            }),
            Action::NetCheck => {
                self.net_check_running = true;
                self.run_job(ctx, "Network check", |env, log, tx| {
                    let report = netcheck::check(env, log);
                    log(&netcheck::format(&report));
                    let kept_out = report.tunnel.is_none() && report.firewall.keeps_players_out();
                    let _ = tx.send(Message::KeptOut(kept_out));
                    let _ = tx.send(Message::NetFindings(netcheck::findings(&report)));
                    Ok(())
                });
            }
            Action::LagCheck => {
                self.lag_findings = None;
                self.lag_check_running = true;
                self.run_job(ctx, "Lag check", |env, log, tx| {
                    let findings = lag::look(env, log)?;
                    log(&netcheck::format_findings(&findings));
                    let _ = tx.send(Message::LagFindings((autopilot::now(), findings)));
                    Ok(())
                });
            }
            Action::Report => {
                let lines = self.log.clone();
                self.run_job(ctx, "Problem report", move |env, _, tx| {
                    let _ = tx.send(Message::Clipboard(report::text(env, &lines)));
                    let _ = tx.send(Message::Info("Problem report".into(), REPORT_COPIED.into()));
                    Ok(())
                });
            }
            Action::Copy(text, label) => {
                ctx.copy_text(text);
                self.toast(format!("{label} copied"));
            }

            Action::SteamInstall if !steam::has_client() => {
                self.dialog = Some(Dialog::notice("Steam is not on this PC", NO_STEAM));
            }
            Action::SteamInstall => {
                open_url(&format!("steam://install/{SERVER_APP_ID}"));
                self.log.push(
                    "Asked Steam to install \"Call of Duty: Black Ops III - Unranked Dedicated Server\" \
                     (free tool, about 5 GB). This window tells you when Steam has finished."
                        .into(),
                );
                self.toast("Steam asks where to put it. This window tells you when it is done");
            }
            Action::Steamcmd => self.download_with_steamcmd(ctx),
            Action::PickServerDir => {
                if let Some(dir) = rfd::FileDialog::new().set_title("Server folder").pick_folder() {
                    self.settings.server_dir = Some(dir);
                    self.refresh(ctx);
                }
            }
            Action::PickGameDir => self.pick_game_dir(ctx),
            Action::AutoDirs => {
                self.settings.server_dir = None;
                self.settings.game_dir = None;
                self.refresh(ctx);
            }
            Action::SaveBackup => {
                let picked = rfd::FileDialog::new()
                    .set_title("Save a backup")
                    .set_file_name(backup::file_name())
                    .add_filter("Backup", &["zip"])
                    .save_file();
                let Some(file) = picked else { return };
                self.run_job(ctx, "Save a backup", move |env, log, tx| {
                    let made = backup::make(env, &file)?;
                    log(&format!("Saved in {}: {}.", file.display(), made.describe()));
                    let mut text =
                        format!("In it: {}.\n\n{}\n\n{}", made.describe(), file.display(), backup::KEEP_IT);
                    if let Some(not) = backup::left_behind(env) {
                        text = format!("{text}\n\n{not}");
                    }
                    let _ = tx.send(Message::Info("The backup is saved".into(), text));
                    Ok(())
                });
            }
            Action::RestoreBackup => {
                let picked = rfd::FileDialog::new()
                    .set_title("Restore a backup")
                    .add_filter("Backup", &["zip"])
                    .pick_file();
                let Some(file) = picked else { return };
                let wake = ctx.clone();
                self.run_job(ctx, "Restore a backup", move |env, log, tx| {
                    let found = Backup::read(&file)?;
                    let question = format!(
                        "It was made {} and has in it: {}.\n\n{}They take the place of what is here now. That is \
                         kept, too: in a backup of its own.",
                        found.when(),
                        found.describe(),
                        found.is_of_another().map(|note| format!("{note}\n\n")).unwrap_or_default()
                    );
                    if !ask(tx, &wake, "Restore this backup?", question, "Restore") {
                        return Ok(());
                    }
                    let before = backup::restore(env, &found, log)?;
                    let _ = tx.send(Message::Restored);
                    let text = format!(
                        "Back from the backup: {}.\n\nWhat was here before is in\n{}",
                        found.describe(),
                        before.display()
                    );
                    let _ = tx.send(Message::Info("Everything is back".into(), text));
                    Ok(())
                });
            }
            Action::OpenServer(name) => self.open_server(name.as_deref()),
            Action::AddServer => {
                let name = self.new_server.trim().to_string();
                if name.is_empty() {
                    self.toast("Write a name for it first");
                    return;
                }
                self.run_job(ctx, "Add a server", move |env, log, tx| {
                    servers::add(&paths::first_data_dir(), &name, env)?;
                    log(&format!("The server \"{name}\" was added. It has a window of its own."));
                    let _ = tx.send(Message::ServerAdded(name));
                    Ok(())
                });
            }
            Action::RemoveServer(name) => {
                let wake = ctx.clone();
                self.run_job(ctx, "Remove a server", move |_, log, tx| {
                    let question = format!(
                        "The folder of the server \"{name}\" is deleted. Its settings, scores and saved games are \
                         kept in a backup, and the files of the game stay where they are."
                    );
                    let title = format!("Remove \"{name}\"?");
                    if ask(tx, &wake, &title, question, "Remove it") {
                        let kept = servers::remove(&paths::first_data_dir(), &name, log)?;
                        let text = format!("What was its own is kept in\n{}", kept.display());
                        let _ = tx.send(Message::Info(format!("\"{name}\" is removed"), text));
                    }
                    Ok(())
                });
            }
            Action::Undo(change) => {
                let folders = change.touches("game_dir") || change.touches("server_dir");
                if !change.undo(&mut self.settings) {
                    self.toast("It is like that already");
                    return;
                }
                self.toast("Undone. Everything else stays as it is");
                if folders {
                    self.refresh(ctx);
                }
            }
            Action::Open(path) => open_in_explorer(&path),
            Action::OpenUrl(url) => open_url(&url),
            Action::UpdateRead(page) => {
                self.updated_from = None;
                if page {
                    open_url(&update::page_of_this());
                }
            }
            Action::GetUpdate if !self.installed => open_url(&update::page()),
            Action::GetUpdate => {
                let Some(version) = self.update.clone() else { return };
                let wake = ctx.clone();
                self.run_job(ctx, "Install the new version", move |env, log, tx| {
                    let question = format!(
                        "{}\n\nThe setup program comes from the page of this project on GitHub, and is run only \
                         if its checksum is the one that GitHub names.",
                        update::WHAT_HAPPENS
                    );
                    if !ask(tx, &wake, &format!("Install version {version}?"), question, "Install") {
                        return Ok(());
                    }
                    let (version, setup) = update::fetch(&env.data_dir, log)?;
                    log(&format!("Installing version {version}. This window closes and opens again."));
                    update::install(&setup, &paths::exe_dir())?;
                    // Usually this window is closed by now.
                    let text = format!("Version {version} is installed. Close this window and open it again.");
                    let _ = tx.send(Message::Info("The new version is there".into(), text));
                    Ok(())
                });
            }
            Action::LookForUpdate => self.run_job(ctx, "Looking for a newer version", |env, log, tx| {
                let found = update::look(&env.data_dir)?;
                if found.is_none() {
                    let newest = format!("Version {} is the newest.", bsm_core::VERSION);
                    log(&newest);
                    let _ = tx.send(Message::Info("No newer version".into(), newest));
                }
                let _ = tx.send(Message::Update(found));
                Ok(())
            }),
            // Ids come from files of other people: only digits get through.
            Action::OpenWorkshop(id) => {
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                    open_url(&format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}"));
                }
            }
            Action::GoTo(tab) => self.go_to(ctx, tab),

            Action::PickScriptFiles => {
                let picked = rfd::FileDialog::new()
                    .set_title("Script mods")
                    .add_filter("Script mods", &["gsc", "zip"])
                    .pick_files();
                self.add_script_mods(picked.unwrap_or_default());
            }
            Action::PickScriptFolder => {
                let picked = rfd::FileDialog::new().set_title("Folder of a script mod").pick_folder();
                self.add_script_mods(picked.into_iter().collect());
            }
            Action::AddScriptMods(files) => {
                self.tab = Tab::Mods;
                self.add_script_mods(files);
            }
            Action::RemoveScriptMod(name) => {
                match script_mods::remove(&paths::data_dir(), &name) {
                    Ok(()) => self.toast(format!("{name} was removed")),
                    Err(e) => self.dialog = Some(Dialog::notice("Script mods", e.to_string())),
                }
                self.settings.script_mods.retain(|n| *n != name);
                self.discovery.script_mods = script_mods::list(&paths::data_dir());
            }
            Action::CheckDiscord => self.run_job(ctx, "Check the Discord webhook", |env, log, tx| {
                let name = discord::check(&env.settings.discord_webhook)?;
                log(&format!("Discord knows the webhook. Its name there is \"{name}\"."));
                let text = format!(
                    "Discord knows this webhook. It is called \"{name}\" there.\n\nThe message appears in \
                     the channel a few seconds after the server is up."
                );
                let _ = tx.send(Message::Info("The webhook works".into(), text));
                Ok(())
            }),

            Action::OpenPhonePage => self.run_job(ctx, "Letting your phone in", |_, log, tx| {
                match phone::let_in(log)? {
                    Answer::Added => drop(tx.send(Message::PhoneMayCome)),
                    Answer::Declined => {
                        log(PHONE_KEPT_OUT);
                        let _ = tx.send(Message::Info("Nothing was changed".into(), PHONE_KEPT_OUT.into()));
                    }
                }
                Ok(())
            }),
            Action::ShowPhoneCode => self.show_phone_code(),
            Action::NewPhoneLink => match phone::new_key(&paths::data_dir()) {
                Ok(_) => {
                    self.show_phone_code();
                    self.toast("The old link does not work any more. Scan the new code");
                }
                Err(e) => self.dialog = Some(Dialog::notice("That did not work", e.to_string())),
            },

            Action::SavePreset => {
                let name = self.preset_name.trim().to_string();
                if presets::is_in(&name) {
                    self.add_shared_preset(&name);
                } else if self.settings.save_preset(&name) {
                    self.preset_name.clear();
                    self.toast(format!("Preset \"{name}\" saved"));
                } else if name.is_empty() {
                    self.toast("Type a name for the preset first");
                } else {
                    let begin = presets::START;
                    self.toast(format!(
                        "That is too long for a name. If it is a code: it begins with {begin}"
                    ));
                }
            }
            Action::LoadPreset(name) => {
                if let Some(preset) = self.settings.presets.get(&name).cloned() {
                    let before = self.settings.clone();
                    self.settings.apply_preset(&preset);
                    self.toast_with_undo(format!("Preset \"{name}\" loaded"), &before);
                }
            }
            Action::CopyPreset(name) => {
                if let Some(preset) = self.settings.presets.get(&name) {
                    ctx.copy_text(presets::code(&name, preset, &self.found()));
                    self.toast("Code copied. It goes into the field for the name, on another server or PC");
                }
            }
            Action::DeletePreset(name) => {
                let before = self.settings.clone();
                self.settings.presets.remove(&name);
                self.toast_with_undo(format!("Preset \"{name}\" deleted"), &before);
            }
            Action::ContinueSave(slot) => self.continue_from_save(slot),
            Action::DeleteSave(slot) => self.delete_save(&slot),
        }
    }

    pub(crate) fn show_phone_code(&mut self) {
        match phone::code(&paths::data_dir()) {
            Ok(code) => {
                self.phone_code = Some(code);
                self.find_phone_code = true;
            }
            Err(e) => {
                self.phone_code = None;
                self.dialog = Some(Dialog::notice("Your phone", e.to_string()));
            }
        }
    }

    /// Takes scripts into the library and switches them on.
    fn add_script_mods(&mut self, files: Vec<PathBuf>) {
        let data = paths::data_dir();
        let (mut added, mut problems) = (Vec::new(), Vec::new());
        for file in files {
            match script_mods::import(&data, &file) {
                Ok(name) => added.push(name),
                Err(e) => problems.push(format!("{}: {e}", file.display())),
            }
        }
        for name in &added {
            if !self.settings.script_mods.contains(name) {
                self.settings.script_mods.push(name.clone());
            }
        }
        self.settings.script_mods.sort();
        self.discovery.script_mods = script_mods::list(&data);
        if !added.is_empty() {
            self.log.push(format!("Script mods added: {}", added.join(", ")));
            self.toast(format!("Added and switched on: {}", added.join(", ")));
        }
        if !problems.is_empty() {
            self.dialog = Some(Dialog::notice("Not added", problems.join("\n\n")));
        }
    }

    /// Runs a command on the server. The answer goes into the log.
    fn console_command(&mut self, ctx: &egui::Context, line: String) {
        if line.trim().eq_ignore_ascii_case("quit") {
            // To the server alone it would be a crash, and it would be back at once.
            return self.perform(ctx, Action::Stop);
        }
        self.log.push(format!("> {line}"));
        // It is not in the server's own log.
        self.server_log.push(Line { text: format!("> {line}"), tone: Tone::Good });
        let (tx, ctx, settings) = (self.tx.clone(), ctx.clone(), self.saved.clone());
        std::thread::spawn(move || {
            let env = Env::new(settings, paths::data_dir(), Vec::new());
            let answer = server::console(&env).and_then(|console| console.send(&line));
            let answer = match answer {
                Ok(text) if text.trim().is_empty() => "(no answer, which is normal for many commands)".into(),
                Ok(text) => text.trim_end().to_string(),
                Err(e) => format!("ERROR: {e}"),
            };
            let _ = tx.send(Message::Answer(answer));
            ctx.request_repaint();
        });
    }

    fn add_favorite(&mut self) {
        let mut settings = self.settings.clone();
        settings.sanitize();
        let (title, text) = match game::add_favorite(&Env::discover(settings)) {
            Ok((true, endpoint)) => (
                "Added to Favorites",
                format!(
                    "{endpoint} is now in the game's Favorites.\n\nIn the game: open the server browser \
                     and choose Favorites. The server has to be running to show up. If you change the \
                     port, press the star again."
                ),
            ),
            Ok((false, endpoint)) => {
                ("Already a favourite", format!("{endpoint} is already in the game's Favorites."))
            }
            Err(e) => ("Favorites", e.to_string()),
        };
        self.log.push(format!("{title}: {}", text.lines().next().unwrap_or_default()));
        self.dialog = Some(Dialog::notice(title, text));
    }

    fn pick_game_dir(&mut self, ctx: &egui::Context) {
        let Some(dir) = rfd::FileDialog::new().set_title("Black Ops III folder").pick_folder() else {
            return;
        };
        if steam::is_game_dir(&dir) {
            self.settings.game_dir = Some(dir);
            self.refresh(ctx);
        } else {
            self.dialog = Some(Dialog::notice(
                "Not a game folder",
                "That folder has no \"zone\" folder, so it is not a Black Ops III install.",
            ));
        }
    }

    /// The next server start loads this save (and its map) instead of starting fresh.
    fn continue_from_save(&mut self, slot: String) {
        let Some(save) = self.saves.iter().find(|s| s.slot == slot).cloned() else { return };
        self.settings.continue_save = slot;
        self.settings.rotation.clear();
        self.settings.map = save.map.clone();
        let next_step = if self.running() { "Restart the server" } else { "Start the server" };
        let map = self.discovery.map_title(&save.map);
        self.toast(format!("{next_step} to continue at round {} on {map}", save.round));
    }

    fn found(&self) -> Content {
        Content { maps: self.discovery.maps.clone(), mods: self.discovery.mods.clone() }
    }

    fn add_shared_preset(&mut self, text: &str) {
        let shared = match presets::read(text) {
            Ok(shared) => shared,
            Err(e) => {
                self.dialog = Some(Dialog::notice("That preset did not arrive", e.to_string()));
                return;
            }
        };
        self.preset_name.clear();
        let before = self.settings.clone();
        let name = shared.add_to(&mut self.settings);
        self.toast_with_undo(format!("Preset \"{name}\" added"), &before);
        let missing = shared.missing(&self.found(), &self.discovery.script_mods);
        if !missing.is_empty() {
            let text = format!("This PC does not have everything for it yet:\n\n{}", missing.join("\n\n"));
            self.dialog = Some(Dialog::notice(format!("\"{name}\" is one of your presets now"), text));
        }
    }

    fn delete_save(&mut self, slot: &str) {
        let server_dir = self.discovery.server_dir.clone();
        match saves::delete(&server_dir, slot) {
            Ok(_) => {
                self.saves = saves::list(&server_dir);
                if self.settings.continue_save == slot {
                    self.settings.continue_save.clear();
                }
                self.toast(format!("Deleted: {}", saves::slot_name(slot)));
            }
            Err(e) => self.toast(e.to_string()),
        }
    }

    fn download_with_steamcmd(&mut self, ctx: &egui::Context) {
        if !steamcmd::valid_user(self.settings.steam_user.trim()) {
            self.dialog = Some(Dialog::notice(
                "Steam login name needed",
                "Type your Steam login name into the box first.\n\nOnly the name is needed here. \
                 The password is typed later, in steamcmd's own window.",
            ));
            return;
        }
        if self.settings.server_dir.is_some() {
            self.dialog = Some(Dialog::notice(
                "steamcmd",
                "steamcmd downloads into the default server folder. Press \"Automatic folders\" first.",
            ));
            return;
        }
        let wake = ctx.clone();
        self.run_job(ctx, "Download server files with steamcmd", move |env, log, tx| {
            steamcmd_job(env, log, tx, &wake)
        });
    }
}

// ----------------------------------------------------------------------------
// Jobs: these run on a worker thread (see `App::run_job`).

/// Asks the user a yes/no question from a worker thread and waits for the answer.
pub(crate) fn ask(
    tx: &Sender<Message>,
    wake: &egui::Context,
    title: &str,
    text: String,
    yes: &'static str,
) -> bool {
    let (reply_tx, reply_rx) = channel();
    let question = Message::AskYesNo { title: title.to_string(), text, yes, no: "Cancel", reply: reply_tx };
    let _ = tx.send(question);
    wake.request_repaint();
    reply_rx.recv().unwrap_or(false)
}

/// Runs setup. When the server files are missing, sends the user to the Setup
/// page with instructions instead of failing; returns false in that case.
fn ensure_setup(
    env: &Env,
    options: SetupOptions,
    log: &dyn Fn(&str),
    tx: &Sender<Message>,
) -> Result<bool, Error> {
    Ok(or_next_step(server::run_setup(env, options, log), tx)?.is_some())
}

/// Turns "something is missing" into the next step on the Setup page (None).
fn or_next_step<T>(result: Result<T, Error>, tx: &Sender<Message>) -> Result<Option<T>, Error> {
    match result {
        Ok(done) => Ok(Some(done)),
        Err(Error::NeedFiles(step)) => {
            let _ = tx.send(Message::GoTo(Tab::Setup));
            let _ = tx.send(Message::Info(
                "Something is still missing".into(),
                format!("Next step: {}.\n\n{}\n\n{THE_WAY}", step.title(), step.text()),
            ));
            Ok(None)
        }
        Err(other) => Err(other),
    }
}

fn setup_job(env: &Env, log: &dyn Fn(&str), tx: &Sender<Message>, repair: bool) -> JobResult {
    let status = server::status(env);
    if repair && status.state != State::Running && (status.pid.is_some() || status.log.is_some()) {
        // It has no map, and it holds the files open. What went wrong is over
        // then, also if the server is gone already.
        server::stop(env, log)?;
    }
    let options = SetupOptions { repair, ..SetupOptions::default() };
    ensure_setup(env, options, log, tx).map(drop)
}

/// Asks if there may be too little memory for one more server on this PC.
fn enough_memory(env: &Env, tx: &Sender<Message>, wake: &egui::Context) -> bool {
    let little = bsm_core::servers::too_little_memory(env);
    little.is_none_or(|little| ask(tx, wake, "Start one more server?", little, "Start it anyway"))
}

fn start_job(env: &Env, log: &dyn Fn(&str), tx: &Sender<Message>, wake: &egui::Context) -> JobResult {
    // Setup is quick when everything is in place, so Start always makes sure of it.
    if !ensure_setup(env, SetupOptions::default(), log, tx)? {
        return Ok(());
    }
    if !enough_memory(env, tx, wake) {
        return Ok(());
    }
    // Start is for your own network: a port left open by a crash is closed.
    public::close(env, log);
    server::start(env, log)?;
    if env.settings.menu {
        log("Mod menu in the game: hold AIM and press MELEE. FIRE = down, AIM = up, USE = select, MELEE = back.");
    }
    log("If Windows asks whether boiii.exe may use the network, choose Allow.");
    log("You can close this window; the server keeps running until you press Stop.");
    Ok(())
}

fn go_public_job(env: &Env, log: &dyn Fn(&str), tx: &Sender<Message>, wake: &egui::Context) -> JobResult {
    // First, because without them there is nothing to agree to.
    if or_next_step(files_at_hand(env), tx)?.is_none() {
        return Ok(());
    }
    let plan = public::plan(env, true, log);
    if let Some(question) = plan.question() {
        if !ask(tx, wake, "Go public", question, "Go public") {
            log("Going public was cancelled. Nothing was changed.");
            return Ok(());
        }
    }
    if !enough_memory(env, tx, wake) {
        return Ok(());
    }
    let done = or_next_step(public::go(env, &plan, log), tx)?;
    let Some(report) = done else { return Ok(()) };

    log(report.title());
    log(&netcheck::format_findings(&report.findings));
    let _ = tx.send(Message::NoWayIn(report.address.is_none()));
    let mut text = String::new();
    if let Some(address) = &report.address {
        let invite = net::connect_to(address, &server::live::met(env).password);
        let _ = tx.send(Message::Clipboard(invite.clone()));
        text = format!(
            "Send this to the people you want to play with. It is copied already:\n\n{invite}\n\n\
             They press {} in the game's main menu, paste it with Ctrl+V and press Enter.\n\n",
            net::CONSOLE_KEY
        );
    } else {
        let _ = tx.send(Message::GoTo(Tab::Friends));
    }
    let findings: Vec<&str> = report.findings.iter().map(|(_, text)| text.as_str()).collect();
    text.push_str(&findings.join("\n\n"));
    let _ = tx.send(Message::Info(report.title().into(), text));
    Ok(())
}

fn play_job(env: &Env, log: &dyn Fn(&str), tx: &Sender<Message>, wake: &egui::Context) -> JobResult {
    let launched = match game::launch(env, false, log) {
        // boiii.exe is missing from the game folder: offer to copy it there.
        Err(Error::NeedClient(why)) => {
            let question = format!(
                "{}\n\nCopy boiii.exe from the server folder into the game folder now? \
                 Nothing else in the game folder is changed.",
                why.replace("\r\n", "\n")
            );
            if !ask(tx, wake, "Play", question, "Copy it") {
                log("Play cancelled: boiii.exe is not in the game folder.");
                return Ok(());
            }
            game::launch(env, true, log)?
        }
        other => other?,
    };

    let connect = launched.plan.connect.clone();
    let _ = tx.send(Message::Clipboard(connect.clone()));
    let running = server::status(env).state != State::Stopped;
    log(&game::how_to_join(&launched, running));

    let not_running_yet = if running {
        ""
    } else {
        "The server is not running yet: press Start server and wait for RUNNING.\n\n"
    };
    let _ = tx.send(Message::Info(
        "Game started".into(),
        format!(
            "{not_running_yet}When the game shows its main menu:\n\n\
             1. Press {} for the console\n2. Paste with Ctrl+V\n3. Press Enter\n\n\
             The join command is already on your clipboard:\n{connect}",
            net::CONSOLE_KEY
        ),
    ));
    Ok(())
}

fn steamcmd_job(env: &Env, log: &dyn Fn(&str), tx: &Sender<Message>, wake: &egui::Context) -> JobResult {
    let intro = format!(
        "This downloads Valve's steamcmd, then the server files (Steam app {SERVER_APP_ID}) with your \
         Steam account \"{}\".\n\n{}",
        env.settings.steam_user,
        steamcmd::LOGIN_HELP.replace("\r\n", "\n")
    );
    if !ask(tx, wake, "Download with steamcmd", intro, "Start download") {
        return Ok(());
    }

    let exe = steamcmd::ensure(&env.data_dir, log)?;
    let root = env.data_dir.join("server");
    loop {
        log("steamcmd is running in its own window...");
        if let Some(dir) = steamcmd::run_once(&exe, &root, &env.settings.steam_user, true)? {
            log(&format!("Server files downloaded to {}.", dir.display()));
            let _ = tx.send(Message::FilesCame);
            return Ok(());
        }
        let retry = format!("The server files are not complete yet.\n\n{}", steamcmd::what_went_wrong(&root));
        if !ask(tx, wake, "steamcmd did not finish", retry, "Try again") {
            log("steamcmd download cancelled.");
            return Ok(());
        }
    }
}

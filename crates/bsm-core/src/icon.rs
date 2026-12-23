//! What the icon near the clock says and does while the server runs: for the
//! window, which can be behind others, and for the part in the background.

use crate::caretaker::{count_players, places};
use crate::hours::{self, Clock};
use crate::server::{self, Env, Mended, State, Status};
use crate::settings::Settings;
use crate::tray::{self, Tray, Voice, Wish};
use crate::{background, net, public, sent_invite, servers, visits, APP_TITLE};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// What is wrong, if this line of the log is worth a notification. A mistake in
/// a script (`ERROR in ...`) is not: the server goes on without the host. If it
/// ended the map, the server is started again, and what became of it is told.
pub fn needs_the_host(line: &str) -> Option<&str> {
    line.strip_prefix("ERROR:").map(str::trim_start)
}

/// What the icon's menu needs.
struct Hands {
    data_dir: PathBuf,
    /// Shows the window, or says why it cannot.
    open: Box<dyn Fn() -> Result<(), String> + Send + Sync>,
    log: Box<dyn Fn(&str) + Send + Sync>,
    /// Somebody has picked "Stop server".
    stopped: AtomicBool,
    /// Somebody has picked "Quit".
    quit: AtomicBool,
}

pub struct ServerIcon {
    hands: Arc<Hands>,
    tray: Option<Tray>,
    /// The program ends.
    closed: bool,
    /// The last map and its title.
    map: (String, String),
    mended: Option<Mended>,
}

impl ServerIcon {
    /// Shows nothing yet.
    pub fn new(
        data_dir: &Path,
        open: impl Fn() -> Result<(), String> + Send + Sync + 'static,
        log: impl Fn(&str) + Send + Sync + 'static,
    ) -> ServerIcon {
        let hands = Hands {
            data_dir: data_dir.to_path_buf(),
            open: Box::new(open),
            log: Box::new(log),
            stopped: AtomicBool::new(false),
            quit: AtomicBool::new(false),
        };
        // What happened before is told by the window, or was told already.
        let mended = server::load_run(&hands.env()).and_then(|run| run.mended);
        ServerIcon { hands: Arc::new(hands), tray: None, closed: false, map: Default::default(), mended }
    }

    pub fn say(&mut self, state: &str) {
        let state = &servers::named(state);
        match &self.tray {
            Some(tray) => tray.voice.say(state),
            None if self.closed => {}
            None => {
                let hands = self.hands.clone();
                self.tray = Tray::show(state, move |wish, voice| hands.fulfil(wish, voice));
            }
        }
    }

    pub fn is_there(&self) -> bool {
        self.tray.is_some()
    }

    pub fn hide(&mut self) {
        self.tray = None;
    }

    /// Takes the icon away for good, before the program ends. Windows would
    /// go on showing it.
    pub fn close(&mut self) {
        self.closed = true;
        self.hide();
    }

    /// A notification, if the icon is there.
    pub fn tell(&self, title: &str, text: &str) {
        if let Some(tray) = &self.tray {
            tray.voice.tell(&servers::named(title), text);
        }
    }

    /// Somebody has picked "Stop server".
    pub fn was_stopped(&self) -> bool {
        self.hands.stopped.load(Ordering::Acquire)
    }

    /// Nobody shall wait for the opening time or the phone any more.
    pub fn was_quit(&self) -> bool {
        self.hands.quit.load(Ordering::Acquire)
    }

    /// Says how the server is, and what is new: who has `joined`, and what
    /// went wrong. Not while the user is looking at the window (`seen`), which
    /// says it too. Returns true if there was something to tell.
    pub fn look(
        &mut self,
        env: &Env,
        status: &Status,
        joined: &[String],
        errors: &[String],
        seen: bool,
    ) -> bool {
        let state = describe(env, status, &mut self.map);
        self.say(&state);
        if let Some(tray) = &self.tray {
            tray.voice.is_closed(status.state == State::Stopped && background::waits(&env.settings));
        }
        let mended = server::load_run(env).and_then(|run| run.mended);
        let before = std::mem::replace(&mut self.mended, mended);
        let mut news = Vec::new();
        if !joined.is_empty() && env.settings.tell_joins {
            news.push((format!("{} joined your server", visits::names(joined)), state));
        }
        news.extend(errors.iter().map(|error| ("Your server needs you".into(), error.clone())));
        if let Some(what) = mended.filter(|_| mended != before) {
            news.push(("Your server is back".into(), what.explain()));
        }
        if seen {
            return false;
        }
        news.iter().for_each(|(title, text)| self.tell(title, text));
        !news.is_empty()
    }
}

/// `Shadows of Evil, 2 of 4 players`. `map`: the last one and its title.
fn describe(env: &Env, status: &Status, map: &mut (String, String)) -> String {
    match status.state {
        State::Running if status.stopped_by.is_some() => "The map has ended".into(),
        State::Running => {
            let name = status.info.get("mapname").cloned().unwrap_or_default();
            if map.0 != name {
                // Looks through all maps on the PC, so not each time.
                let maps = Env::discover(env.settings.clone()).content().maps;
                let title = maps.into_iter().find(|m| m.name == name).map_or(name.clone(), |m| m.title);
                *map = (name, title);
            }
            format!("{}, {} of {} players", map.1, count_players(status), places(status, &env.settings))
        }
        State::Starting => "The server is starting".into(),
        State::Stopped => match hours::opens(&env.settings, Clock::now()) {
            Some(when) => format!("The server is closed. It opens {when}"),
            None if env.settings.phone => "The server is stopped. Your phone can start it".into(),
            None => "The server is not running".into(),
        },
    }
}

impl Hands {
    fn env(&self) -> Env {
        Env::new(Settings::load(&self.data_dir), self.data_dir.clone(), Vec::new())
    }

    fn fulfil(&self, wish: Wish, voice: &Voice) {
        let env = self.env();
        match wish {
            Wish::Open => {
                if let Err(why) = (self.open)() {
                    voice.tell(APP_TITLE, &why);
                }
            }
            Wish::CopyInvite => {
                let (invite, limit) = invite(&env, server::status(&env).port);
                if tray::copy(&invite) {
                    let help = "Friends paste it into the game's console: the key under Esc.";
                    voice.tell("Invite copied", limit.unwrap_or(help));
                } else {
                    voice.tell(APP_TITLE, "The invite was not copied: another program uses the clipboard.");
                }
            }
            Wish::Quit => self.quit.store(true, Ordering::Release),
            Wish::Stop => {
                let question = match count_players(&server::status(&env)) {
                    0 => None,
                    1 => Some("Somebody is playing. Stop the server?".to_string()),
                    many => Some(format!("{many} players are in the game. Stop the server?")),
                };
                if question.is_some_and(|question| !tray::ask(&question)) {
                    return;
                }
                self.stopped.store(true, Ordering::Release);
                let env = Env::discover(env.settings);
                if let Err(e) = public::stop(&env, &*self.log) {
                    voice.tell("The server was not stopped", &e.to_string());
                }
            }
        }
    }
}

/// The command for friends, and who cannot use it.
fn invite(env: &Env, port: u16) -> (String, Option<&'static str>) {
    let password = server::live::met(env).password;
    let command = |address: &str| net::connect_to(address, &password);
    if let Some(tunnel) = env.settings.tunnel_address() {
        sent_invite::note_password(&env.data_dir, &password);
        return (command(tunnel), None);
    }
    if let Some(open) = public::current(env) {
        sent_invite::note(&env.data_dir, &open.address, &password);
        return (command(&open.address), None);
    }
    match net::preferred(&net::addresses()) {
        Some(here) => {
            sent_invite::note_at_home(&env.data_dir, here, port, &password);
            (command(&format!("{}:{port}", here.ip)), net::limit_of_invite(here.kind))
        }
        None => {
            let alone = "It works on this PC only, which is not connected to a network.";
            (command(&format!("127.0.0.1:{port}")), Some(alone))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_the_server_is_and_gives_the_command_for_friends() {
        let tmp = tempfile::tempdir().unwrap();
        let settings = Settings {
            password: "zombies".into(),
            use_playit: true,
            playit_address: "a.gl.at.ply.gg:1234".into(),
            ..Settings::default()
        };
        let env = Env::new(settings, tmp.path().to_path_buf(), Vec::new());
        assert_eq!(
            invite(&env, 27017),
            ("password zombies; connect a.gl.at.ply.gg:1234".to_string(), None),
            "the tunnel leads to it from everywhere"
        );

        let status = |state| Status {
            state,
            pid: None,
            port: 27017,
            managed: true,
            info: Default::default(),
            log: None,
            stopped_by: None,
            warnings: Vec::new(),
        };
        let mut map = Default::default();
        assert_eq!(describe(&env, &status(State::Starting), &mut map), "The server is starting");
        assert_eq!(describe(&env, &status(State::Stopped), &mut map), "The server is not running");
        let mut env = env;
        assert!(!background::waits(&env.settings));
        env.settings.phone = true;
        assert!(background::waits(&env.settings), "or the phone could not start it again");
        let state = describe(&env, &status(State::Stopped), &mut map);
        assert_eq!(state, "The server is stopped. Your phone can start it");
    }

    #[test]
    fn mistakes_in_scripts_do_not_call_the_host() {
        let full = "ERROR: Only 900 MB are free on drive C:.";
        assert_eq!(needs_the_host(full), Some("Only 900 MB are free on drive C:."));
        for line in [
            "ERROR in the script mod hud: hud.gsc, line 4: undefined is not an int",
            "ERROR in a script of the game or of the map, which ended the map: x",
            "Nova joined the game.",
        ] {
            assert_eq!(needs_the_host(line), None);
        }
    }

    #[test]
    fn there_is_no_icon_any_more_when_the_program_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let mut icon = ServerIcon::new(tmp.path(), || Ok(()), |_| {});
        assert!(!icon.is_there() && !icon.was_stopped());
        icon.close();
        icon.say("The server is starting");
        assert!(!icon.is_there(), "the one that looks after the server may still be at it");
    }
}

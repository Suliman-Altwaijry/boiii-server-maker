//! The care for the server while no window is open (`bsm watch --unseen`).
//! What it does is written down for the next window, and an icon near the
//! clock shows that the server runs.

use bsm_core::caretaker::{self, count_players, Caretaker};
use bsm_core::server::{self, Env, State, Status};
use bsm_core::settings::Settings;
use bsm_core::tray::{self, Tray, Voice, Wish};
use bsm_core::{autostart, background, crash, net, public, scores, sent_invite, visits, Error, APP_TITLE};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a window takes at most until it asks this one to end.
const WINDOW_OPENS: Duration = Duration::from_secs(4);

fn load(data: &Path) -> Env {
    Env::new(Settings::load(data), data.to_path_buf(), Vec::new())
}

/// Until the server is stopped or a window opens again. `resume`: Windows was
/// started, and the server has to be started again first.
pub fn watch(data: &Path, window_app: PathBuf, resume: bool) -> Result<i32, Error> {
    let Some(duty) = background::on_duty(data) else { return Ok(1) };
    let errors = RefCell::new(Vec::new());
    let note = |line: &str| {
        background::note(data, line);
        if let Some(error) = line.strip_prefix("ERROR") {
            errors.borrow_mut().push(error.trim_start_matches([':', ' ']).to_string());
        }
    };
    let mut care = Caretaker::default();
    let (mut last, mut gone) = (None, 0);
    let mut game_log = scores::Follower::default();
    // Somebody has picked "Stop server".
    let stopped = Arc::new(AtomicBool::new(false));
    let show = |state: &str| {
        let (data, window_app, stopped) = (data.to_path_buf(), window_app.clone(), stopped.clone());
        Tray::show(state, move |wish, voice| fulfil(wish, voice, &data, &window_app, &stopped))
    };
    let mut icon: Option<Tray> = None;
    if resume {
        // A window that opens meanwhile waits, and then reads how it went.
        care.in_charge(data);
        icon = show("The server is starting");
        note("--- Windows was started: starting the server ---");
        if let Err(e) = bring_back(data, &stopped, &note) {
            note(&format!("ERROR: {e}"));
            // It tries once more, and says what is wrong. One that is open
            // already, or opens just now, shows the line above.
            let deadline = Instant::now() + WINDOW_OPENS;
            while !duty.is_touched() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(100));
            }
            if !duty.is_touched() {
                Command::new(&window_app).args(["--do", autostart::IN_THE_WINDOW]).spawn()?;
            }
            return Ok(1);
        }
        // Or somebody has stopped it in the meantime.
        let runs = server::status(&load(data)).state == State::Running;
        if let Some(Tray { voice, .. }) = icon.as_ref().filter(|_| runs) {
            voice.tell("Your server is running", "It was started again after you signed in to Windows.");
        }
    }
    let mut map = (String::new(), String::new());
    let mut mended = server::load_run(&load(data)).and_then(|run| run.mended);
    caretaker::keep_looking(note, || {
        if duty.is_touched() {
            return false;
        }
        let env = load(data);
        // A restart from somewhere else is a stop, and a start a moment later.
        gone = if server::load_run(&env).is_some() { 0 } else { gone + 1 };
        let status = server::status(&env);
        if last.replace(status.state).is_some_and(|last| last != status.state) {
            note(&status.summary());
        }
        care.look(&env, &status, public::current(&env).as_ref(), false, &note);
        if env.settings.scoreboard && care.in_charge(data) {
            let _ = game_log.import(&env.server_dir, &env.data_dir);
        }
        if gone > 0 || !care.in_charge(data) {
            icon = None;
            return gone < 10;
        }

        let state = state(&env, &status, &mut map);
        if icon.is_none() {
            icon = show(&state);
        }
        let Some(Tray { voice, .. }) = &icon else { return true };
        voice.say(&state);
        let new = care.take_arrivals();
        if !new.is_empty() && env.settings.tell_joins {
            voice.tell(&format!("{} joined your server", visits::names(&new)), &state);
        }
        for error in errors.take() {
            voice.tell("Your server needs you", &error);
        }
        let now = server::load_run(&env).and_then(|run| run.mended);
        if let Some(what) = now.as_ref().filter(|_| now != mended) {
            voice.tell("Your server is back", &what.explain());
        }
        mended = now;
        true
    });
    Ok(0)
}

fn bring_back(data: &Path, stopped: &AtomicBool, note: &dyn Fn(&str)) -> Result<(), Error> {
    let settings = Settings::load(data);
    server::validate_settings(&settings)?;
    crash::contained(|| {
        autostart::resume(&Env::discover(settings), &|| stopped.load(Ordering::Acquire), note)
    })?
}

/// `Shadows of Evil, 2 of 4 players`. `map`: the last one and its title.
fn state(env: &Env, status: &Status, map: &mut (String, String)) -> String {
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
            format!("{}, {} of {} players", map.1, count_players(status), env.settings.max_players)
        }
        State::Starting => "The server is starting".into(),
        State::Stopped => "The server is not running".into(),
    }
}

fn fulfil(wish: Wish, voice: &Voice, data: &Path, window_app: &Path, stopped: &AtomicBool) {
    let env = load(data);
    match wish {
        Wish::Open => {
            if let Err(e) = Command::new(window_app).spawn() {
                voice.tell(APP_TITLE, &format!("{} does not open: {e}", window_app.display()));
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
        Wish::Stop => {
            let question = match count_players(&server::status(&env)) {
                0 => None,
                1 => Some("Somebody is playing. Stop the server?".to_string()),
                many => Some(format!("{many} players are in the game. Stop the server?")),
            };
            if question.is_some_and(|question| !tray::ask(&question)) {
                return;
            }
            stopped.store(true, Ordering::Release);
            let env = Env::discover(env.settings);
            if let Err(e) = public::stop(&env, &|line| background::note(data, line)) {
                voice.tell("The server was not stopped", &e.to_string());
            }
        }
    }
}

/// The command for friends, and who cannot use it.
fn invite(env: &Env, port: u16) -> (String, Option<&'static str>) {
    let command = |address: &str| net::connect_to(address, &env.settings.password);
    if let Some(tunnel) = env.settings.tunnel_address() {
        return (command(tunnel), None);
    }
    if let Some(open) = public::current(env) {
        sent_invite::note(&env.data_dir, &open.address);
        return (command(&open.address), None);
    }
    match net::preferred(&net::addresses()) {
        Some(here) => {
            sent_invite::note_at_home(&env.data_dir, here, port);
            (command(&format!("{}:{port}", here.ip)), net::limit_of_invite(here.kind))
        }
        None => {
            let alone = "It works on this PC only, which is not connected to a network.";
            (command(&format!("127.0.0.1:{port}")), Some(alone))
        }
    }
}

//! The care for the server while no window is open (`bsm watch --unseen`).
//! What it does is written down for the next window, and an icon near the
//! clock shows that the server runs.

use bsm_core::caretaker::{self, Caretaker};
use bsm_core::icon::{needs_the_host, ServerIcon};
use bsm_core::server::{self, Env, State};
use bsm_core::settings::Settings;
use bsm_core::{autostart, background, crash, public, scores, Error};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// How long a window takes at most until it asks this one to end.
const WINDOW_OPENS: Duration = Duration::from_secs(4);

fn load(data: &Path) -> Env {
    Env::new(Settings::load(data), data.to_path_buf(), Vec::new())
}

/// Until the server is stopped or a window opens again; with opening hours it
/// or the page for the phone it also waits while the server is stopped.
/// `resume`: Windows was started, and the server has to be started again first.
pub fn watch(data: &Path, window_app: PathBuf, resume: bool) -> Result<i32, Error> {
    let Some(duty) = background::on_duty(data) else { return Ok(1) };
    let errors = RefCell::new(Vec::new());
    let note = |line: &str| {
        background::note(data, line);
        if let Some(error) = needs_the_host(line) {
            errors.borrow_mut().push(error.to_string());
        }
    };
    let mut care = Caretaker::default();
    let (mut last, mut gone) = (None, 0);
    let mut game_log = scores::Follower::default();
    let app = window_app.clone();
    let open = move || match Command::new(&app).spawn() {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("{} does not open: {e}", app.display())),
    };
    let notes = data.to_path_buf();
    let mut icon = ServerIcon::new(data, open, move |line| background::note(&notes, line));
    if resume {
        // A window that opens meanwhile waits, and then reads how it went.
        care.in_charge(data);
        icon.say("The server is starting");
        note("--- Windows was started ---");
        if let Err(e) = bring_back(data, &|| icon.was_stopped(), &note) {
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
        if server::status(&load(data)).state == State::Running {
            icon.tell("Your server is running", "It was started again after you signed in to Windows.");
        }
    }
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
        let waits = background::waits(&env.settings);
        if icon.was_quit() && gone > 0 {
            note("--- Quit near the clock: until this program is opened, the server does not open by itself, and your phone cannot start it ---");
            return false;
        }
        if (gone > 0 && !waits) || !care.in_charge(data) {
            icon.hide();
            return gone < 10 || waits;
        }

        icon.look(&env, &status, &care.take_arrivals(), &errors.take(), false);
        true
    });
    Ok(0)
}

fn bring_back(data: &Path, stopped: &dyn Fn() -> bool, note: &dyn Fn(&str)) -> Result<(), Error> {
    let settings = Settings::load(data);
    server::validate_settings(&settings)?;
    crash::contained(|| autostart::resume(&Env::discover(settings), stopped, note))?
}

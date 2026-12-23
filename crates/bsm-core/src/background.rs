//! The care for a running server after the window was closed: `bsm watch`
//! without a console, until the server is stopped. A window that opens takes
//! over again, and the setup program ends it for an update.

use crate::caretaker::Caretaker;
use crate::error::{io_ctx, Error, Result};
use crate::settings::Settings;
use crate::signal::{self, Signal};
use crate::{autopilot, fsutil, hours, paths, proc, server, servers};
use sha1::{Digest, Sha1};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const PROGRAM: &str = "bsm.exe";
/// What [`start`] calls it with, after `watch`.
pub const UNSEEN: &str = "--unseen";
/// For [`resume`]: start the server first.
pub const RESUME: &str = "--resume";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// How long one waits for another that has been asked to end. That one may be
/// in the middle of starting a crashed server.
const HAND_OVER: Duration = Duration::from_secs(60);
/// How long a new one takes at most to begin; an antivirus program may look
/// at it first.
const BEGINNING: Duration = Duration::from_secs(15);
/// Nobody reads more than this. The oldest go first.
const MOST_NOTES: u64 = 256 * 1024;

/// Each data folder has a server of its own.
fn sign(data_dir: &Path) -> String {
    let folder = Sha1::digest(paths::norm(data_dir)).iter().map(|b| format!("{b:02x}")).collect::<String>();
    format!("BoiiiServerMaker-background-{folder}")
}

fn notes(data_dir: &Path) -> PathBuf {
    data_dir.join("background.log")
}

/// Starts it. `programs` is the folder of this program.
pub fn start(programs: &Path, data_dir: &Path) -> Result<()> {
    begin(programs, data_dir, &["watch", UNSEEN])
}

/// The same after Windows was started: it brings the server back first, see
/// [`crate::autostart::resume`].
pub fn resume(programs: &Path, data_dir: &Path) -> Result<()> {
    if is_looked_after(data_dir) {
        return Err(Error::other("The server is looked after already."));
    }
    begin(programs, data_dir, &["watch", UNSEEN, RESUME])
}

fn begin(programs: &Path, data_dir: &Path, how: &[&str]) -> Result<()> {
    let program = programs.join(PROGRAM);
    if !program.is_file() {
        return Err(Error::Other(format!("{} is missing, which looks after the server.", program.display())));
    }
    let mut watch = Command::new(&program);
    // Not in the program folder, or that could not be removed.
    watch.args(how).current_dir(data_dir).creation_flags(CREATE_NO_WINDOW);
    // For the server with this folder, which may be another one.
    watch.env(servers::VARIABLE, servers::name_of(data_dir).unwrap_or_default());
    watch.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // Or whoever reads what this program writes waits until the server stops.
    proc::keep_std_handles_private();
    io_ctx(watch.spawn(), "start", &program).map(drop)
}

/// Sees to it that somebody looks after the server from now on: a window or
/// `bsm watch` that does already, or else a new one in the background.
pub fn make_sure(programs: &Path, data_dir: &Path) -> Result<()> {
    if is_looked_after(data_dir) {
        return Ok(());
    }
    start(programs, data_dir)?;
    let deadline = Instant::now() + BEGINNING;
    while !is_on(data_dir) {
        if Instant::now() >= deadline {
            return Err(Error::other("The part of this program that looks after the server did not start."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

/// Whether somebody has to be there while the server is stopped: for its
/// opening time, or for the phone, which can start it.
pub fn waits(settings: &Settings) -> bool {
    hours::are_kept(settings) || settings.phone
}

pub fn is_looked_after(data_dir: &Path) -> bool {
    is_on(data_dir) || somebody_else(data_dir)
}

/// A window or `bsm watch` is in charge.
fn somebody_else(data_dir: &Path) -> bool {
    fsutil::open_alone(&Caretaker::lock_file(data_dir)).is_err()
}

/// For the one in the background itself: what tells it to end. None if there
/// is another one already that stays.
pub fn on_duty(data_dir: &Path) -> Option<Signal> {
    let deadline = Instant::now() + HAND_OVER;
    loop {
        let duty = Signal::put_up(&sign(data_dir));
        if duty.is_some() || Instant::now() >= deadline {
            return duty;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

pub fn is_on(data_dir: &Path) -> bool {
    signal::is_up(&sign(data_dir))
}

/// Asks the one in the background to end, which can take a moment. Returns
/// false if there is none.
pub fn relieve(data_dir: &Path) -> bool {
    signal::touch(&sign(data_dir))
}

/// Writes down what it did, for the next window.
pub fn note(data_dir: &Path, line: &str) {
    let path = notes(data_dir);
    if std::fs::metadata(&path).is_ok_and(|file| file.len() > MOST_NOTES) {
        let _ = fsutil::keep_ends(&path, 0, MOST_NOTES / 2);
    }
    if let Ok(mut file) = std::fs::File::options().create(true).append(true).open(path) {
        let _ = writeln!(file, "{} {}", autopilot::stamp(), line.replace("\r\n", "\n").replace('\n', " "));
    }
}

/// What was written down since the last time.
pub fn take_notes(data_dir: &Path) -> Vec<String> {
    let Ok(text) = fsutil::read(&notes(data_dir)) else { return Vec::new() };
    let _ = std::fs::remove_file(notes(data_dir));
    String::from_utf8_lossy(&text).lines().map(str::to_string).collect()
}

/// The last lines of that, for somebody who opens no window. They stay.
pub fn last_notes(data_dir: &Path, most: usize) -> String {
    server::log_tail(&notes(data_dir), most)
}

/// The last things that somebody would want to know: what it did, and what
/// went wrong, without the lines in between.
pub fn headlines(data_dir: &Path, most: usize) -> Vec<String> {
    let all = last_notes(data_dir, usize::MAX);
    let mut found: Vec<String> = all
        .lines()
        .rev()
        .filter(|line| line.contains(" --- ") || line.contains(" ERROR"))
        .take(most)
        .map(|line| line.replace("--- ", "").trim_end_matches("---").trim_end().to_string())
        .collect();
    found.reverse();
    found
}

/// For a window that opens: takes over from the one in the background.
#[derive(Default)]
pub struct TakeOver {
    asked: bool,
    done: bool,
}

impl TakeOver {
    pub fn look(&mut self, care: &mut Caretaker, data_dir: &Path, log: &dyn Fn(&str)) {
        if self.done {
            return;
        }
        if !self.asked {
            relieve(data_dir);
            self.asked = true;
        }
        if !care.in_charge(data_dir) {
            return;
        }
        self.done = true;
        let notes = take_notes(data_dir);
        if !notes.is_empty() {
            log("--- While the window was closed ---");
            notes.iter().for_each(|line| log(line));
        }
    }
}

/// Who looks after the server, for `bsm status`.
pub fn who(data_dir: &Path) -> &'static str {
    if is_on(data_dir) {
        "Looked after in the background, also after a crash."
    } else if somebody_else(data_dir) {
        "Looked after by the open window or bsm watch, also after a crash."
    } else {
        "Nobody looks after it: open the window app, or run bsm watch --background."
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn a_window_takes_over_and_reads_what_happened() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        assert!(!is_on(data) && !relieve(data));
        assert!(who(data).starts_with("Nobody"));

        let duty = on_duty(data).unwrap();
        let mut unseen = Caretaker::default();
        assert!(unseen.in_charge(data) && is_on(data) && !is_on(&data.join("other")));
        note(data, "The server stopped\r\nunexpectedly.");
        assert!(who(data).contains("background"));
        let twice = resume(data, data).unwrap_err().to_string();
        assert!(twice.contains("looked after already"), "{twice}");

        let lines = RefCell::new(Vec::new());
        let log = |line: &str| lines.borrow_mut().push(line.to_string());
        let (mut window, mut take_over) = (Caretaker::default(), TakeOver::default());
        take_over.look(&mut window, data, &log);
        assert!(duty.is_touched(), "asked to end");
        assert!(lines.borrow().is_empty(), "it has not ended yet");

        drop((duty, unseen));
        take_over.look(&mut window, data, &log);
        take_over.look(&mut window, data, &log);
        let lines = lines.into_inner();
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[1].ends_with(" The server stopped unexpectedly."), "{lines:?}");
        assert!(take_notes(data).is_empty());
        assert!(who(data).contains("window"));
    }

    #[test]
    fn the_newest_notes_are_kept_and_the_important_ones_stand_out() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        assert!(last_notes(data, 5).is_empty() && headlines(data, 5).is_empty());
        note(data, "--- Long ago ---");
        let line = "Server: RUNNING ".repeat(20);
        while std::fs::metadata(notes(data)).unwrap().len() <= MOST_NOTES {
            note(data, &line);
        }
        note(data, "--- The server stopped unexpectedly: starting it again ---");
        note(data, "ERROR: no map");
        note(data, "Server: stopped");
        assert!(std::fs::metadata(notes(data)).unwrap().len() < MOST_NOTES * 2 / 3);
        assert!(last_notes(data, 1).ends_with("Server: stopped"));
        let found = headlines(data, 5);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].ends_with(" The server stopped unexpectedly: starting it again"), "{found:?}");
        assert!(found[1].ends_with(" ERROR: no map"), "{found:?}");
        assert_eq!(headlines(data, 1).len(), 1);
    }

    #[test]
    fn it_says_when_the_program_is_missing() {
        let tmp = tempfile::tempdir().unwrap();
        for error in [start(tmp.path(), tmp.path()), make_sure(tmp.path(), tmp.path())] {
            let error = error.unwrap_err().to_string();
            assert!(error.contains("bsm.exe is missing"), "{error}");
        }
    }

    #[test]
    fn nobody_is_started_where_somebody_looks_after_it() {
        let tmp = tempfile::tempdir().unwrap();
        // There is no program here that could be started.
        let mut window = Caretaker::default();
        assert!(window.in_charge(tmp.path()) && make_sure(tmp.path(), tmp.path()).is_ok());
        drop(window);
        assert!(make_sure(tmp.path(), tmp.path()).is_err());
        let _duty = on_duty(tmp.path()).unwrap();
        assert!(make_sure(tmp.path(), tmp.path()).is_ok());
    }
}

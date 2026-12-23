//! "Start with Windows": after the user signs in, the server is started again,
//! public if it was public. Windows opens the main window's program for that,
//! which hands it on to the part in the background: no window appears. Only
//! when the server does not start, the window opens and says why.
//!
//! This is one entry in the user's own list of startup apps, the one that
//! Windows shows under Settings > Apps > Startup. Each further server on this PC
//! has one of its own.

use crate::error::{Error, Result};
use crate::hours::{self, Clock};
use crate::server::{self, Env, State};
use crate::settings::Settings;
use crate::{net, public, servers};
use std::io;
use std::path::{Component, Path, Prefix};
use std::time::{Duration, Instant};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// What the user switched off in Windows itself, in Task Manager or Settings.
/// The entry stays in the list then, and nothing starts.
const MARKS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const NAME: &str = "BoiiiServerMaker";

const ON: &str =
    "Start with Windows is on: after you sign in to Windows, the server is started again in the background, \
                  public if it was public.";
const OFF: &str = "Start with Windows is off: after a restart of Windows the server stays down.";

/// The action the main window's program carries out when Windows opens it (`--do resume`).
pub const ACTION: &str = "resume";
/// The same in the window itself, after it did not work in the background.
pub const IN_THE_WINDOW: &str = "resume-here";

/// True if Windows opens this program (`exe`, the main window) at sign-in.
pub fn is_on(exe: &Path) -> bool {
    Startup::open(KEY_READ).is_ok_and(|startup| startup.is_on(exe))
}

/// The same in words, for `bsm autostart`.
pub fn describe(exe: &Path) -> String {
    Startup::open(KEY_READ).map_or(OFF.to_string(), |startup| startup.describe(exe))
}

pub fn set(exe: &Path, on: bool) -> Result<()> {
    let changed = Startup::open(KEY_READ | KEY_SET_VALUE).and_then(|startup| startup.write(exe, on));
    changed.map_err(|e| Error::Other(format!("The list of startup apps could not be changed: {e}")))
}

/// The folder of the portable version was moved, or its new version unpacked
/// somewhere else: Windows would look for the program where it was. Returns
/// true if it opens `exe` from now on.
pub fn follow(exe: &Path, data_dir: &Path) -> bool {
    // A copy that nobody has used yet has no server to start.
    Settings::file(data_dir).is_file()
        && Startup::open(KEY_READ | KEY_SET_VALUE).and_then(|startup| startup.follow(exe)).unwrap_or(false)
}

/// A server is removed, and starts no more.
pub fn forget(server: &str) {
    if let Ok(startup) = Startup::open_for(Some(server.to_string()), KEY_READ | KEY_SET_VALUE) {
        let _ = startup.run.delete_value(startup.name());
    }
}

/// This program is uninstalled: none of the servers starts any more.
pub fn forget_all(exe: &Path) {
    each(|startup| startup.write(exe, false));
}

/// This program was installed in another folder.
pub fn move_all(old: &Path, new: &Path) {
    each(|startup| {
        let was_on = startup.is_on(old);
        startup.write(old, false)?;
        if was_on {
            startup.write(new, true)
        } else {
            Ok(())
        }
    });
}

fn each(work: impl Fn(&Startup) -> io::Result<()>) {
    let Ok(first) = Startup::open_for(None, KEY_READ | KEY_SET_VALUE) else { return };
    let entries: Vec<String> = first.run.enum_values().flatten().map(|(name, _)| name).collect();
    for server in entries.iter().filter_map(|name| server_of(name)) {
        let _ = Startup::open_for(server, KEY_READ | KEY_SET_VALUE).and_then(|startup| work(&startup));
    }
}

/// Which server an entry of ours is for; None if it is not one of ours.
fn server_of(entry_name: &str) -> Option<Option<String>> {
    let rest = entry_name.strip_prefix(NAME)?;
    if rest.is_empty() {
        return Some(None);
    }
    Some(Some(rest.strip_prefix(" (")?.strip_suffix(')')?.to_string()))
}

/// Not if it is on a drive that is not plugged in, or on another PC: it may
/// still be there.
fn is_gone(program: &Path) -> bool {
    let Some(Component::Prefix(drive)) = program.components().next() else { return false };
    let drive_is_here = || program.ancestors().last().is_some_and(Path::exists);
    matches!(drive.kind(), Prefix::Disk(_)) && drive_is_here() && !program.exists()
}

struct Startup {
    /// None for the first one.
    server: Option<String>,
    run: RegKey,
    /// Windows adds this one when it needs it.
    marks: Option<RegKey>,
}

impl Startup {
    /// For the server this program is for.
    fn open(rights: u32) -> io::Result<Self> {
        Self::open_for(servers::current(), rights)
    }

    fn open_for(server: Option<String>, rights: u32) -> io::Result<Self> {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let run = match rights {
            KEY_READ => user.open_subkey(RUN_KEY)?,
            _ => user.create_subkey_with_flags(RUN_KEY, rights)?.0,
        };
        Ok(Startup { server, run, marks: user.open_subkey_with_flags(MARKS_KEY, rights).ok() })
    }

    fn name(&self) -> String {
        match &self.server {
            None => NAME.into(),
            Some(server) => format!("{NAME} ({server})"),
        }
    }

    fn arguments(&self) -> String {
        match &self.server {
            None => format!(" --do {ACTION}"),
            Some(server) => format!(" {} \"{server}\" --do {ACTION}", servers::OPTION),
        }
    }

    fn command(&self, exe: &Path) -> String {
        format!("\"{}\"{}", exe.display(), self.arguments())
    }

    /// The program in an entry that [`Startup::command`] wrote.
    fn program<'a>(&self, entry: &'a str) -> Option<&'a Path> {
        let (program, rest) = entry.strip_prefix('"')?.split_once('"')?;
        (rest == self.arguments()).then_some(Path::new(program))
    }

    fn entry(&self) -> Option<String> {
        self.run.get_value(self.name()).ok()
    }

    fn entry_of(&self, exe: &Path) -> bool {
        self.entry().is_some_and(|entry| entry.eq_ignore_ascii_case(&self.command(exe)))
    }

    /// Its first byte is odd for an entry that is switched off.
    fn is_switched_off(&self) -> bool {
        let mark = self.marks.as_ref().and_then(|marks| marks.get_raw_value(self.name()).ok());
        mark.is_some_and(|mark| mark.bytes.first().is_some_and(|first| first & 1 == 1))
    }

    fn is_on(&self, exe: &Path) -> bool {
        self.entry_of(exe) && !self.is_switched_off()
    }

    fn describe(&self, exe: &Path) -> String {
        let entry = self.entry().unwrap_or_default();
        match self.program(&entry) {
            Some(_) if self.is_switched_off() => {
                format!("{OFF} Windows itself has it switched off (Settings > Apps > Startup).")
            }
            Some(_) if self.entry_of(exe) => ON.into(),
            Some(other) => format!("{OFF} Windows opens another copy of this program: {}", other.display()),
            None => OFF.into(),
        }
    }

    /// Switching it off leaves the entry of another copy of this program alone.
    fn write(&self, exe: &Path, on: bool) -> io::Result<()> {
        if on {
            self.run.set_value(self.name(), &self.command(exe))?;
        } else if self.entry_of(exe) {
            self.run.delete_value(self.name())?;
        } else {
            return Ok(());
        }
        // Or a new entry would be off from the beginning.
        match &self.marks {
            Some(marks) if self.is_switched_off() => marks.delete_value(self.name()),
            _ => Ok(()),
        }
    }

    fn follow(&self, exe: &Path) -> io::Result<bool> {
        let entry = self.entry().unwrap_or_default();
        let Some(old) = self.program(&entry) else { return Ok(false) };
        if old.file_name() != exe.file_name() || !is_gone(old) {
            return Ok(false);
        }
        // One that is switched off stays that way.
        self.run.set_value(self.name(), &self.command(exe))?;
        Ok(!self.is_switched_off())
    }
}

/// How long to wait for the network after signing in.
const NETWORK: Duration = Duration::from_secs(120);

/// Starts the server after Windows was started. If the PC went off while the
/// server ran, the players go on from the autosave, as after a crash.
/// `unwanted`: somebody does not want it any more, before it has begun.
pub fn resume(env: &Env, unwanted: &dyn Fn() -> bool, log: &dyn Fn(&str)) -> Result<()> {
    let status = server::status(env);
    if status.state != State::Stopped {
        log(&status.summary());
        return Ok(());
    }
    let before = server::load_run(env);
    let came_up = before.as_ref().map(|run| run.came_up());
    if let Some(when) = hours::stays_closed(&env.settings, came_up, Clock::now()) {
        // Or it would look like one that has crashed.
        server::forget(env);
        public::close(env, log);
        log(&format!("The server is closed now. It opens {when}."));
        return Ok(());
    }
    let deadline = Instant::now() + NETWORK;
    if net::default_local_ip().is_none() {
        log("Waiting for the network...");
    }
    while net::default_local_ip().is_none() && Instant::now() < deadline && !unwanted() {
        std::thread::sleep(Duration::from_secs(1));
    }
    let run = server::load_run(env);
    // Stopping the server takes the note about it away.
    if unwanted() || (before.is_some() && run.is_none()) {
        log("Somebody has stopped the server before it was started.");
        return Ok(());
    }
    let resumed = match run {
        Some(run) => server::restart_crashed(env, &run, false, log)?,
        None => false,
    };
    if !resumed {
        server::start(env, log)?;
    }
    if let Err(why) = public::keep_open(env, log) {
        // After a power cut the router may need longer than this PC.
        log(&format!(
            "The router could not be asked to open the port ({why}). It is asked again in a moment."
        ));
    }
    let status = server::wait_and_mend(env, server::LOADING_TIME, log)?;
    if status.stopped_by.is_some() {
        return Err(Error::Other(status.summary()));
    }
    if let Some(why) = status.closed(true).or(status.trouble(Duration::ZERO)) {
        log(&why);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::REG_BINARY;
    use winreg::RegValue;

    /// In a registry file of its own: the real list of startup apps is not touched.
    fn startup(folder: &Path) -> Startup {
        let hive = RegKey::load_app_key(folder.join("hive"), true).unwrap();
        let (run, _) = hive.create_subkey("run").unwrap();
        Startup { server: None, run, marks: Some(hive.create_subkey("marks").unwrap().0) }
    }

    /// What Task Manager writes.
    fn mark(startup: &Startup, first: u8) {
        let mut bytes = vec![0; 12];
        bytes[0] = first;
        let mark = RegValue { bytes, vtype: REG_BINARY };
        startup.marks.as_ref().unwrap().set_raw_value(NAME, &mark).unwrap();
    }

    #[test]
    fn nothing_starts_when_somebody_says_stop_first() {
        let tmp = tempfile::tempdir().unwrap();
        let env = Env::new(Settings::default(), tmp.path().join("data"), Vec::new());
        let said = std::cell::RefCell::new(Vec::new());
        let log = |line: &str| said.borrow_mut().push(line.to_string());
        resume(&env, &|| true, &log).unwrap();
        assert!(said.take().last().unwrap().contains("has stopped the server"));
        // There is no game here, so a start fails.
        assert!(resume(&env, &|| false, &log).is_err());
    }

    #[test]
    fn the_startup_entry_is_set_and_taken_back() {
        let tmp = tempfile::tempdir().unwrap();
        let startup = startup(tmp.path());
        let (here, other) = (Path::new(r"C:\Games & more\B.exe"), Path::new(r"D:\Copy\B.exe"));
        assert!(!startup.is_on(here));
        startup.write(here, false).unwrap(); // nothing to do

        startup.write(here, true).unwrap();
        assert!(startup.is_on(here) && !startup.is_on(other));
        assert_eq!(startup.entry().unwrap(), "\"C:\\Games & more\\B.exe\" --do resume");
        assert_eq!(startup.program(&startup.entry().unwrap()), Some(here));
        startup.write(other, false).unwrap();
        assert!(startup.is_on(here), "another copy does not take it away");

        startup.write(here, false).unwrap();
        assert!(startup.entry().is_none());
    }

    #[test]
    fn each_server_has_an_entry_of_its_own() {
        let tmp = tempfile::tempdir().unwrap();
        let first = startup(tmp.path());
        let run = first.run.open_subkey_with_flags("", KEY_READ | KEY_SET_VALUE).unwrap();
        let modded = Startup { server: Some("My mods".into()), run, marks: None };
        let exe = Path::new(r"C:\B.exe");
        modded.write(exe, true).unwrap();
        assert!(modded.is_on(exe) && !first.is_on(exe));
        assert_eq!(modded.entry().unwrap(), r#""C:\B.exe" --server "My mods" --do resume"#);
        assert_eq!(server_of(&modded.name()), Some(Some("My mods".into())));
        first.write(exe, true).unwrap();
        modded.write(exe, false).unwrap();
        assert!(first.is_on(exe) && !modded.is_on(exe));
        assert_eq!((server_of(NAME), server_of("OneDrive")), (Some(None), None));
    }

    #[test]
    fn switched_off_in_windows_is_off_until_it_is_switched_on_here() {
        let tmp = tempfile::tempdir().unwrap();
        let startup = startup(tmp.path());
        let exe = Path::new(r"C:\B.exe");
        startup.write(exe, true).unwrap();
        mark(&startup, 2);
        assert!(startup.is_on(exe));
        mark(&startup, 3);
        assert!(!startup.is_on(exe) && startup.entry_of(exe));
        startup.write(exe, true).unwrap();
        assert!(startup.is_on(exe));

        // Nor does an old mark keep a new entry off.
        mark(&startup, 3);
        startup.write(exe, false).unwrap();
        assert!(startup.entry().is_none() && !startup.is_switched_off());
        // Without the list of marks everything is on.
        let startup = Startup { marks: None, ..startup };
        startup.write(exe, true).unwrap();
        assert!(startup.is_on(exe));
    }

    #[test]
    fn it_says_why_nothing_starts() {
        let tmp = tempfile::tempdir().unwrap();
        let startup = startup(tmp.path());
        let (here, other) = (Path::new(r"C:\B.exe"), Path::new(r"D:\Copy\B.exe"));
        assert_eq!(startup.describe(here), OFF);
        startup.write(here, true).unwrap();
        assert_eq!(startup.describe(here), ON);
        assert!(startup.describe(other).ends_with(r"another copy of this program: C:\B.exe"));
        mark(&startup, 3);
        assert!(startup.describe(here).contains("Settings > Apps > Startup"));
    }

    #[test]
    fn a_program_that_was_moved_is_started_from_its_new_place() {
        let tmp = tempfile::tempdir().unwrap();
        let startup = startup(tmp.path());
        let (old, new) = (tmp.path().join(r"old\B.exe"), tmp.path().join(r"new\B.exe"));
        assert!(!startup.follow(&new).unwrap(), "it was never on");
        startup.write(&old, true).unwrap();
        assert!(!startup.follow(&tmp.path().join("other.exe")).unwrap());
        assert!(startup.follow(&new).unwrap() && startup.is_on(&new));

        // The other copy is still there, or its drive is not.
        std::fs::create_dir(tmp.path().join("old")).unwrap();
        std::fs::write(&old, "").unwrap();
        startup.write(&old, true).unwrap();
        assert!(!startup.follow(&new).unwrap() && startup.is_on(&old));
        let elsewhere = Path::new(r"\\nowhere.invalid\share\B.exe");
        startup.write(elsewhere, true).unwrap();
        assert!(!startup.follow(&new).unwrap() && startup.is_on(elsewhere));

        std::fs::remove_file(&old).unwrap();
        startup.write(&old, true).unwrap();
        mark(&startup, 3);
        assert!(!startup.follow(&new).unwrap() && startup.entry_of(&new) && !startup.is_on(&new));
    }
}

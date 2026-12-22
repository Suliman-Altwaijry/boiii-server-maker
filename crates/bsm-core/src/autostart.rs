//! "Start with Windows": after the user signs in, the main window opens and
//! starts the server again, public if it was public.
//!
//! This is one entry in the user's own list of startup apps, the one that
//! Windows shows under Settings > Apps > Startup.

use crate::error::{Error, Result};
use crate::server::{self, Env, State};
use crate::{net, public};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NAME: &str = "BoiiiServerMaker";

/// The action the main window carries out when Windows opens it (`--do resume`).
pub const ACTION: &str = "resume";

/// True if Windows opens this program (`exe`, the main window) at sign-in.
pub fn is_on(exe: &Path) -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN_KEY).is_ok_and(|run| entry_of(&run, exe))
}

pub fn set(exe: &Path, on: bool) -> Result<()> {
    let changed = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey_with_flags(RUN_KEY, KEY_READ | KEY_SET_VALUE)
        .and_then(|(run, _)| write(&run, exe, on));
    changed.map_err(|e| Error::Other(format!("The list of startup apps could not be changed: {e}")))
}

fn command(exe: &Path) -> String {
    format!("\"{}\" --do {ACTION}", exe.display())
}

fn entry_of(run: &RegKey, exe: &Path) -> bool {
    run.get_value::<String, _>(NAME).is_ok_and(|entry| entry.eq_ignore_ascii_case(&command(exe)))
}

/// Switching it off leaves the entry of another copy of this program alone.
fn write(run: &RegKey, exe: &Path, on: bool) -> io::Result<()> {
    if on {
        run.set_value(NAME, &command(exe))
    } else if entry_of(run, exe) {
        run.delete_value(NAME)
    } else {
        Ok(())
    }
}

/// How long to wait for the network after signing in.
const NETWORK: Duration = Duration::from_secs(120);

/// Starts the server after Windows was started. If the PC went off while the
/// server ran, the players go on from the autosave, as after a crash.
pub fn resume(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    let status = server::status(env);
    if status.state != State::Stopped {
        log(&status.summary());
        return Ok(());
    }
    let deadline = Instant::now() + NETWORK;
    if net::default_local_ip().is_none() {
        log("Waiting for the network...");
    }
    while net::default_local_ip().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_secs(1));
    }
    let resumed = match server::load_run(env) {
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

    /// In a registry file of its own: the real list of startup apps is not touched.
    #[test]
    fn the_startup_entry_is_set_and_taken_back() {
        let tmp = tempfile::tempdir().unwrap();
        let run = RegKey::load_app_key(tmp.path().join("hive"), true).unwrap();
        let (here, other) = (Path::new(r"C:\Games & more\B.exe"), Path::new(r"D:\Copy\B.exe"));
        assert!(!entry_of(&run, here));
        write(&run, here, false).unwrap(); // nothing to do

        write(&run, here, true).unwrap();
        assert!(entry_of(&run, here) && !entry_of(&run, other));
        assert_eq!(run.get_value::<String, _>(NAME).unwrap(), "\"C:\\Games & more\\B.exe\" --do resume");
        write(&run, other, false).unwrap();
        assert!(entry_of(&run, here), "another copy does not take it away");

        write(&run, here, false).unwrap();
        assert!(run.get_raw_value(NAME).is_err());
    }
}

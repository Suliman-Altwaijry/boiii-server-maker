//! Fallback for PCs where the dedicated server is not installed through the
//! Steam client: Valve's `steamcmd` downloads app 545990.
//!
//! The tool never sees or stores a password. steamcmd runs in its own console
//! window and the user types the password (and approves Steam Guard) there.

use crate::error::{io_ctx, Error, Result};
use crate::plain_path;
use crate::steam::{self, APP_BO3_SERVER, SERVER_EXE, SERVER_SUBDIR};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};

/// Valve's official download address for steamcmd.
pub const STEAMCMD_URL: &str = "https://steamcdn-a.akamaihd.net/client/installer/steamcmd.zip";

const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
/// About as large as the server files are.
const DOWNLOAD_SIZE: u64 = 5 * 1024 * 1024 * 1024;

pub const LOGIN_HELP: &str = "A black console window opens and asks for your Steam password. \
Type it there and press Enter (nothing is shown while you type; this tool never sees it).\r\n\
If your account uses the Steam mobile app (Steam Guard): open the app on your phone right away \
and approve the sign-in. steamcmd only waits a short time. If it gives up, choose Retry; \
after one successful sign-in steamcmd remembers this PC and does not ask again.\r\n\
If it asks for a Steam Guard code instead, type the code from the app or e-mail.\r\n\
The download is about 5 GB. Close the console window when it says it is done.";

pub fn steamcmd_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("steamcmd")
}

/// Steam account names: letters, digits, `_`, `.`, `-`, `@`. Anything else is
/// refused so it cannot be mistaken for another steamcmd command.
pub fn valid_user(user: &str) -> bool {
    !user.is_empty()
        && user.len() <= 64
        && user.chars().all(|c| c.is_ascii_alphanumeric() || "_.-@".contains(c))
}

/// Downloads and unpacks steamcmd if it is not there yet.
pub fn ensure(data_dir: &Path, log: &dyn Fn(&str)) -> Result<PathBuf> {
    let dir = steamcmd_dir(data_dir);
    let exe = dir.join("steamcmd.exe");
    if exe.is_file() {
        return Ok(exe);
    }
    log(&format!("Downloading steamcmd from Valve ({STEAMCMD_URL})"));
    let zip = dir.join("steamcmd.zip");
    crate::download::download(STEAMCMD_URL, &zip)?;
    crate::fsutil::extract_zip_file(&zip, &dir)?;
    let _ = fs::remove_file(&zip);
    if !exe.is_file() {
        return Err(Error::Other("steamcmd.zip did not contain steamcmd.exe".into()));
    }
    Ok(exe)
}

/// The steamcmd arguments for installing the server into `install_root`
/// (the server then lives in `<install_root>\UnrankedServer`).
pub fn arguments(install_root: &Path, user: &str) -> String {
    format!(
        "+force_install_dir \"{}\" +login {} +app_update {} validate +quit",
        install_root.display(),
        user,
        APP_BO3_SERVER
    )
}

/// The server folder, once all of it was downloaded.
pub fn installed_server(install_root: &Path) -> Option<PathBuf> {
    let s = install_root.join(SERVER_SUBDIR);
    (s.join(SERVER_EXE).is_file() && !stopped_early(install_root)).then_some(s)
}

/// steamcmd notes down how far it is, like Steam does. The server's program
/// can be there long before the other files are.
pub fn stopped_early(install_root: &Path) -> bool {
    steam::unfinished_app(&[install_root.to_path_buf()], APP_BO3_SERVER).is_some()
}

/// Forgets a download that was not finished, because the files came from
/// somewhere else.
pub(crate) fn forget_download(install_root: &Path) {
    if stopped_early(install_root) {
        let _ = fs::remove_file(steam::manifest(install_root, APP_BO3_SERVER));
    }
}

/// Why the files are not complete after steamcmd has ended, and what helps.
pub fn what_went_wrong(install_root: &Path) -> String {
    reason(crate::fsutil::free_space(install_root), stopped_early(install_root))
}

fn reason(free: Option<u64>, signed_in: bool) -> String {
    const LITTLE: u64 = 1024 * 1024 * 1024;
    match free {
        Some(free) if free < LITTLE => format!(
            "The drive is full: only {} MB are free. Make room, then try again. The download goes on where it stopped.",
            free / (1024 * 1024)
        ),
        _ if signed_in => "The sign-in worked, but the download stopped before the end. Try again: it goes on where it stopped.".into(),
        _ => "Most common reason: the sign-in was not approved in the Steam mobile app in time, or the password was mistyped.\n\nGet your phone ready first, then approve the sign-in as soon as steamcmd asks.".into(),
    }
}

/// Runs one steamcmd attempt and waits for it. `own_window` opens a separate
/// console that stays open until a key is pressed (for the window app); without
/// it steamcmd uses the current console (for the command-line tool).
/// Returns the server folder if the files are there afterwards.
pub fn run_once(
    steamcmd_exe: &Path,
    install_root: &Path,
    user: &str,
    own_window: bool,
) -> Result<Option<PathBuf>> {
    if !valid_user(user) {
        return Err(Error::Other(
            "Enter your Steam account name (the login name, not the display name).".into(),
        ));
    }
    if install_root.to_string_lossy().contains('"') {
        return Err(Error::Other("The server folder path contains a quote character.".into()));
    }
    io_ctx(fs::create_dir_all(install_root), "create", install_root)?;
    if installed_server(install_root).is_none() && !stopped_early(install_root) {
        crate::server::need_room(install_root, DOWNLOAD_SIZE, crate::fsutil::free_space(install_root))?;
    }
    let args = arguments(&plain_path::for_steam(install_root), user);
    let dir = steamcmd_exe.parent().map(plain_path::for_steam);
    let program = dir.zip(steamcmd_exe.file_name()).map(|(dir, name)| dir.join(name));
    let program = program.as_deref().unwrap_or(steamcmd_exe);
    let status = if own_window {
        let cmd = std::env::var_os("ComSpec")
            .map(PathBuf::from)
            .or_else(|| crate::paths::system32().map(|d| d.join("cmd.exe")))
            .ok_or_else(|| Error::Other("cmd.exe not found".into()))?;
        // cmd /c ""program" args & pause" : the outer quotes are removed by cmd.
        let line = format!(
            "/c \"\"{}\" {} & echo. & echo You can close this window. & pause\"",
            program.display(),
            args
        );
        std::process::Command::new(cmd).raw_arg(line).creation_flags(CREATE_NEW_CONSOLE).status()
    } else {
        std::process::Command::new(program).raw_arg(&args).status()
    };
    io_ctx(status, "run", steamcmd_exe)?;
    Ok(installed_server(install_root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names() {
        assert!(valid_user("some_user-1.x"));
        assert!(valid_user("me@example.com"));
        for bad in ["", "a b", "x +quit", "a\"b", "a;b", "a&b"] {
            assert!(!valid_user(bad), "{bad}");
        }
    }

    #[test]
    fn argument_line() {
        let a = arguments(Path::new(r"X:\My Data\server"), "user1");
        assert_eq!(
            a,
            "+force_install_dir \"X:\\My Data\\server\" +login user1 +app_update 545990 validate +quit"
        );
        assert!(!a.to_lowercase().contains("anonymous"));
    }

    #[test]
    fn a_download_that_was_cut_off_is_not_complete() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("server");
        let folder = root.join(SERVER_SUBDIR);
        fs::create_dir_all(&folder).unwrap();
        fs::create_dir_all(root.join("steamapps")).unwrap();
        fs::write(folder.join(SERVER_EXE), "x").unwrap();
        let note = |flags: u32| {
            let text = format!("\"AppState\"\n{{\n\"StateFlags\" \"{flags}\"\n\"installdir\" \"x\"\n}}");
            fs::write(steam::manifest(&root, APP_BO3_SERVER), text).unwrap();
        };
        assert_eq!(installed_server(&root), Some(folder.clone()), "copied from elsewhere: no note");
        note(1026);
        assert_eq!(installed_server(&root), None);
        note(4);
        assert_eq!(installed_server(&root), Some(folder.clone()));
        note(1030);
        assert_eq!(installed_server(&root), Some(folder.clone()), "an update is no reason to stop");
        forget_download(&root);
        assert!(steam::manifest(&root, APP_BO3_SERVER).is_file(), "nothing to forget");
        note(514);
        forget_download(&root);
        assert_eq!(installed_server(&root), Some(folder));
    }

    #[test]
    fn says_why_a_download_failed() {
        let gb = 1024 * 1024 * 1024;
        assert!(reason(Some(gb / 2), true).contains("only 512 MB"));
        assert!(reason(Some(9 * gb), true).contains("where it stopped"));
        assert!(reason(None, false).contains("mobile app"));
    }

    #[test]
    fn bad_user_is_refused_before_anything_runs() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(run_once(&tmp.path().join("steamcmd.exe"), tmp.path(), "x +quit", false).is_err());
        assert_eq!(installed_server(tmp.path()), None);
    }
}

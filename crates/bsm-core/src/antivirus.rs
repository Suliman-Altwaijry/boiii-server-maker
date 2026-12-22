//! When an antivirus program blocks or removes a file. Scanners can take
//! `boiii.exe` for something bad, as it changes a game while that runs.
//! Whether to trust it is for the user to say: this program only tells what
//! has happened and where to look, and changes nothing about the scanner.

use crate::error::{Error, Result};
use crate::server::CLIENT_EXE;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::time::{Duration, Instant};

/// Opens the list of what Windows Security has blocked.
pub const HISTORY: &str = "windowsdefender://history";
/// Title of the question whether to open it.
pub const TITLE: &str = "Blocked by the antivirus program";

const ERROR_VIRUS_INFECTED: i32 = 225;
const ERROR_VIRUS_DELETED: i32 = 226;

/// Whether Windows says that a scanner is the reason.
pub fn is_behind(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(ERROR_VIRUS_INFECTED | ERROR_VIRUS_DELETED))
}

/// A scanner is the reason: Windows says so.
pub fn blocked(path: &Path) -> Error {
    say("The antivirus program of this PC has blocked this file:", path)
}

/// The file was there and is not any more, or cannot be opened.
pub fn gone(path: &Path) -> Error {
    say("This file was in its place and is not any more. An antivirus program has probably removed or blocked it:", path)
}

/// Says what has happened to the file and what the user can do.
fn say(what: &str, path: &Path) -> Error {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let about = match name.to_lowercase().starts_with(CLIENT_EXE) {
        true => format!(
            "BOIII changes the game while it runs, and scanners can take that for something bad. Whether you \
             trust it is your decision. This program downloads it only from BOIII's own page:\r\n{}\r\n\r\n",
            crate::download::CLIENT_PAGE
        ),
        false => String::new(),
    };
    Error::Blocked(format!(
        "{what}\r\n{}\r\n\r\n{about}If you trust the \
         file: open Windows Security, \"Virus & threat protection\", then \"Protection history\". Choose the \
         entry about it, then \"Actions\" and \"Allow\" or \"Restore\". With another antivirus program, look \
         into its quarantine. Then try again. The antivirus program can stay on.",
        path.display()
    ))
}

/// Opens a program that was put there a moment ago. That is when scanners
/// look at it; some refuse it, others take it away.
pub fn let_through(path: &Path) -> Result<()> {
    match File::open(path).and_then(|mut file| file.read(&mut [0; 2])) {
        Err(e) if is_behind(&e) => Err(blocked(path)),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::PermissionDenied) => Err(gone(path)),
        // Whatever else it is, others tell it better.
        _ => Ok(()),
    }
}

/// [`let_through`], and for a while longer: the scanner may take its time.
pub fn stays(path: &Path, time: Duration) -> Result<()> {
    let until = Instant::now() + time;
    loop {
        let_through(path)?;
        if Instant::now() >= until {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::io_ctx;

    #[test]
    fn an_error_of_the_scanner_is_told_from_others() {
        let exe = Path::new(r"C:\server\boiii.exe");
        for code in [225, 226] {
            let refused: std::io::Result<()> = Err(std::io::Error::from_raw_os_error(code));
            let error = io_ctx(refused, "start", exe).unwrap_err();
            assert!(matches!(error, Error::Blocked(_)), "{error}");
            let text = error.to_string();
            assert!(text.contains(r"C:\server\boiii.exe") && text.contains("your decision"), "{text}");
            assert!(text.contains("can stay on"), "nobody is told to switch it off");
        }
        let refused: std::io::Result<()> = Err(std::io::Error::from_raw_os_error(5));
        assert!(matches!(io_ctx(refused, "start", exe), Err(Error::Other(_))));
        assert!(!blocked(Path::new(r"C:\x\steamcmd.exe")).to_string().contains("BOIII"));
    }

    #[test]
    fn a_program_that_is_taken_away_is_noticed() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("boiii.exe");
        std::fs::write(&exe, "MZ").unwrap();
        stays(&exe, Duration::ZERO).unwrap();
        let (scanner, taken) = (exe.clone(), Duration::from_millis(400));
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(taken);
            std::fs::remove_file(scanner).unwrap();
        });
        assert!(matches!(stays(&exe, Duration::from_secs(20)), Err(Error::Blocked(_))));
        scanner.join().unwrap();
    }
}

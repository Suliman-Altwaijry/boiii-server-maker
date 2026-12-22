//! Errors in this program itself. They are written down for a bug report, and
//! kept from ending the work that has to go on, such as looking after a
//! public server.

use crate::error::{Error, Result};
use crate::{fsutil, VERSION};
use std::fs;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// An error that comes again and again must not fill the drive.
const LARGEST: u64 = 256 * 1024;

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("crash.log")
}

/// Writes every such error into [`file`] from now on.
pub fn write_down(data_dir: PathBuf) {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |error| {
        let thread = std::thread::current();
        note(&data_dir, &format!("thread {}: {error}", thread.name().unwrap_or("-")));
        before(error);
    }));
}

fn note(data_dir: &Path, text: &str) {
    let path = file(data_dir);
    if fs::metadata(&path).is_ok_and(|m| m.len() > LARGEST) {
        let _ = fsutil::keep_ends(&path, 0, LARGEST / 2);
    }
    let when = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let line = format!("{when} version {VERSION}, {text}\r\n");
    let file = fs::File::options().create(true).append(true).open(path);
    let _ = file.and_then(|mut f| f.write_all(line.as_bytes()));
}

/// Runs `work`. An error in the program itself comes back like any other
/// error, instead of ending the thread.
pub fn contained<T>(work: impl FnOnce() -> T) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|why| {
        let text = why.downcast_ref::<String>().map(String::as_str);
        let text = text.or(why.downcast_ref::<&str>().copied()).unwrap_or("unknown");
        Error::Other(format!(
            "This program made a mistake ({text}). Please report it: \"Copy problem report\" on the Log page, or bsm report, collects what is needed."
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_becomes_an_error() {
        assert_eq!(contained(|| 5).unwrap(), 5);
        let number = String::from("five");
        let error = contained(|| number.parse::<u32>().unwrap()).unwrap_err().to_string();
        assert!(error.contains("InvalidDigit") && error.contains("report"), "{error}");
        assert!(contained(|| panic!("plain")).unwrap_err().to_string().contains("(plain)"));
    }

    #[test]
    fn the_file_does_not_grow_for_ever() {
        let tmp = tempfile::tempdir().unwrap();
        note(tmp.path(), "the first");
        for n in 0..300 {
            note(tmp.path(), &format!("{n} {}", "x".repeat(2000)));
        }
        let text = fs::read_to_string(file(tmp.path())).unwrap();
        assert!(text.len() as u64 <= LARGEST + 3000, "{}", text.len());
        assert!(!text.contains("the first") && text.contains(", 299 xxx") && text.contains(VERSION));
    }
}

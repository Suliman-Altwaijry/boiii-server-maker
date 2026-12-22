//! Folders with names that BOIII cannot read. BOIII and the game turn the
//! names of their folders into the old character set of Windows, the one of
//! the "language for non-Unicode programs". A letter that it does not have,
//! as in `C:\Users\Максим` on a PC set to English, ends them at the start.
//!
//! The way round is a link with a plain name that leads into the folder.

use crate::error::{io_ctx, Error, Result};
use crate::{fsutil, paths};
use sha1::{Digest, Sha1};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use windows_sys::Win32::Globalization::{GetACP, WideCharToMultiByte, WC_NO_BEST_FIT_CHARS};
use winreg::{enums::HKEY_LOCAL_MACHINE, RegKey};

/// Character sets that have every letter: UTF-8 and GB 18030.
const HAVE_ALL: [u32; 2] = [65001, 54936];

/// Whether BOIII can read this path, or a part of one.
pub fn readable(path: impl AsRef<OsStr>) -> bool {
    fits(path.as_ref(), character_set())
}

/// The one that this PC gives to old programs. This program has UTF-8 for
/// itself, so Windows would answer with that.
fn character_set() -> u32 {
    let key = r"SYSTEM\CurrentControlSet\Control\Nls\CodePage";
    let set = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key).and_then(|key| key.get_value("ACP"));
    let set = set.ok().and_then(|number: String| number.trim().parse().ok());
    // SAFETY: a plain call without memory of ours.
    set.unwrap_or_else(|| unsafe { GetACP() })
}

fn fits(text: &OsStr, code_page: u32) -> bool {
    let wide: Vec<u16> = text.encode_wide().collect();
    if text.is_ascii() || HAVE_ALL.contains(&code_page) {
        return true;
    }
    let mut left_out = 0;
    // SAFETY: only asks how much room the text needs; `wide` and `left_out`
    // outlive the call.
    let len = unsafe {
        WideCharToMultiByte(
            code_page,
            WC_NO_BEST_FIT_CHARS,
            wide.as_ptr(),
            wide.len() as i32,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            &mut left_out,
        )
    };
    len > 0 && left_out == 0
}

/// Where the links are: a folder that every account can use, with a name that
/// is the same in every language.
fn links() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("ProgramData")?).join(crate::APP_NAME))
}

/// The same folder by a way that is `fine`: itself, or through a link in
/// `links` to its last part that is not.
fn way_to(folder: &Path, links: &Path, fine: impl Fn(&OsStr) -> bool) -> Result<PathBuf> {
    let parts: Vec<Component> = folder.components().collect();
    let Some(last) = parts.iter().rposition(|part| !fine(part.as_os_str())) else {
        return Ok(folder.to_path_buf());
    };
    let target: PathBuf = parts[..=last].iter().collect();
    let name: String =
        Sha1::digest(paths::norm(&target)).iter().take(8).map(|byte| format!("{byte:02x}")).collect();
    let link = links.join(name);
    let leads_there = |link: &Path| {
        fsutil::is_reparse_point(link)
            && fsutil::link_target(link).is_some_and(|to| paths::norm(&to) == paths::norm(&target))
    };
    if !leads_there(&link) {
        if fsutil::is_reparse_point(&link) {
            io_ctx(std::fs::remove_dir(&link), "replace the link", &link)?;
        }
        fsutil::make_junction(&target, &link)?;
    }
    Ok(parts[last + 1..].iter().fold(link, |way, part| way.join(part)))
}

/// How BOIII is started, so that it can read its folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    /// The folder with `boiii.exe`.
    pub dir: PathBuf,
    /// Windows' folder of the user, if BOIII cannot read its name. That is
    /// where it looks for its own files.
    user: Option<PathBuf>,
}

impl Way {
    /// `dir` is the folder with `boiii.exe`.
    pub fn to(dir: &Path, log: &dyn Fn(&str)) -> Result<Way> {
        let user = std::env::var_os("USERPROFILE").map(PathBuf::from);
        // Its own files are below it, unless somebody has moved them.
        let user = user.filter(|_| !readable(paths::local_app_data()));
        let way = Way::with(dir, user.as_deref(), links().as_deref(), |name| readable(name))?;
        if way.dir != dir || way.user.is_some() {
            log(&format!(
                "BOIII cannot read all letters in the names of its folders. It is started through a link: {}",
                way.dir.display()
            ));
        }
        Ok(way)
    }

    fn with(
        dir: &Path,
        user: Option<&Path>,
        links: Option<&Path>,
        fine: impl Fn(&OsStr) -> bool,
    ) -> Result<Way> {
        let way = |folder: &Path| {
            let links = links.ok_or_else(|| Error::other("Windows does not say where ProgramData is."));
            links.and_then(|links| way_to(folder, links, &fine)).map_err(|e| {
                Error::Other(format!(
                    "BOIII cannot read all letters in the name of this folder, and would end at the start:\r\n\
                     {}\r\nA link with a plain name could not be made: {e}\r\nChoose a server folder with plain \
                     letters (a to z) on the Setup page.",
                    folder.display()
                ))
            })
        };
        Ok(Way { dir: way(dir)?, user: user.map(way).transpose()? })
    }

    /// For the program that is started, or the one that will start it.
    pub fn show(&self, command: &mut Command) {
        if let Some(user) = &self.user {
            command.env("USERPROFILE", user);
        }
    }
}

/// The same folder for steamcmd. Steam does not run from a folder with any
/// letter but the English ones.
pub fn for_steam(folder: &Path) -> PathBuf {
    let way = links().and_then(|links| way_to(folder, &links, OsStr::is_ascii).ok());
    way.unwrap_or_else(|| folder.to_path_buf())
}

/// Takes the links away. What they lead to stays.
pub fn remove_links() {
    links().iter().for_each(|links| remove_links_in(links));
}

fn remove_links_in(links: &Path) {
    for entry in std::fs::read_dir(links).into_iter().flatten().flatten() {
        if fsutil::is_reparse_point(&entry.path()) {
            let _ = std::fs::remove_dir(entry.path());
        }
    }
    let _ = std::fs::remove_dir(links);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_name_is_readable_where_the_character_set_has_its_letters() {
        let fits = |name: &str, code_page| fits(OsStr::new(name), code_page);
        // Western, Cyrillic, Arabic, Turkish and Japanese Windows.
        for code_page in [1252, 1251, 1256, 1254, 932, 65001] {
            assert!(fits(r"C:\Users\Max Power (2)\x", code_page));
        }
        assert!(fits("Müller", 1252) && !fits("Müller", 1251));
        assert!(fits("Максим", 1251) && !fits("Максим", 1252));
        assert!(fits("سليمان", 1256) && !fits("سليمان", 1252));
        // Not one that only looks like it.
        assert!(fits("Işık", 1254) && !fits("Işık", 1252));
        assert!(fits("さくら", 932) && !fits("さくら", 1252));
        assert!(!fits("🎮", 1252) && fits("🎮", 65001));
    }

    #[test]
    fn a_link_leads_into_a_folder_that_boiii_cannot_read() {
        let tmp = tempfile::tempdir().unwrap();
        let links = tmp.path().join("links");
        let user = tmp.path().join("Максим");
        let server = user.join("AppData").join("server");
        fs::create_dir_all(&server).unwrap();
        fs::write(server.join("boiii.exe"), "MZ").unwrap();
        let ascii = OsStr::is_ascii;

        assert_eq!(way_to(tmp.path(), &links, ascii).unwrap(), tmp.path());
        assert!(!links.exists(), "no link without need");

        let way = Way::with(&server, Some(&user), Some(&links), ascii).unwrap();
        assert!(way.dir.as_os_str().is_ascii() && way.dir.ends_with(r"AppData\server"));
        assert_eq!(fs::read_to_string(way.dir.join("boiii.exe")).unwrap(), "MZ");
        // One link does for both.
        let link = way.user.clone().unwrap();
        assert!(way.dir.starts_with(&link));
        assert_eq!(fs::read_dir(&links).unwrap().count(), 1);
        assert_eq!(Way::with(&server, Some(&user), Some(&links), ascii).unwrap(), way);

        // A link that somebody bent leads there again.
        fs::remove_dir(&link).unwrap();
        fsutil::make_junction(&links, &link).unwrap();
        assert_eq!(way_to(&server, &links, ascii).unwrap(), way.dir);
        assert!(way.dir.join("boiii.exe").is_file());

        let mut command = Command::new("boiii.exe");
        way.show(&mut command);
        assert!(command
            .get_envs()
            .any(|(name, value)| name == "USERPROFILE" && value == Some(link.as_os_str())));

        fs::write(links.join("note.txt"), "somebody's own").unwrap();
        remove_links_in(&links);
        assert!(!link.exists() && links.join("note.txt").is_file());
        assert!(server.join("boiii.exe").is_file(), "only the link is gone");
    }

    #[test]
    fn without_a_link_it_says_what_helps() {
        let tmp = tempfile::tempdir().unwrap();
        let server = tmp.path().join("игры");
        fs::create_dir_all(&server).unwrap();
        // A file is in the way.
        let links = tmp.path().join("links");
        fs::write(&links, "x").unwrap();
        for links in [Some(links.as_path()), None] {
            let error = Way::with(&server, None, links, OsStr::is_ascii).unwrap_err().to_string();
            assert!(error.contains("игры") && error.contains("Setup page"), "{error}");
        }
    }
}

//! Puts the files of a new version into the program folder: all of them or
//! none, also while the old version is open. Used by the setup program.

use crate::error::{io_ctx, Error, Result};
use crate::proc::{self, ProcInfo};
use crate::signal::{self, Signal};
use crate::{background, fsutil};
use std::fs;
use std::io::{Read, Seek};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

/// The entry in Settings > Apps, in the user's part of the registry.
pub const APPS_ENTRY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\BoiiiServerMaker";
const LIST: &str = "install-manifest.txt";
/// The new files are unpacked here first, inside the program folder.
const NEW: &str = "new-version.tmp";
/// Windows cannot delete a program that runs, but it can rename it.
const REPLACED: &str = ".old-version";
/// Up while the setup program closes windows.
const CLOSING: &str = "BoiiiServerMaker-setup";

/// What the setup program put on the PC, kept in the program folder.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Installed {
    /// Relative to the program folder.
    pub files: Vec<PathBuf>,
    pub shortcuts: Vec<PathBuf>,
}

impl Installed {
    /// None if the folder is not one that the setup program made.
    pub fn load(dir: &Path) -> Option<Installed> {
        let text = fs::read_to_string(dir.join(LIST)).ok()?;
        let paths =
            |kind: &str| text.lines().filter_map(|l| l.strip_prefix(kind)).map(PathBuf::from).collect();
        let (mut files, mut shortcuts): (Vec<PathBuf>, Vec<PathBuf>) = (paths("file:"), paths("shortcut:"));
        // Everything in here gets deleted one day, so only what can be ours.
        files.retain(|f| f.components().all(|c| matches!(c, Component::Normal(_))) && f != Path::new(""));
        shortcuts.retain(|l| l.is_absolute() && l.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")));
        Some(Installed { files, shortcuts })
    }

    pub fn save(&self, dir: &Path) -> Result<()> {
        let line = |kind: &str, path: &PathBuf| format!("{kind}:{}\r\n", path.display());
        let files = self.files.iter().map(|f| line("file", f));
        let text: String = files.chain(self.shortcuts.iter().map(|l| line("shortcut", l))).collect();
        fsutil::write_whole(&dir.join(LIST), &text)
    }

    /// Path of the list itself.
    pub fn list(dir: &Path) -> PathBuf {
        dir.join(LIST)
    }

    /// The installed programs that run at the moment.
    pub fn open_programs(&self, dir: &Path) -> Vec<ProcInfo> {
        let is_program = |f: &&PathBuf| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe"));
        self.files.iter().filter(is_program).flat_map(|f| proc::running_from(&dir.join(f))).collect()
    }
}

/// The copy of this program that Settings > Apps shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Copy {
    pub dir: PathBuf,
    pub version: String,
    pub installed: Installed,
}

/// What the setup program did without a window, and why not.
pub fn silent_log() -> PathBuf {
    std::env::temp_dir().join("BoiiiServerMakerSetup.log")
}

/// Why the setup program has failed. `said`: how long its log was before.
pub fn problem_since(said: u64) -> Option<String> {
    let text = fs::read(silent_log()).ok()?;
    let news = String::from_utf8_lossy(text.get(usize::try_from(said).ok()?..)?).into_owned();
    let (_, why) = news.split_once("error: ")?;
    Some(why.split_whitespace().collect::<Vec<_>>().join(" "))
}

impl Copy {
    pub fn of_this_user() -> Option<Copy> {
        Copy::find(&RegKey::predef(HKEY_CURRENT_USER))
    }

    /// `user` is the user's part of the registry. None if there is no copy, or
    /// if its folder is gone.
    pub fn find(user: &RegKey) -> Option<Copy> {
        let entry = user.open_subkey(APPS_ENTRY).ok()?;
        let dir = PathBuf::from(entry.get_value::<String, _>("InstallLocation").ok()?);
        let installed = Installed::load(&dir).filter(|_| dir.is_absolute())?;
        Some(Copy { dir, version: entry.get_value("DisplayVersion").unwrap_or_default(), installed })
    }

    pub fn is_in(&self, dir: &Path) -> bool {
        proc::same_file(&self.dir, dir)
    }
}

/// Asks programs to close their windows, as a click on the X does, and waits
/// for them. Those that look after a server in the background end too.
/// Returns those that are still there: they have no window, or are in the
/// middle of something.
pub fn close(programs: &[ProcInfo], data_dirs: &[PathBuf], patience: Duration) -> Vec<ProcInfo> {
    let _sign = Signal::put_up(CLOSING);
    let is_open = |p: &ProcInfo| proc::info(p.pid).is_some_and(|now| now.created == p.created);
    let is_tool =
        |p: &ProcInfo| p.exe.file_name().is_some_and(|name| name.eq_ignore_ascii_case(background::PROGRAM));
    let relieve = |dirs: &[PathBuf]| dirs.iter().filter(|dir| background::relieve(dir)).count() > 0;
    let relieved = programs.iter().any(is_tool) && relieve(data_dirs);
    let asked: Vec<&ProcInfo> =
        programs.iter().filter(|p| proc::ask_to_close(p.pid) || relieved && is_tool(p)).collect();
    let deadline = Instant::now() + patience;
    while asked.iter().any(|p| is_open(p)) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
    }
    programs.iter().filter(|p| is_open(p)).cloned().collect()
}

/// The setup program closes the windows at the moment, and does what is needed
/// for a running server itself. A window does not ask about it then.
pub fn is_closing_windows() -> bool {
    signal::is_up(CLOSING)
}

/// Replaces the files in `dir` with those of the archive. If one of them
/// cannot be replaced, all of the old ones are put back. Returns the files,
/// relative to `dir`.
pub fn replace_files<R: Read + Seek>(archive: R, dir: &Path) -> Result<Vec<PathBuf>> {
    io_ctx(fs::create_dir_all(dir), "create", dir)?;
    let new = dir.join(NEW);
    let _ = fs::remove_dir_all(&new);
    let files = fsutil::extract_zip(archive, &new).and_then(|files| {
        files.iter().for_each(|f| fsutil::flush_to_disk(&new.join(f)));
        swap(&files, &new, dir)?;
        Ok(files)
    });
    let _ = fs::remove_dir_all(&new);
    remove_replaced(dir, Duration::ZERO);
    files
}

fn swap(files: &[PathBuf], new: &Path, dir: &Path) -> Result<()> {
    // (file, the old one)
    let mut done: Vec<(PathBuf, Option<PathBuf>)> = Vec::new();
    let result = files.iter().try_for_each(|file| {
        let target = dir.join(file);
        if let Some(parent) = target.parent() {
            io_ctx(fs::create_dir_all(parent), "create", parent)?;
        }
        let old = if target.exists() {
            let old = free_name(&target)?;
            io_ctx(fsutil::replace(&target, &old), "replace", &target)?;
            Some(old)
        } else {
            None
        };
        done.push((target.clone(), old));
        io_ctx(fsutil::replace(&new.join(file), &target), "write", &target)
    });
    if result.is_err() {
        for (target, old) in done.iter().rev() {
            let _ = match old {
                Some(old) => fsutil::replace(old, target),
                None => fs::remove_file(target),
            };
        }
    }
    result
}

/// A version before the last one may be open too, and have its name still.
fn free_name(target: &Path) -> Result<PathBuf> {
    let name = |n: u32| {
        let mut name = target.as_os_str().to_owned();
        name.push(format!("{REPLACED}{n}"));
        PathBuf::from(name)
    };
    (1..100).map(name).find(|p| !p.exists()).ok_or_else(|| {
        Error::Other(format!("Too many old versions of {} are open. Restart Windows.", target.display()))
    })
}

/// Deletes files. Windows holds on to a program for a moment after it was
/// closed, so this is tried for a while. Returns those that are still there.
pub fn remove(files: Vec<PathBuf>, patience: Duration) -> Vec<PathBuf> {
    let deadline = Instant::now() + patience;
    let mut left = files;
    loop {
        left.retain(|f| fs::remove_file(f).is_err() && fs::symlink_metadata(f).is_ok());
        if left.is_empty() || Instant::now() >= deadline {
            return left;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Deletes the files of old versions, except those still in use.
pub fn remove_replaced(dir: &Path, patience: Duration) {
    let mut replaced = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let number = name.rsplit_once(REPLACED).map(|(_, number)| number);
        if number.is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            replaced.push(entry.path());
        }
    }
    remove(replaced, patience);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use std::process::{Child, Command, Stdio};

    fn archive(files: &[(&str, &[u8])]) -> Cursor<Vec<u8>> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            zip.write_all(content).unwrap();
        }
        zip.finish().unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let entries = fs::read_dir(dir).unwrap().flatten();
        let mut names: Vec<String> = entries.map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        names
    }

    /// A small Windows program that runs for a while, from `exe`.
    fn running(exe: &Path) -> Child {
        fs::copy(crate::paths::system32().unwrap().join("PING.EXE"), exe).unwrap();
        let mut ping = Command::new(exe);
        ping.args(["-n", "60", "127.0.0.1"]).stdin(Stdio::null()).stdout(Stdio::null());
        ping.spawn().unwrap()
    }

    #[test]
    fn a_program_is_replaced_while_it_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("readme.txt"), "old").unwrap();
        fs::write(dir.join("notes.old-version"), "the user's own").unwrap();
        let mut old = running(&dir.join("tool.exe"));
        let installed =
            Installed { files: vec!["tool.exe".into(), "readme.txt".into()], ..Default::default() };
        assert_eq!(installed.open_programs(dir)[0].pid, old.id());

        let new: [(&str, &[u8]); 3] = [("readme.txt", b"new"), ("tool.exe", b"MZ new"), ("more/x.txt", b"x")];
        let files = replace_files(archive(&new), dir).unwrap();
        assert_eq!(files, [Path::new("readme.txt"), Path::new("tool.exe"), Path::new("more/x.txt")]);
        assert_eq!(fs::read(dir.join("tool.exe")).unwrap(), b"MZ new");
        assert_eq!(fs::read(dir.join("readme.txt")).unwrap(), b"new");
        assert!(old.try_wait().unwrap().is_none(), "the old one still runs");
        // It has no window that could be closed.
        assert_eq!(
            close(&[proc::info(old.id()).unwrap()], &[dir.to_path_buf()], Duration::from_secs(5)).len(),
            1
        );
        let kept = ["more", "notes.old-version", "readme.txt", "tool.exe"];
        assert_eq!(names(dir), [&kept[..], &["tool.exe.old-version1"]].concat());

        old.kill().unwrap();
        old.wait().unwrap();
        remove_replaced(dir, Duration::from_secs(10));
        assert_eq!(names(dir), kept);
    }

    #[test]
    fn if_one_file_cannot_be_replaced_all_stay_as_they_are() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        fs::write(dir.join("a.txt"), "old a").unwrap();
        fs::write(dir.join("c.txt"), "old c").unwrap();
        // Another program has it open and lets nobody rename it.
        let held = fsutil::open_alone(&dir.join("c.txt")).unwrap();
        let new: [(&str, &[u8]); 3] = [("a.txt", b"new a"), ("b.txt", b"new b"), ("c.txt", b"new c")];
        let error = replace_files(archive(&new), dir).unwrap_err().to_string();
        assert!(error.contains("c.txt"), "{error}");
        let both = || vec![dir.join("c.txt"), dir.join("missing.txt")];
        assert_eq!(remove(both(), Duration::from_millis(150)), [dir.join("c.txt")]);
        drop(held);
        assert_eq!(names(dir), ["a.txt", "c.txt"]);
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"old a");
        assert_eq!(fs::read(dir.join("c.txt")).unwrap(), b"old c");

        // An installer that is broken changes nothing either.
        assert!(replace_files(Cursor::new(b"no archive".to_vec()), dir).is_err());
        assert_eq!(fs::read(dir.join("a.txt")).unwrap(), b"old a");
    }

    #[test]
    fn an_update_finds_the_copy_that_is_there() {
        let tmp = tempfile::tempdir().unwrap();
        // In a registry file of its own: the real list of apps is not touched.
        let user = RegKey::load_app_key(tmp.path().join("hive"), true).unwrap();
        assert_eq!(Copy::find(&user), None);
        let dir = tmp.path().join("Games").join("Boiii");
        fs::create_dir_all(&dir).unwrap();
        let (entry, _) = user.create_subkey(APPS_ENTRY).unwrap();
        entry.set_value("InstallLocation", &dir.display().to_string()).unwrap();
        entry.set_value("DisplayVersion", &"0.50.0").unwrap();
        assert_eq!(Copy::find(&user), None, "the folder is not ours any more");

        let installed = Installed { files: vec!["bsm.exe".into()], ..Default::default() };
        installed.save(&dir).unwrap();
        let copy = Copy::find(&user).unwrap();
        assert_eq!((&copy.dir, copy.version.as_str(), &copy.installed), (&dir, "0.50.0", &installed));
        assert!(copy.is_in(&tmp.path().join("games").join("BOIII")));
        assert!(!copy.is_in(tmp.path()));
    }

    #[test]
    fn the_list_names_only_what_can_be_ours() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(Installed::load(tmp.path()), None);
        let mine = Installed {
            files: vec!["bsm.exe".into(), r"docs\a.txt".into()],
            shortcuts: vec![r"C:\Users\me\Boiii.lnk".into()],
        };
        mine.save(tmp.path()).unwrap();
        assert_eq!(Installed::load(tmp.path()), Some(mine.clone()));

        let text = fs::read_to_string(tmp.path().join(LIST)).unwrap();
        let more =
            "file:..\\x\r\nfile:C:\\x\r\nfile:\\x\r\nfile:\r\nshortcut:C:\\x.txt\r\nshortcut:x.lnk\r\n";
        fs::write(tmp.path().join(LIST), text + more).unwrap();
        assert_eq!(Installed::load(tmp.path()), Some(mine));
    }
}

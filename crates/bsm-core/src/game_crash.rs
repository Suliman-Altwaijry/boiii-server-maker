//! What BOIII writes when the game crashes: a few lines in the server's
//! output, and a report in its `minidumps` folder that can name the script
//! that was running. After most crashes the process goes on without a map, so
//! nobody can join and nothing else tells it from a map that is loading.

use crate::script_errors::{added_script, without_colours};
use crate::{fsutil, paths};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

const START: &str = "CRASH DETECTED";
/// Written when the report is complete, if the process goes on.
const OVER: &str = "Server crash: ";
/// Longer than writing the report takes.
const WRITING: Duration = Duration::from_secs(20);
/// Newest reports that are looked at: the game writes some of its own.
const REPORTS: usize = 6;
/// Reports about the server that are kept. BOIII deletes none, and each holds
/// a part of the game's memory.
const KEPT: usize = 10;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameCrash {
    /// `invalid memory access in BlackOps3.exe + 0x12AB`
    pub what: String,
    /// The script that ran at that moment. It need not be to blame.
    pub script: Option<String>,
    /// For the people who make BOIII.
    pub report: Option<PathBuf>,
}

/// The crash in the output of the last server. `gone`: its process has ended.
/// None as well while BOIII is still writing about it.
pub fn find(log: &Path, gone: bool) -> Option<GameCrash> {
    find_with(log, gone, &paths::boiii_data_dir().join("minidumps"))
}

fn find_with(log: &Path, gone: bool, reports: &Path) -> Option<GameCrash> {
    let said = Said::in_text(&fsutil::read_end(log, 512 * 1024).ok()?)?;
    let report = report_of(&said, reports);
    let quiet = || {
        let changed = fs::metadata(log).and_then(|m| m.modified()).ok();
        changed.is_none_or(|at| at.elapsed().is_ok_and(|time| time > WRITING))
    };
    if !(gone || said.over || report.is_some() || quiet()) {
        return None;
    }
    let (report, told) = report.unzip();
    let script = said.script.clone().or_else(|| script_in(&told?));
    Some(GameCrash { what: said.what(), script, report })
}

/// The lines about a crash. BOIII writes each one twice, by two ways that can
/// be at different speeds.
#[derive(Debug, Default)]
struct Said {
    exception: String,
    module: String,
    address: String,
    thread: String,
    script: Option<String>,
    over: bool,
}

impl Said {
    fn in_text(output: &str) -> Option<Said> {
        let mut said: Option<Said> = None;
        for line in output.lines() {
            let line = without_colours(line);
            if line.contains(START) {
                // The same crash again, or another one later on.
                said = said.filter(|s| !s.over).or_else(|| Some(Said::default()));
                continue;
            }
            let Some(said) = &mut said else { continue };
            said.over |= line.contains(OVER);
            said.script = said.script.take().or_else(|| script_in(&line));
            let Some((name, value)) = line.split_once(':') else { continue };
            let place = match name.trim() {
                "Exception" => &mut said.exception,
                "Module" => &mut said.module,
                "Address" => &mut said.address,
                "Thread" => &mut said.thread,
                _ => continue,
            };
            if place.is_empty() {
                *place = value.trim().into();
            }
        }
        said
    }

    fn what(&self) -> String {
        // `EXCEPTION_ACCESS_VIOLATION (0xC0000005)`
        let (name, code) = self.exception.split_once(' ').unwrap_or((&self.exception, ""));
        let name = match name.trim_start_matches("EXCEPTION_") {
            "" => "unknown error".into(),
            "ACCESS_VIOLATION" => "invalid memory access".into(),
            "UNKNOWN" => format!("error {}", code.trim_matches(['(', ')'])),
            other => other.replace('_', " ").to_lowercase(),
        };
        if self.module.is_empty() {
            return name;
        }
        format!("{name} in {}", self.module)
    }
}

/// `The GSC script 'custom_scripts/zm/hud.gsc' was running when the game crashed`
fn script_in(text: &str) -> Option<String> {
    let (_, rest) = text.split_once("The GSC script '")?;
    let (path, rest) = rest.split_once('\'')?;
    if !rest.starts_with(" was running") {
        return None;
    }
    Some(added_script(path).unwrap_or_else(|| path.replace('\\', "/").to_lowercase()))
}

/// The report about this crash and its text. The game on this PC writes its
/// own there too, so address and thread have to be the same.
fn report_of(said: &Said, reports: &Path) -> Option<(PathBuf, String)> {
    if said.address.is_empty() {
        return None;
    }
    let thread = said.thread.split(' ').next().unwrap_or("");
    newest_first(reports).into_iter().take(REPORTS).find_map(|path| {
        let text = info(&path)?;
        let value = |name: &str| {
            let line = text.lines().find_map(|line| line.strip_prefix(name)?.strip_prefix(": "));
            line.unwrap_or("").split(' ').next().unwrap_or("").to_string()
        };
        let same = value("Address").eq_ignore_ascii_case(&said.address) && value("Thread ID") == thread;
        same.then_some((path, text))
    })
}

fn newest_first(reports: &Path) -> Vec<PathBuf> {
    let is_report = |path: &Path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        name.contains("crash") && name.ends_with(".zip")
    };
    let files = fs::read_dir(reports).into_iter().flatten().flatten().map(|e| e.path());
    let mut files: Vec<_> = files
        .filter(|path| is_report(path))
        .filter_map(|p| Some((fs::metadata(&p).and_then(|m| m.modified()).ok()?, p)))
        .collect();
    files.sort();
    files.into_iter().rev().map(|(_, path)| path).collect()
}

/// Deletes all but the newest reports about crashes of the server: one that
/// crashes now and then is started again for months. Those of the game that
/// somebody plays on this PC are in the same folder, and stay.
pub fn remove_old_reports(log: &dyn Fn(&str)) {
    let (gone, bytes) = remove_old(&paths::boiii_data_dir().join("minidumps"), KEPT);
    if gone > 0 {
        let size = fsutil::size_text(bytes);
        log(&format!(
            "Old crash reports of the server deleted: {gone} ({size}). The newest {KEPT} are kept."
        ));
    }
}

/// How many it has deleted, and their size.
fn remove_old(reports: &Path, keep: usize) -> (usize, u64) {
    let all = newest_first(reports);
    if all.len() <= keep {
        return (0, 0);
    }
    let of_server = |path: &PathBuf| {
        let program = crate::steam::SERVER_EXE.to_lowercase();
        info(path).is_some_and(|text| text.to_lowercase().contains(&program))
    };
    let old = all.into_iter().filter(of_server).skip(keep);
    old.fold((0, 0), |(gone, bytes), path| {
        let size = fs::metadata(&path).map_or(0, |m| m.len());
        match fs::remove_file(&path) {
            Ok(()) => (gone + 1, bytes + size),
            Err(_) => (gone, bytes),
        }
    })
}

fn info(report: &Path) -> Option<String> {
    let mut zip = zip::ZipArchive::new(fs::File::open(report).ok()?).ok()?;
    let mut text = Vec::new();
    zip.by_name("info.txt").ok()?.take(256 * 1024).read_to_end(&mut text).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// As in BOIII's `exception.cpp`.
    const LINES: &str = "\
========== CRASH DETECTED ==========
  Exception:  EXCEPTION_ACCESS_VIOLATION (0xC0000005)
  Module:     BlackOps3_UnrankedDedicatedServer.exe + 0x1402D710E
  Address:    0x7FF6A1B2C3D4
  Thread:     4711 (server)
  Details:    Attempted to read from 0x000000000010 (NULL pointer dereference)
  Callstack:
    [0] 0x7FF6A1B2C3D4 - BlackOps3_UnrankedDedicatedServer.exe + 0x2D710E
=====================================
";
    const WHAT: &str = "invalid memory access in BlackOps3_UnrankedDedicatedServer.exe + 0x1402D710E";

    fn report(dir: &Path, name: &str, address: &str, thread: u32, script: &str) -> PathBuf {
        fs::create_dir_all(dir).unwrap();
        let path = dir.join(name);
        let mut zip = zip::ZipWriter::new(fs::File::create(&path).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("info.txt", options).unwrap();
        let scripts = match script {
            "" => String::new(),
            name => format!("Scripts:\nThe GSC script '{name}' was running when the game crashed, so a script (often from a mod or custom map) may have triggered it.\r\n"),
        };
        let text = format!("Ezz Crash Dump\r\n\r\nVersion: 3.1\r\nAddress: {address}\r\n{scripts}Thread ID: {thread} (server)\r\n");
        zip.write_all(text.as_bytes()).unwrap();
        zip.finish().unwrap();
        path
    }

    #[test]
    fn finds_the_crash_and_the_report_about_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (log, reports) = (tmp.path().join("server-1.log"), tmp.path().join("minidumps"));
        assert_eq!(find_with(&log, true, &reports), None);
        fs::write(&log, "Loading map zm_zod\n").unwrap();
        assert_eq!(find_with(&log, true, &reports), None);

        // Still writing the report. When the process is gone, there will be none.
        fs::write(&log, format!("Loading map zm_zod\n{LINES}")).unwrap();
        assert_eq!(find_with(&log, false, &reports), None);
        let bare = GameCrash { what: WHAT.into(), ..GameCrash::default() };
        assert_eq!(find_with(&log, true, &reports), Some(bare.clone()));

        // Not this one: the game itself, another crash, no archive.
        report(&reports, "ezz-crash-1.zip", "0x7FF6A1B2C3D4", 9, "scripts/zm/other.gsc");
        report(&reports, "ezz-crash-2.zip", "0x7FF6A1B2C3D5", 4711, "scripts/zm/other.gsc");
        fs::write(reports.join("ezz-crash-3.zip"), "PK").unwrap();
        fs::write(reports.join("freeze-1.txt"), "").unwrap();
        assert_eq!(find_with(&log, false, &reports), None);
        let ours =
            report(&reports, "ezz-crash-4.zip", "0x7ff6a1b2c3d4", 4711, r"custom_scripts\ZM\heads.gsc");
        let known = GameCrash {
            script: Some("custom_scripts/zm/heads.gsc".into()),
            report: Some(ours),
            ..bare.clone()
        };
        assert_eq!(find_with(&log, false, &reports), Some(known));

        // The process goes on: this line comes last.
        fs::write(&log, format!("{LINES}Server crash: EXCEPTION_ACCESS_VIOLATION (0xC0000005) at x\n"))
            .unwrap();
        assert_eq!(find_with(&log, false, &tmp.path().join("none")), Some(bare));
    }

    #[test]
    fn only_old_reports_about_the_server_are_deleted() {
        let tmp = tempfile::tempdir().unwrap();
        let reports = tmp.path();
        assert_eq!(remove_old(&reports.join("none"), 1), (0, 0));
        // The report's text names the module, as BOIII's does.
        let of = |name: &str, program: &str, days: u64| {
            let path = report(reports, name, &format!("0x1\r\nModule: {program} + 0x12AB"), 7, "");
            let at = std::time::SystemTime::now() - Duration::from_secs(days * 86_400);
            fs::File::options().write(true).open(&path).unwrap().set_modified(at).unwrap();
        };
        const SERVER: &str = "blackops3_unrankeddedicatedserver.exe";
        for (name, program, days) in [
            ("ezz-crash-a.zip", SERVER, 1),
            ("ezz-crash-b.zip", "BlackOps3.exe", 2),
            ("ezz-crash-c.zip", SERVER, 3),
            ("ezz-crash-d.zip", SERVER, 4),
            ("ezz-crash-e.zip", "BlackOps3.exe", 5),
            ("ezz-crash-f.zip", SERVER, 6),
        ] {
            of(name, program, days);
        }
        fs::write(reports.join("ezz-crash-0.zip"), "PK").unwrap();
        fs::write(reports.join("freeze-1.txt"), SERVER).unwrap();

        let (gone, bytes) = remove_old(reports, 2);
        assert!(gone == 2 && bytes > 0, "{gone} {bytes}");
        let mut left: Vec<_> =
            fs::read_dir(reports).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let stay = ["a", "b", "c", "e"].map(|name| format!("ezz-crash-{name}.zip"));
        assert_eq!(left[1..5], stay);
        assert_eq!((left[0].as_str(), left[5].as_str()), ("ezz-crash-0.zip", "freeze-1.txt"));
        assert_eq!(remove_old(reports, 2).0, 0);
    }

    #[test]
    fn reads_lines_that_come_twice() {
        let double: String = LINES.lines().map(|line| format!("{line}\n^1{line}\n")).collect();
        let said = Said::in_text(&double).unwrap();
        assert_eq!((said.what().as_str(), said.thread.as_str()), (WHAT, "4711 (server)"));
        // The second time it was cut off.
        let cut = Said::in_text(&format!("{LINES}^1========== CRASH DETECTED ==========\n")).unwrap();
        assert_eq!(cut.what(), WHAT);
        // Another one after a new map.
        let next = LINES.replace("ACCESS_VIOLATION", "STACK_OVERFLOW");
        let later = Said::in_text(&format!("{LINES}Server crash: x\n{next}")).unwrap();
        assert!(later.what().starts_with("stack overflow in BlackOps3"));
        // On another thread, the script is named in the output.
        let text = "The game crashed: ...\nThe GSC script 'scripts/zm/_zm.gsc' was running when the game crashed, so";
        let said = Said::in_text(&format!("{LINES}{text}")).unwrap();
        assert_eq!(said.script.as_deref(), Some("scripts/zm/_zm.gsc"));
        assert_eq!(
            Said { exception: "UNKNOWN (0xE06D7363)".into(), ..Said::default() }.what(),
            "error 0xE06D7363"
        );
    }
}

//! Errors of the game itself that end the map: a limit that the map and the
//! mods go over together, or a file that is missing or damaged. BOIII writes
//! each one into the server's output and explains many of them. The server
//! runs on without a map, or ends.

use crate::fsutil;
use crate::script_errors::without_colours;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// `[Com][Error] Called from 0x1401D48E0 with message: "...", code: 2`
const ERROR: &str = "[Com][Error] Called from ";
/// The same without a code. The server ends after it.
const FATAL: &str = "[Sys_Error] Called from ";
const MESSAGE: &str = "with message: \"";
const CODE: &str = "\", code: ";
/// Fatal, "drop", and "drop" by a script. Others mean a client, or a change of the map.
const ENDS_THE_MAP: u32 = 0x1 | 0x2 | 0x40;
/// These are told better elsewhere (see [`crate::script_errors`] and [`crate::game_crash`]).
const TOLD_ELSEWHERE: [&str; 3] = ["Server crash", "because of a script error", "*****"];
/// A message has fewer lines.
const LINES: usize = 12;
/// What BOIII does not explain only counts when nothing comes after it.
const QUIET: Duration = Duration::from_secs(30);
/// Of the game's own words, which can go on for long.
const LONGEST: usize = 160;

/// BOIII's advice is for players, with the files of their game.
const FILES_AGAIN: &str = "If it belongs to a Workshop map or mod, unsubscribe from that in Steam and \
    subscribe again. Otherwise use \"Repair files\" (Setup page, or: bsm setup --repair).";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameError {
    /// What happened and what helps, in sentences.
    pub what: String,
    /// A file is missing or damaged, so it does not help to go without mods.
    pub files: bool,
}

/// The error that ended the last map, if the server's output has one.
/// `gone`: its process has ended.
pub fn find(log: &Path, gone: bool) -> Option<GameError> {
    let output = fsutil::read_end(log, 512 * 1024).ok()?;
    let said = parse(&output).into_iter().rev().find(Said::ends_the_map)?;
    let quiet = || {
        let changed = fs::metadata(log).and_then(|m| m.modified()).ok()?;
        Some(changed.elapsed().ok()? > QUIET)
    };
    (!said.fix.is_empty() || gone || quiet() == Some(true)).then(|| said.explain())
}

/// One message, taken apart.
#[derive(Debug, Default)]
struct Said {
    /// What it means. Without an explanation, the game's own words.
    meaning: String,
    fix: String,
    /// The game's own words, below an explanation.
    error: String,
    /// None for the kind that ends the server.
    code: Option<u32>,
}

impl Said {
    fn ends_the_map(&self) -> bool {
        self.code.is_none_or(|code| code & ENDS_THE_MAP != 0)
            && !self.meaning.is_empty()
            && !TOLD_ELSEWHERE.iter().any(|known| self.meaning.contains(known))
    }

    fn explain(self) -> GameError {
        let files =
            ["missing or damaged", "damaged or incomplete", "do not have the map", "a mod you do not have"]
                .iter()
                .any(|text| self.meaning.contains(text));
        let mut what = match self.meaning.trim_end_matches('.') {
            // As it is said to a player.
            text if text.starts_with("You do not have the map") => "The map is not there".into(),
            text if text.contains("a mod you do not have") => "The mod is not there".into(),
            text => text.to_string(),
        };
        let error = self.error.trim_end_matches('.');
        // An explanation with a name in it says as much.
        if !error.is_empty() && !what.contains('\'') {
            let cut = if error.chars().count() > LONGEST { "..." } else { "" };
            what += &format!(" ({}{cut})", error.chars().take(LONGEST).collect::<String>());
        }
        what += ".";
        if files || self.fix.contains("Verify the game files") {
            what += &format!(" {FILES_AGAIN}");
        } else if !self.fix.is_empty() {
            what += &format!(" {}", self.fix);
        }
        GameError { what, files }
    }
}

/// All messages that are there to their end. BOIII writes each one twice, by
/// two ways that can be at different speeds, so their lines can be mixed.
fn parse(output: &str) -> Vec<Said> {
    let mut found = Vec::new();
    // With the number of lines it has.
    let mut open: Option<(Said, usize)> = None;
    for line in output.lines() {
        let line = without_colours(line);
        let fatal = line.contains(FATAL);
        let start = if fatal || line.contains(ERROR) { line.split_once(MESSAGE) } else { None };
        let text = match (start, &mut open) {
            (Some((_, text)), _) => {
                // The game marks its own texts with a sign for "do not translate".
                let text = text.trim_start_matches(|c: char| c.is_control() || c == '§').trim();
                let meaning = text.split(CODE).next().unwrap_or(text).trim_end_matches('"');
                if open.as_ref().is_some_and(|(said, _)| said.meaning == meaning) {
                    continue;
                }
                let code = (!fatal).then_some(0);
                open = Some((Said { meaning: meaning.into(), code, ..Said::default() }, 0));
                text
            }
            (None, Some((said, lines))) => {
                *lines += 1;
                let value = |name: &str| {
                    let text = line.strip_prefix(name)?.split(CODE).next()?;
                    Some(text.trim().trim_end_matches('"').to_string())
                };
                if let Some(fix) = value("Fix:").filter(|_| said.fix.is_empty()) {
                    said.fix = fix;
                } else if let Some(error) = value("Error:").filter(|_| said.error.is_empty()) {
                    // This kind has no line end, so the next text stands behind it.
                    let end = error.rfind('"').filter(|_| said.code.is_none());
                    said.error = error[..end.unwrap_or(error.len())].to_string();
                }
                line.as_str()
            }
            (None, None) => continue,
        };
        let Some((mut said, lines)) = open.take() else { continue };
        let code = text.rsplit_once(CODE).map(|(_, code)| code.trim());
        let over = match said.code {
            Some(_) => code.is_some(),
            None => !said.error.is_empty() || (lines == 0 && text.ends_with('"')),
        };
        if over {
            said.code = said.code.map(|_| code.and_then(|code| code.parse().ok()).unwrap_or(0));
            found.push(said);
        } else if lines < LINES {
            open = Some((said, lines));
        }
    }
    // The server ended while it was written.
    found.extend(open.map(|(said, _)| said).filter(|said| said.code.is_none()));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As BOIII's `error_help.cpp` and `patches.cpp` write it.
    const LIMIT: &str = "\
Loading map zm_town
[Com][Error] Called from 0x00000001401D48E0 with message: \"\u{15}^1The map or mods loaded more 'xmodel' assets than the game allows (limit: 4096).
^3Fix: ^7Disable some mods, or ask the map/mod author to reduce the number of xmodel assets.

^7Error: Exceeded limit of 4096 'xmodel' assets.
\", code: 2

";
    const TOLD: &str = "The map or mods loaded more 'xmodel' assets than the game allows (limit: 4096). \
        Disable some mods, or ask the map/mod author to reduce \
        the number of xmodel assets.";

    fn told(output: &str) -> Vec<GameError> {
        parse(output).into_iter().filter(Said::ends_the_map).map(Said::explain).collect()
    }

    #[test]
    fn reads_a_limit_that_the_map_goes_over() {
        let limit = GameError { what: TOLD.into(), files: false };
        assert_eq!(told(LIMIT), std::slice::from_ref(&limit));
        // Each line twice, once with the sign as a console shows it.
        let mixed: String =
            LIMIT.lines().map(|line| format!("{line}\r\n{}\r\n", line.replace('\u{15}', "§"))).collect();
        assert_eq!(told(&mixed), std::slice::from_ref(&limit));
        // One after the other, and the second one was cut off.
        let end = LIMIT.find("Fix:").unwrap();
        assert_eq!(told(&format!("{LIMIT}{}", &LIMIT[..end])), [limit]);
        assert_eq!(told(&LIMIT[..end]), []);
    }

    #[test]
    fn a_damaged_file_gets_advice_for_a_server() {
        let damaged = "\
[Sys_Error] Called from 0x0000000140507AE7 with message: \"A game data file (fast file) is damaged or incomplete.
Fix: If it belongs to a Workshop map or mod, re-download it. Otherwise: Verify the game files in Steam (Black Ops III > Properties).

Error: Fastfile for zone 'zm_town' is corrupt or unreadable.\"[server] bye
";
        let all = told(damaged);
        let what = &all[0].what;
        assert!(all.len() == 1 && all[0].files, "{all:?}");
        assert!(what.starts_with("A game data file (fast file) is damaged or incomplete (Fastfile for zone 'zm_town' is corrupt or unreadable). If it"), "{what}");
        assert!(what.contains("Repair files") && !what.contains("Properties"), "{what}");

        // Twice, without a line end in between, and cut off.
        let twice = damaged.replace("[server] bye\n", "").repeat(2);
        assert_eq!(told(&twice)[0].what, *what);
        let cut = &twice[..twice.rfind("Fix:").unwrap()];
        assert!(told(cut)[0].files, "{cut}");

        let mod_gone = "[Com][Error] Called from 0x1 with message: \"^1This server uses a mod you do not have installed.\n^3Fix: ^7Download it.\n\n^7Error: EXE_ERR_MOD\", code: 2\n";
        assert!(told(mod_gone)[0].what.starts_with("The mod is not there (EXE_ERR_MOD). If it"));
    }

    #[test]
    fn leaves_alone_what_does_not_end_the_map_or_is_told_elsewhere() {
        let one = |text: &str, code: u32| {
            told(&format!("[Com][Error] Called from 0x1 with message: \"{text}\", code: {code}\n\n"))
        };
        assert_eq!(
            one("Unknown gametype name '' in playlist", 2)[0].what,
            "Unknown gametype name '' in playlist."
        );
        assert_eq!(one("EXE_SERVERISFULL", 0x10), [], "a client that leaves");
        assert_eq!(one("restart", 0x400), [], "another map");
        assert_eq!(one("Server crashed", 2), []);
        assert_eq!(one("\u{15}The server stopped because of a script error.", 2), []);
        assert_eq!(told("Error: something else\nFix: nothing\n\", code: 2\n"), []);
    }

    #[test]
    fn waits_whether_the_game_goes_on_after_a_short_message() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("server-1.log");
        assert_eq!(find(&log, true), None);
        fs::write(&log, LIMIT).unwrap();
        assert_eq!(find(&log, false).unwrap().what, TOLD);
        fs::write(&log, "[Com][Error] Called from 0x1 with message: \"Bad thing\", code: 2\n").unwrap();
        assert_eq!(find(&log, false), None);
        assert_eq!(find(&log, true).unwrap().what, "Bad thing.");
        let before = std::time::SystemTime::now() - 2 * QUIET;
        fs::File::options().write(true).open(&log).unwrap().set_modified(before).unwrap();
        assert_eq!(find(&log, false).unwrap().what, "Bad thing.");
    }
}

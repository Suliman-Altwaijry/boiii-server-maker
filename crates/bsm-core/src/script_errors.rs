//! Mistakes in game scripts, as BOIII writes them into the server's output:
//! a script that could not be compiled or linked, one that needs something the
//! map does not have, a function that could not be replaced, and errors while
//! the game runs. Some of them end the map.

use crate::{fsutil, newer};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// More different ones than that help nobody.
const MOST: usize = 50;
/// One message has several lines. Looking back that far finds one again that
/// was only half there at the last look.
const LOOK_BACK: u64 = 8 * 1024;
/// A longer explanation fits on no line.
const LONGEST: usize = 300;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError {
    /// Path below the `boiii` folder, such as `custom_scripts/zm/hud.gsc`.
    pub file: String,
    /// 0 if it is not known.
    pub line: u32,
    pub text: String,
    /// The map ended because of it. The server runs on without one, and
    /// nobody can join.
    pub stops: bool,
}

impl ScriptError {
    /// `hud.gsc, line 12: text`
    pub fn describe(&self) -> String {
        let name = self.file.rsplit('/').next().unwrap_or(&self.file);
        match self.line {
            _ if name.is_empty() => self.text.clone(),
            0 => format!("{name}: {}", self.text),
            line => format!("{name}, line {line}: {}", self.text),
        }
    }
}

/// The game's colours (`^1`) are for its own console.
pub(crate) fn without_colours(line: &str) -> String {
    strip_colours(line).trim().to_string()
}

/// The same with the spaces at both ends.
pub(crate) fn strip_colours(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '^' && rest.peek().is_some_and(char::is_ascii_digit) {
            rest.next();
        } else {
            out.push(c);
        }
    }
    out
}

/// The path as this program writes it, if the script is an added one and not
/// one of the game.
pub(crate) fn added_script(path: &str) -> Option<String> {
    let path = path.trim().replace('\\', "/").to_lowercase();
    let at = path.find("custom_scripts/")?;
    let path = &path[at..];
    Some(if path.ends_with("sc") && path.contains('.') { path.into() } else { format!("{path}.gsc") })
}

fn number_after(text: &str, mark: &str) -> u32 {
    let digits = text.split_once(mark).map_or("", |(_, rest)| rest).trim_start();
    digits.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// What a framed report of BOIII is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// The map goes on without the script.
    Compile,
    /// It calls something that is not there.
    Link,
    /// It needs a script that is not there.
    Load,
    Runtime,
    Loop,
}

impl Kind {
    /// From the line above a report: `*****GSC LINK ERROR*****`.
    fn of(line: &str) -> Option<Kind> {
        match line.strip_prefix("****")?.trim_matches('*') {
            "GSC COMPILE ERROR" => Some(Kind::Compile),
            "GSC LINK ERROR" => Some(Kind::Link),
            "GSC LOAD ERROR" => Some(Kind::Load),
            "GSC RUNTIME ERROR" => Some(Kind::Runtime),
            "GSC INFINITE LOOP" => Some(Kind::Loop),
            _ => None,
        }
    }

    fn stops_the_map(self) -> bool {
        matches!(self, Kind::Link | Kind::Load | Kind::Runtime)
    }
}

/// The lines of one error, collected until the report says that it is over.
#[derive(Debug, Default)]
struct Entry {
    /// The script itself, then the ones that called it, each with a line.
    places: Vec<(String, u32)>,
    line: u32,
    errors: Vec<String>,
    /// What is missing: a function, or a script.
    missing: String,
    cause: String,
}

impl Entry {
    fn add(&mut self, kind: Kind, line: &str) {
        let Some((name, value)) = line.split_once(':') else { return };
        let value = value.trim();
        match name.trim() {
            "Script" if kind == Kind::Load => self.missing = value.into(),
            "File" | "Script" => self.places.push((value.into(), 0)),
            // `a/b.gsc:12`
            "Called" => {
                let (file, line) = value.rsplit_once(':').unwrap_or((value, ""));
                self.places.push((file.into(), line.parse().unwrap_or(0)));
            }
            "Used by" => self.places.extend(value.split(", ").map(|file| (file.into(), 0))),
            "Line" | "Lines" if self.line == 0 => self.line = number_after(line, ":"),
            "Error" => self.errors.push(value.into()),
            "Call" => self.missing = value.into(),
            "Cause" | "Detail" if self.cause.is_empty() => self.cause = value.into(),
            _ => {}
        }
    }

    fn finish(self, kind: Kind) -> Option<ScriptError> {
        if self.errors.is_empty() {
            return None;
        }
        let added = self.places.iter().position(|(file, _)| added_script(file).is_some());
        let (file, line) = match (added, self.places.first()) {
            (Some(at), _) => {
                let (file, line) = &self.places[at];
                (added_script(file)?, if at == 0 { self.line } else { *line })
            }
            // Only files somebody added are compiled, so also `scripts/...`.
            // And what ended the map is said in any case.
            (None, Some((file, _))) if kind == Kind::Compile || kind.stops_the_map() => {
                (file.replace('\\', "/").to_lowercase(), self.line)
            }
            (None, None) if kind.stops_the_map() => (self.missing.replace('\\', "/"), 0),
            _ => return None,
        };
        let mut text = self.errors.join("; ");
        if !self.missing.is_empty() && !file.starts_with(&self.missing) {
            text += &format!(": {}", self.missing);
        }
        let mut cause = self.cause.chars();
        if let Some(first) = cause.next() {
            text += &format!(". {}{}", first.to_uppercase(), cause.as_str());
        }
        if text.chars().count() > LONGEST {
            text = text.chars().take(LONGEST - 3).chain("...".chars()).collect();
        }
        Some(ScriptError { file, line, text, stops: kind.stops_the_map() })
    }
}

/// All errors in a part of the server's output.
fn parse(output: &str) -> Vec<ScriptError> {
    let mut found = Vec::new();
    let mut report: Option<(Kind, Entry)> = None;
    let mut running: Option<String> = None;
    for line in output.lines() {
        let line = without_colours(line);
        if let Some(kind) = Kind::of(&line) {
            report = Some((kind, Entry::default()));
        } else if let Some((kind, entry)) = &mut report {
            // The end can stand behind a text that was cut off.
            let end = line.find("********");
            entry.add(*kind, &line[..end.unwrap_or(line.len())]);
            if end.is_some() || line.starts_with("--------") {
                found.extend(std::mem::take(entry).finish(*kind));
            }
            if end.is_some() {
                report = None;
            }
        } else if let Some(rest) = line.strip_prefix("Skipped script '") {
            // Skipped script 'custom_scripts/zm/a.gsc' because it needs 'scripts/zm/b', which ...
            let parts = rest.split_once('\'').zip(rest.split_once("needs '"));
            if let Some(((script, _), (_, needs))) = parts {
                let needs = needs.split('\'').next().unwrap_or("");
                if let Some(file) = added_script(script) {
                    let text =
                        format!("not used here, because it needs {needs}, which this map does not have");
                    found.push(ScriptError { file, line: 0, text, stops: false });
                }
            }
        } else if let Some(rest) = line.strip_prefix("[gsc] detour bind failed ") {
            // game::function(1) -> custom_scripts/zm/mine::function(1): why
            if let Some((target, rest)) = rest.split_once(" -> ") {
                let file = rest.split("::").next().and_then(added_script);
                let why = rest.split_once("): ").map_or("", |(_, why)| why);
                if let Some(file) = file {
                    found.push(ScriptError {
                        file,
                        line: 0,
                        text: format!("{target} was not replaced: {why}"),
                        stops: false,
                    });
                }
            }
        } else if line.starts_with("Scr_Error called from") {
            let text = line.split_once("error: \"").and_then(|(_, rest)| rest.split_once("\", terminal:"));
            running = text.map(|(text, _)| text.to_string());
        } else if let Some(text) = running.take() {
            // The first line of the call stack: [0] file 'x', line 5 :: source
            let path = line.split_once("file '").and_then(|(_, rest)| rest.split_once('\''));
            if let Some(file) = path.and_then(|(path, _)| added_script(path)) {
                found.push(ScriptError { file, line: number_after(&line, "', line "), text, stops: false });
            }
        }
    }
    found
}

/// The mistake that ended the last map, if the server's output names one.
pub fn what_stopped_the_map(log: &Path) -> Option<ScriptError> {
    // After it, the server has little to write.
    let end = fsutil::read_end(log, 512 * 1024).ok()?;
    parse(&end).into_iter().rev().find(|error| error.stops)
}

/// Follows the output of the running server.
#[derive(Debug, Default)]
pub struct Watch {
    log: PathBuf,
    read_to: u64,
    pub found: Vec<ScriptError>,
    /// Maps and mods, as title and id, that BOIII calls older than the ones in
    /// the Workshop.
    pub outdated: Vec<(String, String)>,
}

impl Watch {
    /// Reads what is new in the server's output. Returns the errors that were
    /// not there before.
    pub fn look(&mut self, log: &Path) -> Vec<ScriptError> {
        if self.log != log {
            *self = Watch { log: log.to_path_buf(), ..Watch::default() };
        }
        let Ok(text) = self.new_text() else { return Vec::new() };
        for item in newer::warned_about(&text) {
            if !self.outdated.contains(&item) {
                self.outdated.push(item);
            }
        }
        let mut new = Vec::new();
        for error in parse(&text) {
            if self.found.len() < MOST && !self.found.contains(&error) {
                self.found.push(error.clone());
                new.push(error);
            }
        }
        new
    }

    fn new_text(&mut self) -> std::io::Result<String> {
        let length = fs::metadata(&self.log)?.len();
        if length == self.read_to {
            return Ok(String::new());
        }
        if length < self.read_to {
            self.read_to = 0; // it was shortened
        }
        let mut file = fs::File::open(&self.log)?;
        file.seek(SeekFrom::Start(self.read_to.saturating_sub(LOOK_BACK)))?;
        let mut bytes = Vec::new();
        file.take(16 * 1024 * 1024).read_to_end(&mut bytes)?;
        self.read_to = length;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OUTPUT: &str = "\
Loading map zm_zod\r
^1*********************GSC COMPILE ERROR*********************\r
^1  File:    ^5custom_scripts/zm/hud.gsc\r
^1  Line:    ^212^7, ^1Column: ^23\r
^1  Source:  ^7foo(\r
^1  Error:   ^1unexpected token: }\r
^1------------------------------------------------------------\r
^1  Result:  ^7script not loaded, the map continues without it\r
^1************************************************************\r
  Error: something of the game itself\r
[gsc] detour bind failed scripts/zm/_zm::foo(1) -> custom_scripts/zm/pack/box::bar(1): target function export not found\r
Scr_Error called from 0x0000 with inst: server, error: \"undefined is not a field object\", terminal: false, callstack:\r
[0] \tfile 'C:/s/boiii/custom_scripts/zm/hud.gsc', line 40 :: x.y = 1;\r
[1] \tfile 'scripts/zm/_zm.gsc', line 1 :: z\r
Scr_Error called from 0x0000 with inst: server, error: \"the game's own\", terminal: false, callstack:\r
[0] \tfile 'scripts/zm/_zm.gsc', line 7 :: x\r
";

    fn error(file: &str, line: u32, text: &str) -> ScriptError {
        ScriptError { file: file.into(), line, text: text.into(), stops: false }
    }

    fn end_of_map(file: &str, line: u32, text: &str) -> ScriptError {
        ScriptError { stops: true, ..error(file, line, text) }
    }

    const STAR: &str = "*********************";

    /// BOIII pads the names: `File:    `, `Error:   `.
    fn report(title: &str, lines: &[(&str, &str)]) -> String {
        let mut text = format!("^1{STAR}{title}{STAR}\n");
        for (name, value) in lines {
            text += &match *name {
                "-" => "^1------------------------------------------------------------\n".into(),
                name => format!("^1  {:<8} ^5{value}\n", format!("{name}:")),
            };
        }
        text + "^1************************************************************\n"
    }

    #[test]
    fn knows_what_ends_the_map() {
        let link = report(
            "GSC LINK ERROR",
            &[
                ("File", "custom_scripts/zm/hud.gsc"),
                ("Lines", "12, 40"),
                ("Source", "foo::bar(1);"),
                ("Call", "foo::bar(1 arg)"),
                ("Error", "Unresolved external"),
                ("Cause", "no loaded script defines it"),
                ("Fix", "check the spelling"),
                ("-", ""),
                ("File", "custom_scripts/zm/hud.gsc"),
                ("Line", "50"),
                ("Call", "Baz(0 args)"),
                ("Error", "Too few arguments"),
            ],
        );
        let expected = [
            end_of_map(
                "custom_scripts/zm/hud.gsc",
                12,
                "Unresolved external: foo::bar(1 arg). No loaded script defines it",
            ),
            end_of_map("custom_scripts/zm/hud.gsc", 50, "Too few arguments: Baz(0 args)"),
        ];
        assert_eq!(parse(&link), expected);

        let load = report(
            "GSC LOAD ERROR",
            &[
                ("Script", "scripts/zm/_mine"),
                ("Error", "Script file not found"),
                ("Used by", "scripts/zm/_zm.gsc, custom_scripts/zm/pack/a.gsc"),
            ],
        );
        let missing = "Script file not found: scripts/zm/_mine";
        assert_eq!(parse(&load), [end_of_map("custom_scripts/zm/pack/a.gsc", 0, missing)]);

        // In a script of the game that an added one called.
        let runtime = report(
            "GSC RUNTIME ERROR",
            &[
                ("Error", "exceeded maximum number of script variables"),
                ("Cause", "out of variable slots"),
                ("File", "scripts/shared/array_shared.gsc"),
                ("Line", "7"),
                ("Called", "custom_scripts/zm/box.gsc:33"),
                ("Called", "custom_scripts/zm/hud.gsc:2"),
            ],
        );
        let text = "exceeded maximum number of script variables. Out of variable slots";
        assert_eq!(parse(&runtime), [end_of_map("custom_scripts/zm/box.gsc", 33, text)]);
        // Nobody's script: said all the same, because the map is gone.
        let own = runtime.replace("custom_scripts", "scripts");
        assert_eq!(parse(&own), [end_of_map("scripts/shared/array_shared.gsc", 7, text)]);

        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("server-1.log");
        assert_eq!(what_stopped_the_map(&log), None);
        fs::write(&log, OUTPUT).unwrap();
        assert_eq!(what_stopped_the_map(&log), None, "the map goes on");
        fs::write(&log, format!("{link}{OUTPUT}")).unwrap();
        assert_eq!(what_stopped_the_map(&log).as_ref(), Some(&expected[1]));
    }

    #[test]
    fn reads_what_does_not_end_the_map() {
        let text = "Skipped script 'custom_scripts/zm_zod/a.gsc' because it needs 'scripts/zm/zm_castle', \
                    which this game mode does not have\n";
        let why = "not used here, because it needs scripts/zm/zm_castle, which this map does not have";
        assert_eq!(parse(text), [error("custom_scripts/zm_zod/a.gsc", 0, why)]);

        let frozen = report(
            "GSC INFINITE LOOP",
            &[
                ("Error", "a loop ran for 5000 ms without a wait"),
                ("File", "custom_scripts/zm/a.gsc"),
                ("Line", "9"),
                ("Cause", "the whole server freezes"),
            ],
        );
        let why = "a loop ran for 5000 ms without a wait. The whole server freezes";
        assert_eq!(parse(&frozen), [error("custom_scripts/zm/a.gsc", 9, why)]);

        // A script of the game that a script mod takes the place of.
        let replaced = report(
            "GSC COMPILE ERROR",
            &[("File", "scripts/zm/_zm.gsc"), ("Line", "3, Column: 1"), ("Error", "unexpected token")],
        );
        assert_eq!(parse(&replaced), [error("scripts/zm/_zm.gsc", 3, "unexpected token")]);

        // BOIII cuts a long report off, and its end stands in the same line.
        let long = format!("^1{STAR}GSC LINK ERROR{STAR}\n^1  File:    ^5custom_scripts/zm/a.gsc\n");
        let cut = format!("{long}^1  Error:   ^1Unresolved ext^1{STAR}\nFile: x\nError: y\n");
        assert_eq!(parse(&cut), [end_of_map("custom_scripts/zm/a.gsc", 0, "Unresolved ext")]);
        let endless = format!("{long}^1  Error:   ^1{}\n^1{STAR}\n", "x".repeat(2000));
        assert_eq!(parse(&endless)[0].text.len(), LONGEST);
        assert!(parse(&long).is_empty(), "not all of it is there yet");
    }

    #[test]
    fn reads_what_boiii_writes() {
        let expected = [
            error("custom_scripts/zm/hud.gsc", 12, "unexpected token: }"),
            error(
                "custom_scripts/zm/pack/box.gsc",
                0,
                "scripts/zm/_zm::foo(1) was not replaced: target function export not found",
            ),
            error("custom_scripts/zm/hud.gsc", 40, "undefined is not a field object"),
        ];
        assert_eq!(parse(OUTPUT), expected);
        assert_eq!(expected[0].describe(), "hud.gsc, line 12: unexpected token: }");
        assert!(parse("nothing\nError: x\nScr_Error called from").is_empty());
    }

    #[test]
    fn says_each_error_once_also_when_it_arrives_in_pieces() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("server-1.log");
        let mut watch = Watch::default();
        assert!(watch.look(&log).is_empty(), "no file yet");
        let half = OUTPUT.find("^1  Error:").unwrap();
        fs::write(&log, &OUTPUT[..half]).unwrap();
        assert!(watch.look(&log).is_empty());
        fs::write(&log, OUTPUT).unwrap();
        assert_eq!(watch.look(&log).len(), 3);
        assert!(watch.look(&log).is_empty());
        fs::write(&log, format!("{OUTPUT}{OUTPUT}")).unwrap();
        assert!(watch.look(&log).is_empty(), "the same again");
        assert_eq!(watch.found.len(), 3);
        // Another start has another log.
        let next = tmp.path().join("server-2.log");
        fs::write(&next, OUTPUT).unwrap();
        assert_eq!(watch.look(&next).len(), 3);
    }
}

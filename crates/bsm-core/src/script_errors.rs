//! Mistakes in game scripts, as BOIII writes them into the server's output:
//! a script that could not be compiled, a function that could not be
//! replaced, and errors while the game runs.

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// More different ones than that help nobody.
const MOST: usize = 50;
/// One message has several lines. Looking back that far finds one again that
/// was only half there at the last look.
const LOOK_BACK: u64 = 8 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError {
    /// Path below the `boiii` folder, such as `custom_scripts/zm/hud.gsc`.
    pub file: String,
    /// 0 if it is not known.
    pub line: u32,
    pub text: String,
}

impl ScriptError {
    /// `hud.gsc, line 12: text`
    pub fn describe(&self) -> String {
        let name = self.file.rsplit('/').next().unwrap_or(&self.file);
        match self.line {
            0 => format!("{name}: {}", self.text),
            line => format!("{name}, line {line}: {}", self.text),
        }
    }
}

/// The game's colours (`^1`) are for its own console.
fn without_colours(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line.chars().peekable();
    while let Some(c) = rest.next() {
        if c == '^' && rest.peek().is_some_and(char::is_ascii_digit) {
            rest.next();
        } else {
            out.push(c);
        }
    }
    out.trim().to_string()
}

/// The path as this program writes it, if the script is an added one and not
/// one of the game.
fn added_script(path: &str) -> Option<String> {
    let path = path.trim().replace('\\', "/").to_lowercase();
    let at = path.find("custom_scripts/")?;
    let path = &path[at..];
    Some(if path.ends_with("sc") && path.contains('.') { path.into() } else { format!("{path}.gsc") })
}

fn number_after(text: &str, mark: &str) -> u32 {
    let digits = text.split_once(mark).map_or("", |(_, rest)| rest).trim_start();
    digits.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)
}

/// All errors in a part of the server's output.
fn parse(output: &str) -> Vec<ScriptError> {
    let mut found = Vec::new();
    let mut compiling = false;
    let (mut file, mut line_number) = (None, 0);
    let mut running: Option<String> = None;
    for line in output.lines() {
        let line = without_colours(line);
        if line.contains("COMPILE ERROR") {
            (compiling, file, line_number) = (true, None, 0);
        } else if compiling && line.starts_with("Result:") {
            compiling = false;
        } else if let Some(path) = line.strip_prefix("File:").filter(|_| compiling) {
            (file, line_number) = (added_script(path), 0);
        } else if compiling && line.starts_with("Line:") {
            line_number = number_after(&line, "Line:");
        } else if let Some(text) = line.strip_prefix("Error:").filter(|_| compiling) {
            if let Some(file) = &file {
                found.push(ScriptError { file: file.clone(), line: line_number, text: text.trim().into() });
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
                found.push(ScriptError { file, line: number_after(&line, "', line "), text });
            }
        }
    }
    found
}

/// Follows the output of the running server.
#[derive(Debug, Default)]
pub struct Watch {
    log: PathBuf,
    read_to: u64,
    pub found: Vec<ScriptError>,
}

impl Watch {
    /// Reads what is new in the server's output. Returns the errors that were
    /// not there before.
    pub fn look(&mut self, log: &Path) -> Vec<ScriptError> {
        if self.log != log {
            *self = Watch { log: log.to_path_buf(), ..Watch::default() };
        }
        let Ok(text) = self.new_text() else { return Vec::new() };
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
        ScriptError { file: file.into(), line, text: text.into() }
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

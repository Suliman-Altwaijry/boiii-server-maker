//! "Test the running server": what only the real game can show. Does the
//! remote console take changes over while a game runs, do the scripts run, can
//! they write a saved game, and do they know the players by the same id as the
//! server? Nobody in the game notices anything.
//!
//! The scripts look at `bsm_ask`. When it changes they repeat its value in
//! `bsm_answer_menu` and `bsm_answer_rules`; the menu's script adds the ids of
//! the players, and writes the same into a file beside the saved games.

use super::live::{self, Listens};
use super::*;
use crate::netcheck::{format_findings, Level};
use crate::rcon::Player;
use crate::trusted::Trusted;

pub type Findings = Vec<(Level, String)>;

const TEST_FILE: &str = "test.txt";
const RESULT_FILE: &str = "last-test.txt";

/// What came out of asking.
#[derive(Debug, Clone, Default)]
struct Facts {
    /// None: the remote console did not answer.
    players: Option<Vec<Player>>,
    listens: Listens,
    /// It took over a config file and showed a value of it.
    takes_changes: bool,
    /// The ids the menu's script sees, if it has answered.
    menu: Option<Vec<String>>,
    wrote_file: bool,
    rules: bool,
}

/// Asks the running server. Takes about ten seconds.
pub fn test_now(env: &Env, log: &dyn Fn(&str)) -> Result<Findings> {
    let status = status(env);
    if status.state != State::Running || status.stopped_by.is_some() {
        return Err(Error::other("Start the server first, and wait until its map is loaded. Then test it."));
    }
    let console = console(env)?;
    let Some(runs) = live::running(env).filter(|runs| runs.listens.server) else {
        return Err(Error::other(
            "An older version of this program started this server. Restart the server, then test it.",
        ));
    };
    log("Asking the server and its scripts. This takes about ten seconds...");
    let mut facts = Facts { listens: runs.listens, ..Facts::default() };
    facts.players = console.players().ok();
    if facts.players.is_some() {
        ask(env, &console, &mut facts)?;
    }
    let findings = judge(&facts);
    let map = status.info.get("mapname").map_or("?", |map| map.as_str());
    let text = format!("{} on {map}\r\n{}", crate::autopilot::stamp(), { format_findings(&findings) });
    let _ = fsutil::write_whole(&env.data_dir.join(RESULT_FILE), &text);
    Ok(findings)
}

/// How the last test went, for a problem report.
pub fn last_result(env: &Env) -> Option<String> {
    let text = fsutil::read(&env.data_dir.join(RESULT_FILE)).ok()?;
    Some(String::from_utf8_lossy(&text).to_string())
}

fn ask(env: &Env, console: &Rcon, facts: &mut Facts) -> Result<()> {
    let file = crate::saves::dir(&env.server_dir).join(TEST_FILE);
    let _ = fs::remove_file(&file);
    let mark = format!("ask{}", crate::autopilot::now());
    facts.takes_changes = live::tell(env, console, &[format!("set bsm_ask \"{mark}\"")]).is_ok();
    if !facts.takes_changes {
        // The scripts can answer all the same.
        console.send(&format!("set bsm_ask {mark}"))?;
    }
    let answer = |name: &str| -> Option<Vec<String>> {
        for _ in 0..2 {
            if let Some(words) = console.send(name).ok().and_then(|text| after_mark(&text, &mark)) {
                return Some(words);
            }
        }
        None
    };
    facts.rules = facts.listens.rules && answer("bsm_answer_rules").is_some();
    if facts.listens.menu {
        facts.menu = answer("bsm_answer_menu");
        let text = fsutil::read(&file).unwrap_or_default();
        let written = after_mark(&String::from_utf8_lossy(&text), &mark);
        facts.wrote_file = written.is_some();
        facts.menu = facts.menu.take().or(written);
    }
    let _ = fs::remove_file(&file);
    Ok(())
}

/// The words behind the mark, as in `"name" is: "ask17 11a1 -^7" default: ""`.
fn after_mark(text: &str, mark: &str) -> Option<Vec<String>> {
    let (_, rest) = text.split_once(mark)?;
    let rest = crate::script_errors::strip_colours(rest.split('"').next().unwrap_or_default());
    Some(rest.split_whitespace().map(str::to_lowercase).collect())
}

/// What an id looks like, without saying whose it is.
fn shape(id: &str) -> String {
    let sign = |c: char| match c {
        '0'..='9' => '9',
        c if c.is_ascii_alphabetic() => 'a',
        c => c,
    };
    id.chars().map(sign).collect()
}

fn judge(facts: &Facts) -> Findings {
    let good = |text: &str| (Level::Good, text.to_string());
    let bad = |text: &str| (Level::Warn, text.to_string());
    let info = |text: &str| (Level::Info, text.to_string());
    let Some(players) = &facts.players else {
        return vec![bad(
            "The remote console does not answer. The list of players, kicking, messages and \"Use now\" do not \
             work. Restart the server and test again.",
        )];
    };
    let mut all = vec![good("The remote console answers: players, kicking and messages in the game work.")];
    all.push(if facts.takes_changes {
        good("The server takes changes over while a game runs: \"Use now\" works.")
    } else {
        bad("The server does not take changes over while a game runs. \"Use now\" does not work here; \"Restart \
             now\" does.")
    });
    let silent = |what: &str| {
        bad(&format!(
            "The script for {what} does not answer. A mistake in a script may have ended it: see \"Server\" on the \
             Log page."
        ))
    };
    if !facts.listens.rules {
        all.push(info("No game rule is on, so their script is not loaded."));
    } else if facts.rules {
        all.push(good("The script for the game rules runs."));
    } else {
        all.push(silent("the game rules"));
    }
    if !facts.listens.menu {
        all.push(info("The mod menu and what goes with it are off, so their script is not loaded."));
        return all;
    }
    let Some(ids) = &facts.menu else {
        all.push(silent("the mod menu, the start options and saved games"));
        return all;
    };
    all.push(good("The script for the mod menu, the start options and saved games runs."));
    all.push(if facts.wrote_file {
        good("It can write files: saved games work.")
    } else {
        bad("It cannot write a file, so no game can be saved. Is the server folder on a drive that is full, or \
             write-protected?")
    });
    let real: Vec<&Player> = players.iter().filter(|p| !p.is_bot()).collect();
    let known = |p: &&&Player| {
        let forms = Trusted::new(&p.id, "").map(|one| one.forms()).unwrap_or_default();
        forms.split('|').any(|form| ids.iter().any(|id| id == form))
    };
    let count = real.iter().filter(known).count();
    all.push(match (real.len(), count) {
        (0, _) => info(
            "Nobody is on the server. Join it and test once more: only then it shows whether the scripts know \
             players by their id.",
        ),
        (here, known) if known == here => good(
            "The scripts know every player by their id: choosing who opens the mod menu, \"Give back what they \
             had\" and saved games go by it.",
        ),
        (here, known) => {
            let of = |ids: Vec<String>| if ids.is_empty() { "none".into() } else { ids.join(", ") };
            bad(&format!(
                "The scripts know {known} of {here} players by their id. For the others the mod menu opens only by \
                 name, and nothing is given back. Please report this. The server's ids look like {}, those of the \
                 scripts like {}.",
                of(real.iter().map(|p| shape(&p.id)).collect()),
                of(ids.iter().map(|id| shape(id)).collect())
            ))
        }
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: &str) -> Player {
        Player { slot: 0, id: id.into(), name: "Nova".into(), ping: Some(20), from: None }
    }

    fn all_well() -> Facts {
        Facts {
            players: Some(vec![player("11000010a2b3c4d"), player("bot1")]),
            listens: Listens { server: true, menu: true, rules: true },
            takes_changes: true,
            menu: Some(vec!["011000010a2b3c4d".into(), "-".into()]),
            wrote_file: true,
            rules: true,
        }
    }

    fn bad(facts: &Facts) -> Vec<String> {
        judge(facts).into_iter().filter(|(level, _)| *level == Level::Warn).map(|(_, text)| text).collect()
    }

    #[test]
    fn says_what_does_not_work_and_what_that_means() {
        let facts = all_well();
        assert_eq!((judge(&facts).len(), bad(&facts).len()), (6, 0), "{:?}", judge(&facts));
        // In whatever way the game writes the id.
        for id in [0x11000010a2b3c4d_u64.to_string(), "11000010a2b3c4d".into()] {
            assert!(bad(&Facts { menu: Some(vec![id.clone()]), ..facts.clone() }).is_empty(), "{id}");
        }

        let only = |facts: Facts| match bad(&facts).as_slice() {
            [one] => one.clone(),
            other => panic!("{other:?}"),
        };
        assert!(only(Facts { players: None, ..facts.clone() }).contains("remote console"));
        assert!(only(Facts { takes_changes: false, ..facts.clone() }).contains("Use now"));
        assert!(only(Facts { rules: false, ..facts.clone() }).contains("script for the game rules"));
        assert!(only(Facts { menu: None, ..facts.clone() }).contains("script for the mod menu"));
        assert!(only(Facts { wrote_file: false, ..facts.clone() }).contains("saved"));
        let other = only(Facts { menu: Some(vec!["Steam_7f".into(), "-".into()]), ..facts.clone() });
        assert!(other.contains("know 0 of 1 players") && other.contains("99999999a9a9a9a"), "{other}");
        assert!(other.contains("aaaaa_9a, -") && !other.contains("7f") && !other.contains("b3c4"), "{other}");

        // What is not loaded cannot answer.
        let off = Listens { server: true, menu: false, rules: false };
        let none = Facts { listens: off, menu: None, rules: false, wrote_file: false, ..facts.clone() };
        assert!(bad(&none).is_empty());
        let empty = Facts { players: Some(Vec::new()), menu: Some(Vec::new()), ..facts };
        assert!(bad(&empty).is_empty() && judge(&empty).last().unwrap().1.contains("Join it"));
    }

    #[test]
    fn reads_the_answer_behind_the_mark() {
        let shown = "\"bsm_answer_menu\" is: \"ask17 11A1 -^7\" default: \"^7\"";
        assert_eq!(after_mark(shown, "ask17").unwrap(), ["11a1", "-"]);
        assert_eq!(after_mark("ask17", "ask17").unwrap(), Vec::<String>::new());
        assert_eq!(after_mark(shown, "ask18"), None);
    }
}

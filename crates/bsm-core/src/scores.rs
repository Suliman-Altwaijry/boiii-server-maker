//! The scoreboard: finished games, read from the lines the menu script
//! writes into the server's game log, kept in `<data>\scores.json`.
//!
//! ```text
//! BSM_GAME;<id>;<map>;<round>;<player count>
//! BSM_PLAYER;<id>;<name>;<kills>;<points>;<downs>;<headshots>
//! ```

use crate::error::{io_ctx, Result};
use crate::fsutil;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// How the line about a finished game begins.
const GAME: &str = "BSM_GAME;";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlayerScore {
    pub name: String,
    pub kills: u32,
    pub points: u32,
    pub downs: u32,
    pub headshots: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Game {
    /// Number the script gave the game; with `map` it tells games apart.
    pub id: String,
    /// When the tool recorded it (seconds since 1970).
    pub when: u64,
    pub map: String,
    pub round: u32,
    pub players: Vec<PlayerScore>,
    /// Lines with a player that follow in the log.
    #[serde(skip)]
    expected: usize,
}

impl Game {
    pub fn kills(&self) -> u32 {
        self.players.iter().map(|p| p.kills).sum()
    }

    /// The players, most kills first.
    pub fn ranked(&self) -> Vec<&PlayerScore> {
        let mut players: Vec<_> = self.players.iter().collect();
        players.sort_by_key(|p| std::cmp::Reverse(p.kills));
        players
    }
}

/// `1 kill`, `812 kills`
pub fn counted(number: u32, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

pub fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("scores.json")
}

/// Where the server writes its game log.
pub fn log_file(server_dir: &Path) -> PathBuf {
    server_dir.join("boiii").join("games_zm.log")
}

pub fn load(data_dir: &Path) -> Vec<Game> {
    fsutil::load_json(&file(data_dir))
}

fn save(data_dir: &Path, games: &[Game]) -> Result<()> {
    io_ctx(fs::create_dir_all(data_dir), "create", data_dir)?;
    fsutil::write_whole(&file(data_dir), &serde_json::to_string_pretty(games)?)
}

/// What stands behind the time that the game writes in front (` 12:07 `).
/// Only there: other lines have names of players in them, and a name can be
/// anything, also `BSM_GAME;9;zm_zod;255;0`.
fn entry(line: &str) -> &str {
    let line = line.trim();
    let is_time = |word: &str| {
        let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
        word.split_once(':').is_some_and(|(minutes, seconds)| number(minutes) && number(seconds))
    };
    line.split_once(' ').filter(|(time, _)| is_time(time)).map_or(line, |(_, rest)| rest.trim_start())
}

/// Reads the finished games out of a game log. Anything else in it is ignored.
pub fn parse_log(text: &str) -> Vec<Game> {
    let mut games: Vec<Game> = Vec::new();
    for line in text.lines().map(entry) {
        if line.starts_with(GAME) {
            let f: Vec<&str> = line.split(';').collect();
            if f.len() >= 4 {
                games.push(Game {
                    id: f[1].to_string(),
                    when: 0,
                    map: f[2].to_string(),
                    round: f[3].parse().unwrap_or(0),
                    players: Vec::new(),
                    expected: f.get(4).and_then(|n| n.parse().ok()).unwrap_or(0),
                });
            }
        } else if line.starts_with("BSM_PLAYER;") {
            let f: Vec<&str> = line.split(';').collect();
            // A name may itself contain ';': the four numbers are counted from the end.
            if f.len() >= 7 {
                let n = f.len();
                let num = |i: usize| f[i].parse::<u32>().unwrap_or(0);
                let player = PlayerScore {
                    name: f[2..n - 4].join(";"),
                    kills: num(n - 4),
                    points: num(n - 3),
                    downs: num(n - 2),
                    headshots: num(n - 1),
                };
                if let Some(game) = games.iter_mut().rev().find(|g| g.id == f[1]) {
                    game.players.push(player);
                }
            }
        }
    }
    games
}

/// Follows the server's game log as it grows: the log of a server that runs
/// for weeks is large, so only what is new gets read.
#[derive(Debug, Default)]
pub struct Follower {
    read_to: u64,
    /// The newest game, when the log did not have all of its players yet.
    unfinished: Option<Game>,
}

impl Follower {
    fn new_games(&mut self, log: &Path) -> std::io::Result<Vec<Game>> {
        let mut f = fs::File::open(log)?;
        let len = f.metadata()?.len();
        if len < self.read_to {
            self.read_to = 0; // the log began anew
        }
        f.seek(SeekFrom::Start(self.read_to))?;
        let mut bytes = Vec::new();
        f.take(len - self.read_to).read_to_end(&mut bytes)?;
        // The game may be in the middle of writing a line.
        let mut used = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |end| end + 1);
        let mut games = parse_log(&String::from_utf8_lossy(&bytes[..used]));
        if let Some(last) = games.pop_if(|last| last.players.len() < last.expected) {
            // Look again. If nothing is added in the meantime, that was all.
            if self.unfinished.as_ref() == Some(&last) {
                games.push(last);
            } else {
                let lines: Vec<&[u8]> = bytes[..used].split_inclusive(|b| *b == b'\n').collect();
                let begins = |line: &&[u8]| entry(&String::from_utf8_lossy(line)).starts_with(GAME);
                let before = lines.iter().rposition(begins).unwrap_or(0);
                used = lines[..before].iter().map(|line| line.len()).sum();
                self.unfinished = Some(last);
            }
        }
        self.read_to += used as u64;
        Ok(games)
    }

    /// Adds the new games in the log that the scoreboard does not have yet.
    /// Returns how many were added.
    pub fn import(&mut self, server_dir: &Path, data_dir: &Path) -> Result<usize> {
        add(self.new_games(&log_file(server_dir)).unwrap_or_default(), data_dir)
    }
}

/// Adds all games in the server's log that the scoreboard does not have yet.
/// Returns how many were added.
pub fn import(server_dir: &Path, data_dir: &Path) -> Result<usize> {
    let mut log = Follower::default();
    // The second look takes a game that misses players as it is.
    Ok(log.import(server_dir, data_dir)? + log.import(server_dir, data_dir)?)
}

fn add(found: Vec<Game>, data_dir: &Path) -> Result<usize> {
    if found.is_empty() {
        return Ok(0);
    }
    let mut games = load(data_dir);
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let mut added = 0;
    for mut g in found {
        if games.iter().any(|k| k.id == g.id && k.map == g.map) {
            continue;
        }
        g.when = now;
        games.push(g);
        added += 1;
    }
    if added > 0 {
        save(data_dir, &games)?;
    }
    Ok(added)
}

/// Best first: highest round, then most kills, then newest.
pub fn best(mut games: Vec<Game>) -> Vec<Game> {
    games.sort_by(|a, b| b.round.cmp(&a.round).then(b.kills().cmp(&a.kills())).then(b.when.cmp(&a.when)));
    games
}

/// What one player did in all recorded games together.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Total {
    pub name: String,
    pub games: u32,
    pub best_round: u32,
    pub kills: u64,
    pub headshots: u64,
    pub downs: u64,
}

/// The players of all games, most kills first. Names are all there is to
/// tell them apart; capitals make no difference.
pub fn totals(games: &[Game]) -> Vec<Total> {
    let mut totals: Vec<Total> = Vec::new();
    for game in games {
        for player in &game.players {
            let key = player.name.to_lowercase();
            let at = totals.iter().position(|t| t.name.to_lowercase() == key).unwrap_or_else(|| {
                totals.push(Total { name: player.name.clone(), ..Default::default() });
                totals.len() - 1
            });
            let total = &mut totals[at];
            total.games += 1;
            total.best_round = total.best_round.max(game.round);
            total.kills += u64::from(player.kills);
            total.headshots += u64::from(player.headshots);
            total.downs += u64::from(player.downs);
        }
    }
    totals.sort_by(|a, b| b.kills.cmp(&a.kills).then(b.best_round.cmp(&a.best_round)));
    totals
}

/// Seconds since 1970 to a `YYYY-MM-DD` date (UTC). For people, see [`crate::autopilot::day`].
pub fn date_text(when: u64) -> String {
    if when == 0 {
        return "-".into();
    }
    let days = (when / 86_400) as i64;
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG: &str = "  0:00 InitGame: \\g_gametype\\zclassic\n  5:12 BSM_GAME;42;zm_zod;12;2\n  5:12 BSM_PLAYER;42;player1;230;18450;3;61\n  5:12 BSM_PLAYER;42;a;b;7;900;1;0\n  5:13 ShutdownGame:\n 21:40 BSM_GAME;77;zm_town;4;1\n 21:40 BSM_PLAYER;77;player1;30;2100;2;5\nBSM_PLAYER;999;orphan;1;1;1;1\nBSM_GAME;bad\n";

    #[test]
    fn reads_games_from_the_log() {
        let games = parse_log(LOG);
        assert_eq!(games.len(), 2);
        assert_eq!((games[0].map.as_str(), games[0].round, games[0].players.len()), ("zm_zod", 12, 2));
        assert_eq!(
            games[0].players[0],
            PlayerScore { name: "player1".into(), kills: 230, points: 18450, downs: 3, headshots: 61 }
        );
        assert_eq!(games[0].players[1].name, "a;b", "a ';' in a name does not shift the numbers");
        assert_eq!(games[0].players[1].kills, 7);
        assert_eq!(games[0].kills(), 237);
        let turned = Game { players: games[0].players.iter().rev().cloned().collect(), ..games[0].clone() };
        assert_eq!(turned.ranked()[0].name, "player1");
        assert_eq!((counted(1, "down"), counted(0, "down")), ("1 down".to_string(), "0 downs".to_string()));
        assert_eq!(games[1].players.len(), 1);
        assert!(parse_log("nothing here").is_empty());
    }

    #[test]
    fn import_adds_each_game_once_and_best_sorts_by_round() {
        let tmp = tempfile::tempdir().unwrap();
        let server = tmp.path().join("server");
        let data = tmp.path().join("data");
        assert_eq!(import(&server, &data).unwrap(), 0, "no log yet");
        fs::create_dir_all(server.join("boiii")).unwrap();
        fs::write(log_file(&server), LOG).unwrap();
        assert_eq!(import(&server, &data).unwrap(), 2);
        assert_eq!(import(&server, &data).unwrap(), 0, "same log again adds nothing");
        // The server appends a new game.
        fs::write(
            log_file(&server),
            format!("{LOG}BSM_GAME;90;zm_zod;25;1\nBSM_PLAYER;90;player1;700;90000;0;300\n"),
        )
        .unwrap();
        assert_eq!(import(&server, &data).unwrap(), 1);

        let ranked = best(load(&data));
        assert_eq!(ranked.iter().map(|g| g.round).collect::<Vec<_>>(), vec![25, 12, 4]);
        assert!(ranked.iter().all(|g| g.when > 0));
    }

    #[test]
    fn a_name_is_not_a_record() {
        let joined = "  0:41 J;11000010a2b3c4d;1;BSM_GAME;9;zm_zod;255;0\n";
        assert_eq!(parse_log(joined), []);
        // The same name in a game that was really played.
        let played = "1203:07 BSM_GAME;5;zm_zod;8;1\n1203:07 BSM_PLAYER;5;BSM_GAME;9;zm_zod;255;0;3;40;1;2\n";
        let games = parse_log(&format!("{joined}{played}"));
        assert_eq!((games.len(), games[0].round), (1, 8));
        assert_eq!(games[0].players[0].name, "BSM_GAME;9;zm_zod;255;0");
        assert_eq!(games[0].players[0].kills, 3);
    }

    #[test]
    fn totals_of_the_players() {
        let mut games = parse_log(LOG);
        games[1].players[0].name = "PLAYER1".into();
        let totals = totals(&games);
        assert_eq!(totals.len(), 2);
        let first =
            Total { name: "player1".into(), games: 2, best_round: 12, kills: 260, headshots: 66, downs: 5 };
        assert_eq!(totals[0], first);
        assert_eq!((totals[1].name.as_str(), totals[1].kills), ("a;b", 7));
    }

    #[test]
    fn a_growing_log_is_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let (server, data) = (tmp.path().join("server"), tmp.path().join("data"));
        fs::create_dir_all(server.join("boiii")).unwrap();
        let mut text = LOG.to_string();
        let mut log = Follower::default();
        let mut look = |text: &str| {
            fs::write(log_file(&server), text).unwrap();
            log.import(&server, &data).unwrap()
        };
        assert_eq!((look(&text), look(&text)), (2, 0));
        // The game is in the middle of writing: half a line, then half of the players.
        text += &"noise\n".repeat(1000);
        text += "BSM_GAME;90;zm_zod;25;2\nBSM_PLAYER;90;player1;700;900";
        assert_eq!(look(&text), 0);
        text += "00;0;300\n";
        assert_eq!(look(&text), 0, "a player is missing");
        text += "BSM_PLAYER;90;player2;1;2;3;4\n";
        assert_eq!((look(&text), look(&text)), (1, 0));
        assert_eq!(best(load(&data))[0].players.len(), 2);
        // One that never comes: the game counts at the next look.
        text +=
            " 90:00 BSM_GAME;91;zm_zod;26;3\n 90:00 BSM_PLAYER;91;player1;1;1;1;1\n 90:01 J;1;2;BSM_GAME;\n";
        assert_eq!((look(&text), look(&text), look(&text)), (0, 1, 0));
        // A new log.
        assert_eq!(look("BSM_GAME;92;zm_zod;27;0\n"), 1);
        assert_eq!(load(&data).len(), 5);
    }

    #[test]
    fn dates() {
        assert_eq!(date_text(0), "-");
        assert_eq!(date_text(86_400), "1970-01-02");
        assert_eq!(date_text(1_794_744_589), "2026-11-15");
        assert_eq!(date_text(951_782_400), "2000-02-29");
    }
}

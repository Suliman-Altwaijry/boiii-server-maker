//! Records: the best game on each map, from the scoreboard. The running server
//! is told which round is to beat, so that its script can say "New record!" in
//! the moment it happens, and the log and Discord say how the last game went.

use crate::rcon::clean_message;
use crate::scores::{self, Game, PlayerScore};
use crate::{autopilot, visits};
use std::path::Path;
use std::time::{Instant, SystemTime};

/// A game that came to the scoreboard longer ago than that, in seconds, is no
/// news: a backup was put back.
const NEWS: u64 = 5 * 60;

/// The best game on this map, as the scoreboard ranks them.
fn best_on<'a>(games: &'a [Game], map: &str) -> Option<&'a Game> {
    let here = games.iter().filter(|game| game.map == map && game.round > 0);
    here.max_by_key(|game| (game.round, game.kills(), game.when))
}

fn who(game: &Game) -> String {
    visits::names(&game.ranked().iter().map(|p| p.name.clone()).collect::<Vec<_>>())
}

/// `Round 31 by Nova and Moth`
fn round_by(game: &Game) -> String {
    match who(game) {
        who if who.is_empty() => format!("Round {}", game.round),
        who => format!("Round {} by {who}", game.round),
    }
}

/// What the script reads: `zm_zod|31|Nova~and~Moth`. Empty if nobody has
/// finished a game on this map yet. The remote console loses what holds a text
/// with spaces together, so a ~ stands for a space, as in [`crate::trusted`].
fn to_beat(games: &[Game], map: &str) -> String {
    let Some(best) = best_on(games, map) else { return String::new() };
    clean_message(&format!("{map}|{}|{}", best.round, who(best).replace('|', "")))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("~")
}

/// `Round 31 on Shadows of Evil, a new record (before: round 24)`
fn how_it_went(game: &Game, title: &str, before: &[Game]) -> String {
    let record = match best_on(before, &game.map).map(|best| best.round) {
        Some(best) if game.round > best => format!(", a new record (before: round {best})"),
        _ => String::new(),
    };
    format!("Round {} on {title}{record}", game.round)
}

/// `Nova 812 kills, Moth 655 kills`
fn kills(game: &Game) -> String {
    let kills = |p: &&PlayerScore| format!("{} {}", p.name, scores::counted(p.kills, "kill"));
    game.ranked().iter().map(kills).collect::<Vec<_>>().join(", ")
}

/// How the last game went, for Discord.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Last {
    pub round: String,
    pub kills: String,
    /// When it ended, in seconds since 1970.
    pub when: u64,
}

/// Follows the scoreboard, whoever writes into it.
#[derive(Default)]
pub(crate) struct Watch {
    /// Size and time of the file when it was read. None before the first look.
    read: Option<Option<(u64, SystemTime)>>,
    games: Vec<Game>,
    last: Option<Last>,
    /// The process that was told, and what.
    told: Option<((u32, u64), String)>,
    /// The last try to do that.
    pub(crate) tried: Option<Instant>,
}

impl Watch {
    /// Reads the scoreboard when it has changed. Returns the news about a game
    /// that has just ended. `title` finds the title of a map.
    pub(crate) fn look(&mut self, data_dir: &Path, title: impl Fn(&str) -> String) -> Option<String> {
        let now = std::fs::metadata(scores::file(data_dir)).and_then(|m| Ok((m.len(), m.modified()?))).ok();
        if self.read == Some(now) {
            return None;
        }
        let first = self.read.replace(now).is_none();
        let old = std::mem::replace(&mut self.games, scores::load(data_dir));
        self.last = None;
        self.games.sort_by_key(|game| game.when);
        let (game, before) = self.games.split_last()?;
        let last =
            Last { round: how_it_went(game, &title(&game.map), before), kills: kills(game), when: game.when };
        let known = first || old.iter().any(|g| g.id == game.id && g.map == game.map);
        let news = !known && autopilot::now().abs_diff(game.when) < NEWS;
        let text = if last.kills.is_empty() {
            last.round.clone()
        } else {
            format!("{}. {}", last.round, last.kills)
        };
        self.last = Some(last);
        news.then(|| format!("Game over: {}{}", text[..1].to_lowercase(), &text[1..]))
    }

    /// `Round 31 by Nova and Moth`
    pub(crate) fn on(&self, map: &str) -> Option<String> {
        best_on(&self.games, map).map(round_by)
    }

    pub(crate) fn last(&self) -> Option<Last> {
        self.last.clone()
    }

    /// The command that tells this server what is to beat on this map. None if
    /// it knows.
    pub(crate) fn news_for(&self, server: (u32, u64), map: &str) -> Option<String> {
        let text = to_beat(&self.games, map);
        let known = self.told.as_ref().filter(|(told, _)| *told == server).map(|(_, text)| text.as_str());
        // The script minds the map, so an old record does no harm.
        (!text.is_empty() && known != Some(text.as_str())).then(|| format!("set bsm_record {text}"))
    }

    pub(crate) fn has_told(&mut self, server: (u32, u64), map: &str) {
        self.told = Some((server, to_beat(&self.games, map)));
        self.tried = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn game(id: &str, map: &str, round: u32, players: &[(&str, u32)]) -> Game {
        let players: Vec<_> =
            players.iter().map(|(name, kills)| json!({"name": name, "kills": kills})).collect();
        let game =
            json!({"id": id, "when": autopilot::now(), "map": map, "round": round, "players": players});
        serde_json::from_value(game).unwrap()
    }

    fn write(data: &Path, games: &[Game]) {
        std::fs::write(scores::file(data), serde_json::to_string(games).unwrap()).unwrap();
    }

    #[test]
    fn the_script_gets_the_best_game_on_its_map() {
        let games = [
            game("1", "zm_zod", 24, &[("Moth", 300)]),
            game("2", "zm_zod", 31, &[("Nova", 812), ("a|b\";quit;\"", 1)]),
            game("3", "zm_zod", 31, &[("Rook", 700)]),
            game("4", "zm_town", 40, &[("Moth", 900)]),
            game("5", "zm_moon", 0, &[]),
        ];
        assert_eq!(to_beat(&games, "zm_zod"), "zm_zod|31|Nova~and~abquit", "nothing that ends the text");
        assert_eq!(to_beat(&games, "zm_town"), "zm_town|40|Moth");
        assert_eq!(to_beat(&games, "zm_moon"), "", "no round was played");
        assert_eq!(to_beat(&games[4..], "zm_zod"), "");
        assert_eq!(round_by(&games[3]), "Round 40 by Moth");
    }

    #[test]
    fn a_game_that_ends_is_news_once() {
        let data = tempfile::tempdir().unwrap();
        let data = data.path();
        let title = |map: &str| map.replace("zm_zod", "Shadows of Evil");
        let mut watch = Watch::default();
        assert_eq!(watch.look(data, title), None);
        assert!(watch.last().is_none() && watch.on("zm_zod").is_none());

        let mut games = vec![game("1", "zm_zod", 24, &[("Moth", 1), ("Nova", 300)])];
        write(data, &games);
        let first = "Game over: round 24 on Shadows of Evil. Nova 300 kills, Moth 1 kill";
        assert_eq!(watch.look(data, title).as_deref(), Some(first), "the first one is no record");
        assert_eq!(watch.look(data, title), None);

        games.push(game("2", "zm_zod", 31, &[("Nova", 812)]));
        write(data, &games);
        let second =
            "Game over: round 31 on Shadows of Evil, a new record (before: round 24). Nova 812 kills";
        assert_eq!(watch.look(data, title).as_deref(), Some(second));
        assert_eq!(watch.on("zm_zod").as_deref(), Some("Round 31 by Nova"));
        let last = watch.last().unwrap();
        assert_eq!(last.round, "Round 31 on Shadows of Evil, a new record (before: round 24)");

        games.push(game("3", "zm_zod", 12, &[]));
        write(data, &games);
        assert_eq!(watch.look(data, title).as_deref(), Some("Game over: round 12 on Shadows of Evil"));

        // A backup from long ago is put back.
        games.push(game("4", "zm_zod", 50, &[("Nova", 5)]));
        games[3].when = 1_700_000_000;
        write(data, &games);
        assert_eq!(watch.look(data, title), None);
        // Whoever looks for the first time tells nothing either.
        assert_eq!(Watch::default().look(data, title), None);
    }

    #[test]
    fn a_server_is_told_once() {
        let mut watch = Watch { games: vec![game("1", "zm_zod", 24, &[("Moth", 300)])], ..Watch::default() };
        let (one, next) = ((1, 1), (2, 2));
        assert_eq!(watch.news_for(one, "zm_zod").as_deref(), Some("set bsm_record zm_zod|24|Moth"));
        watch.has_told(one, "zm_zod");
        assert_eq!(watch.news_for(one, "zm_zod"), None);
        assert_eq!(watch.news_for(one, "zm_moon"), None, "there is none to beat");
        assert!(watch.news_for(next, "zm_zod").is_some(), "after a restart");
        watch.games.push(game("2", "zm_zod", 31, &[("Nova", 812)]));
        assert!(watch.news_for(one, "zm_zod").unwrap().contains("|31|Nova"));
    }
}

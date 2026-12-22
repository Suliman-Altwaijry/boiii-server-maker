//! Who has just joined the server, for the host who does something else.

use crate::rcon::Player;
use crate::script_errors::strip_colours;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Whoever comes back within this time was hardly gone: their connection
/// broke, or the server changed the map.
const HARDLY_GONE: Duration = Duration::from_secs(600);

/// Follows the list of players.
#[derive(Debug, Default)]
pub struct Arrivals {
    /// When each player was seen last, by their id.
    seen: HashMap<String, Instant>,
    begun: bool,
    /// Somebody is there whose name is not known yet.
    pub unnamed: bool,
}

impl Arrivals {
    /// The names of those who are new since the last look. At the first look
    /// nobody knows who is new.
    pub fn look(&mut self, players: &[Player], now: Instant) -> Vec<String> {
        self.unnamed = false;
        let mut new = Vec::new();
        for player in players.iter().filter(|player| !player.is_bot()) {
            let name = strip_colours(player.name.trim());
            if name.is_empty() {
                self.unnamed = true;
                continue;
            }
            let last = self.seen.insert(player.id.clone(), now);
            let was_here = last.is_some_and(|last| now.duration_since(last) < HARDLY_GONE);
            if self.begun && !was_here {
                new.push(name);
            }
        }
        self.seen.retain(|_, last| now.duration_since(*last) < HARDLY_GONE);
        self.begun = true;
        new
    }
}

/// `Nova`, `Nova and Moth`, `Nova, Moth and Rook`.
pub fn names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn player(id: &str, name: &str) -> Player {
        Player { slot: 0, id: id.into(), name: name.into(), ping: Some(40) }
    }

    #[test]
    fn says_who_is_new_and_nobody_twice() {
        let (nova, moth) = (player("a1", "^2Nova"), player("a2", "Moth"));
        let start = Instant::now();
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut arrivals = Arrivals::default();
        assert!(arrivals.look(std::slice::from_ref(&nova), start).is_empty(), "was there before");
        assert_eq!(arrivals.look(&[nova.clone(), moth.clone()], after(5)), ["Moth"]);
        assert!(arrivals.look(&[nova.clone(), moth.clone()], after(10)).is_empty());

        // The next map: all are gone for a minute.
        assert!(arrivals.look(&[], after(15)).is_empty());
        assert!(arrivals.look(&[nova.clone(), moth], after(75)).is_empty());
        // Gone for the evening.
        assert!(arrivals.look(&[], after(80)).is_empty());
        assert_eq!(arrivals.look(&[nova], after(3600)), ["Nova"]);
    }

    #[test]
    fn waits_for_a_name_and_leaves_out_bots() {
        let mut arrivals = Arrivals::default();
        let now = Instant::now();
        arrivals.look(&[], now);
        assert!(arrivals.look(&[player("a1", ""), player("bot1", "Bot")], now).is_empty());
        assert!(arrivals.unnamed);
        assert_eq!(arrivals.look(&[player("a1", "Nova")], now), ["Nova"]);
        assert!(!arrivals.unnamed);
    }

    #[test]
    fn several_names_make_a_sentence() {
        let all = ["Nova", "Moth", "Rook"].map(String::from);
        assert_eq!(names(&all[..1]), "Nova");
        assert_eq!(names(&all[..2]), "Nova and Moth");
        assert_eq!(names(&all), "Nova, Moth and Rook");
    }
}

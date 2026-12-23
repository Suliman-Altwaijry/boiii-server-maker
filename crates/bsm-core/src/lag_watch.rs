//! Notices by itself that it lags while somebody plays, and finds out why while
//! it still does: whoever is in the game cannot press a button.

use crate::error::Result;
use crate::lag::{self, Found, Look, SLOW};
use crate::netcheck::Level;
use crate::rcon::Player;
use crate::server::{Env, State, Status};
use crate::{autopilot, crash, net};
use std::collections::{HashMap, VecDeque};
use std::net::Ipv4Addr;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The server answers between two of its steps, and makes 20 in a second.
const LATE: Duration = Duration::from_millis(150);
/// It is not waited for longer than that.
const PATIENCE: Duration = Duration::from_millis(700);
/// So many answers count, which is about a minute, and so many may be late:
/// a new round or somebody who joins can hold the server up for a moment.
const ANSWERS: usize = 30;
const MAY_BE_LATE: usize = 4;
/// How often the players' pings are looked at, and how often in a row they
/// have to be bad.
const PINGS_EVERY: Duration = Duration::from_secs(20);
const IN_A_ROW: u32 = 3;
/// It is quiet for so long after it said something, or found nothing.
const AFTER_NEWS: Duration = Duration::from_secs(3600);
const AFTER_NOTHING: Duration = Duration::from_secs(300);

/// What it was noticed by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Server,
    Players,
}

/// The way to a player.
#[derive(Debug, Default)]
struct Way {
    /// The best ping so far: some always have a high one.
    best: u32,
    /// How often in a row it was much worse.
    bad: u32,
}

type Job = JoinHandle<Result<Result<Look>>>;

#[derive(Default)]
pub struct Watch {
    /// The process and the map that all this is about.
    game: Option<(u32, String)>,
    /// Whether the last answers were late, the newest last.
    late: VecDeque<bool>,
    ways: HashMap<String, Way>,
    pings_seen: Option<Instant>,
    /// Somebody who is no bot plays.
    played: bool,
    quiet_until: Option<Instant>,
    job: Option<(Sign, Job)>,
    last: Option<Found>,
}

impl Watch {
    /// Whether the players should be asked for, for their pings.
    pub fn wants_players(&self, now: Instant) -> bool {
        self.pings_seen.is_none_or(|seen| now.saturating_duration_since(seen) >= PINGS_EVERY)
    }

    /// What was found the last time that it lagged.
    pub fn found(&self) -> Option<&Found> {
        self.last.as_ref()
    }

    /// Looks once, without waiting. Returns true if something new was found.
    pub fn look(
        &mut self,
        env: &Env,
        status: &Status,
        players: Option<&[Player]>,
        now: Instant,
        log: &dyn Fn(&str),
    ) -> bool {
        if let Some((sign, job)) = self.job.take_if(|(_, job)| job.is_finished()) {
            let seen = job.join().ok().and_then(Result::ok).and_then(Result::ok);
            return self.tell(sign, seen.as_ref(), now, log);
        }
        let map = status.info.get("mapname");
        let (Some(pid), Some(map), true) = (status.pid, map, status.state == State::Running) else {
            // It loads a map, or is so late that it seems to.
            return false;
        };
        self.is_about(pid, map);
        if let Some(players) = players {
            self.note_players(players, now);
        }
        if !self.played {
            return false;
        }
        let asked = Instant::now();
        let answered = net::query(Ipv4Addr::LOCALHOST.into(), status.port, PATIENCE).is_some();
        self.note_answer(!answered || asked.elapsed() >= LATE);
        if self.job.is_none() && self.quiet_until.is_none_or(|until| now >= until) {
            if let Some(sign) = self.sign() {
                let env = env.clone();
                let job = std::thread::spawn(move || crash::contained(|| lag::seen(&env, &|_| ())));
                self.job = Some((sign, job));
            }
        }
        false
    }

    /// Another map or another start: nothing from before counts.
    fn is_about(&mut self, pid: u32, map: &str) {
        if self.game.as_ref().is_none_or(|(of, on)| *of != pid || on != map) {
            self.game = Some((pid, map.to_string()));
            self.late.clear();
            self.ways.clear();
        }
    }

    fn note_answer(&mut self, late: bool) {
        self.late.push_back(late);
        if self.late.len() > ANSWERS {
            self.late.pop_front();
        }
    }

    fn note_players(&mut self, players: &[Player], now: Instant) {
        self.played = players.iter().any(|p| !p.is_bot());
        // The window asks more often.
        if !self.wants_players(now) {
            return;
        }
        self.pings_seen = Some(now);
        self.ways.retain(|id, _| players.iter().any(|p| p.id == *id));
        for (player, ping) in players.iter().filter(|p| !p.is_bot()).filter_map(|p| Some((p, p.ping?))) {
            let way = self.ways.entry(player.id.clone()).or_insert(Way { best: ping, bad: 0 });
            way.best = way.best.min(ping);
            way.bad = if ping >= SLOW && ping >= way.best * 2 { way.bad + 1 } else { 0 };
        }
    }

    fn sign(&self) -> Option<Sign> {
        if self.late.iter().filter(|late| **late).count() > MAY_BE_LATE {
            Some(Sign::Server)
        } else {
            self.ways.values().any(|way| way.bad >= IN_A_ROW).then_some(Sign::Players)
        }
    }

    /// Returns true if there was something to say.
    fn tell(&mut self, sign: Sign, seen: Option<&Look>, now: Instant, log: &dyn Fn(&str)) -> bool {
        self.late.clear();
        self.ways.values_mut().for_each(|way| way.bad = 0);
        self.quiet_until = Some(now + AFTER_NOTHING);
        let Some(seen) = seen else { return false };
        let ours = seen.at_fault();
        // One player who is far away does not make the server late.
        if !ours && sign == Sign::Server {
            return false;
        }
        let found = lag::findings(seen);
        let reasons = found.iter().filter(|(level, _)| *level == Level::Warn).map(|(_, text)| text.as_str());
        let reasons: Vec<&str> = reasons.take(2).collect();
        if reasons.is_empty() {
            return false;
        }
        let reasons = reasons.join(" ");
        // Only what the host can change is worth a notification.
        log(&if ours {
            format!("ERROR: it lags. {reasons}")
        } else {
            format!("It lags for some. {reasons}")
        });
        self.quiet_until = Some(now + AFTER_NEWS);
        self.last = Some((autopilot::now(), found));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn player(id: &str, ping: u32) -> Player {
        Player { slot: 0, id: id.into(), name: id.into(), ping: Some(ping), from: None }
    }

    #[test]
    fn a_server_that_is_late_again_and_again_is_noticed() {
        let mut watch = Watch::default();
        watch.is_about(1, "zm_tomb");
        for n in 0..100 {
            watch.note_answer(n % 10 == 0);
        }
        assert_eq!((watch.late.len(), watch.sign()), (ANSWERS, None), "a new round now and then");
        for n in 0..12 {
            watch.note_answer(n % 3 == 0);
        }
        assert_eq!(watch.sign(), Some(Sign::Server));
        watch.is_about(1, "zm_tomb");
        assert!(watch.sign().is_some());
        watch.is_about(1, "zm_factory");
        assert_eq!(watch.sign(), None, "that was the map before");
    }

    #[test]
    fn a_ping_counts_when_it_is_worse_than_it_was() {
        let (mut watch, mut now) = (Watch::default(), Instant::now());
        let mut look = |watch: &mut Watch, pings: [u32; 2]| {
            assert!(watch.wants_players(now));
            watch.note_players(&[player("near", pings[0]), player("far", pings[1])], now);
            assert!(!watch.wants_players(now), "the next one is asked for later");
            // The window asks again and again, which is no new look.
            watch.note_players(&[player("near", 900)], now);
            now += PINGS_EVERY;
            watch.sign()
        };
        let all = [[40, 210], [300, 250], [350, 300], [60, 220], [300, 200], [250, 210]];
        assert!(all.map(|pings| look(&mut watch, pings)).iter().all(Option::is_none));
        assert_eq!(look(&mut watch, [280, 210]), Some(Sign::Players));
        watch.note_players(&[Player { id: "bot1".into(), ..player("x", 999) }], now);
        assert_eq!((watch.sign(), watch.played), (None, false), "the one with the bad line has left");
    }

    #[test]
    fn says_why_once_and_only_what_was_seen() {
        let (mut watch, now) = (Watch::default(), Instant::now());
        let said = RefCell::new(Vec::new());
        let log = |line: &str| said.borrow_mut().push(line.to_string());
        let (busy, far, fine) = lag::tests::for_the_watch();

        assert!(!watch.tell(Sign::Server, Some(&fine), now, &log));
        assert!(!watch.tell(Sign::Server, Some(&far), now, &log), "that is not why the server is late");
        assert!(!watch.tell(Sign::Server, None, now, &log));
        assert!(!watch.tell(Sign::Players, Some(&fine), now, &log), "it is over");
        assert!(said.borrow().is_empty() && watch.found().is_none());
        assert_eq!(watch.quiet_until, Some(now + AFTER_NOTHING));

        assert!(watch.tell(Sign::Players, Some(&far), now, &log));
        assert!(said.borrow()[0].starts_with("It lags for some. A slow connection: Rex (250 ms)."));
        assert!(watch.tell(Sign::Server, Some(&busy), now, &log));
        assert!(said.borrow()[1].starts_with("ERROR: it lags. The processor of this PC is busy: 97%"));
        assert_eq!(watch.quiet_until, Some(now + AFTER_NEWS));
        assert_eq!(watch.found().unwrap().1[0].0, Level::Warn);
    }
}

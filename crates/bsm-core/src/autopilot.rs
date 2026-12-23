//! What a server can do by itself while somebody looks after it: a restart
//! every night, a stop when nobody comes, and messages to the players.

use crate::hours::{Clock, Hours};
use crate::scores::date_text;
use crate::settings::Settings;
use crate::week;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const DAY: i64 = 24 * 60 * 60;

/// Nobody has been there for that long before the server is restarted, so
/// that a player who only lost the connection finds it again.
const EMPTY_BEFORE_RESTART: Duration = Duration::from_secs(60);
/// A server that was only just started needs no restart.
const YOUNGEST: i64 = 60 * 60;

/// What is seen of the server at one look.
#[derive(Debug, Clone, Copy)]
pub struct Seen {
    pub running: bool,
    pub players: u32,
    /// The server plays a map, or runs a BOIII, that is out of date.
    pub outdated: bool,
    /// When the server was started, in seconds since 1970.
    pub started: u64,
    /// The same, but of the first one if this one took over after a crash.
    pub came_up: u64,
    /// The time now, in seconds since 1970, and what this PC's clock adds to it.
    pub time: u64,
    pub offset: Offset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// It is the hour for it.
    Restart,
    /// With the new version of its map, or of BOIII.
    Renew,
    /// Nobody has come for a while.
    Stop,
    /// The opening hours are over.
    Close,
    Say(String),
}

#[derive(Debug, Default)]
pub struct Autopilot {
    empty_since: Option<Instant>,
    playing_since: Option<Instant>,
    said: Option<Instant>,
    message: usize,
    /// The players know that it is closing time.
    told: bool,
}

/// To those who still play then. The game may go on.
pub const CLOSING: &str =
    "It is closing time. Finish your game: the server closes when all of you have left.";

impl Autopilot {
    /// What to do now, if anything.
    pub fn look(&mut self, s: &Settings, seen: &Seen, now: Instant) -> Option<Step> {
        if !seen.running {
            *self = Autopilot { message: self.message, ..Autopilot::default() };
            return None;
        }
        let clock = Clock { time: seen.time as i64, offset: seen.offset };
        let over = Hours::of(s).is_some_and(|hours| hours.are_over(seen.came_up, clock));
        if seen.players > 0 {
            self.empty_since = None;
            if over && !std::mem::replace(&mut self.told, over) {
                return Some(Step::Say(CLOSING.into()));
            }
            let since = *self.playing_since.get_or_insert(now);
            return self.next_message(s, since, now).map(Step::Say);
        }
        (self.playing_since, self.said, self.told) = (None, None, false);
        let empty = now.saturating_duration_since(*self.empty_since.get_or_insert(now));
        let minutes = u64::from(s.stop_when_empty);
        if minutes > 0 && empty >= Duration::from_secs(minutes * 60) {
            self.empty_since = None;
            return Some(Step::Stop);
        }
        if over && empty >= EMPTY_BEFORE_RESTART {
            self.empty_since = None;
            return Some(Step::Close);
        }
        if seen.outdated && empty >= EMPTY_BEFORE_RESTART {
            self.empty_since = None;
            return Some(Step::Renew);
        }
        let due = |since| restart_is_due(s.restart_hour, since, seen);
        // After a crash the server is new, but still has the game of yesterday.
        let changes = || due(seen.came_up) && week::restart_changes_the_game(s, clock);
        if s.daily_restart && empty >= EMPTY_BEFORE_RESTART && (due(seen.started) || changes()) {
            self.empty_since = None;
            return Some(Step::Restart);
        }
        None
    }

    /// The first message comes one interval after somebody joined.
    fn next_message(&mut self, s: &Settings, since: Instant, now: Instant) -> Option<String> {
        let every = Duration::from_secs(u64::from(s.announce_minutes) * 60);
        let messages: Vec<&str> = s.announcements.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if every.is_zero() || messages.is_empty() {
            return None;
        }
        if now.saturating_duration_since(self.said.unwrap_or(since)) < every {
            return None;
        }
        self.said = Some(now);
        let text = messages[self.message % messages.len()].to_string();
        self.message = self.message.wrapping_add(1);
        Some(text)
    }
}

/// True if the hour for the restart has passed since that start of the server.
/// A PC that was off, or players at that hour, only make it later.
fn restart_is_due(hour: u8, started: u64, seen: &Seen) -> bool {
    let started = i64::try_from(started).unwrap_or(i64::MAX);
    let time = seen.time as i64;
    started > 0
        && time.saturating_sub(started) >= YOUNGEST
        && started < last_time_at(hour, time, (seen.offset)(time))
}

/// The last moment at which this PC's clock showed that hour.
pub(crate) fn last_time_at(hour: u8, time: i64, offset: i64) -> i64 {
    let local = time + offset;
    let midnight = local - local.rem_euclid(DAY);
    let mut at = midnight + i64::from(hour) * 60 * 60;
    if at > local {
        at -= DAY;
    }
    at - offset
}

/// Seconds since 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// What this PC's calendar and clock show, as `2026-12-22 21:07`.
pub fn stamp() -> String {
    let now = now();
    format!("{} {}", date(now, clock_offset), time_of_day(now, clock_offset))
}

/// The day of that time on this PC's calendar, as `2026-12-22`.
pub fn day(when: u64) -> String {
    if when == 0 {
        return "-".into();
    }
    date(when, clock_offset)
}

/// When that was, for a sentence: `at 21:07`, `yesterday at 21:07` or
/// `on 2026-12-20 at 21:07`.
pub fn moment(when: u64) -> String {
    moment_from(when, now(), clock_offset)
}

fn moment_from(when: u64, now: u64, offset: Offset) -> String {
    let day = |utc: u64| (utc as i64 + offset(utc as i64)).div_euclid(DAY);
    let time = time_of_day(when, offset);
    match day(now) - day(when) {
        0 => format!("at {time}"),
        1 => format!("yesterday at {time}"),
        _ => format!("on {} at {time}", date(when, offset)),
    }
}

fn date(utc: u64, offset: Offset) -> String {
    date_text(utc.saturating_add_signed(offset(utc as i64)))
}

fn time_of_day(utc: u64, offset: Offset) -> String {
    let minutes = (utc as i64 + offset(utc as i64)).rem_euclid(24 * 3600) / 60;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Gives for a time how many seconds a PC's clock is ahead of UTC then.
pub type Offset = fn(i64) -> i64;

/// That of this PC. In summer it can be another one than in winter.
pub fn clock_offset(time: i64) -> i64 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, SystemTimeToFileTime, SystemTimeToTzSpecificLocalTimeEx,
    };
    // Windows counts in steps of 100 nanoseconds since 1601.
    const SINCE_1601: i64 = 11_644_473_600;
    const STEPS: i64 = 10_000_000;
    let steps = time.saturating_add(SINCE_1601).saturating_mul(STEPS).max(0) as u64;
    let file = FILETIME { dwLowDateTime: steps as u32, dwHighDateTime: (steps >> 32) as u32 };
    // SAFETY: plain values, which the calls only read and fill.
    let local = unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        let mut back: FILETIME = std::mem::zeroed();
        let worked = FileTimeToSystemTime(&file, &mut utc) != 0
            && SystemTimeToTzSpecificLocalTimeEx(std::ptr::null(), &utc, &mut local) != 0
            && SystemTimeToFileTime(&local, &mut back) != 0;
        if !worked {
            return 0;
        }
        (u64::from(back.dwHighDateTime) << 32) | u64::from(back.dwLowDateTime)
    };
    // Whole minutes are what is meant.
    let difference = (local as i64 - steps as i64) / STEPS;
    (difference + 30).div_euclid(60) * 60
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Preset;

    const HOUR: i64 = 60 * 60;
    /// 2026-12-22, 00:00 UTC.
    const MIDNIGHT: i64 = 20_809 * DAY;

    fn seen(players: u32, started: i64, time: i64) -> Seen {
        Seen {
            running: true,
            players,
            outdated: false,
            started: started as u64,
            came_up: started as u64,
            time: time as u64,
            offset: |_| 0,
        }
    }

    #[test]
    fn when_something_happened() {
        let at = |when: i64, now: i64, offset: Offset| moment_from(when as u64, now as u64, offset);
        let (utc, riyadh): (Offset, Offset) = (|_| 0, |_| 3 * HOUR);
        let evening = MIDNIGHT + 21 * HOUR + 7 * 60;
        assert_eq!(at(evening, evening + HOUR, utc), "at 21:07");
        assert_eq!(at(evening, evening + 4 * HOUR, utc), "yesterday at 21:07");
        assert_eq!(at(evening, evening + 40 * HOUR, utc), "on 2026-12-22 at 21:07");
        // In Riyadh a new day has begun by then.
        assert_eq!(at(evening, evening + HOUR, riyadh), "at 00:07");
        assert_eq!(at(evening, evening + 40 * HOUR, riyadh), "yesterday at 00:07");
        assert_eq!(at(evening, evening + 70 * HOUR, riyadh), "on 2026-12-23 at 00:07");
        assert_eq!(stamp().len(), "2026-12-22 21:07".len());
    }

    #[test]
    fn the_hour_on_this_pcs_clock() {
        assert_eq!(last_time_at(5, MIDNIGHT + 6 * HOUR, 0), MIDNIGHT + 5 * HOUR);
        assert_eq!(last_time_at(5, MIDNIGHT + 4 * HOUR, 0), MIDNIGHT + 5 * HOUR - DAY);
        assert_eq!(last_time_at(5, MIDNIGHT + 5 * HOUR, 0), MIDNIGHT + 5 * HOUR);
        // Riyadh is three hours ahead, New York five behind.
        assert_eq!(last_time_at(5, MIDNIGHT + 3 * HOUR, 3 * HOUR), MIDNIGHT + 2 * HOUR);
        assert_eq!(last_time_at(5, MIDNIGHT + 9 * HOUR, -5 * HOUR), MIDNIGHT + 10 * HOUR - DAY);
        for time in [0, now() as i64, now() as i64 + 180 * DAY, -1, i64::MAX] {
            let offset = clock_offset(time);
            assert!(offset % 60 == 0 && offset.abs() <= 15 * HOUR, "{offset}");
        }
    }

    #[test]
    fn restarts_once_a_night_when_nobody_plays() {
        let s = Settings { daily_restart: true, restart_hour: 5, ..Settings::default() };
        let mut pilot = Autopilot::default();
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        let yesterday = MIDNIGHT - 10 * HOUR;
        // Before the hour nothing happens, and not while somebody plays.
        assert_eq!(pilot.look(&s, &seen(0, yesterday, MIDNIGHT + 4 * HOUR), at(0)), None);
        assert_eq!(pilot.look(&s, &seen(0, yesterday, MIDNIGHT + 4 * HOUR), at(5)), None);
        assert_eq!(pilot.look(&s, &seen(2, yesterday, MIDNIGHT + 5 * HOUR), at(60)), None);
        // They left: a minute later.
        let late = MIDNIGHT + 9 * HOUR;
        assert_eq!(pilot.look(&s, &seen(0, yesterday, late), at(300)), None);
        assert_eq!(pilot.look(&s, &seen(0, yesterday, late), at(301)), Some(Step::Restart));
        // The new server has its night before it.
        assert_eq!(pilot.look(&s, &seen(0, late, late + 8 * HOUR), at(302)), None);
        assert_eq!(pilot.look(&s, &seen(0, late, late + 8 * HOUR), at(900)), None);
        // Started at ten to five: not again at five.
        let ten_to = MIDNIGHT + 5 * HOUR - 600;
        let due = |started: i64, time: i64| restart_is_due(5, started as u64, &seen(0, started, time));
        assert!(!due(ten_to, ten_to + 900));
        assert!(due(ten_to, ten_to + 2 * HOUR));
        assert!(!due(0, MIDNIGHT), "the start is not known");
        assert!(!restart_is_due(5, u64::MAX, &seen(0, ten_to, late)), "nor is this one");
    }

    #[test]
    fn a_crash_in_the_morning_does_not_keep_the_game_of_yesterday() {
        let mut s = Settings { daily_restart: true, restart_hour: 5, ..Settings::default() };
        let start = Instant::now();
        // Tuesday, 9:00. It crashed at 6:00, when somebody was playing.
        let crashed = Seen {
            came_up: (MIDNIGHT - 10 * HOUR) as u64,
            ..seen(0, MIDNIGHT + 6 * HOUR, MIDNIGHT + 9 * HOUR)
        };
        let look = |s: &Settings| {
            let mut pilot = Autopilot::default();
            assert_eq!(pilot.look(s, &crashed, start), None);
            pilot.look(s, &crashed, start + Duration::from_secs(60))
        };
        assert_eq!(look(&s), None, "it is fresh");
        s.presets.insert("Hard".into(), Preset { map: "zm_castle".into(), ..Preset::default() });
        s.week[1] = "Hard".into();
        assert_eq!(look(&s), Some(Step::Restart));
        s.apply_preset(&s.presets["Hard"].clone());
        assert_eq!(look(&s), None, "that is played already");
    }

    #[test]
    fn a_new_version_of_the_map_waits_for_the_players() {
        let s = Settings::default();
        let mut pilot = Autopilot::default();
        let start = Instant::now();
        let at = |seconds: u64| start + Duration::from_secs(seconds);
        let seen = |players, outdated| Seen { outdated, ..seen(players, 1, 2) };
        assert_eq!(pilot.look(&s, &seen(0, false), at(0)), None);
        assert_eq!(pilot.look(&s, &seen(1, true), at(100)), None, "somebody plays");
        assert_eq!(pilot.look(&s, &seen(0, true), at(200)), None, "they may come back");
        assert_eq!(pilot.look(&s, &seen(0, true), at(260)), Some(Step::Renew));
    }

    #[test]
    fn the_time_of_day() {
        assert_eq!(time_of_day(MIDNIGHT as u64 + 60 * 60 * 5 + 7 * 60 + 59, |_| 0), "05:07");
        assert_eq!(time_of_day(MIDNIGHT as u64, |_| 3 * HOUR), "03:00");
        assert_eq!(time_of_day(MIDNIGHT as u64, |_| -90 * 60), "22:30");
    }

    #[test]
    fn stops_when_nobody_comes() {
        let s = Settings { stop_when_empty: 30, ..Settings::default() };
        let mut pilot = Autopilot::default();
        let start = Instant::now();
        let at = |minutes: u64| start + Duration::from_secs(minutes * 60);
        assert_eq!(pilot.look(&s, &seen(0, 1, 2), at(0)), None);
        assert_eq!(pilot.look(&s, &seen(1, 1, 2), at(29)), None, "somebody came");
        assert_eq!(pilot.look(&s, &seen(0, 1, 2), at(31)), None);
        assert_eq!(pilot.look(&s, &seen(0, 1, 2), at(60)), None);
        assert_eq!(pilot.look(&s, &seen(0, 1, 2), at(61)), Some(Step::Stop));
        // Loading a map is not being empty.
        assert_eq!(pilot.look(&s, &seen(0, 1, 2), at(62)), None);
        assert_eq!(pilot.look(&s, &Seen { running: false, ..seen(0, 1, 2) }, at(90)), None);
        assert_eq!(pilot.look(&s, &seen(0, 1, 2), at(92)), None);
        let off = Settings::default();
        assert_eq!(pilot.look(&off, &seen(0, 1, 2), at(9000)), None);
    }

    #[test]
    fn closes_when_the_last_player_has_left() {
        // 2026-12-22 is a Tuesday.
        let (opens_at, closes_at) = (18 * 60, 23 * 60);
        let s = Settings { opening_hours: true, opens_at, closes_at, ..Settings::default() };
        let mut pilot = Autopilot::default();
        let start = Instant::now();
        let mut look = |players: u32, came_up: i64, minute: i64| {
            let time = MIDNIGHT + 22 * HOUR + minute * 60;
            let started = MIDNIGHT + 23 * HOUR + 60; // after a crash, at 23:01
            let seen = Seen { came_up: (MIDNIGHT + came_up * HOUR) as u64, ..seen(players, started, time) };
            pilot.look(&s, &seen, start + Duration::from_secs(minute as u64 * 60))
        };
        assert_eq!(look(0, 18, 30), None);
        assert_eq!(look(0, 18, 59), None, "22:59");
        assert_eq!(look(2, 18, 61), Some(Step::Say(CLOSING.into())));
        assert_eq!(look(2, 18, 62), None, "once");
        assert_eq!(look(0, 18, 90), None);
        assert_eq!(look(1, 18, 91), Some(Step::Say(CLOSING.into())), "somebody came back");
        assert_eq!(look(0, 18, 92), None);
        assert_eq!(look(0, 18, 93), Some(Step::Close));
        // Started by hand at 23:00, or later.
        assert_eq!(look(0, 23, 94), None);
        assert_eq!(look(0, 23, 99), None);
    }

    #[test]
    fn messages_in_turn_while_somebody_plays() {
        let s = Settings {
            announce_minutes: 10,
            announcements: "Join our Discord\n\n  Be nice  \n".into(),
            ..Settings::default()
        };
        let mut pilot = Autopilot::default();
        let start = Instant::now();
        let mut said = Vec::new();
        for minute in 0..45 {
            let players = u32::from(minute >= 5);
            if let Some(Step::Say(text)) =
                pilot.look(&s, &seen(players, 1, 2), start + Duration::from_secs(minute * 60))
            {
                said.push((minute, text));
            }
        }
        let expected = [(15, "Join our Discord"), (25, "Be nice"), (35, "Join our Discord")];
        assert_eq!(said, expected.map(|(m, t)| (m, t.to_string())));
    }
}

//! Opening hours: on the chosen days the server starts by itself, and at the
//! end it stops once nobody is playing. Somebody has to be there for that: a
//! window, `bsm watch`, or the part in the background, which waits for it.
//!
//! Whoever starts or stops the server by hand has the last word until the next
//! opening or closing time.

use crate::autopilot::{self, Offset};
use crate::fsutil;
use crate::proc::WakeTimer;
use crate::server::State;
use crate::settings::Settings;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DAY: i64 = 24 * 60 * 60;
pub const MINUTES_OF_A_DAY: u16 = 24 * 60;
/// The first bit is Monday.
pub const EVERY_DAY: u8 = 0b111_1111;
pub const DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// Tries to open or to go public, and the time between two of them.
const TRIES: u32 = 3;
const PAUSE: Duration = Duration::from_secs(5 * 60);
/// How long a PC that was asleep may need to find its network again.
const NETWORK: Duration = Duration::from_secs(120);

/// The time now, in seconds since 1970, and what this PC's clock adds to it.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    pub time: i64,
    pub offset: Offset,
}

impl Clock {
    pub fn now() -> Clock {
        Clock { time: autopilot::now() as i64, offset: autopilot::clock_offset }
    }

    /// Days since 1970 on this PC's calendar.
    pub(crate) fn day_of(&self, time: i64) -> i64 {
        (time + (self.offset)(time)).div_euclid(DAY)
    }

    /// The place of that day in [`DAYS`].
    pub(crate) fn weekday(&self, time: i64) -> usize {
        weekday(self.day_of(time))
    }

    /// When this PC's clock shows so many minutes since the midnight that such
    /// a day begins with. There may be summer time then and not now.
    pub(crate) fn at(&self, day: i64, minutes: i64) -> i64 {
        let local = day * DAY + minutes * 60;
        let about = local - (self.offset)(local);
        local - (self.offset)(about)
    }

    /// `today at 18:00`, `tomorrow at 18:00` or `on Friday at 18:00`; on a
    /// Friday, `next Friday at 18:00`.
    pub(crate) fn words(&self, time: i64) -> String {
        let minutes = (time + (self.offset)(time)).rem_euclid(DAY) / 60;
        let day = match self.day_of(time) - self.day_of(self.time) {
            0 => "today".to_string(),
            1 => "tomorrow".to_string(),
            7 => format!("next {}", DAYS[self.weekday(time)]),
            _ => format!("on {}", DAYS[self.weekday(time)]),
        };
        format!("{day} at {}", time_text(minutes as u16))
    }
}

/// 1 January 1970 was a Thursday.
pub(crate) fn weekday(day: i64) -> usize {
    (day + 3).rem_euclid(7) as usize
}

/// `18:30`, for minutes since midnight.
pub fn time_text(minutes: u16) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hours {
    opens: u16,
    closes: u16,
    days: u8,
}

/// From opening to closing, in seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub from: i64,
    pub until: i64,
}

impl Hours {
    /// None without a day.
    pub(crate) fn new(from: u16, until: u16, days: u8) -> Option<Hours> {
        let hours = Hours { opens: from, closes: until, days: days & EVERY_DAY };
        (hours.days != 0).then_some(hours)
    }

    /// None if the server opens and closes by hand only.
    pub fn of(s: &Settings) -> Option<Hours> {
        Self::new(s.opens_at, s.closes_at, s.open_days).filter(|_| s.opening_hours)
    }

    /// If it closes at an earlier time of day than it opens, that is on the
    /// next day; at the same time, a whole day later.
    pub(crate) fn span(&self, day: i64, clock: Clock) -> Option<Span> {
        let closes_on = if self.closes > self.opens { day } else { day + 1 };
        let from = clock.at(day, self.opens.into());
        let until = clock.at(closes_on, self.closes.into());
        (self.days >> weekday(day) & 1 == 1).then_some(Span { from, until })
    }

    /// The one that began last.
    fn last(&self, clock: Clock) -> Option<Span> {
        let today = clock.day_of(clock.time);
        (0..=7).filter_map(|back| self.span(today - back, clock)).find(|span| span.from <= clock.time)
    }

    pub(crate) fn next(&self, clock: Clock) -> Option<Span> {
        let today = clock.day_of(clock.time);
        (0..=7).filter_map(|on| self.span(today + on, clock)).find(|span| span.from > clock.time)
    }

    pub(crate) fn now(&self, clock: Clock) -> Option<Span> {
        self.last(clock).filter(|span| clock.time < span.until)
    }

    /// A server that came up then has passed its closing time.
    pub fn are_over(&self, came_up: u64, clock: Clock) -> bool {
        let before = |time: i64| i64::try_from(came_up).is_ok_and(|came_up| came_up < time);
        self.last(clock).is_some_and(|span| span.until <= clock.time && before(span.until))
    }
}

/// Somebody has to be there while the server is closed.
pub fn are_kept(s: &Settings) -> bool {
    Hours::of(s).is_some()
}

pub fn is_open(s: &Settings, clock: Clock) -> bool {
    Hours::of(s).is_some_and(|hours| hours.now(clock).is_some())
}

/// The next opening, in seconds since 1970.
pub fn next_opening(s: &Settings, clock: Clock) -> Option<i64> {
    Hours::of(s)?.next(clock).map(|span| span.from)
}

/// `today at 18:00`: when a server that is stopped opens by itself.
pub fn opens(s: &Settings, clock: Clock) -> Option<String> {
    next_opening(s, clock).map(|time| clock.words(time))
}

/// What comes next, for the Automation page and `bsm status`.
pub fn outlook(s: &Settings, runs: bool, clock: Clock) -> Option<String> {
    let next = opens(s, clock)?;
    Some(match Hours::of(s)?.now(clock) {
        Some(now) if runs => {
            format!("Open. Closes {}, once nobody is playing.", clock.words(now.until))
        }
        None if runs => format!("Outside the opening hours, which begin again {next}."),
        _ => format!("Closed. Opens by itself {next}."),
    })
}

/// When a server that was running at `came_up` as Windows ended has to stay
/// closed: until when.
pub fn stays_closed(s: &Settings, came_up: Option<u64>, clock: Clock) -> Option<String> {
    let hours = Hours::of(s)?;
    // One that somebody has started outside the hours may go on.
    let by_hand = came_up.is_some_and(|came_up| !hours.are_over(came_up, clock));
    if hours.now(clock).is_some() || by_hand {
        return None;
    }
    opens(s, clock)
}

/// `18`, `18:30` or `24:00`, as minutes since midnight.
fn minutes_of(text: &str) -> Option<u16> {
    let (hour, minute) = text.trim().split_once(':').unwrap_or((text.trim(), "0"));
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    let minutes = hour.checked_mul(60)?.checked_add(minute)?;
    (minute < 60 && minutes <= MINUTES_OF_A_DAY).then_some(minutes % MINUTES_OF_A_DAY)
}

/// `18:00-23:30`: when it opens and closes.
pub fn read_times(text: &str) -> Option<(u16, u16)> {
    let (from, until) = text.split_once('-')?;
    Some((minutes_of(from)?, minutes_of(until)?))
}

/// `mon-fri,sun` or `every day`.
pub fn read_days(text: &str) -> Option<u8> {
    let text = text.trim().to_lowercase();
    if matches!(text.as_str(), "all" | "every" | "every day" | "daily") {
        return Some(EVERY_DAY);
    }
    let day = |name: &str| {
        let name = name.trim();
        DAYS.iter().position(|day| name.len() >= 2 && day.to_lowercase().starts_with(name))
    };
    let mut days = 0;
    for part in text.split(',') {
        let (from, until) = part.split_once('-').unwrap_or((part, part));
        let (mut at, until) = (day(from)?, day(until)?);
        days |= 1 << at;
        // Also over the weekend: fri-mon.
        while at != until {
            at = (at + 1) % 7;
            days |= 1 << at;
        }
    }
    Some(days)
}

/// `every day`, or `Mon, Tue, Fri`.
pub fn days_text(days: u8) -> String {
    if days & EVERY_DAY == EVERY_DAY {
        return "every day".into();
    }
    let chosen = DAYS.iter().enumerate().filter(|(i, _)| days >> i & 1 == 1).map(|(_, day)| &day[..3]);
    chosen.collect::<Vec<_>>().join(", ")
}

/// `opening.json`, for the next one who looks after the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Noted {
    hours: Option<Hours>,
    /// When the last opening began that needs nothing any more.
    settled: i64,
    /// The server was public when it was last seen running, or should have been.
    public: bool,
    /// It was opened and has to become public again: the tries that are left.
    publish: Option<u32>,
}

/// What the one who looks after the server sees.
pub struct Look<'a> {
    pub settings: &'a Settings,
    pub state: State,
    /// It is public.
    pub public: bool,
    /// It has crashed, and is started again anyway.
    pub cared_for: bool,
    /// Nobody has stopped it since the last start.
    pub started: bool,
    /// This PC is connected to a network.
    pub network: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wanted {
    Nothing,
    Open,
    /// It runs, and was public the last time.
    Publish,
}

/// Opens the server on time.
#[derive(Default)]
pub struct Opener {
    noted: Option<Noted>,
    failed: u32,
    again: Option<Instant>,
    publish_again: Option<Instant>,
    /// Since when it could open, if there were a network.
    offline: Option<Instant>,
    alarm: Option<(i64, Option<WakeTimer>)>,
}

impl Opener {
    fn file(data_dir: &Path) -> PathBuf {
        data_dir.join("opening.json")
    }

    pub fn look(&mut self, data_dir: &Path, seen: &Look, clock: Clock, now: Instant) -> Wanted {
        let mut noted = match &self.noted {
            Some(noted) => noted.clone(),
            None => fsutil::load_json(&Self::file(data_dir)),
        };
        let wanted = self.decide(&mut noted, seen, clock, now);
        self.note(data_dir, noted);
        wanted
    }

    fn note(&mut self, data_dir: &Path, noted: Noted) {
        let before = self.noted.replace(noted);
        let (now, new) = (self.noted.as_ref(), before != self.noted);
        // Most servers have no opening hours and need no such file.
        if new && (before.is_some() || now != Some(&Noted::default())) {
            if let Some(text) = now.and_then(|noted| serde_json::to_string_pretty(noted).ok()) {
                let _ = fsutil::write_whole(&Self::file(data_dir), &text);
            }
        }
    }

    fn decide(&mut self, noted: &mut Noted, seen: &Look, clock: Clock, now: Instant) -> Wanted {
        let hours = Hours::of(seen.settings);
        self.set_alarm(hours.filter(|_| seen.settings.wake_pc).and_then(|hours| hours.next(clock)));
        let last = hours.and_then(|hours| hours.last(clock)).map_or(0, |span| span.from);
        if noted.hours != hours {
            // Whoever chooses 18:00 at 19:00 does not mean "now".
            (noted.hours, noted.settled) = (hours, last);
        }
        if seen.state != State::Stopped {
            noted.settled = last;
            (self.failed, self.again) = (0, None);
            if seen.state != State::Running {
                return Wanted::Nothing;
            }
            match &mut noted.publish {
                // If the router does not answer this evening, it may the next.
                Some(left) if !seen.public => {
                    if *left == 0 || self.publish_again.is_some_and(|again| now < again) {
                        return Wanted::Nothing;
                    }
                    *left -= 1;
                    self.publish_again = Some(now + PAUSE);
                    return Wanted::Publish;
                }
                _ => (noted.public, noted.publish) = (seen.public, None),
            }
            self.publish_again = None;
            return Wanted::Nothing;
        }
        if !seen.started {
            // Somebody has stopped it.
            (noted.publish, self.publish_again) = (None, None);
        }
        let open = hours.is_some_and(|hours| hours.now(clock).is_some());
        let waits = self.again.is_some_and(|again| now < again);
        if !open || last <= noted.settled || seen.cared_for || waits {
            self.offline = None;
            return Wanted::Nothing;
        }
        if !seen.network && now.saturating_duration_since(*self.offline.get_or_insert(now)) < NETWORK {
            return Wanted::Nothing;
        }
        Wanted::Open
    }

    /// How [`Wanted::Open`] went. After a few tries it is left alone until the
    /// next opening.
    pub fn opened(&mut self, data_dir: &Path, worked: bool, clock: Clock, now: Instant) {
        let mut noted = self.noted.clone().unwrap_or_default();
        self.failed += 1;
        if worked || self.failed >= TRIES {
            noted.settled = noted.hours.and_then(|hours| hours.last(clock)).map_or(0, |span| span.from);
            noted.publish = (worked && noted.public).then_some(TRIES);
            (self.failed, self.again) = (0, None);
        } else {
            self.again = Some(now + PAUSE);
        }
        self.note(data_dir, noted);
    }

    /// The server was public when it was last seen running.
    pub fn was_public(&self) -> bool {
        self.noted.as_ref().is_some_and(|noted| noted.public)
    }

    /// It was started from the phone, where nobody can press "Go public": it
    /// becomes public again if it was.
    pub fn started_from_afar(&mut self, data_dir: &Path) {
        let mut noted = self.noted.clone().unwrap_or_default();
        noted.publish = noted.public.then_some(TRIES);
        self.publish_again = None;
        self.note(data_dir, noted);
    }

    /// True if nothing more is tried for this opening.
    pub fn has_given_up(&self) -> bool {
        self.again.is_none()
    }

    /// Going public needs the host: trying again leads nowhere.
    pub fn needs_the_host(&mut self, data_dir: &Path) {
        let mut noted = self.noted.clone().unwrap_or_default();
        noted.publish = noted.publish.map(|_| 0);
        self.note(data_dir, noted);
    }

    /// [`Wanted::Publish`] comes once more.
    pub fn goes_on_trying(&self) -> bool {
        self.noted.as_ref().and_then(|noted| noted.publish).is_some_and(|left| left > 0)
    }

    /// The PC may sleep while the server is closed.
    fn set_alarm(&mut self, next: Option<Span>) {
        let time = next.map(|span| span.from);
        if self.alarm.as_ref().map(|(at, _)| *at) != time {
            self.alarm = time.map(|at| (at, WakeTimer::at(at)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * 60;
    /// Tuesday, 2026-12-22, 00:00 UTC.
    const TUESDAY: i64 = 20_809 * DAY;

    fn at(hours: i64) -> Clock {
        Clock { time: TUESDAY + hours * HOUR, offset: |_| 0 }
    }

    fn evenings(days: &str) -> Settings {
        let (opens_at, closes_at) = read_times("18:00-01:30").unwrap();
        let open_days = read_days(days).unwrap();
        Settings { opening_hours: true, opens_at, closes_at, open_days, ..Settings::default() }
    }

    #[test]
    fn times_and_days_as_people_write_them() {
        assert_eq!(read_times("18-24:00"), Some((18 * 60, 0)));
        assert_eq!(read_times(" 9:05 - 23:30 "), Some((9 * 60 + 5, 23 * 60 + 30)));
        for wrong in ["18", "18:60-20", "25-26", "24:01-3", "a-b", "", "-", "-1-5", "70000-1"] {
            assert_eq!(read_times(wrong), None, "{wrong}");
        }
        assert_eq!(read_days("mon"), Some(1));
        assert_eq!(read_days("Mon-Fri"), Some(0b001_1111));
        assert_eq!(read_days("fri-mon, wednesday"), Some(0b111_0101));
        assert_eq!(read_days("every day"), Some(EVERY_DAY));
        for wrong in ["", "t", "someday", "mon-", "mon fri", ","] {
            assert_eq!(read_days(wrong), None, "{wrong}");
        }
        assert_eq!(days_text(0b111_0101), "Mon, Wed, Fri, Sat, Sun");
        assert_eq!(days_text(EVERY_DAY), "every day");
        assert_eq!((time_text(18 * 60 + 5).as_str(), time_text(0).as_str()), ("18:05", "00:00"));
    }

    #[test]
    fn past_midnight_it_is_still_the_evening_before() {
        let hours = Hours::of(&evenings("tue,fri")).unwrap();
        assert!(hours.now(at(17)).is_none());
        assert!(hours.now(at(18)).is_some() && hours.now(at(25)).is_some());
        assert!(hours.now(at(26)).is_none(), "Wednesday, 02:00");
        assert!(hours.now(at(42)).is_none(), "Wednesday evening");
        assert_eq!(hours.next(at(26)).unwrap().from, TUESDAY + (3 * 24 + 18) * HOUR, "Friday");
        assert_eq!(hours.last(at(17)).unwrap().from, TUESDAY + (18 - 4 * 24) * HOUR, "last Friday");
        // In Riyadh 18:00 is three hours earlier.
        let riyadh = Clock { offset: |_| 3 * HOUR, ..at(15) };
        assert!(hours.now(riyadh).is_some() && hours.now(at(15)).is_none());

        // The same time twice: a whole day.
        let day = Settings { opens_at: 600, closes_at: 600, open_days: 0b10, ..evenings("mon") };
        let hours = Hours::of(&day).unwrap();
        assert!(hours.now(at(10)).is_some() && hours.now(at(33)).is_some() && hours.now(at(34)).is_none());
        let always = Hours::of(&Settings { open_days: EVERY_DAY, ..day }).unwrap();
        assert!((0..200).all(|hour| always.now(at(hour)).is_some()));
        assert!((0..200).all(|hour| !always.are_over(1, at(hour))), "it never closes");
        assert!(Hours::of(&Settings::default()).is_none());
    }

    #[test]
    fn says_what_comes_next() {
        let s = evenings("tue,fri");
        let say = |hour, runs| outlook(&s, runs, at(hour)).unwrap();
        assert_eq!(say(12, false), "Closed. Opens by itself today at 18:00.");
        assert_eq!(say(12, true), "Outside the opening hours, which begin again today at 18:00.");
        assert_eq!(say(20, true), "Open. Closes tomorrow at 01:30, once nobody is playing.");
        assert_eq!(say(25, true), "Open. Closes today at 01:30, once nobody is playing.");
        assert_eq!(say(20, false), "Closed. Opens by itself on Friday at 18:00.", "stopped by hand");
        assert_eq!(opens(&s, at(3 * 24 - 1)).unwrap(), "tomorrow at 18:00");
        assert_eq!(outlook(&Settings::default(), false, at(1)), None);
    }

    #[test]
    fn closes_what_was_there_before_the_end() {
        let hours = Hours::of(&evenings("tue")).unwrap();
        let came_up = |hour: i64| (TUESDAY + hour * HOUR) as u64;
        assert!(!hours.are_over(came_up(18), at(25)));
        assert!(hours.are_over(came_up(18), at(26)));
        assert!(hours.are_over(came_up(12), at(26)), "started by hand before it opened");
        assert!(!hours.are_over(came_up(26), at(30)), "started by hand after it closed");
        assert!(hours.are_over(came_up(26), at(26 + 7 * 24)), "until the next time");
        assert!(!hours.are_over(u64::MAX, at(26)), "nobody knows since when it runs");
    }

    #[test]
    fn a_restart_of_windows_outside_the_hours_opens_nothing() {
        let s = evenings("tue");
        let came_up = |hour: i64| Some((TUESDAY + hour * HOUR) as u64);
        assert_eq!(stays_closed(&s, None, at(12)).as_deref(), Some("today at 18:00"));
        assert_eq!(stays_closed(&s, None, at(19)), None);
        assert_eq!(stays_closed(&s, came_up(20), at(30)).as_deref(), Some("on Tuesday at 18:00"));
        assert_eq!(stays_closed(&s, came_up(28), at(30)), None, "somebody wanted it then");
        assert_eq!(stays_closed(&Settings::default(), None, at(12)), None);
    }

    struct Trial {
        data: tempfile::TempDir,
        opener: Opener,
        start: Instant,
        offset: Offset,
    }

    impl Trial {
        fn new() -> Trial {
            Trial {
                data: tempfile::tempdir().unwrap(),
                opener: Opener::default(),
                start: Instant::now(),
                offset: |_| 0,
            }
        }

        fn look(&mut self, s: &Settings, state: State, public: bool, minute: i64) -> Wanted {
            let clock = Clock { time: TUESDAY + minute * 60, offset: self.offset };
            let started = state != State::Stopped;
            let seen = Look { settings: s, state, public, cared_for: false, started, network: true };
            let now = self.start + Duration::from_secs(minute as u64 * 60);
            self.opener.look(self.data.path(), &seen, clock, now)
        }

        fn opened(&mut self, worked: bool, minute: i64) {
            let clock = Clock { time: TUESDAY + minute * 60, offset: self.offset };
            let now = self.start + Duration::from_secs(minute as u64 * 60);
            self.opener.opened(self.data.path(), worked, clock, now);
        }
    }

    #[test]
    fn opens_once_and_leaves_the_last_word_to_the_host() {
        use State::*;
        use Wanted::*;
        let s = Settings { wake_pc: false, ..evenings("every day") };
        let mut t = Trial::new();
        // Chosen at 19:00: that evening is over for it.
        assert_eq!(t.look(&s, Stopped, false, 19 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, (24 + 17) * 60 + 59), Nothing);
        assert_eq!(t.look(&s, Stopped, false, (24 + 18) * 60), Open);
        t.opened(true, (24 + 18) * 60);
        assert_eq!(t.look(&s, Starting, false, (24 + 18) * 60 + 1), Nothing);
        assert_eq!(t.look(&s, Running, false, (24 + 18) * 60 + 2), Nothing, "it was never public");
        // Stopped by hand at 20:00.
        assert_eq!(t.look(&s, Stopped, false, (24 + 20) * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, (48 + 18) * 60), Open);

        // The PC slept, or was off, until 21:00. Another one looks after it now.
        t.opener = Opener::default();
        assert_eq!(t.look(&s, Stopped, false, (48 + 21) * 60), Open);
        // Other hours are another beginning.
        let later = Settings { opens_at: 19 * 60, ..s.clone() };
        assert_eq!(t.look(&later, Stopped, false, (48 + 21) * 60 + 1), Nothing);
        assert_eq!(t.look(&Settings::default(), Stopped, false, (72 + 21) * 60), Nothing);
    }

    /// Two hours ahead of UTC until Wednesday, 01:00 UTC; from then on one.
    fn end_of_summer(time: i64) -> i64 {
        if time < TUESDAY + 25 * HOUR {
            2 * HOUR
        } else {
            HOUR
        }
    }

    #[test]
    fn the_end_of_summer_time_moves_no_other_day() {
        let clock = |hours: i64| Clock { offset: end_of_summer, ..at(hours) };
        let s = evenings("every day");
        let hours = Hours::of(&s).unwrap();
        // From Tuesday evening, the next opening is 25 hours after this one.
        assert_eq!(hours.last(clock(17)).unwrap().from, TUESDAY + 16 * HOUR);
        assert_eq!(hours.next(clock(17)).unwrap().from, TUESDAY + 41 * HOUR);
        assert_eq!(opens(&s, clock(17)).unwrap(), "tomorrow at 18:00");
        // The same evening, seen from after the change.
        let late = Settings { closes_at: 5 * 60, ..s.clone() };
        let hours = Hours::of(&late).unwrap();
        let evening = Span { from: TUESDAY + 16 * HOUR, until: TUESDAY + 28 * HOUR };
        assert_eq!((hours.now(clock(17)), hours.now(clock(26))), (Some(evening), Some(evening)));
        assert_eq!(hours.now(clock(28)), None);

        // Stopped by hand at 23:00: it stays closed when the clock goes back.
        let mut t = Trial { offset: end_of_summer, ..Trial::new() };
        let late = Settings { wake_pc: false, ..late };
        assert_eq!(t.look(&late, State::Running, false, 20 * 60), Wanted::Nothing);
        for hour in [21, 24, 25, 26, 27] {
            assert_eq!(t.look(&late, State::Stopped, false, hour * 60), Wanted::Nothing, "{hour}");
        }
        assert_eq!(t.look(&late, State::Stopped, false, 41 * 60), Wanted::Open);
    }

    #[test]
    fn a_server_that_was_public_is_public_again() {
        use State::*;
        use Wanted::*;
        let s = Settings { wake_pc: false, ..evenings("every day") };
        let mut t = Trial::new();
        assert_eq!(t.look(&s, Running, true, 20 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 26 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 42 * 60), Open);
        t.opened(true, 42 * 60);
        assert_eq!(t.look(&s, Starting, false, 42 * 60 + 1), Nothing);
        t.opener = Opener::default(); // a window was opened meanwhile
        assert_eq!(t.look(&s, Running, false, 42 * 60 + 2), Publish);
        assert_eq!(t.look(&s, Running, true, 42 * 60 + 3), Nothing, "once");

        // At home only the next time.
        assert_eq!(t.look(&s, Running, false, 43 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 66 * 60), Open);
        t.opened(true, 66 * 60);
        assert_eq!(t.look(&s, Running, false, 66 * 60 + 2), Nothing);
    }

    #[test]
    fn started_from_the_phone_it_is_as_public_as_before() {
        use State::*;
        use Wanted::*;
        let s = Settings::default(); // no opening hours
        let mut t = Trial::new();
        t.look(&s, Running, false, 0);
        t.opener.started_from_afar(t.data.path());
        assert!(!t.opener.was_public());
        assert_eq!(t.look(&s, Running, false, 1), Nothing, "it never was");

        t.look(&s, Running, true, 2);
        assert_eq!(t.look(&s, Stopped, false, 3), Nothing);
        assert!(t.opener.was_public());
        t.opener.started_from_afar(t.data.path());
        assert_eq!(t.look(&s, Starting, false, 4), Nothing);
        assert_eq!(t.look(&s, Running, false, 5), Publish);
        assert_eq!(t.look(&s, Running, true, 6), Nothing);
        // Started at the PC, for home only: that counts from then on.
        t.look(&s, Stopped, false, 7);
        t.look(&s, Running, false, 8);
        assert!(!t.opener.was_public());
    }

    #[test]
    fn a_router_that_does_not_answer_changes_nothing_for_the_next_evening() {
        use State::*;
        use Wanted::*;
        let s = Settings { wake_pc: false, ..evenings("every day") };
        let mut t = Trial::new();
        t.look(&s, Running, true, 20 * 60);
        assert_eq!(t.look(&s, Stopped, false, 42 * 60), Open);
        t.opened(true, 42 * 60);
        for minute in [1, 6, 11] {
            assert_eq!(t.look(&s, Running, false, 42 * 60 + minute), Publish, "{minute}");
            assert_eq!(t.opener.goes_on_trying(), minute < 11);
            assert_eq!(t.look(&s, Running, false, 42 * 60 + minute + 4), Nothing);
        }
        assert_eq!(t.look(&s, Running, false, 43 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 50 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 66 * 60), Open);
        t.opened(true, 66 * 60);
        assert_eq!(t.look(&s, Running, false, 66 * 60 + 1), Publish);
        t.opener.needs_the_host(t.data.path());
        assert_eq!(t.look(&s, Running, false, 66 * 60 + 9), Nothing, "it has something to ask");
        // The host answers, and later stops it and starts it for the home only.
        assert_eq!(t.look(&s, Running, true, 67 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 68 * 60), Nothing);
        assert_eq!(t.look(&s, Running, false, 69 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 90 * 60), Open);
        t.opened(true, 90 * 60);
        assert_eq!(t.look(&s, Running, false, 90 * 60 + 1), Nothing);
    }

    #[test]
    fn tries_a_few_times() {
        use State::*;
        use Wanted::*;
        let s = Settings { wake_pc: false, ..evenings("every day") };
        let mut t = Trial::new();
        t.look(&s, Stopped, false, 12 * 60);
        for minute in [0, 5, 10] {
            assert_eq!(t.look(&s, Stopped, false, 18 * 60 + minute), Open, "{minute}");
            t.opened(false, 18 * 60 + minute);
            assert_eq!(t.look(&s, Stopped, false, 18 * 60 + minute + 4), Nothing);
        }
        assert!(t.opener.has_given_up());
        assert_eq!(t.look(&s, Stopped, false, 20 * 60), Nothing);
        assert_eq!(t.look(&s, Stopped, false, 42 * 60), Open, "the next evening");
    }

    #[test]
    fn a_crashed_server_is_left_to_the_watchdog() {
        let s = Settings { wake_pc: false, ..evenings("every day") };
        let mut t = Trial::new();
        t.look(&s, State::Stopped, false, 12 * 60);
        let clock = Clock { time: TUESDAY + 18 * HOUR, offset: |_| 0 };
        let seen = Look {
            settings: &s,
            state: State::Stopped,
            public: false,
            cared_for: true,
            started: true,
            network: false,
        };
        let mut look = |seen: &Look, seconds| {
            t.opener.look(t.data.path(), seen, clock, t.start + Duration::from_secs(seconds))
        };
        assert_eq!(look(&seen, 0), Wanted::Nothing);
        // It has given up on that one. The PC has just woken up.
        let seen = Look { cared_for: false, ..seen };
        assert_eq!(look(&seen, 300), Wanted::Nothing);
        assert_eq!(look(&seen, 310), Wanted::Nothing);
        assert_eq!(look(&Look { network: true, ..seen }, 312), Wanted::Open);
        assert_eq!(look(&seen, 421), Wanted::Open, "it may have none");
    }

    #[test]
    fn nobody_else_gets_a_file() {
        let mut t = Trial::new();
        t.look(&Settings::default(), State::Running, false, 1);
        t.look(&Settings::default(), State::Stopped, false, 2);
        assert!(!Opener::file(t.data.path()).exists());
    }
}

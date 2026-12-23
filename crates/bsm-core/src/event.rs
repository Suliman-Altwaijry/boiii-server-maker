//! Event hours: on the chosen days and between two times, everybody who plays
//! gets something extra, such as double points. The running server is told
//! when an event begins and ends, so nobody is dropped for it; the scripts it
//! takes are there from the start.

use crate::hours::{Clock, Hours};
use crate::settings::Settings;
use crate::visits;
use std::time::Duration;

/// What an event can give.
struct Gift {
    name: &'static str,
    chosen: fn(&Settings) -> bool,
    /// Whether a server with these settings gives it.
    given: fn(&Settings) -> bool,
    give: fn(&mut Settings),
}

const GIFTS: [Gift; 3] = [
    Gift {
        name: "double points",
        chosen: |s| s.event_points,
        given: |s| s.double_points,
        give: |s| s.double_points = true,
    },
    Gift {
        name: "a mystery box for 10 points",
        chosen: |s| s.event_box,
        given: |s| s.rules.box_cheap,
        give: |s| s.rules.box_cheap = true,
    },
    Gift {
        name: "no perk limit",
        chosen: |s| s.event_perks,
        given: |s| s.rules.no_perk_limit,
        give: |s| s.rules.no_perk_limit = true,
    },
];

fn chosen(s: &Settings) -> impl Iterator<Item = &'static Gift> + '_ {
    GIFTS.iter().filter(|gift| (gift.chosen)(s))
}

/// `double points and no perk limit`
pub fn gifts(s: &Settings) -> String {
    visits::names(&chosen(s).map(|gift| gift.name.to_string()).collect::<Vec<_>>())
}

fn hours(s: &Settings) -> Option<Hours> {
    Hours::new(s.event_from, s.event_until, s.event_days).filter(|_| s.event && chosen(s).next().is_some())
}

pub fn is_on(s: &Settings, clock: Clock) -> bool {
    ends(s, clock).is_some()
}

/// When the event that is on now ends, in seconds since 1970.
pub fn ends(s: &Settings, clock: Clock) -> Option<i64> {
    hours(s)?.now(clock).map(|span| span.until)
}

/// When the next one begins.
pub fn begins(s: &Settings, clock: Clock) -> Option<i64> {
    hours(s)?.next(clock).map(|span| span.from)
}

/// The settings with everything that the event gives, if there is one: what
/// the server has to be ready for.
pub(crate) fn at_its_height(s: &Settings) -> Settings {
    let mut s = s.clone();
    if hours(&s).is_some() {
        let event = format!("Event: {}!", gifts(&s));
        s.rules.welcome = format!("{event} {}", s.rules.welcome).trim().to_string();
        for gift in GIFTS.iter().filter(|gift| (gift.chosen)(&s)).collect::<Vec<_>>() {
            (gift.give)(&mut s);
        }
        s.rules.sanitize();
    }
    s
}

/// The settings as the server plays with them at this time.
pub(crate) fn as_played(s: &Settings, clock: Clock) -> Settings {
    if is_on(s, clock) {
        at_its_height(s)
    } else {
        s.clone()
    }
}

/// What a server that plays with `runs` does not give of it.
pub(crate) fn missing(s: &Settings, runs: &Settings) -> Vec<&'static str> {
    chosen(s).filter(|gift| !(gift.given)(runs)).map(|gift| gift.name).collect()
}

/// `for the next 2 hours`: the players may live where it is another time.
pub(crate) fn time_left(ends: i64, clock: Clock) -> String {
    let minutes = Duration::from_secs(u64::try_from(ends - clock.time).unwrap_or(0)).as_secs().div_ceil(60);
    match (minutes, minutes.div_ceil(60)) {
        (..=90, _) => format!("for the next {} minutes", minutes.max(2)),
        (_, hours) => format!("for the next {hours} hours"),
    }
}

/// For the Automation page and the command line. None if there is no event.
pub fn outlook(s: &Settings, clock: Clock) -> Option<String> {
    let hours = hours(s)?;
    Some(match hours.now(clock) {
        Some(now) => format!("On now: {}. It ends {}.", gifts(s), clock.words(now.until)),
        None => format!("Begins {}: {}.", clock.words(hours.next(clock)?.from), gifts(s)),
    })
}

/// For the message in Discord.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub gifts: String,
    pub on: bool,
    /// When it ends, or else when it begins; in seconds since 1970.
    pub time: i64,
}

pub fn shown(s: &Settings, clock: Clock) -> Option<Shown> {
    let ends = ends(s, clock);
    let time = ends.or_else(|| begins(s, clock))?;
    Some(Shown { gifts: gifts(s), on: ends.is_some(), time })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Friday, 5 January 2024, so many hours after midnight.
    fn friday(hours: i64) -> Clock {
        Clock { time: 1_704_412_800 + hours * 3600, offset: |_| 0 }
    }

    fn weekend() -> Settings {
        Settings { event: true, event_box: true, ..Settings::default() }
    }

    #[test]
    fn it_begins_and_ends_by_the_clock() {
        let s = weekend();
        assert_eq!((s.event_from, s.event_until, s.event_days), (18 * 60, 0, 0b111_0000), "Friday to Sunday");
        let on: Vec<i64> = (-24..96).filter(|hour| is_on(&s, friday(*hour))).collect();
        assert_eq!(on, [18, 19, 20, 21, 22, 23, 42, 43, 44, 45, 46, 47, 66, 67, 68, 69, 70, 71]);

        let gifts = "double points and a mystery box for 10 points";
        assert_eq!(outlook(&s, friday(20)).unwrap(), format!("On now: {gifts}. It ends tomorrow at 00:00."));
        assert_eq!(outlook(&s, friday(12)).unwrap(), format!("Begins today at 18:00: {gifts}."));
        assert_eq!(outlook(&s, friday(80)).unwrap(), format!("Begins on Friday at 18:00: {gifts}."));
        let (now, before) = (shown(&s, friday(20)).unwrap(), shown(&s, friday(12)).unwrap());
        assert_eq!((now.on, now.time), (true, friday(24).time));
        assert_eq!((before.on, before.time), (false, friday(18).time));

        assert_eq!(time_left(friday(24).time, friday(20)), "for the next 4 hours");
        assert_eq!(time_left(friday(21).time, friday(20)), "for the next 60 minutes");
        assert_eq!(time_left(friday(20).time, friday(20)), "for the next 2 minutes");
    }

    #[test]
    fn nothing_happens_without_a_day_or_a_gift() {
        for none in [
            Settings { event: false, ..weekend() },
            Settings { event_days: 0, ..weekend() },
            Settings { event_points: false, event_box: false, ..weekend() },
        ] {
            assert!(outlook(&none, friday(20)).is_none() && shown(&none, friday(20)).is_none());
            assert_eq!(as_played(&none, friday(20)), none);
            assert_eq!(at_its_height(&none), none);
        }
    }

    #[test]
    fn everybody_gets_what_was_chosen_and_nothing_else() {
        let mut s = weekend();
        s.rules.welcome = "Have fun".into();
        assert_eq!(as_played(&s, friday(12)), s);
        let on = as_played(&s, friday(20));
        assert!(on.double_points && on.rules.box_cheap && !on.rules.no_perk_limit);
        assert_eq!(on.rules.welcome, "Event: double points and a mystery box for 10 points! Have fun");
        assert_eq!(missing(&s, &on), Vec::<&str>::new());
        assert_eq!(
            missing(&s, &Settings { double_points: true, ..s.clone() }),
            ["a mystery box for 10 points"]
        );

        // Whatever it gives, both scripts are there before it begins.
        let bare = Settings { scoreboard: false, autosave: false, menu: false, ..weekend() };
        use crate::left_out::Part;
        assert!(Part::Menu.wanted(&bare) && Part::Rules.wanted(&bare));
        let without = Settings { event: false, ..bare };
        assert!(!Part::Menu.wanted(&without) && !Part::Rules.wanted(&without));
    }
}

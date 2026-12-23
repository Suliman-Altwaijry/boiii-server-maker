//! A preset for each day of the week. The game changes when the server starts
//! by itself anyway: at the daily restart, and when it opens.
//!
//! Whoever starts it by hand plays what the Host page shows, until the next of
//! these moments.

use crate::autopilot;
use crate::error::{Error, Result};
use crate::hours::{self, Clock, Hours, DAYS};
use crate::server::{self, Env};
use crate::settings::Settings;

/// The names of presets, Monday first. Empty: the game stays as it is.
pub type Week = [String; 7];

/// What is played from that day on, and the preset it comes from. None if that
/// is what is played already.
fn game_of(s: &Settings, day: usize) -> Option<(&str, Settings)> {
    let (name, preset) = s.presets.get_key_value(&s.week[day])?;
    let mut settings = s.clone();
    settings.apply_preset(preset);
    if settings == *s {
        return None;
    }
    // That would be a game on another map.
    settings.continue_save.clear();
    Some((name, settings))
}

/// The day of the daily restart that was due last. Players may have made it
/// later, also past midnight.
fn day_of_restart(s: &Settings, clock: Clock) -> usize {
    clock.weekday(autopilot::last_time_at(s.restart_hour, clock.time, (clock.offset)(clock.time)))
}

/// True if the daily restart brings another game.
pub fn restart_changes_the_game(s: &Settings, clock: Clock) -> bool {
    game_of(s, day_of_restart(s, clock)).is_some()
}

/// The settings for the daily restart.
pub fn at_restart(env: &Env, clock: Clock, log: &dyn Fn(&str)) -> Settings {
    turn_to(env, day_of_restart(&env.settings, clock), log)
}

/// The settings for the opening that has just begun.
pub fn at_opening(env: &Env, clock: Clock, log: &dyn Fn(&str)) -> Settings {
    match Hours::of(&env.settings).and_then(|hours| hours.now(clock)) {
        Some(open) => turn_to(env, clock.weekday(open.from), log),
        None => env.settings.clone(),
    }
}

/// Saves the game of that day as the one that is played from now on. One that
/// cannot be played changes nothing: a server with yesterday's game is better
/// than none.
fn turn_to(env: &Env, day: usize, log: &dyn Fn(&str)) -> Settings {
    let Some((name, settings)) = game_of(&env.settings, day) else { return env.settings.clone() };
    let next = Env { settings, ..env.clone() };
    match server::is_playable(&next).and_then(|()| next.settings.save(&next.data_dir)) {
        Ok(()) => {
            log(&format!("--- {}: \"{name}\" is played from now on ---", DAYS[day]));
            next.settings
        }
        Err(e) => {
            log(&format!("ERROR: The preset for {}, \"{name}\", was left out. {e}", DAYS[day]));
            env.settings.clone()
        }
    }
}

/// When the game can change on that day, by the number of the day.
fn moments(s: &Settings, day: i64, clock: Clock) -> impl Iterator<Item = i64> {
    let hours = Hours::of(s);
    let restart = clock.at(day, i64::from(s.restart_hour) * 60);
    // A closed server is not restarted.
    let runs = hours.is_none_or(|hours| hours.now(Clock { time: restart, ..clock }).is_some());
    let restart = (s.daily_restart && runs).then_some(restart);
    let opening = hours.and_then(|hours| hours.span(day, clock)).map(|span| span.from);
    restart.into_iter().chain(opening)
}

/// `"Gun game night" on Friday at 05:00`: what changes next.
pub fn outlook(s: &Settings, clock: Clock) -> Option<String> {
    let today = clock.day_of(clock.time);
    let coming = (0..=7).flat_map(|on| moments(s, today + on, clock));
    let coming = coming.filter(|time| *time > clock.time).map(|time| (time, &s.week[clock.weekday(time)]));
    let (time, name) = coming.filter(|(_, name)| !name.is_empty()).min()?;
    Some(format!("\"{name}\" {}", clock.words(time)))
}

/// Why a preset that was chosen is never played.
pub fn without_effect(s: &Settings, clock: Clock) -> Option<String> {
    let today = clock.day_of(clock.time);
    let mut idle = 0;
    for day in today..today + 7 {
        let weekday = hours::weekday(day);
        if !s.week[weekday].is_empty() && moments(s, day, clock).next().is_none() {
            idle |= 1 << weekday;
        }
    }
    if idle == 0 {
        return None;
    }
    if !s.daily_restart && !hours::are_kept(s) {
        return Some("Nothing changes yet: switch on the daily restart or the opening hours.".into());
    }
    let days = hours::days_text(idle);
    Some(format!("Nothing changes on these days, because the server does not open then: {days}."))
}

/// `Fri=Gun game night | Sat, Sun=Hard`, or nothing.
pub fn text(week: &Week) -> String {
    let mut parts: Vec<(&str, u8)> = Vec::new();
    for (day, name) in week.iter().enumerate().filter(|(_, name)| !name.is_empty()) {
        match parts.iter_mut().find(|(other, _)| other == name) {
            Some((_, days)) => *days |= 1 << day,
            None => parts.push((name, 1 << day)),
        }
    }
    let parts = parts.iter().map(|(name, days)| format!("{}={name}", hours::days_text(*days)));
    parts.collect::<Vec<_>>().join(" | ")
}

/// The other way round. Days that are not named keep the game as it is.
pub fn read(text: &str, s: &Settings) -> Result<Week> {
    let mut week = Week::default();
    for part in text.split('|') {
        let (days, name) = part
            .split_once('=')
            .and_then(|(days, name)| Some((hours::read_days(days)?, name.trim())))
            .ok_or_else(|| {
                Error::other("week needs days and presets, such as \"fri=Gun game | sat,sun=Hard\".")
            })?;
        let known = s.presets.keys().find(|known| known.to_lowercase() == name.to_lowercase());
        let known =
            known.ok_or_else(|| Error::Other(format!("There is no preset \"{name}\". See: bsm preset")))?;
        for (day, chosen) in week.iter_mut().enumerate() {
            if days >> day & 1 == 1 {
                chosen.clone_from(known);
            }
        }
    }
    Ok(week)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Preset;
    use std::cell::RefCell;

    const HOUR: i64 = 60 * 60;
    /// Monday, 2026-12-21, 00:00 UTC.
    const MONDAY: i64 = 20_808 * 24 * HOUR;

    fn at(hours: i64) -> Clock {
        Clock { time: MONDAY + hours * HOUR, offset: |_| 0 }
    }

    /// Two presets, and the first of them on Friday.
    fn friday() -> Settings {
        let mut s = Settings::default();
        let hard = Preset { map: "zm_castle".into(), ..Preset::default() };
        let gun = Preset { map: "zm_factory".into(), start_points: 5000, ..Preset::default() };
        s.presets.extend([("Hard".to_string(), hard), ("Gun game".to_string(), gun)]);
        s.week[4] = "Gun game".into();
        s
    }

    #[test]
    fn every_way_to_write_a_week() {
        let mut s = friday();
        assert_eq!(text(&s.week), "Fri=Gun game");
        assert_eq!(text(&Week::default()), "");
        s.week = read("fri = gun GAME|sat-mon=Hard", &s).unwrap();
        assert_eq!(s.week, ["Hard", "", "", "", "Gun game", "Hard", "Hard"].map(String::from));
        assert_eq!(text(&s.week), "Mon, Sat, Sun=Hard | Fri=Gun game");
        assert_eq!(read(&text(&s.week), &s).unwrap(), s.week);
        assert_eq!(text(&read("every day=hard", &s).unwrap()), "every day=Hard");
        for wrong in ["", "fri", "someday=Hard", "fri=Soft", "fri=Hard|"] {
            assert!(read(wrong, &s).is_err(), "{wrong}");
        }
        // A preset that is deleted leaves the week as well.
        s.presets.remove("Hard");
        s.sanitize();
        assert_eq!(text(&s.week), "Fri=Gun game");
    }

    #[test]
    fn says_what_comes_next_and_what_never_comes() {
        let mut s = friday();
        assert_eq!(outlook(&s, at(0)), None);
        assert!(without_effect(&s, at(0)).unwrap().contains("switch on the daily restart"));
        s.daily_restart = true;
        assert_eq!(without_effect(&s, at(0)), None);
        assert_eq!(outlook(&s, at(0)).unwrap(), "\"Gun game\" on Friday at 05:00");
        assert_eq!(outlook(&s, at(4 * 24 + 4)).unwrap(), "\"Gun game\" today at 05:00");
        // Friday's has begun: the next one is in a week.
        assert_eq!(outlook(&s, at(4 * 24 + 5)).unwrap(), "\"Gun game\" next Friday at 05:00");

        // It is closed at five, so the opening is what counts.
        (s.opening_hours, s.opens_at, s.closes_at) = (true, 18 * 60, 23 * 60);
        assert_eq!(outlook(&s, at(0)).unwrap(), "\"Gun game\" on Friday at 18:00");
        s.week[0] = "Hard".into();
        s.open_days = hours::read_days("fri,sat").unwrap();
        assert_eq!(outlook(&s, at(0)).unwrap(), "\"Gun game\" on Friday at 18:00");
        assert!(without_effect(&s, at(0)).unwrap().ends_with("does not open then: Mon."));
        // Open around the clock, with a restart in the night.
        (s.opens_at, s.closes_at, s.open_days) = (18 * 60, 18 * 60, hours::EVERY_DAY);
        assert_eq!(outlook(&s, at(0)).unwrap(), "\"Hard\" today at 05:00");
        assert_eq!(outlook(&s, at(5)).unwrap(), "\"Hard\" today at 18:00");
        s.week = Week::default();
        assert_eq!((outlook(&s, at(0)), without_effect(&s, at(0))), (None, None));
    }

    #[test]
    fn the_game_changes_on_its_day_only() {
        let tmp = tempfile::tempdir().unwrap();
        let mut s = friday();
        (s.daily_restart, s.restart_hour, s.continue_save) = (true, 23, "save1".into());
        s.server_dir = Some(tmp.path().join("server"));
        let env = Env::new(s, tmp.path().join("data"), Vec::new());
        let told = RefCell::new(Vec::new());
        let log = |line: &str| told.borrow_mut().push(line.to_string());

        // Thursday's restart changes nothing.
        assert!(!restart_changes_the_game(&env.settings, at(4 * 24)));
        assert_eq!(at_restart(&env, at(4 * 24), &log), env.settings);
        assert!(told.borrow().is_empty());

        // Friday's does, also when the last player leaves on Saturday. This
        // PC has no such map: the server goes on with what it has.
        let late = at(5 * 24 + 1);
        assert!(restart_changes_the_game(&env.settings, late));
        assert_eq!(at_restart(&env, late, &log), env.settings);
        assert!(told.borrow()[0].starts_with("ERROR: The preset for Friday, \"Gun game\", was left out. "));
        assert!(!env.data_dir.exists(), "nothing was saved");
        // Outside the opening hours there is no opening.
        assert_eq!(at_opening(&env, late, &log), env.settings);

        let (name, next) = game_of(&env.settings, 4).unwrap();
        assert_eq!((name, next.map.as_str(), next.start_points), ("Gun game", "zm_factory", 5000));
        assert_eq!((next.continue_save.as_str(), &next.week), ("", &env.settings.week));
        assert_eq!(game_of(&next, 4), None, "it is played already");
    }
}

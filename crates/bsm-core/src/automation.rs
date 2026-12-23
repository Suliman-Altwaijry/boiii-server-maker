//! The Automation page for the command line: `bsm automation restart=5`.

use crate::error::{Error, Result};
use crate::settings::Settings;
use crate::{discord, hours, rules, week};
use std::ops::RangeInclusive;

/// Name, value and what it does. The address of a webhook is a secret, so
/// only its number is told.
pub fn values(s: &Settings) -> [(&'static str, String, &'static str); 16] {
    let on = |on: bool| if on { "on" } else { "off" }.to_string();
    let minutes = |n: u16| if n == 0 { on(false) } else { n.to_string() };
    let restart = if s.daily_restart { format!("{:02}:00", s.restart_hour) } else { on(false) };
    let times = format!("{}-{}", hours::time_text(s.opens_at), hours::time_text(s.closes_at));
    let event = format!("{}-{}", hours::time_text(s.event_from), hours::time_text(s.event_until));
    let gives = [(s.event_points, "points"), (s.event_box, "box"), (s.event_perks, "perks")];
    let gives: Vec<&str> = gives.into_iter().filter_map(|(on, name)| on.then_some(name)).collect();
    let messages: Vec<&str> = s.announcements.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let webhook = match s.discord_webhook.as_str() {
        "" => on(false),
        webhook => format!("webhook {}", discord::webhook_id(webhook)),
    };
    [
        ("restart", restart, "Restart every day at this hour, once nobody is playing"),
        (
            "week",
            if s.week.concat().is_empty() { on(false) } else { week::text(&s.week) },
            "A preset for each day, from the daily restart or the opening on",
        ),
        ("stop_when_empty", minutes(s.stop_when_empty), "Stop after so many minutes without players"),
        ("open", if s.opening_hours { times } else { on(false) }, "Open and close the server at these times"),
        ("open_days", hours::days_text(s.open_days), "The days on which it opens then"),
        ("wake_pc", on(s.wake_pc), "Wake this PC from sleep to open it"),
        ("tell_joins", on(s.tell_joins), "A notification on this PC when somebody joins"),
        ("server_first", on(s.server_first), "The server goes before other programs on this PC"),
        ("event", if s.event { event } else { on(false) }, "Between these times everybody gets more"),
        ("event_days", hours::days_text(s.event_days), "The days on which that begins"),
        ("event_gives", gives.join(","), "Double points, the box for 10 points, no perk limit"),
        ("message_every", minutes(s.announce_minutes), "Minutes between two messages in the game"),
        ("messages", messages.join(" | "), "They take turns; a | is between two"),
        ("discord", webhook, "Address of the webhook that shows the server's state"),
        ("discord_invite", on(s.discord_invite), "Also show there how to join, with the password"),
        ("discord_call", on(s.discord_call), "Call the others there when somebody starts playing"),
    ]
}

/// Changes one of them.
pub fn set(s: &mut Settings, name: &str, value: &str) -> Result<()> {
    let value = value.trim();
    let off = value.is_empty() || rules::on_or_off(value) == Some(false) && value != "0";
    let switch = || rules::on_or_off(value).ok_or_else(|| Error::Other(format!("{name} is on or off.")));
    let minutes = |range: RangeInclusive<u16>| match value.parse() {
        _ if off || value == "0" => Ok(0),
        Ok(minutes) if range.contains(&minutes) => Ok(minutes),
        _ => Err(Error::Other(format!(
            "{name} needs a number of minutes from {} to {}, or off.",
            range.start(),
            range.end()
        ))),
    };
    match name {
        "restart" if off => s.daily_restart = false,
        "restart" => {
            let hour = value.strip_suffix(":00").unwrap_or(value).parse().ok().filter(|hour| *hour < 24);
            s.restart_hour =
                hour.ok_or_else(|| Error::other("restart needs an hour from 0 to 23, such as 5, or off."))?;
            s.daily_restart = true;
        }
        "week" if off => s.week = Default::default(),
        "week" => s.week = week::read(value, s)?,
        "stop_when_empty" => s.stop_when_empty = minutes(5..=1440)?,
        "open" if off => s.opening_hours = false,
        "open" => {
            (s.opens_at, s.closes_at) = hours::read_times(value)
                .ok_or_else(|| Error::other("open needs two times, such as 18:00-23:30, or off."))?;
            s.opening_hours = true;
        }
        "open_days" => {
            s.open_days = hours::read_days(value)
                .ok_or_else(|| Error::other("open_days needs days, such as mon-fri,sun or every day."))?;
        }
        "wake_pc" => s.wake_pc = switch()?,
        "event" if off => s.event = false,
        "event" => {
            (s.event_from, s.event_until) = hours::read_times(value)
                .ok_or_else(|| Error::other("event needs two times, such as 18:00-24:00, or off."))?;
            s.event = true;
        }
        "event_days" => {
            s.event_days = hours::read_days(value)
                .ok_or_else(|| Error::other("event_days needs days, such as fri-sun or every day."))?;
        }
        "event_gives" => {
            let chosen: Vec<&str> = value.split(',').map(str::trim).collect();
            if !chosen.iter().all(|gift| ["points", "box", "perks"].contains(gift)) {
                return Err(Error::other(
                    "event_gives needs one or more of points, box and perks: points,box",
                ));
            }
            (s.event_points, s.event_box, s.event_perks) =
                (chosen.contains(&"points"), chosen.contains(&"box"), chosen.contains(&"perks"));
        }
        "tell_joins" => s.tell_joins = switch()?,
        "server_first" => s.server_first = switch()?,
        "message_every" => s.announce_minutes = minutes(1..=240)?,
        "messages" if off => s.announcements.clear(),
        "messages" => s.announcements = value.split('|').map(str::trim).collect::<Vec<_>>().join("\n"),
        "discord" if off => s.discord_webhook.clear(),
        "discord" => {
            s.discord_webhook = discord::normalize(value).ok_or_else(|| {
                Error::other(
                    "This is not the address of a Discord webhook. In Discord: Edit Channel, Integrations, \
                     Webhooks, New Webhook, Copy Webhook URL.",
                )
            })?;
        }
        "discord_invite" => s.discord_invite = switch()?,
        "discord_call" => s.discord_call = switch()?,
        _ => return Err(Error::Other(format!("There is nothing called \"{name}\". See: bsm automation"))),
    }
    Ok(())
}

/// What is switched on and does nothing yet, because something else is missing.
pub fn missing(s: &Settings) -> Vec<&'static str> {
    let messages = !s.announcements.trim().is_empty();
    let all = [
        (
            s.announce_minutes > 0 && !messages,
            "There is no message yet: bsm automation messages=\"Hello | Have fun\"",
        ),
        (
            messages && s.announce_minutes == 0,
            "The messages are not shown yet: bsm automation message_every=15",
        ),
        (
            (s.discord_invite || s.discord_call) && s.discord_webhook.is_empty(),
            "Discord has no address yet: bsm automation discord=https://discord.com/api/webhooks/...",
        ),
    ];
    all.into_iter().filter(|(is, _)| *is).map(|(_, text)| text).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_on_the_page_can_be_changed_by_its_name() {
        let mut s = Settings { tell_joins: false, ..Settings::default() };
        assert!(s.save_preset("Hard"));
        let token = "x".repeat(68);
        let webhook = format!("https://discord.com/api/webhooks/123456789012345678/{token}");
        let wanted = [
            ("restart", "5", "05:00"),
            ("week", "fri-sun=hard", "Fri, Sat, Sun=Hard"),
            ("stop_when_empty", "60", "60"),
            ("open", "18-1:30", "18:00-01:30"),
            ("open_days", "fri-sun,mon", "Mon, Fri, Sat, Sun"),
            ("wake_pc", "on", "on"),
            ("tell_joins", "ON", "on"),
            ("server_first", "off", "off"),
            ("event", "19-24:00", "19:00-00:00"),
            ("event_days", "sat,sun", "Sat, Sun"),
            ("event_gives", "perks, points", "points,perks"),
            ("message_every", "15", "15"),
            ("messages", "Be nice|  Friday at 8 ", "Be nice | Friday at 8"),
            ("discord", webhook.as_str(), "webhook 123456789012345678"),
            ("discord_invite", "yes", "on"),
            ("discord_call", "on", "on"),
        ];
        for (name, value, _) in wanted {
            set(&mut s, name, value).unwrap();
        }
        let shown = values(&s);
        assert_eq!(shown.each_ref().map(|(n, v, _)| (*n, v.as_str())), wanted.map(|(n, _, v)| (n, v)));
        assert_eq!(
            (s.daily_restart, s.restart_hour, s.announcements.as_str()),
            (true, 5, "Be nice\nFriday at 8")
        );
        assert_eq!(s.discord_webhook, webhook);
        assert!(!format!("{shown:?}").contains(&token), "it is a secret");
        assert!(missing(&s).is_empty());
        // As the window and the file have it.
        let mut clean = s.clone();
        clean.sanitize();
        assert_eq!(clean, s);

        // Midnight is an hour, not "off".
        set(&mut s, "restart", "0").unwrap();
        assert_eq!(values(&s)[0].1, "00:00");
        for (name, ..) in
            wanted.into_iter().filter(|(name, ..)| !["open_days", "event_days", "event_gives"].contains(name))
        {
            set(&mut s, name, "off").unwrap();
        }
        set(&mut s, "open_days", "every day").unwrap();
        set(&mut s, "event_days", "fri-sun").unwrap();
        set(&mut s, "event_gives", "points").unwrap();
        let (opens_at, closes_at) = (18 * 60, 90); // for the next time
        let off = Settings {
            tell_joins: false,
            server_first: false,
            restart_hour: 0,
            wake_pc: false,
            event_from: 19 * 60, // for the next time, too
            presets: s.presets.clone(),
            ..Settings::default()
        };
        assert_eq!(s, Settings { opens_at, closes_at, ..off });
    }

    #[test]
    fn says_what_is_wrong_and_changes_nothing() {
        let mut s = Settings::default();
        for (name, value, why) in [
            ("restart", "24", "from 0 to 23"),
            ("restart", "5:30", "from 0 to 23"),
            ("stop_when_empty", "3", "from 5 to 1440"),
            ("open", "18:00", "two times"),
            ("open_days", "off", "mon-fri"),
            ("wake_pc", "5", "on or off"),
            ("event", "fri-sun", "two times"),
            ("event_gives", "points,money", "one or more"),
            ("message_every", "often", "from 1 to 240"),
            ("tell_joins", "maybe", "on or off"),
            ("discord", "https://example.com/api/webhooks/1/x", "not the address"),
            ("coffee", "on", "nothing called \"coffee\""),
        ] {
            let e = set(&mut s, name, value).unwrap_err().to_string();
            assert!(e.contains(why), "{name}={value}: {e}");
        }
        assert_eq!(s, Settings::default());
        set(&mut s, "discord_call", "on").unwrap();
        set(&mut s, "message_every", "5").unwrap();
        assert_eq!(missing(&s).len(), 2);
    }
}

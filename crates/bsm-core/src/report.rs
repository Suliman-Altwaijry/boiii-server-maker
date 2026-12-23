//! What somebody who helps needs to know, as text to paste into a bug report:
//! versions, the checklist, the settings and the end of the logs. Passwords,
//! account names, the Windows user name, internet addresses, player ids and
//! the names of players are taken out first.

use crate::router::is_internet_address;
use crate::server::{self, Env};
use crate::settings::normalize_players;
use crate::{background, rcon, saves, scores, visits};
use std::collections::BTreeSet;
use std::net::Ipv4Addr;

/// Lines taken from the end of each log.
const LINES: usize = 80;
/// Never put into a report, whatever they hold.
const PRIVATE_SETTINGS: [&str; 10] = [
    "password",
    "steam_user",
    "playit_address",
    "menu_players",
    "trusted",
    "server_name",
    "presets",
    "week",
    "discord_webhook",
    "announcements",
];

/// What this program writes about a player, after the name.
const ABOUT_PLAYERS: [&str; 8] = [
    " joined the game.",
    " left the game.",
    " dropped out: ",
    " was removed from the game.",
    " is banned and was removed.",
    " is banned: ",
    " was banned.",
    " may join again.",
];
const VOTED_OUT: &str = " was voted out by ";
/// In letters. Shorter names are a part of too many other things.
const SHORTEST_NAME: usize = 3;

/// `program_log`: what the window showed on its Log page. Takes a moment.
pub fn text(env: &Env, program_log: &[String]) -> String {
    let settings = &env.settings;
    let yes_no = |b: bool| if b { "yes" } else { "no" };
    let mut shown = serde_json::to_value(settings).unwrap_or_default();
    if let Some(all) = shown.as_object_mut() {
        all.retain(|key, _| !PRIVATE_SETTINGS.contains(&key.as_str()));
        if let Some(welcome) = all.get_mut("rules").and_then(|rules| rules.get_mut("welcome")) {
            *welcome = yes_no(!settings.rules.welcome.is_empty()).into();
        }
    }
    let last = program_log.len().saturating_sub(LINES);
    let report = [
        format!("{} {} on Windows {}", crate::APP_TITLE, crate::VERSION, windows_build()),
        server::status(env).summary(),
        format!(
            "Password set: {}. Open to the internet: {}. Tunnel: {}.",
            yes_no(!settings.password.is_empty()),
            yes_no(crate::public::current(env).is_some()),
            yes_no(settings.tunnel_address().is_some())
        ),
        crate::left_out::describe(&crate::left_out::list(&env.data_dir, settings)).join("\n"),
        format!("Checklist\n{}", server::format_checks(&server::checks(env))),
        format!(
            "\nLast test of the running server\n{}",
            or_none(server::probe::last_result(env).unwrap_or_default())
        ),
        format!("\nSettings\n{shown}"),
        format!("\nProgram log, last lines\n{}", program_log[last..].join("\n")),
        format!("\nIn the background, last lines\n{}", or_none(background::last_notes(&env.data_dir, LINES))),
        format!("\nServer log, last lines\n{}", newest_server_log(env)),
        format!("\nMistakes of this program\n{}", mistakes(env)),
    ]
    .join("\n");
    Private::of(env).hide(&report.replace("\r\n", "\n"))
}

fn mistakes(env: &Env) -> String {
    or_none(server::log_tail(&crate::crash::file(&env.data_dir), LINES / 4))
}

fn or_none(lines: String) -> String {
    if lines.is_empty() {
        "(none)".into()
    } else {
        lines
    }
}

fn newest_server_log(env: &Env) -> String {
    match crate::server_log::all(&env.logs_dir()).last() {
        Some((_, path)) => server::log_tail(path, LINES),
        None => "(none)".into(),
    }
}

fn windows_build() -> String {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
    let build = key.and_then(|k| k.get_value::<String, _>("CurrentBuild"));
    build.map_or("(unknown build)".into(), |b| format!("build {b}"))
}

/// What must not get into a report.
#[derive(Default)]
struct Private {
    /// (text, what stands there instead). Replaced wherever they appear.
    texts: Vec<(String, &'static str)>,
    /// Replaced only as a whole word: a user name can be part of another word.
    user: String,
    password: String,
    /// Everybody whose name is known here, the longest name first.
    players: Vec<String>,
}

/// All names of players that this PC keeps somewhere.
fn known_players(env: &Env) -> Vec<String> {
    let s = &env.settings;
    let mut all: Vec<String> = normalize_players(&s.menu_players).split(',').map(String::from).collect();
    all.extend(s.trusted.iter().map(|one| one.name.clone()));
    all.extend(rcon::banned(&env.data_dir).into_iter().map(|banned| banned.name));
    all.extend(visits::list(&env.data_dir).into_iter().map(|visit| visit.name));
    let games = scores::load(&env.data_dir).into_iter().flat_map(|game| game.players);
    all.extend(games.map(|player| player.name));
    let games = saves::list(&env.server_dir).into_iter().flat_map(|save| save.players);
    all.extend(games.map(|player| player.name));
    let all: BTreeSet<String> = all.iter().map(|name| name.trim().to_ascii_lowercase()).collect();
    // The word that stands in their place is one, too.
    let fits = |name: &String| name.chars().count() >= SHORTEST_NAME && name != "player";
    let mut all: Vec<String> = all.into_iter().filter(fits).collect();
    all.sort_by_key(|name| std::cmp::Reverse(name.len()));
    all
}

impl Private {
    fn of(env: &Env) -> Private {
        let s = &env.settings;
        let config = std::fs::read_to_string(env.zone_dir().join(server::CFG_NAME)).unwrap_or_default();
        let console = server::load_run(env).map(|r| r.console_password);
        // Another one than in the settings, if it was changed since the start.
        let running = server::started_with(env).map(|started| started.password);
        let home = std::env::var("USERPROFILE").unwrap_or_default();
        let mut texts = vec![
            (home.replace('\\', "/"), "%USERPROFILE%"),
            (home, "%USERPROFILE%"),
            (rcon::password_in(&config).unwrap_or_default(), "<console password>"),
            (console.unwrap_or_default(), "<console password>"),
            (s.playit_address.clone(), "<tunnel address>"),
            (s.steam_user.clone(), "<steam account>"),
            (s.discord_webhook.clone(), "<discord webhook>"),
            (s.password.clone(), "<password>"),
            (running.unwrap_or_default(), "<password>"),
            (s.rules.welcome.clone(), "<welcome text>"),
        ];
        // One word alone can be an ordinary one.
        if s.server_name.trim().contains(' ') {
            texts.push((s.server_name.trim().to_string(), "<server name>"));
        }
        // Something that short is part of ordinary words.
        texts.retain(|(text, _)| text.len() >= 4);
        Private {
            texts,
            user: std::env::var("USERNAME").unwrap_or_default(),
            password: s.password.clone(),
            players: known_players(env),
        }
    }

    fn hide(&self, text: &str) -> String {
        let mut text = text.to_string();
        if !self.password.is_empty() {
            let password = format!("password {}", self.password);
            text = replace(&text, &password, "password <password>", char::is_alphanumeric);
        }
        text = hide_invites(&text);
        for (private, instead) in &self.texts {
            text = replace(&text, private, instead, |_| false);
        }
        if self.user.len() >= 2 {
            text = replace(&text, &self.user, "<user>", char::is_alphanumeric);
        }
        text = hide_players(&text);
        for name in &self.players {
            // Not in zm_moon, for somebody called Moon.
            text = replace(&text, name, "<player>", |c| c.is_alphanumeric() || c == '_');
        }
        hide_numbers(&text)
    }
}

/// The password in every invite, also one that is long out of use.
fn hide_invites(text: &str) -> String {
    let mut parts: Vec<String> = text.split("; connect ").map(String::from).collect();
    let last = parts.len() - 1;
    for part in &mut parts[..last] {
        if let Some(at) = part.rfind("password ").map(|at| at + "password ".len()) {
            if !part[at..].contains(char::is_whitespace) {
                part.replace_range(at.., "<password>");
            }
        }
    }
    parts.join("; connect ")
}

/// Replaces `from`, in capitals or not, but not where one of the letters is
/// next to it with which it would be a part of a longer word.
fn replace(text: &str, from: &str, to: &str, goes_on: fn(char) -> bool) -> String {
    let (lower, from) = (text.to_ascii_lowercase(), from.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut done = 0;
    for (at, found) in lower.match_indices(&from) {
        let end = at + found.len();
        let before = lower[..at].chars().next_back();
        if before.is_some_and(goes_on) || lower[end..].chars().next().is_some_and(goes_on) {
            continue;
        }
        out.push_str(&text[done..at]);
        out.push_str(to);
        done = end;
    }
    out + &text[done..]
}

/// Who plays here, and when, is nobody else's business.
fn hide_players(text: &str) -> String {
    let is_stamp = |start: &str| {
        let like = b"0000-00-00 00:00 ";
        start.bytes().zip(like).all(|(b, l)| if *l == b'0' { b.is_ascii_digit() } else { b == *l })
    };
    let hidden = |line: &str| {
        // As BOIII writes it: `Client 'Moth' (110000112345678) disconnected: ...`
        if let Some((before, who)) = line.split_once("Client '") {
            if let Some((_, after)) = who.rsplit_once("' (") {
                return format!("{before}Client '<player>' ({after}");
            }
        }
        let stamp = line.get(..17).filter(|start| is_stamp(start)).unwrap_or_default();
        if line.contains(VOTED_OUT) {
            return format!("{stamp}--- <player>{VOTED_OUT}<player> ---");
        }
        let Some(name_ends) = ABOUT_PLAYERS.iter().find_map(|about| line.rfind(about)) else {
            return line.to_string();
        };
        format!("{stamp}<player>{}", &line[name_ends..])
    };
    text.split('\n').map(hidden).collect::<Vec<_>>().join("\n")
}

/// Internet addresses and the ids of players.
fn hide_numbers(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let part = |c: char| c.is_ascii_alphanumeric() || c == '.';
    while !rest.is_empty() {
        let end = rest.find(|c| !part(c)).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        let bare = word.trim_end_matches('.');
        let id = (15..=17).contains(&bare.len())
            && bare.bytes().all(|b| b.is_ascii_hexdigit())
            && bare.bytes().any(|b| b.is_ascii_digit());
        if bare.parse::<Ipv4Addr>().is_ok_and(is_internet_address) {
            out.push_str("<internet address>");
        } else if id {
            out.push_str("<player id>");
        } else {
            out.push_str(bare);
        }
        out.push_str(&word[bare.len()..]);
        let next = after.chars().next().map_or(0, char::len_utf8);
        out.push_str(&after[..next]);
        rest = &after[next..];
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn private_things_are_taken_out() {
        let private = Private {
            texts: vec![
                (r"C:\Users\Sam".into(), "%USERPROFILE%"),
                ("0123456789abcdef0123456789abcdef".into(), "<console password>"),
            ],
            user: "Sam".into(),
            password: "xy".into(),
            players: vec!["big moth".into(), "moon".into()],
        };
        for (from, to) in [
            (r"c:\users\SAM\Games", r"%USERPROFILE%\Games"),
            ("the same sample of Sam.", "the same sample of <user>."),
            (
                "Copied: password xy; connect 51.235.8.110:27017",
                "Copied: password <password>; connect <internet address>:27017",
            ),
            ("proxy at 192.168.1.20:27017, 127.0.0.1", "proxy at 192.168.1.20:27017, 127.0.0.1"),
            ("rcon_password 0123456789ABCDEF0123456789abcdef", "rcon_password <console password>"),
            ("join 110000112345678 héro 8.8.8.8.", "join <player id> héro <internet address>."),
            ("Version 0.51.0 zm_zod 1797896817", "Version 0.51.0 zm_zod 1797896817"),
            ("2026-12-23 02:16 Big Moth joined the game.", "2026-12-23 02:16 <player> joined the game."),
            ("ERROR: big Moth's game, zm_moon and MOON", "ERROR: <player>'s game, zm_moon and <player>"),
            (
                "2026-12-23 02:16 --- Rex was voted out by Al, O'Neil ---",
                "2026-12-23 02:16 --- <player> was voted out by <player> ---",
            ),
            ("O'Neil left the game.\nMap: zm_zod", "<player> left the game.\nMap: zm_zod"),
            ("Moth dropped out: BOIII says \"full\".", "<player> dropped out: BOIII says \"full\"."),
            (
                "Client '^1O'Neil' (110000112345678) disconnected: EXE_TIMEDOUT",
                "Client '<player>' (<player id>) disconnected: EXE_TIMEDOUT",
            ),
        ] {
            assert_eq!(private.hide(from), to);
        }
    }

    #[test]
    fn a_report_says_what_helps_and_nothing_else() {
        let tmp = tempfile::tempdir().unwrap();
        let settings = Settings {
            password: "hunter22".into(),
            steam_user: "samsaccount".into(),
            server_name: "Sams house".into(),
            menu_players: "Alex".into(),
            trusted: vec![crate::trusted::Trusted { id: "11000010a2b3c4d".into(), name: "Nova".into() }],
            menu: true,
            menu_only: true,
            port: 27044,
            rules: crate::rules::Rules { welcome: "Hello from Sam and Eve".into(), ..Default::default() },
            ..Default::default()
        };
        let env = Env::new(settings, tmp.path().to_path_buf(), Vec::new());
        rcon::ban_id(tmp.path(), "11000010a2b3c4e", "Rook").unwrap();
        let game = r#"[{"id": "5", "map": "zm_zod", "round": 31, "players": [{"name": "Kai"}, {"name": "Kai Zwo"}]}]"#;
        std::fs::write(tmp.path().join("scores.json"), game).unwrap();
        std::fs::create_dir_all(env.logs_dir()).unwrap();
        std::fs::write(env.logs_dir().join("server-100.log"), "an older one").unwrap();
        let long: String = (0..500).map(|n| format!("line {n}\n")).collect();
        std::fs::write(env.logs_dir().join("server-200.log"), long + "bad password hunter22").unwrap();

        // The server that runs still has another one, and there was one before.
        let started = Settings { password: "oldhunter".into(), ..Settings::default() };
        std::fs::write(tmp.path().join("started-with.json"), serde_json::to_string(&started).unwrap())
            .unwrap();
        let log = [
            "Invite: password hunter22; connect 51.235.8.110:27044",
            "The password oldhunter is too old",
            "With this password password xyz; connect 192.168.8.28:27044",
            "Copied: password abc; connect 192.168.8.28:27044   (other addresses)",
            "--- Game over: round 31 on Shadows of Evil. Kai Zwo 812 kills, KAI 655 kills ---",
            "--- Guest One was voted out by Guest Two, Rook ---",
            "From the phone: Guest One was banned.",
            "From the phone: Guest Two may join again.",
            "Who can open the mod menu in the game now: Nova, alex.",
            "[ !! ] A slow connection: Rook (240 ms).",
            "From the phone: Welcome text: from nothing to \"Hello from Sam and Eve\"",
            "Sams house is on zm_kai now",
        ]
        .map(String::from);
        background::note(tmp.path(), "The address is now 51.235.8.110:27044");
        background::note(tmp.path(), "Moth joined the game.");
        let report = text(&env, &log);
        for there in [
            crate::VERSION,
            "Password set: yes",
            "27044",
            "[ !! ]",
            "line 499",
            "Invite:",
            "The address is now",
            "round 31 on Shadows of Evil. <player> 812 kills, <player> 655 kills ---",
            "<player> was voted out by <player>",
            "A slow connection: <player> (240 ms).",
            "zm_kai",
        ] {
            assert!(report.contains(there), "{there} is missing in:\n{report}");
        }
        for private in [
            "hunter22",
            "oldhunter",
            "password abc",
            "xyz",
            "samsaccount",
            "Sams house",
            "Alex",
            "alex",
            "Nova",
            "Rook",
            "Kai",
            "KAI",
            "Zwo",
            "Guest",
            "Eve",
            "11000010a2b3c4d",
            "Moth",
            "51.235.8.110",
            "an older one",
            "line 300\n",
        ] {
            assert!(!report.contains(private), "{private} is in:\n{report}");
        }
    }
}

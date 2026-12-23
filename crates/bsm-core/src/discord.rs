//! The server's state in a Discord channel: one message that is kept up to
//! date, sent through a webhook the user made for that channel. If the user
//! wants it, a second one calls the others when somebody starts playing.
//!
//! Nothing is sent unless the user has entered a webhook, and never to
//! anything but Discord. How to join (address and password) is only in it if
//! the user has switched that on.

use crate::error::{Error, Result};
use crate::event::Shown;
use crate::fsutil;
use crate::records::Last;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const HOSTS: [&str; 4] = ["discord.com", "discordapp.com", "ptb.discord.com", "canary.discord.com"];
const API: &str = "/api/webhooks/";

/// Discord allows more, but nobody needs it faster.
const BETWEEN: Duration = Duration::from_secs(15);
/// The message says when the server was last looked at. It is written again after
/// that long, so that nobody trusts one from a PC that was switched off.
const REFRESH: Duration = Duration::from_secs(10 * 60);
/// The others are called once in that time, in seconds.
const BETWEEN_CALLS: u64 = 60 * 60;
/// After errors, doubled each time up to the second one.
const PAUSE: Duration = Duration::from_secs(60);
const LONGEST_PAUSE: Duration = Duration::from_secs(60 * 60);

/// The address of a webhook in its plain form, or None if it is none.
pub fn normalize(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let host = host.to_lowercase();
    if !HOSTS.contains(&host.as_str()) {
        return None;
    }
    // Newer ones have a version in it: /api/v10/webhooks/...
    let path = format!("/{path}");
    let tail = path.strip_prefix("/api/")?;
    let tail = match tail.split_once('/') {
        Some((v, rest)) if v.starts_with('v') && v[1..].chars().all(|c| c.is_ascii_digit()) => rest,
        _ => tail,
    };
    let tail = tail.strip_prefix("webhooks/")?;
    let tail = tail.split(['?', '#']).next().unwrap_or("").trim_end_matches('/');
    let (id, token) = tail.split_once('/')?;
    let good_id = (15..=22).contains(&id.len()) && id.chars().all(|c| c.is_ascii_digit());
    let good_token = (40..=120).contains(&token.len())
        && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    (good_id && good_token).then(|| format!("https://discord.com{API}{id}/{token}"))
}

/// The number in a webhook's address. It is no secret, the part behind it is.
pub(crate) fn webhook_id(webhook: &str) -> &str {
    webhook.split(API).nth(1).and_then(|t| t.split('/').next()).unwrap_or("")
}

/// What the message says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notice {
    pub online: bool,
    pub server: String,
    pub map: String,
    pub players: u32,
    pub room: u32,
    pub names: Vec<String>,
    /// When a server that is closed opens by itself, in seconds since 1970.
    pub opens: Option<i64>,
    /// The command to join with; None if it is not to be shown.
    pub join: Option<String>,
    /// It runs, but nobody gets to it from the internet.
    pub cut_off: bool,
    /// An event of the server, now or the next one.
    pub event: Option<Shown>,
    /// The best game on this map.
    pub record: Option<String>,
    pub last_game: Option<Last>,
}

/// Names of players may hold signs that Discord takes for formatting.
fn plain(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars().filter(|c| !c.is_control()) {
        if "\\`*_~|>#[]()<@:-".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// `now` is in seconds since 1970; Discord shows it as "5 minutes ago".
fn body(notice: &Notice, now: u64) -> Value {
    let cut = |text: String, most: usize| text.chars().take(most).collect::<String>();
    let mut fields = Vec::new();
    if notice.online {
        fields.push(json!({"name": "Map", "value": cut(plain(&notice.map), 200), "inline": true}));
        let players = format!("{} of {}", notice.players, notice.room);
        fields.push(json!({"name": "Players", "value": players, "inline": true}));
        if let Some(event) = &notice.event {
            // Everybody sees the time of their own place.
            let (name, when) = match event.on {
                true => ("Event", format!("until <t:{0}:t>, <t:{0}:R>", event.time)),
                false => ("Next event", format!("<t:{0}:F>, <t:{0}:R>", event.time)),
            };
            fields.push(json!({"name": name, "value": format!("{}, {when}", plain(&event.gifts))}));
        }
        if !notice.names.is_empty() {
            let names: Vec<String> = notice.names.iter().map(|n| plain(n)).collect();
            fields.push(json!({"name": "Playing now", "value": cut(names.join("\n"), 900)}));
        }
        if let Some(record) = &notice.record {
            fields.push(json!({"name": "Record on this map", "value": cut(plain(record), 300)}));
        }
        if let Some(join) = notice.join.as_ref().filter(|_| !notice.cut_off) {
            // In a code block, so nothing in it is formatting.
            let join = join.replace('`', "'");
            fields.push(
                json!({"name": "Join (BOIII console)", "value": format!("```\n{}\n```", cut(join, 300))}),
            );
        }
    }
    if let Some(last) = &notice.last_game {
        let text = format!("{}, <t:{}:R>\n{}", plain(&last.round), last.when, cut(plain(&last.kills), 700));
        fields.push(json!({"name": "Last game", "value": text.trim_end()}));
    }
    json!({
        "embeds": [{
            "title": cut(plain(&notice.server), 200),
            "description": if notice.online && notice.cut_off {
                format!("The server runs, but **nobody can join from the internet** at the moment: its tunnel \
                         does not work. Checked <t:{now}:R>.")
            } else if notice.online {
                format!("The server is **online**, checked <t:{now}:R>.")
            } else {
                // Everybody sees it in the time of their own place.
                let opens = notice.opens.map(|at| format!("\nIt opens at <t:{at}:t>, <t:{at}:R>."));
                format!("The server is **offline**, checked <t:{now}:R>.{}", opens.unwrap_or_default())
            },
            "color": match (notice.online, notice.cut_off) {
                (true, true) => 0xFF_B3_00,
                (true, false) => 0x4C_AF_50,
                (false, _) => 0x9E_9E_9E,
            },
            "fields": fields,
            "footer": {"text": "Boiii Server Maker"},
        }],
        // Whatever a player is called, nobody gets a ping.
        "allowed_mentions": {"parse": []},
    })
}

/// `**Nova** is playing **Shadows of Evil** on Friday Night Zombies. There is
/// room for 3 more.` None if nobody else can come.
fn call_text(notice: &Notice, who: &[String]) -> Option<String> {
    let free = notice.room.checked_sub(notice.players).filter(|free| *free > 0 && !notice.cut_off)?;
    let who: Vec<String> = who.iter().map(|name| format!("**{}**", plain(name))).collect();
    let are = if who.len() == 1 { "is" } else { "are" };
    let map = if notice.map.is_empty() { String::new() } else { format!(" **{}**", plain(&notice.map)) };
    Some(format!(
        "{} {are} playing{map} on {}. There is room for {free} more.",
        crate::visits::names(&who),
        plain(&notice.server)
    ))
}

/// JSON with nothing but ASCII in it.
fn ascii(value: &Value) -> String {
    let mut out = String::new();
    for c in value.to_string().chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let mut units = [0u16; 2];
            for unit in c.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// Sends one request with Windows' own curl. The address is a secret, so it
/// goes in through the standard input: a command line can be read by every
/// program on the PC. Returns the status and the answer.
fn request(method: &str, url: &str, body: Option<&Value>) -> Result<(u16, String)> {
    let curl = crate::paths::system32()
        .map(|d| d.join("curl.exe"))
        .filter(|p| p.is_file())
        .ok_or_else(|| Error::other("curl.exe is missing from Windows."))?;
    let quoted = |text: &str| format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""));
    let mut config = format!(
        "url = {}\nrequest = {}\nuser-agent = \"BoiiiServerMaker\"\nwrite-out = \"\\n%{{http_code}}\"\n",
        quoted(url),
        quoted(method)
    );
    if let Some(body) = body {
        // An older curl asks first and waits for an answer when a text is long.
        config.push_str("header = \"Content-Type: application/json\"\nheader = \"Expect:\"\n");
        config.push_str(&format!("data-raw = {}\n", quoted(&ascii(body))));
    }
    let kinds = if url.starts_with("https:") { "=https" } else { "=http" };
    let failed = |e: std::io::Error| Error::Other(format!("curl: {e}"));
    let mut child = Command::new(curl)
        // -q first: no settings file of the user gets in between.
        .args(["-q", "--silent", "--show-error", "--proto", kinds, "--connect-timeout", "10"])
        .args(["--max-time", "20", "--config", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map_err(failed)?;
    child.stdin.take().expect("piped above").write_all(config.as_bytes()).map_err(failed)?;
    let out = child.wait_with_output().map_err(failed)?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (answer, status) = text.rsplit_once('\n').unwrap_or(("", &text));
    match status.trim().parse() {
        Ok(status) if out.status.success() && status > 0 => Ok((status, answer.to_string())),
        _ => {
            // Never with the address in it.
            let why = String::from_utf8_lossy(&out.stderr).trim().replace(url, "Discord");
            Err(Error::Other(format!("Discord cannot be reached ({why}).")))
        }
    }
}

/// `BSM_DISCORD_ADDRESS` (`127.0.0.1:port`) leads trials to a stand-in on this PC.
fn target(webhook: &str) -> String {
    match std::env::var("BSM_DISCORD_ADDRESS") {
        Ok(address) => webhook.replacen("https://discord.com", &format!("http://{address}"), 1),
        Err(_) => webhook.to_string(),
    }
}

fn explain(status: u16) -> String {
    match status {
        401 | 403 | 404 => {
            "Discord does not know this webhook (any more). Make a new one and enter it.".into()
        }
        429 => "Discord asks to slow down.".into(),
        _ => format!("Discord answered with error {status}."),
    }
}

/// Asks Discord whether the webhook is there. Returns the name it has;
/// nothing appears in the channel.
pub fn check(webhook: &str) -> Result<String> {
    let webhook = normalize(webhook).ok_or_else(|| {
        Error::other("This is not the address of a Discord webhook (https://discord.com/api/webhooks/...).")
    })?;
    match request("GET", &target(&webhook), None)? {
        (200, answer) => {
            let answer: Value = serde_json::from_str(&answer).unwrap_or_default();
            Ok(answer["name"].as_str().unwrap_or("webhook").to_string())
        }
        (status, _) => Err(Error::Other(explain(status))),
    }
}

/// Which message is ours, so that it is changed and not written anew.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    webhook: String,
    message: String,
    /// The one that called the others, and when, in seconds since 1970.
    call: String,
    called: u64,
}

/// The number of the message that was written.
fn number_in(answer: &str) -> String {
    let answer: Value = serde_json::from_str(answer).unwrap_or_default();
    answer["id"].as_str().unwrap_or("").to_string()
}

/// It becomes a part of an address.
fn is_number(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_digit())
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("discord.json")
}

/// Changes our message, or writes it if there is none. `url` is where the
/// webhook with this `id` is reached.
fn publish(data_dir: &Path, id: &str, url: &str, notice: &Notice) -> Result<()> {
    let text = body(notice, now());
    let mut saved: Saved = fsutil::load_json(&file(data_dir));
    if saved.webhook != id {
        saved = Saved { webhook: id.to_string(), ..Saved::default() };
    }
    if is_number(&saved.message) {
        match request("PATCH", &format!("{url}/messages/{}", saved.message), Some(&text))? {
            (200..=299, _) => return Ok(()),
            // Somebody deleted it.
            (404, _) => {}
            (status, _) => return Err(Error::Other(explain(status))),
        }
    }
    if !notice.online {
        // Nothing is there that would have to say so.
        return Ok(());
    }
    match request("POST", &format!("{url}?wait=true"), Some(&text))? {
        (200..=299, answer) => {
            saved.message = number_in(&answer);
            fsutil::write_whole(&file(data_dir), &serde_json::to_string_pretty(&saved)?)
        }
        (status, _) => Err(Error::Other(explain(status))),
    }
}

/// Tells the channel that `who` has started to play, after [`publish`]. The
/// message before that said so goes: there are never two.
fn call(data_dir: &Path, url: &str, notice: &Notice, who: &[String], now: u64) -> Result<()> {
    let mut saved: Saved = fsutil::load_json(&file(data_dir));
    let Some(text) = call_text(notice, who).filter(|_| now.abs_diff(saved.called) >= BETWEEN_CALLS) else {
        return Ok(());
    };
    // Whatever a player is called, nobody gets a ping.
    let body = json!({"content": text, "allowed_mentions": {"parse": []}});
    let answer = match request("POST", &format!("{url}?wait=true"), Some(&body))? {
        (200..=299, answer) => answer,
        (status, _) => return Err(Error::Other(explain(status))),
    };
    if is_number(&saved.call) {
        // Perhaps somebody has deleted it already.
        let _ = request("DELETE", &format!("{url}/messages/{}", saved.call), None);
    }
    (saved.call, saved.called) = (number_in(&answer), now);
    // It is out, so an error here must not send it again.
    let _ = fsutil::write_whole(&file(data_dir), &serde_json::to_string_pretty(&saved)?);
    Ok(())
}

#[derive(Debug, Default)]
struct Shared {
    /// What the message says now, and in which channel.
    shown: Option<(String, Notice)>,
    shown_at: Option<Instant>,
    /// Who has started to play, until the channel knows.
    call: Vec<String>,
    busy: bool,
    next: Option<Instant>,
    failures: u32,
    /// Said once, not every minute.
    problem: Option<String>,
    news: Vec<String>,
}

/// Keeps the message up to date. Sending happens in the background: a slow
/// connection must not keep anybody from looking after the server.
#[derive(Debug, Default, Clone)]
pub struct Discord(Arc<Mutex<Shared>>);

impl Discord {
    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Calls the others at the next [`Self::show`].
    pub fn call(&self, who: &[String]) {
        self.shared().call = who.to_vec();
    }

    /// Shows `notice` in the channel, if it says something new.
    pub fn show(&self, data_dir: &Path, webhook: &str, notice: Notice, now: Instant, log: &dyn Fn(&str)) {
        for line in std::mem::take(&mut self.shared().news) {
            log(&line);
        }
        if webhook.is_empty() {
            return;
        }
        let wanted = (webhook.to_string(), notice);
        let who = {
            let mut shared = self.shared();
            if wanted.1.players == 0 {
                shared.call.clear();
            }
            let waiting = shared.next.is_some_and(|next| now < next);
            let old = shared.shown_at.is_none_or(|at| now.saturating_duration_since(at) >= REFRESH);
            let known = shared.shown.as_ref() == Some(&wanted) && !(wanted.1.online && old);
            if shared.busy || waiting || known && shared.call.is_empty() {
                return;
            }
            // A server that was never shown needs no message that it is off.
            if shared.shown.is_none() && !wanted.1.online && !file(data_dir).exists() {
                return;
            }
            shared.busy = true;
            std::mem::take(&mut shared.call)
        };
        let (me, data_dir) = (self.clone(), data_dir.to_path_buf());
        std::thread::spawn(move || {
            let (id, url) = (webhook_id(&wanted.0), target(&wanted.0));
            let send = || {
                publish(&data_dir, id, &url, &wanted.1)?;
                if who.is_empty() {
                    return Ok(());
                }
                call(&data_dir, &url, &wanted.1, &who, self::now())
            };
            let sent = crate::crash::contained(send).and_then(|r| r);
            let mut shared = me.shared();
            if sent.is_err() && shared.call.is_empty() {
                shared.call = who;
            }
            shared.sent(wanted, sent, Instant::now());
        });
    }
}

impl Shared {
    fn sent(&mut self, what: (String, Notice), result: Result<()>, now: Instant) {
        self.busy = false;
        match result {
            Ok(()) => {
                if self.problem.take().is_some() {
                    self.news.push("Discord shows the server's state again.".into());
                }
                self.failures = 0;
                self.next = Some(now + BETWEEN);
                self.shown = Some(what);
                self.shown_at = Some(now);
            }
            Err(e) => {
                let pause = PAUSE.saturating_mul(1 << self.failures.min(6)).min(LONGEST_PAUSE);
                self.failures += 1;
                self.next = Some(now + pause);
                let why = e.to_string();
                if self.problem.as_ref() != Some(&why) {
                    self.news.push(format!("The state could not be shown on Discord: {why}"));
                    self.problem = Some(why);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "abcDEF_ghi-0123456789abcDEF_ghi-0123456789abcDEF_ghi-0123456789xyz9";

    fn hook() -> String {
        format!("https://discord.com/api/webhooks/123456789012345678/{TOKEN}")
    }

    #[test]
    fn only_webhooks_of_discord() {
        assert_eq!(normalize(&hook()).as_deref(), Some(hook().as_str()));
        for good in [
            format!("  https://discordapp.com/api/webhooks/123456789012345678/{TOKEN}/ "),
            format!("https://PTB.discord.com/api/v10/webhooks/123456789012345678/{TOKEN}?wait=true"),
        ] {
            assert_eq!(normalize(&good).as_deref(), Some(hook().as_str()), "{good}");
        }
        for bad in [
            "".to_string(),
            "https://discord.com/channels/1/2".into(),
            hook().replace("https", "http"),
            hook().replace("discord.com", "discord.com.evil.example"),
            hook().replace("discord.com", "me@evil.example"),
            hook().replace("123456789012345678", "12a"),
            format!("{}\"\nurl = x", hook()),
            hook()[..80].to_string(),
        ] {
            assert_eq!(normalize(&bad), None, "{bad}");
        }
        assert_eq!(webhook_id(&hook()), "123456789012345678");
    }

    #[test]
    fn the_message_shows_no_more_than_wanted() {
        let mut notice = Notice {
            opens: None,
            online: true,
            server: "Ali's *server*".into(),
            map: "Shadows of Evil".into(),
            players: 2,
            room: 8,
            names: vec!["@everyone".into(), "سليمان".into()],
            join: None,
            cut_off: false,
            event: Some(Shown { gifts: "double points".into(), on: false, time: 1_800_000_000 }),
            record: Some("Round 31 by Nova".into()),
            last_game: Some(Last {
                round: "Round 9 on *Moon*".into(),
                kills: "Nova 5 kills".into(),
                when: 7,
            }),
        };
        let text = body(&notice, 5).to_string();
        assert!(text.contains(r#""Record on this map","value":"Round 31 by Nova""#), "{text}");
        assert!(
            text.contains(r#""Last game","value":"Round 9 on \\*Moon\\*, <t:7:R>\nNova 5 kills""#),
            "{text}"
        );
        (notice.record, notice.last_game) = (None, None);
        assert!(body(&notice, 5)
            .to_string()
            .contains(r#""Next event","value":"double points, <t:1800000000:F>"#));
        notice.event = Some(Shown { gifts: "double points".into(), on: true, time: 1_800_000_000 });
        assert!(body(&notice, 5)
            .to_string()
            .contains(r#""Event","value":"double points, until <t:1800000000:t>"#));
        let text = ascii(&body(&notice, 5));
        assert!(text.is_ascii() && text.contains("2 of 8") && !text.contains("connect"));
        assert!(text.contains(r"\\@everyone") && text.contains(r"\u0633"), "{text}");
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(back, body(&notice, 5));
        assert_eq!(back["allowed_mentions"]["parse"], json!([]));
        notice.join = Some("connect 1.2.3.4:27017".into());
        assert!(body(&notice, 5).to_string().contains("connect 1.2.3.4:27017"));
        // An invite that leads nowhere is worse than none.
        let cut_off = Notice { cut_off: true, ..notice.clone() };
        let text = body(&cut_off, 5).to_string();
        assert!(text.contains("nobody can join") && text.contains("2 of 8") && !text.contains("connect"));
        assert!(call_text(&notice, &["Nova".into()]).is_some());
        assert!(call_text(&cut_off, &["Nova".into()]).is_none());
        notice.online = false;
        assert!(!body(&notice, 5).to_string().contains("connect"));
        assert!(!body(&notice, 5).to_string().contains("opens"));
        notice.opens = Some(1_800_000_000);
        let text = body(&notice, 5).to_string();
        assert!(text.contains("It opens at <t:1800000000:t>, <t:1800000000:R>."), "{text}");
    }

    /// A stand-in for Discord that gives these answers, one after another.
    /// Returns its address, and what it was asked when all are given.
    fn stand_in(answers: &[(u16, &str)]) -> (String, std::thread::JoinHandle<Vec<String>>) {
        use std::io::Read;
        let answers: Vec<(u16, String)> = answers.iter().map(|(s, a)| (*s, a.to_string())).collect();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/api/webhooks/1/x", listener.local_addr().unwrap());
        let asked = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for (status, answer) in answers {
                let (mut line, _) = listener.accept().unwrap();
                line.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
                let mut got = Vec::new();
                let mut part = [0u8; 4096];
                loop {
                    let n = line.read(&mut part).unwrap();
                    got.extend_from_slice(&part[..n]);
                    let text = String::from_utf8_lossy(&got).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else { continue };
                    let length = head.lines().find_map(|l| l.strip_prefix("Content-Length: "));
                    if n == 0 || body.len() >= length.map_or(0, |l| l.parse().unwrap()) {
                        asked.push(text);
                        break;
                    }
                }
                let head = format!("HTTP/1.1 {status} x\r\nContent-Length: {}\r\n", answer.len());
                write!(line, "{head}Connection: close\r\n\r\n{answer}").unwrap();
            }
            asked
        });
        (address, asked)
    }

    #[test]
    fn one_message_is_written_once_and_then_changed() {
        let tmp = tempfile::tempdir().unwrap();
        let mut notice =
            Notice { online: false, server: "A \"b\" \\ سيرفر".into(), ..Notice::default() };
        // Off, and never shown before: nothing is sent (this port answers nobody).
        publish(tmp.path(), "77", "http://127.0.0.1:1/x", &notice).unwrap();
        notice.online = true;
        let made = r#"{"id":"5551","content":""}"#;
        let (url, asked) =
            stand_in(&[(200, made), (200, "{}"), (404, "{}"), (200, r#"{"id":"5552"}"#), (429, "{}")]);
        for _ in 0..3 {
            publish(tmp.path(), "77", &url, &notice).unwrap();
        }
        let slow = publish(tmp.path(), "77", &url, &notice).unwrap_err().to_string();
        assert!(slow.contains("slow down"), "{slow}");
        let asked = asked.join().unwrap();
        let first: Vec<&str> = asked.iter().map(|a| a.lines().next().unwrap()).collect();
        assert_eq!(
            first,
            [
                "POST /api/webhooks/1/x?wait=true HTTP/1.1",
                "PATCH /api/webhooks/1/x/messages/5551 HTTP/1.1",
                "PATCH /api/webhooks/1/x/messages/5551 HTTP/1.1",
                "POST /api/webhooks/1/x?wait=true HTTP/1.1",
                "PATCH /api/webhooks/1/x/messages/5552 HTTP/1.1",
            ]
        );
        // Quotes, backslashes and other letters arrive as they were.
        let sent: Value = serde_json::from_str(asked[0].split_once("\r\n\r\n").unwrap().1).unwrap();
        assert_eq!(sent["embeds"][0]["title"], plain(&notice.server));
        assert!(fsutil::load_json::<Saved>(&file(tmp.path())).message == "5552");
    }

    #[test]
    fn the_others_are_called_once_an_hour() {
        let tmp = tempfile::tempdir().unwrap();
        let notice = Notice {
            online: true,
            server: "Friday *Night*".into(),
            map: "Shadows of Evil".into(),
            players: 1,
            room: 4,
            ..Notice::default()
        };
        let (nova, both) = (["Nova".to_string()], ["@everyone".to_string(), "Moth".to_string()]);
        let made = |id: &str| format!(r#"{{"id":"{id}"}}"#);
        let (first, second, third) = (made("71"), made("72"), made("73"));
        let (url, asked) = stand_in(&[(200, &first), (200, &second), (200, &third), (204, "")]);
        publish(tmp.path(), "77", &url, &notice).unwrap();
        let start = 1_800_000_000;
        call(tmp.path(), &url, &notice, &nova, start).unwrap();
        call(tmp.path(), &url, &notice, &both, start + BETWEEN_CALLS - 1).unwrap();
        let full = Notice { players: 4, ..notice.clone() };
        call(tmp.path(), &url, &full, &both, start + BETWEEN_CALLS).unwrap();
        call(tmp.path(), &url, &Notice { players: 2, ..notice }, &both, start + BETWEEN_CALLS).unwrap();

        let asked = asked.join().unwrap();
        let sent =
            |i: usize| -> Value { serde_json::from_str(asked[i].split_once("\r\n\r\n").unwrap().1).unwrap() };
        assert_eq!(
            sent(1)["content"],
            r"**Nova** is playing **Shadows of Evil** on Friday \*Night\*. There is room for 3 more."
        );
        let text = sent(2)["content"].as_str().unwrap().to_string();
        assert!(text.starts_with(r"**\@everyone** and **Moth** are playing"), "{text}");
        assert_eq!(sent(2)["allowed_mentions"]["parse"], json!([]));
        assert!(asked[3].starts_with("DELETE /api/webhooks/1/x/messages/72 "), "{}", asked[3]);
        // The message with the state is still the same one.
        let saved: Saved = fsutil::load_json(&file(tmp.path()));
        assert_eq!((saved.message.as_str(), saved.call.as_str()), ("71", "73"));
    }

    #[test]
    fn an_error_does_not_give_the_address_away() {
        let url = "http://127.0.0.1:1/api/webhooks/1/secret";
        let e = request("GET", url, None).unwrap_err().to_string();
        assert!(e.contains("cannot be reached") && !e.contains("secret"), "{e}");
    }

    #[test]
    fn waits_longer_after_each_error() {
        let mut shared = Shared::default();
        let what = || (hook(), Notice { online: true, ..Notice::default() });
        let start = Instant::now();
        let mut pauses = Vec::new();
        for _ in 0..8 {
            shared.sent(what(), Err(Error::other("no line")), start);
            pauses.push((shared.next.unwrap() - start).as_secs() / 60);
        }
        assert_eq!(pauses, [1, 2, 4, 8, 16, 32, 60, 60]);
        assert_eq!(shared.news.len(), 1, "said once");
        assert!(shared.shown.is_none());
        shared.sent(what(), Ok(()), start);
        assert_eq!(shared.news.len(), 2);
        assert_eq!((shared.failures, shared.shown.is_some(), shared.shown_at), (0, true, Some(start)));
    }
}

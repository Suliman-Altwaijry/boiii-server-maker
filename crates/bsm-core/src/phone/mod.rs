//! A page for the phone of the host: who is playing, a message to them, and
//! the server's start, stop, map and game rules, while the PC shows the game.
//!
//! It is off at first, and only for the home network: it listens at the PC's
//! address there, no router is asked to let anybody through, and it turns away
//! whoever comes from elsewhere. At home there are other people and devices
//! too, so nothing happens without the key in the link. The page signs with it
//! what it asks for; the key itself is never sent, and neither can anybody who
//! listens in the Wi-Fi send the same once more.

mod web;

use crate::changes::Change;
use crate::content;
use crate::error::{Error, Result};
use crate::firewall::{self, Answer};
use crate::icon::needs_the_host;
use crate::net::{self, AddrKind};
use crate::netcheck::{self, Firewall, Level};
use crate::rcon::{self, Player};
use crate::rules::{Choice, Rules, BOX_CONTENTS, HELP, WEAPON_SETS, WELCOME_LENGTH};
use crate::server::live::{in_words, Running};
use crate::server::{self, Env, State, Status};
use crate::settings::{Preset, Settings};
use crate::{autopilot, changes, crash, fsutil, lag, paths, presets};
use crate::{public, trusted, tunnel, visits};
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use web::{Page, Reply, Request};

/// Always the same one, so that a bookmark on the phone keeps working.
pub const PORT: u16 = 27080;

const PAGE: &str = include_str!("../../assets/phone.html");
/// For the phone's home screen.
const ICON: &[u8] = include_bytes!("../../../../assets/branding/icon.png");

/// The programs of this folder that can look after the server and so serve the page.
const PROGRAMS: [&str; 3] = ["BoiiiServerMaker.exe", "BoiiiServerMakerClassic.exe", "bsm.exe"];

/// The player list is kept fresh for so long after the phone has asked.
const WATCHED: Duration = Duration::from_secs(15);

/// So long the list of maps is good.
const MAPS_KEPT: Duration = Duration::from_secs(60);

/// Nobody reads more of what happened on a phone.
const MOST_TOLD: usize = 6;

/// Those who were banned last. The window shows all.
const MOST_BANNED: usize = 100;

/// Those who were here last.
const MOST_GUESTS_SHOWN: usize = 15;

/// Phones and browsers that are told apart.
const MOST_GUESTS: usize = 64;

fn key_file(data_dir: &Path) -> PathBuf {
    data_dir.join("phone-key.txt")
}

/// The secret in the link. Made when it is needed for the first time.
fn key(data_dir: &Path) -> Result<String> {
    let kept = fsutil::read(&key_file(data_dir)).unwrap_or_default();
    let kept = String::from_utf8_lossy(&kept).trim().to_string();
    if kept.len() == 32 && kept.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Ok(kept);
    }
    new_key(data_dir)
}

/// Every link that was given away before stops working.
pub fn new_key(data_dir: &Path) -> Result<String> {
    let key = rcon::new_password()?;
    std::fs::create_dir_all(data_dir)?;
    fsutil::write_whole(&key_file(data_dir), &key)?;
    Ok(key)
}

/// Where the phone finds this PC at home.
fn home() -> std::result::Result<Ipv4Addr, String> {
    if crate::router::is_trial() {
        return Ok(Ipv4Addr::LOCALHOST);
    }
    let all = net::addresses();
    let home = all.iter().find(|a| a.kind == AddrKind::Lan).map(|a| a.ip);
    home.ok_or_else(|| "This PC is in no home network at the moment, so your phone cannot reach it.".into())
}

/// The link for the phone, and the QR code for it. What is behind the # stays
/// in the phone.
pub fn code(data_dir: &Path) -> Result<(Vec<Vec<bool>>, String)> {
    let home = home().map_err(Error::Other)?;
    let link = format!("http://{home}:{}/#{}", Settings::load(data_dir).phone_port, key(data_dir)?);
    Ok((qr(&link), link))
}

/// The dark squares of a QR code, row by row.
fn qr(text: &str) -> Vec<Vec<bool>> {
    use qrcodegen::{QrCode, QrCodeEcc};
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Medium) else { return Vec::new() };
    (0..code.size()).map(|y| (0..code.size()).map(|x| code.get_module(x, y)).collect()).collect()
}

/// Lets the phone through the Windows Firewall, from the home network only.
/// Windows asks for permission if that takes a new rule.
pub fn let_in(log: &dyn Fn(&str)) -> Result<Answer> {
    if crate::router::is_trial() {
        return Ok(Answer::Added);
    }
    let folder = paths::exe_dir();
    let programs: Vec<PathBuf> =
        PROGRAMS.iter().map(|name| folder.join(name)).filter(|p| p.is_file()).collect();
    log("Reading the Windows firewall rules for this program...");
    // They are set together, so one tells about all.
    let Some(first) = programs.first() else { return Err(Error::other("The program was not found.")) };
    match netcheck::firewall_for_page(first) {
        Firewall::Allowed(_) | Firewall::Off => return Ok(Answer::Added),
        // Another firewall may be in its place. Windows asks by itself, if it has to.
        Firewall::Unknown(why) => {
            log(&format!(
                "The Windows Firewall could not be read ({why}). If your phone does not get the page, allow this \
                 program there."
            ));
            return Ok(Answer::Added);
        }
        Firewall::NoRule | Firewall::Blocked => {}
    }
    log("Asking Windows to let your phone through the firewall (Windows wants your permission)...");
    firewall::allow_page(&programs)
}

/// HMAC-SHA-256 (RFC 2104).
fn seal(key: &[u8], message: &[u8]) -> [u8; 32] {
    let mut block = [0u8; 64];
    if key.len() > block.len() {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let with = |pad: u8| Sha256::new_with_prefix(block.map(|b| b ^ pad));
    let inner = with(0x36).chain_update(message).finalize();
    with(0x5c).chain_update(inner).finalize().into()
}

/// Takes equally long wherever the difference is.
fn is_sealed(key: &str, message: &[u8], said: &str) -> bool {
    let right: String = seal(key.as_bytes(), message).iter().map(|b| format!("{b:02x}")).collect();
    right.len() == said.len() && right.bytes().zip(said.bytes()).fold(0, |all, (a, b)| all | (a ^ b)) == 0
}

/// What the page sends.
#[derive(Deserialize)]
struct Ask {
    /// The number of this opening of the page: older requests are worth nothing.
    n: String,
    /// The browser, a number it has thought up, and its count of requests.
    who: String,
    c: u64,
    #[serde(flatten)]
    wish: Wish,
}

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
enum Wish {
    Look,
    Maps,
    Say {
        text: String,
    },
    Kick {
        slot: u8,
        id: String,
    },
    Ban {
        slot: u8,
        id: String,
    },
    /// Somebody who has left already.
    BanGuest {
        id: String,
    },
    /// Somebody who was banned may join again.
    Unban {
        id: String,
    },
    /// Every game rule, and how it is set.
    Rules,
    /// Change one of them, by its name.
    Rule {
        name: String,
        value: String,
    },
    Start,
    Stop,
    /// Why it lags.
    Lag,
    /// The changes that need no restart, in the running game.
    Use,
    Restart,
    /// Play this map from now on.
    Play {
        map: String,
    },
    /// Play this preset from now on.
    Preset {
        name: String,
    },
}

const STARTING: &str = "Starting the server";
const LOOKING: &str = "Looking why it lags";

/// A start of the server from the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Start {
    Underway,
    /// It has just worked. This is said once.
    Done,
}

/// What happened lately, the newest last: when, what, and whether it is a
/// problem.
#[derive(Default, Clone)]
pub(crate) struct Told(Arc<Mutex<VecDeque<(u64, String, bool)>>>);

impl Told {
    fn all(&self) -> MutexGuard<'_, VecDeque<(u64, String, bool)>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Keeps a line of the log if it says what the server's keeper did, or
    /// what went wrong. Whoever did something with the phone knows that.
    pub fn hear(&self, line: &str) {
        let problem = needs_the_host(line);
        let did = || line.strip_prefix("--- ")?.strip_suffix(" ---").filter(|did| !did.starts_with(BY_PHONE));
        let Some(text) = problem.or_else(did).map(first_line) else { return };
        let mut all = self.all();
        // A router that does not answer says so again and again.
        all.retain(|(_, known, _)| known != text);
        all.push_back((autopilot::now(), text.to_string(), problem.is_some()));
        if all.len() > MOST_TOLD {
            all.pop_front();
        }
    }

    fn list(&self) -> Vec<Value> {
        let line = |(when, text, bad): &(u64, String, bool)| {
            // Behind "ERROR: " most go on in small letters.
            json!({ "when": autopilot::moment(*when), "text": capital(text), "bad": bad })
        };
        self.all().iter().rev().map(line).collect()
    }
}

const BY_PHONE: &str = "From the phone";

/// The others name files on the PC, or are the server's last output.
fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or_default().trim_end()
}

/// The text with a big letter in front.
fn capital(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().to_string()).unwrap_or_default() + letters.as_str()
}

fn in_short((level, text): &(Level, String)) -> Value {
    json!({ "bad": *level == Level::Warn, "text": text })
}

/// Every game rule with all that the page needs to show it.
fn shown(rules: &Rules) -> Value {
    let all = serde_json::to_value(rules).unwrap_or_default();
    let choices = |all: &[Choice]| -> Value {
        all.iter().map(|(id, title, _)| json!({ "id": id, "title": title })).collect()
    };
    let one = |(name, help): &(&str, &str)| {
        let title = changes::title_of(&format!("rules.{name}")).to_string();
        let mut rule = json!({ "name": name, "title": title, "help": capital(help), "value": all[name] });
        match *name {
            "weapon_set" => rule["choices"] = choices(&WEAPON_SETS),
            "box_contents" => rule["choices"] = choices(&BOX_CONTENTS),
            // 0 is the normal game, too.
            "start_round" => {
                (rule["value"], rule["least"], rule["most"]) =
                    (rules.start_round.max(1).into(), 1.into(), 100.into());
            }
            "afk_minutes" => (rule["least"], rule["most"]) = (0.into(), (24 * 60).into()),
            "welcome" => rule["most"] = WELCOME_LENGTH.into(),
            _ => {}
        }
        rule
    };
    HELP.iter().map(one).collect()
}

/// What the one who looks after the server sees.
#[derive(Default)]
struct View {
    state: String,
    /// Why nobody can join.
    trouble: Option<String>,
    map: String,
    port: u16,
    /// It was public the last time.
    was_public: bool,
    /// Its tunnel does not work.
    cut_off: bool,
    players: Vec<Player>,
    /// Why nobody can tell who is there.
    unknown: Option<String>,
}

#[derive(Default)]
struct Papers {
    view: View,
    /// The last request of each browser.
    counts: HashMap<String, u64>,
    asked: Option<Instant>,
    /// What is being done just now.
    job: Option<&'static str>,
    /// The server was started, and nobody has asked yet.
    started: bool,
    /// How the last one went, with a number to tell it from the one before.
    news: (u64, String, bool),
    /// For the log of the one who looks after the server.
    notes: Vec<String>,
    maps: Option<(Instant, Vec<(String, String)>)>,
    /// What was found last about the lag, and when.
    lag: Option<lag::Found>,
}

/// Between the page and the one who looks after the server.
struct Desk {
    data_dir: PathBuf,
    key: String,
    number: Mutex<String>,
    papers: Mutex<Papers>,
    told: Told,
}

type Done = std::result::Result<Value, String>;

impl Desk {
    fn papers(&self) -> MutexGuard<'_, Papers> {
        self.papers.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn env(&self) -> Env {
        Env::new(Settings::load(&self.data_dir), self.data_dir.clone(), Vec::new())
    }

    fn answer(self: &Arc<Self>, request: &Request) -> Reply {
        // Messengers hang something of their own on a link: /?from=chat
        let path = request.path.split('?').next().unwrap_or_default();
        match (request.method.as_str(), path) {
            ("GET", "/") => page(),
            ("GET", "/icon.png") => {
                Reply { status: 200, kind: "image/png", headers: String::new(), body: ICON.to_vec() }
            }
            ("POST", "/ask") => self.ask(request),
            _ => Reply::error(404, "There is nothing here."),
        }
    }

    fn ask(self: &Arc<Self>, request: &Request) -> Reply {
        if !is_sealed(&self.key, &request.body, &request.seal) {
            return Reply::error(403, "This link is not valid any more. Take the new one from the PC.");
        }
        let Ok(ask) = serde_json::from_slice::<Ask>(&request.body) else {
            return Reply::error(400, "The PC does not know this. Load the page again.");
        };
        let number = self.number.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
        if ask.n != number {
            return Reply::json(409, &json!({ "n": number }));
        }
        if !self.is_new(&ask) {
            return Reply::error(400, "This was asked before.");
        }
        match self.grant(ask.wish) {
            Ok(value) => Reply::json(200, &value),
            Err(why) => Reply::json(200, &json!({ "error": why })),
        }
    }

    /// False if somebody sends again what was sent before.
    fn is_new(&self, ask: &Ask) -> bool {
        let mut papers = self.papers();
        let known = papers.counts.get(&ask.who).copied();
        if ask.who.len() > 40 || known.is_some_and(|last| ask.c <= last) {
            return false;
        }
        if known.is_none() && papers.counts.len() >= MOST_GUESTS {
            // Nobody may be forgotten under the same number.
            let Ok(number) = rcon::new_password() else { return false };
            *self.number.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = number;
            papers.counts.clear();
        }
        papers.counts.insert(ask.who.clone(), ask.c);
        true
    }

    fn grant(self: &Arc<Self>, wish: Wish) -> Done {
        let done = |result: Result<()>| result.map(|()| json!({})).map_err(|e| e.to_string());
        match wish {
            Wish::Look => Ok(self.look()),
            Wish::Maps => {
                let maps = self.maps();
                let maps: Vec<Value> =
                    maps.iter().map(|(name, title)| json!({ "name": name, "title": title })).collect();
                let settings = self.env().settings;
                Ok(json!({ "maps": maps, "map": settings.map, "presets": self.presets(&settings) }))
            }
            Wish::Say { text } => done(server::console(&self.env()).and_then(|console| console.say(&text))),
            Wish::Kick { slot, id } => done(self.kick(slot, &id, false)),
            Wish::Ban { slot, id } => done(self.kick(slot, &id, true)),
            Wish::BanGuest { id } => done(self.ban_guest(&id)),
            Wish::Unban { id } => done(self.unban(&id)),
            Wish::Rules => Ok(json!({ "rules": shown(&self.env().settings.rules) })),
            Wish::Rule { name, value } => self
                .set_rule(&name, &value)
                .map(|rules| json!({ "rules": shown(&rules) }))
                .map_err(|e| e.to_string()),
            Wish::Start => self.work(STARTING, |env, log| {
                server::validate_settings(&env.settings)?;
                server::start(env, log).map(drop)
            }),
            Wish::Stop => self.work("Stopping the server", |env, log| public::stop(env, log).map(drop)),
            Wish::Lag => {
                let desk = self.clone();
                self.work(LOOKING, move |env, log| {
                    let found = lag::look(env, log)?;
                    log(&netcheck::format_findings(&found));
                    desk.papers().lag = Some((autopilot::now(), found));
                    Ok(())
                })
            }
            Wish::Use => self.work("Using the changes", |env, log| server::live::use_now(env, log).map(drop)),
            Wish::Restart => self.work("Restarting the server", server::restart),
            Wish::Play { map } => {
                if !self.maps().iter().any(|(name, _)| *name == map) {
                    return Err("This map is not on the PC.".into());
                }
                self.play("Changing the map", move |settings, _| {
                    settings.choose_map(&map);
                })
            }
            Wish::Preset { name } => {
                let Some(preset) = self.env().settings.presets.remove(&name) else {
                    return Err("This preset is not on the PC any more.".into());
                };
                self.play("Changing to a preset", move |settings, log| {
                    log(&format!("Preset: {name}"));
                    settings.apply_preset(&preset);
                })
            }
        }
    }

    /// Plays something else from now on, also when the server is stopped.
    fn play(
        self: &Arc<Self>,
        title: &'static str,
        choose: impl FnOnce(&mut Settings, &dyn Fn(&str)) + Send + 'static,
    ) -> Done {
        let stopped = self.papers().view.state == "stopped";
        self.work(if stopped { STARTING } else { title }, move |env, log| {
            let mut settings = env.settings.clone();
            choose(&mut settings, log);
            // That would be a game on another map.
            settings.continue_save.clear();
            settings.sanitize();
            server::validate_settings(&settings)?;
            let env = Env::discover(settings);
            // Before anything stops: is all of it on this PC?
            content::select_list(&env.content(), &env.settings.play_list(), &env.settings.mod_id)?;
            env.settings.save(&env.data_dir)?;
            server::restart(&env, log)
        })
    }

    /// Every preset, with what is in it.
    fn presets(&self, settings: &Settings) -> Vec<Value> {
        let maps = self.maps();
        let one = |(name, preset): (&String, &Preset)| {
            let there = maps.iter().find(|(map, _)| *map == preset.map).map(|(_, title)| title.as_str());
            let map = there.or(content::official_title(&preset.map)).unwrap_or(&preset.map);
            let with = presets::in_words(preset, settings).join(", ");
            json!({ "name": name, "map": map, "with": with, "there": there.is_some() })
        };
        settings.presets.iter().map(one).collect()
    }

    fn look(&self) -> Value {
        let env = self.env();
        let mut papers = self.papers();
        papers.asked = Some(Instant::now());
        let titles = papers.maps.as_ref().map(|(_, maps)| maps.as_slice()).unwrap_or_default();
        let title = titles.iter().find(|(name, _)| *name == papers.view.map).map(|(_, title)| title.as_str());
        let title = title.or(content::official_title(&papers.view.map)).unwrap_or(&papers.view.map);
        let players: Vec<Value> = papers
            .view
            .players
            .iter()
            .filter(|p| !p.is_bot())
            .map(|p| json!({ "slot": p.slot, "id": p.id, "name": p.name, "ping": p.ping }))
            .collect();
        let banned = rcon::banned(&self.data_dir);
        let known = |id: &str| {
            let mut ids = banned.iter().map(|b| &b.id).chain(papers.view.players.iter().map(|p| &p.id));
            ids.any(|other| trusted::is_same(other, id))
        };
        let visits = visits::list(&self.data_dir);
        let gone = visits::guests(visits.iter()).into_iter().filter(|visit| !known(&visit.id));
        let guests: Vec<Value> = gone
            .take(MOST_GUESTS_SHOWN)
            .map(|v| json!({ "id": v.id, "name": v.name, "when": v.when() }))
            .collect();
        let banned = banned.iter().rev().take(MOST_BANNED);
        let banned: Vec<Value> = banned
            .map(|b| json!({ "id": b.id, "name": b.name, "when": autopilot::moment(b.when) }))
            .collect();
        let open = public::current(&env);
        let running = papers.view.state != "stopped";
        let runs = running.then(|| server::live::running(&env)).flatten();
        // What is on now, not what was changed since.
        let met = runs.as_ref().map_or_else(|| env.settings.clone(), |runs| runs.met(&env.settings));
        let changed = |which: fn(&Running, &Settings) -> Vec<String>| {
            runs.as_ref().map(|runs| in_words(&which(runs, &env.settings))).unwrap_or_default()
        };
        json!({
            "name": met.server_name,
            "state": papers.view.state,
            "map": title,
            "players": players,
            "banned": banned,
            "guests": guests,
            "room": met.max_players,
            "rules": met.rules.summary().join(", "),
            // The server runs with other settings than those of now.
            "ready": changed(Running::can_use),
            "waits": changed(Running::waiting),
            "unknown": papers.view.unknown,
            "trouble": papers.view.trouble,
            "told": self.told.list(),
            "again": !running && papers.view.was_public,
            "public": open.is_some() || env.settings.tunnel_address().is_some(),
            "cut_off": papers.view.cut_off,
            "invite": running.then(|| invite(&met, open.as_ref(), papers.view.port)),
            "lag": papers.lag.as_ref().filter(|_| papers.view.state == "running").map(|(when, found)| json!({
                "when": autopilot::moment(*when),
                "found": found.iter().map(in_short).collect::<Vec<_>>(),
            })),
            "looks": papers.job == Some(LOOKING),
            "job": papers.job,
            "news": { "number": papers.news.0, "text": papers.news.1, "bad": papers.news.2 },
        })
    }

    /// Name and title of every map on this PC.
    fn maps(&self) -> Vec<(String, String)> {
        if let Some((_, maps)) = self.papers().maps.as_ref().filter(|(when, _)| when.elapsed() < MAPS_KEPT) {
            return maps.clone();
        }
        // Looks through all folders of the Workshop.
        let found = Env::discover(Settings::load(&self.data_dir)).content().maps;
        let maps: Vec<_> = found.into_iter().map(|m| (m.name, m.title)).collect();
        self.papers().maps = Some((Instant::now(), maps.clone()));
        maps
    }

    fn kick(&self, slot: u8, id: &str, ban: bool) -> Result<()> {
        let player = self.papers().view.players.iter().find(|p| p.slot == slot && p.id == id).cloned();
        let player = player.ok_or_else(|| Error::other("This player is not in the game any more."))?;
        let env = self.env();
        if ban {
            rcon::ban(&env.data_dir, &player)?;
        }
        server::console(&env)?.kick(&player)?;
        let what = if ban { "banned" } else { "removed from the game" };
        let mut papers = self.papers();
        papers.view.players.retain(|p| *p != player);
        papers.notes.push(format!("{BY_PHONE}: {} was {what}.", player.name));
        Ok(())
    }

    fn ban_guest(&self, id: &str) -> Result<()> {
        let mut papers = self.papers();
        let visits = visits::list(&self.data_dir);
        let guest = visits.iter().find(|visit| visit.id == id);
        let guest = guest.ok_or_else(|| Error::other("Nobody remembers this player any more."))?;
        rcon::ban_id(&self.data_dir, &guest.id, &guest.name)?;
        papers.notes.push(format!("{BY_PHONE}: {} was banned.", guest.name));
        Ok(())
    }

    fn unban(&self, id: &str) -> Result<()> {
        let mut papers = self.papers();
        let banned = rcon::banned(&self.data_dir).into_iter().find(|banned| banned.id == id);
        // Somebody at the PC may have been faster.
        let Some(banned) = banned else { return Ok(()) };
        rcon::unban(&self.data_dir, id)?;
        papers.notes.push(format!("{BY_PHONE}: {} may join again.", banned.name));
        Ok(())
    }

    /// Returns all of them: some hang together.
    fn set_rule(&self, name: &str, value: &str) -> Result<Rules> {
        // Two phones at the same time would undo each other.
        let mut papers = self.papers();
        let before = Settings::load(&self.data_dir);
        let mut settings = before.clone();
        settings.rules.set(name, value).map_err(|e| {
            // It is meant for those who typed the name of the rule.
            Error::Other(e.to_string().replace(name, changes::title_of(&format!("rules.{name}"))))
        })?;
        if let Some(change) = Change::between(&before, &settings) {
            settings.save(&self.data_dir)?;
            papers
                .notes
                .extend(change.lines(&str::to_string).iter().map(|line| format!("{BY_PHONE}: {line}")));
        }
        Ok(settings.rules)
    }

    /// For what takes longer than anybody waits for an answer.
    fn work(
        self: &Arc<Self>,
        title: &'static str,
        work: impl FnOnce(&Env, &dyn Fn(&str)) -> Result<()> + Send + 'static,
    ) -> Done {
        let mut papers = self.papers();
        if let Some(job) = papers.job {
            return Err(format!("The PC is not ready yet: {job}..."));
        }
        papers.job = Some(title);
        // After a restart or on another map it may be different.
        papers.lag = None;
        papers.notes.push(format!("--- {BY_PHONE}: {title} ---"));
        drop(papers);
        let desk = self.clone();
        std::thread::spawn(move || {
            let log = |line: &str| desk.papers().notes.push(line.to_string());
            let done = crash::contained(|| work(&Env::discover(Settings::load(&desk.data_dir)), &log));
            let mut papers = desk.papers();
            let (text, bad) = match done.and_then(|done| done) {
                Ok(()) => {
                    papers.started |= title == STARTING;
                    // What was found is on the page.
                    let said = if title == LOOKING { String::new() } else { format!("{title}: done") };
                    (said, false)
                }
                Err(e) => {
                    papers.notes.push(format!("ERROR: {e}"));
                    (first_line(&e.to_string()).to_string(), true)
                }
            };
            papers.news = (papers.news.0 + 1, text, bad);
            papers.job = None;
        });
        Ok(json!({}))
    }
}

fn page() -> Reply {
    // Only this one script may run, whatever a player calls themselves.
    let Ok(once) = rcon::new_password() else { return Reply::error(500, "Try again.") };
    let headers = format!(
        "Content-Security-Policy: default-src 'none'; script-src 'nonce-{once}'; style-src 'nonce-{once}'; \
         connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'\r\n"
    );
    Reply {
        status: 200,
        kind: "text/html; charset=utf-8",
        headers,
        body: PAGE.replace("{once}", &once).into_bytes(),
    }
}

/// The command that friends join with.
fn invite(settings: &Settings, open: Option<&public::Opening>, port: u16) -> String {
    let public = open.map(|open| open.address.as_str());
    if let Some(address) = settings.tunnel_address().or(public) {
        return net::connect_to(address, &settings.password);
    }
    let all = net::addresses();
    let ip = net::preferred(&all).map_or(Ipv4Addr::LOCALHOST, |a| a.ip);
    net::connect_command(&ip.to_string(), port, &settings.password)
}

/// Whether the page can be reached.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Reach {
    #[default]
    Off,
    Open,
    /// It is switched on, but this is in the way.
    Closed(String),
}

/// Belongs to the one who looks after the server.
#[derive(Default)]
pub(crate) struct Phone {
    open: Option<(Page, Arc<Desk>)>,
    reach: Reach,
    /// Kept while the page is closed, too.
    pub told: Told,
}

impl Phone {
    /// Whether the server is being started from the phone, or just was.
    pub fn start(&self) -> Option<Start> {
        let mut papers = self.open.as_ref()?.1.papers();
        if papers.job == Some(STARTING) {
            return Some(Start::Underway);
        }
        std::mem::take(&mut papers.started).then_some(Start::Done)
    }

    /// Opens or closes the page. Returns true if a phone is looking at it.
    pub fn look(&mut self, env: &Env, status: &Status, was_public: bool, log: &dyn Fn(&str)) -> bool {
        let before = std::mem::take(&mut self.reach);
        self.reach = match env.settings.phone {
            false => Reach::Off,
            true => match self.keep_open(env) {
                Ok(()) => Reach::Open,
                Err(why) => Reach::Closed(why),
            },
        };
        if self.reach != Reach::Open {
            self.open = None;
        }
        if self.reach != before {
            match &self.reach {
                Reach::Off => log("The page for your phone is closed."),
                Reach::Open => log("The page for your phone is open, for your home network."),
                Reach::Closed(why) => log(&format!("The page for your phone does not open. {why}")),
            }
        }
        let Some((_, desk)) = &self.open else { return false };
        let mut papers = desk.papers();
        let notes = std::mem::take(&mut papers.notes);
        let watched = papers.asked.is_some_and(|asked| asked.elapsed() < WATCHED);
        drop(papers);
        notes.iter().for_each(|note| log(note));
        self.see(env, status, was_public);
        watched
    }

    /// Puts down for the page how the server is.
    fn see(&self, env: &Env, status: &Status, was_public: bool) {
        let Some((_, desk)) = &self.open else { return };
        let mut papers = desk.papers();
        let up = status.state == State::Running && status.stopped_by.is_none();
        let cut_off = tunnel::trouble(env, status.port).filter(|_| up);
        papers.view.cut_off = cut_off.is_some();
        papers.view.trouble = match &status.stopped_by {
            Some(culprit) => Some(culprit.explain()),
            None => status.closed(false).or_else(|| status.trouble(Duration::ZERO)).or(cut_off),
        };
        papers.view.state = match status.state {
            // It answers, but there is no map any more.
            State::Running | State::Starting if status.stopped_by.is_some() => "broken",
            State::Running => "running",
            State::Starting => "starting",
            State::Stopped => "stopped",
        }
        .into();
        papers.view.map = status.info.get("mapname").unwrap_or(&env.settings.map).clone();
        papers.view.port = status.port;
        papers.view.was_public = was_public;
        if status.state != State::Running {
            (papers.view.players, papers.view.unknown) = (Vec::new(), None);
        }
    }

    fn keep_open(&mut self, env: &Env) -> std::result::Result<(), String> {
        let address = SocketAddrV4::new(home()?, env.settings.phone_port);
        let key = key(&env.data_dir).map_err(|e| e.to_string())?;
        if self.open.as_ref().is_some_and(|(page, desk)| page.address == address && desk.key == key) {
            return Ok(());
        }
        self.open = None;
        self.open = Some(open_at(address, env.data_dir.clone(), key, self.told.clone())?);
        Ok(())
    }

    /// Who is in the game, as far as that was looked up.
    pub fn show(&self, players: &std::result::Result<Vec<Player>, String>) {
        let Some((_, desk)) = &self.open else { return };
        let mut papers = desk.papers();
        match players {
            Ok(players) => (papers.view.players, papers.view.unknown) = (players.clone(), None),
            Err(why) => papers.view.unknown = Some(why.clone()),
        }
    }

    /// It lagged, and this is why.
    pub fn show_lag(&self, found: Option<&lag::Found>) {
        if let Some((_, desk)) = &self.open {
            desk.papers().lag = found.cloned();
        }
    }

    pub fn close(&mut self) {
        (self.open, self.reach) = (None, Reach::Off);
    }

    pub fn reach(&self) -> &Reach {
        &self.reach
    }
}

fn open_at(
    address: SocketAddrV4,
    data_dir: PathBuf,
    key: String,
    told: Told,
) -> std::result::Result<(Page, Arc<Desk>), String> {
    let number = Mutex::new(rcon::new_password().map_err(|e| e.to_string())?);
    let desk = Arc::new(Desk { data_dir, key, number, papers: Mutex::default(), told });
    let asked = desk.clone();
    let page = Page::open(address, Arc::new(move |request: &Request| asked.answer(request)));
    Ok((
        page.map_err(|e| format!("Another program may be using port {} of this PC ({e}).", address.port()))?,
        desk,
    ))
}

#[cfg(test)]
mod tests;

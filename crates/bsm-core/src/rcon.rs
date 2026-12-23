//! Talks to the running server through its remote console ("rcon"): who is
//! playing, removing a player, a message to everybody.
//!
//! BOIII takes these commands from anyone who sends the right password, over
//! the same UDP port the players use. The server always gets a long random one
//! ([`new_password`]), different at every start and known only to this PC.

use crate::content::clean_title;
use crate::error::{Error, Result};
use crate::fsutil;
use crate::trusted;
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};

/// The server ignores commands that come faster than this.
const PAUSE: Duration = Duration::from_millis(if cfg!(test) { 5 } else { 1100 });
const TIMEOUT: Duration = Duration::from_millis(if cfg!(test) { 300 } else { 1500 });
const HEADER: [u8; 4] = [0xFF; 4];
/// The longest message sent to the players.
pub const MAX_MESSAGE: usize = 120;

/// Short words without letters that are easy to mix up.
const WORDS: [&str; 64] = [
    "amber", "apple", "arrow", "bacon", "banjo", "beach", "bison", "brave", "bread", "cabin", "camel",
    "candy", "cedar", "chess", "cloud", "cobra", "comet", "coral", "crane", "delta", "diner", "eagle",
    "ember", "fable", "fancy", "ferry", "flame", "forest", "ghost", "grape", "happy", "honey", "horse",
    "jelly", "koala", "lemon", "maple", "melon", "metal", "mango", "ninja", "north", "ocean", "olive",
    "otter", "panda", "pearl", "piano", "pizza", "puma", "raven", "river", "robot", "salsa", "scout",
    "shark", "spice", "storm", "sunny", "tiger", "tulip", "wagon", "whale", "zebra",
];

/// A server password that people can say to each other: `tiger-cloud-482`.
pub fn easy_password() -> Result<String> {
    let bytes = random()?;
    let word = |b: u8| WORDS[usize::from(b) % WORDS.len()];
    let number = u16::from_le_bytes([bytes[2], bytes[3]]) % 900 + 100;
    Ok(format!("{}-{}-{number}", word(bytes[0]), word(bytes[1])))
}

/// 128 random bits as text.
pub fn new_password() -> Result<String> {
    Ok(random()?.iter().map(|b| format!("{b:02x}")).collect())
}

fn random() -> Result<[u8; 16]> {
    let mut bytes = [0u8; 16];
    let status = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            bytes.as_mut_ptr(),
            bytes.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(Error::other(format!("Windows gave no random numbers (code 0x{status:08X}).")));
    }
    Ok(bytes)
}

/// The last `rcon_password` a config text sets, if it is not empty: people
/// who use their own admin tool put one into their config.
pub fn password_in(config: &str) -> Option<String> {
    let mut found = None;
    for line in config.lines() {
        let mut words = line.split("//").next().unwrap_or_default().split_whitespace();
        let set = words.next().is_some_and(|w| ["set", "seta", "sets"].contains(&w.to_lowercase().as_str()));
        if set && words.next().is_some_and(|w| w.eq_ignore_ascii_case("rcon_password")) {
            found =
                Some(words.next().unwrap_or_default().trim_end_matches(';').trim_matches('"').to_string());
        }
    }
    found.filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_graphic() && !"\"\\;".contains(c)))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Player {
    /// The server's number for the player while they are in.
    pub slot: u8,
    /// Stays the same when the player leaves and comes back.
    pub id: String,
    pub name: String,
    /// None while the player is still connecting.
    pub ping: Option<u32>,
    /// Where they connect from. Shown nowhere and kept nowhere (see [`crate::reached`]).
    pub from: Option<Ipv4Addr>,
}

impl Player {
    pub fn is_bot(&self) -> bool {
        is_bot(&self.id)
    }
}

fn is_bot(id: &str) -> bool {
    id.starts_with("bot")
}

/// Reads the server's answer to `status`:
///
/// ```text
/// num score ping xuid             name             address                  qport
/// --- ----- ---- ---------------- ---------------- ------------------------ ------
///   0   500   45  11000010a2b3c4d Player One       203.0.113.7:3074          12345
/// ```
pub fn parse_status(text: &str) -> Vec<Player> {
    let rows = text.lines().skip_while(|l| !l.trim_start().starts_with("---")).skip(1);
    rows.filter_map(parse_row).collect()
}

fn parse_row(line: &str) -> Option<Player> {
    let mut rest = line.trim();
    let mut word = || {
        let (word, after) = rest.split_once(char::is_whitespace)?;
        rest = after.trim_start();
        Some(word)
    };
    let slot = word()?.parse().ok()?;
    word()?.parse::<i64>().ok()?; // score
    let ping = word()?;
    // Gone already; the server keeps the number for a moment.
    if ping == "ZMBI" {
        return None;
    }
    let id = word()?;
    if !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    // A name can hold spaces and even look like an address; the last two words cannot be faked.
    let (rest, qport) = rest.rsplit_once(char::is_whitespace)?;
    qport.parse::<i64>().ok()?;
    let rest = rest.trim_end();
    let (name, address) = rest.rsplit_once(char::is_whitespace).unwrap_or(("", rest));
    let from = address.split(':').next().and_then(|ip| ip.parse().ok());
    Some(Player { slot, id: id.to_lowercase(), name: clean_title(name), ping: ping.parse().ok(), from })
}

/// What is left of a message once everything is gone that means something to
/// the console.
pub fn clean_message(text: &str) -> String {
    let plain: String = text.chars().filter(|c| !c.is_control() && !"\"\\;%".contains(*c)).collect();
    plain.trim().chars().take(MAX_MESSAGE).collect()
}

/// The remote console of one running server.
#[derive(Debug, Clone)]
pub struct Rcon {
    port: u16,
    password: String,
}

impl Rcon {
    pub fn new(port: u16, password: impl Into<String>) -> Self {
        Rcon { port, password: password.into() }
    }

    /// Runs one console command on the server and returns what it printed.
    pub fn send(&self, command: &str) -> Result<String> {
        // One after another, for every part of this program.
        static LAST: Mutex<Option<Instant>> = Mutex::new(None);
        let mut last = LAST.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        for _ in 0..2 {
            if let Some(last) = *last {
                std::thread::sleep(PAUSE.saturating_sub(last.elapsed()));
            }
            let answer = self.ask(command);
            *last = Some(Instant::now());
            if let Some(answer) = answer {
                return Ok(answer);
            }
        }
        Err(Error::other("The server does not answer to commands. Is the map still loading?"))
    }

    fn ask(&self, command: &str) -> Option<String> {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
        // Connected: only this server's answers come through.
        socket.connect((Ipv4Addr::LOCALHOST, self.port)).ok()?;
        socket.set_read_timeout(Some(TIMEOUT)).ok()?;
        let mut packet = HEADER.to_vec();
        packet.extend_from_slice(format!("rcon \"{}\" {command}", self.password).as_bytes());
        socket.send(&packet).ok()?;
        let mut buffer = vec![0u8; 65_535];
        let length = socket.recv(&mut buffer).ok()?;
        let text = String::from_utf8_lossy(buffer[..length].strip_prefix(&HEADER)?).to_string();
        Some(text.strip_prefix("print")?.trim_start().trim_end_matches('\0').to_string())
    }

    pub fn players(&self) -> Result<Vec<Player>> {
        Ok(parse_status(&self.send("status")?))
    }

    /// Removes a player from the game. They can come back unless they are
    /// banned or the server has a password they do not know.
    pub fn kick(&self, player: &Player) -> Result<()> {
        // Somebody else may have the number by now.
        let there = |players: &[Player]| players.iter().any(|p| p.slot == player.slot && p.id == player.id);
        if !there(&self.players()?) {
            return Err(Error::Other(format!("{} is not in the game any more.", player.name)));
        }
        self.send(&format!("clientkick {}", player.slot))?;
        if there(&self.players()?) {
            return Err(Error::Other(format!("The server did not remove {}.", player.name)));
        }
        Ok(())
    }

    /// Shows a message to everybody in the game.
    pub fn say(&self, text: &str) -> Result<()> {
        let text = clean_message(text);
        if text.is_empty() {
            return Err(Error::other("The message is empty."));
        }
        self.send(&format!("say {text}")).map(drop)
    }
}

/// Somebody who is removed whenever they join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Banned {
    pub id: String,
    pub name: String,
    /// Seconds since 1970.
    pub when: u64,
}

fn banned_file(data_dir: &Path) -> PathBuf {
    data_dir.join("banned.json")
}

pub fn banned(data_dir: &Path) -> Vec<Banned> {
    fsutil::load_json(&banned_file(data_dir))
}

fn store_banned(data_dir: &Path, list: &[Banned]) -> Result<()> {
    crate::error::io_ctx(std::fs::create_dir_all(data_dir), "create", data_dir)?;
    fsutil::write_whole(&banned_file(data_dir), &serde_json::to_string_pretty(list)?)
}

/// Puts a player on the list. Whoever looks after the server removes them each
/// time they join, and now if they are there.
pub fn ban(data_dir: &Path, player: &Player) -> Result<()> {
    ban_id(data_dir, &player.id, &player.name)
}

/// The same for somebody who is not there any more.
pub fn ban_id(data_dir: &Path, id: &str, name: &str) -> Result<()> {
    if is_bot(id) {
        return Err(Error::other("A bot cannot be banned."));
    }
    let mut list = banned(data_dir);
    list.retain(|b| !trusted::is_same(&b.id, id));
    let when = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    list.push(Banned { id: id.into(), name: name.into(), when });
    store_banned(data_dir, &list)
}

pub fn unban(data_dir: &Path, id: &str) -> Result<()> {
    let mut list = banned(data_dir);
    list.retain(|b| !trusted::is_same(&b.id, id));
    store_banned(data_dir, &list)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    const STATUS: &str = "\
map: zm_zod
num score ping xuid             name             address                  qport  
--- ----- ---- ---------------- ---------------- ------------------------ ------ 
  0   500   45  11000010a2b3c4d Player One^7       203.0.113.7:3074          12345
  1     0 CNCT  11000010FFFFFFF ^1Red              198.51.100.9:27017        -4321
  2  1200    0             bot0 Bot                0.0.0.0:0                     0
  3     0 ZMBI  1100001000000ff Gone             198.51.100.9:27017         4321
 11    -5  999  1100001000000aa 9 0 0 aa 1.2.3.4:5 6 192.0.2.1:3074          77
";

    #[test]
    fn easy_passwords_can_be_used() {
        let password = easy_password().unwrap();
        assert!((13..=17).contains(&password.len()) && password.matches('-').count() == 2, "{password}");
        assert_ne!(password, easy_password().unwrap());
        let settings = crate::settings::Settings { password, ..Default::default() };
        crate::server::validate_settings(&settings).unwrap();
    }

    #[test]
    fn reads_the_player_list() {
        let players = parse_status(STATUS);
        let brief: Vec<_> =
            players.iter().map(|p| (p.slot, p.id.as_str(), p.name.as_str(), p.ping)).collect();
        assert_eq!(
            brief,
            [
                (0, "11000010a2b3c4d", "Player One", Some(45)),
                (1, "11000010fffffff", "Red", None),
                (2, "bot0", "Bot", Some(0)),
                (11, "1100001000000aa", "9 0 0 aa 1.2.3.4:5 6", Some(999)),
            ]
        );
        assert!(players[2].is_bot() && !players[0].is_bot());
        // Not the address that somebody has in their name.
        let from = |ip: [u8; 4]| Some(Ipv4Addr::from(ip));
        assert_eq!((players[0].from, players[3].from), (from([203, 0, 113, 7]), from([192, 0, 2, 1])));
        assert_eq!(parse_status("Server is not running.\n"), []);
        assert_eq!(parse_status("--- ---\nrubbish\n 1 2\n 1 2 3 4\n"), []);
        // Somebody without a name can still be removed.
        let nameless = "---\n  3 0 50 1100001000000bb  192.0.2.1:3074 77\n";
        assert_eq!(parse_status(nameless).first().map(|p| (p.slot, p.name.as_str())), Some((3, "")));
    }

    #[test]
    fn passwords_are_long_and_never_repeat() {
        let (a, b) = (new_password().unwrap(), new_password().unwrap());
        assert!(a != b && a.len() == 32 && a.chars().all(|c| c.is_ascii_hexdigit()), "{a} {b}");
    }

    #[test]
    fn finds_the_password_of_another_admin_tool() {
        let own = "// set rcon_password \"old\"\nset sv_x \"1\"\nset rcon_password \"first\"\n  SET RCON_PASSWORD second; // mine\n";
        assert_eq!(password_in(own).as_deref(), Some("second"));
        assert_eq!(password_in("set rcon_password \"\"\n"), None, "an empty one is none");
        assert_eq!(password_in("set rcon_password\n"), None);
        assert_eq!(password_in("set rcon_password \"a\"\nset rcon_password \"\"\n"), None);
        assert_eq!(password_in(""), None);
    }

    #[test]
    fn a_message_cannot_carry_a_command() {
        assert_eq!(clean_message("  back in 5\"; quit \n"), "back in 5 quit");
        assert_eq!(clean_message("\";\n"), "");
        assert_eq!(clean_message(&"é".repeat(500)).chars().count(), MAX_MESSAGE);
    }

    /// A server that knows `status`, `clientkick` and `say`, and like the real
    /// one stays silent on a wrong password.
    fn fake_server(rows: Vec<(u8, &'static str)>, obeys: bool) -> (u16, Arc<Mutex<Vec<String>>>) {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = socket.local_addr().unwrap().port();
        let heard = Arc::new(Mutex::new(Vec::new()));
        let log = heard.clone();
        std::thread::spawn(move || {
            let mut rows = rows;
            let mut buffer = [0u8; 2048];
            while let Ok((n, from)) = socket.recv_from(&mut buffer) {
                let text = String::from_utf8_lossy(&buffer[4..n]).to_string();
                let Some(command) = text.strip_prefix("rcon \"secret\" ") else { continue };
                log.lock().unwrap().push(command.to_string());
                let mut answer = HEADER.to_vec();
                answer.extend(b"print ");
                if command == "status" {
                    answer.extend(b"num score ping\n--- ----- ----\n");
                    for (slot, id) in &rows {
                        answer.extend(format!("{slot} 0 40 {id} Name 192.0.2.1:3074 7\n").bytes());
                    }
                } else if let Some(slot) = command.strip_prefix("clientkick ").filter(|_| obeys) {
                    rows.retain(|r| r.0.to_string() != slot);
                }
                let _ = socket.send_to(&answer, from);
            }
        });
        (port, heard)
    }

    #[test]
    fn kicks_the_right_player_or_nobody() {
        let (port, heard) = fake_server(vec![(0, "aa"), (1, "bb")], true);
        let server = Rcon::new(port, "secret");
        let players = server.players().unwrap();
        server.kick(&players[1]).unwrap();
        assert_eq!(server.players().unwrap(), players[..1]);

        // The slot belongs to somebody else by now.
        let gone = Player { id: "cc".into(), ..players[0].clone() };
        assert!(server.kick(&gone).unwrap_err().to_string().contains("not in the game"));
        let kicks: Vec<_> =
            heard.lock().unwrap().iter().filter(|c| c.starts_with("clientkick")).cloned().collect();
        assert_eq!(kicks, ["clientkick 1"]);
    }

    #[test]
    fn a_server_that_does_not_obey_or_answer_is_an_error() {
        let (port, _) = fake_server(vec![(0, "aa")], false);
        let server = Rcon::new(port, "secret");
        let player = server.players().unwrap().remove(0);
        assert!(server.kick(&player).unwrap_err().to_string().contains("did not remove"));
        assert!(Rcon::new(port, "wrong").players().unwrap_err().to_string().contains("does not answer"));
        assert!(server.say(" ; ").is_err());
    }

    #[test]
    fn bans_are_kept_and_lifted() {
        let tmp = tempfile::tempdir().unwrap();
        let player = Player { slot: 1, id: "aa".into(), name: "Old".into(), ping: None, from: None };
        ban(tmp.path(), &player).unwrap();
        ban(tmp.path(), &Player { name: "New".into(), ..player.clone() }).unwrap();
        let list = banned(tmp.path());
        assert_eq!(
            list.iter().map(|b| (b.id.as_str(), b.name.as_str())).collect::<Vec<_>>(),
            [("aa", "New")]
        );
        assert!(ban(tmp.path(), &Player { id: "bot0".into(), ..player }).is_err());
        unban(tmp.path(), "aa").unwrap();
        assert_eq!(banned(tmp.path()), []);
        ban_id(tmp.path(), "aa", "Gone").unwrap();
        ban_id(tmp.path(), "00aa", "Gone").unwrap();
        assert_eq!(banned(tmp.path()).len(), 1, "one player, written in two ways");
        unban(tmp.path(), "aa").unwrap();
        assert_eq!(banned(tmp.path()), []);
    }
}

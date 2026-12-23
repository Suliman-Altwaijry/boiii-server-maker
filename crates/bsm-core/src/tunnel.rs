//! Whether the tunnel works, for a server whose friends come through one. Its
//! program is somebody else's and can be closed, or lead to another port, and
//! nothing here would show it. But unlike the public address of a home, a
//! tunnel can be tried from this PC: the question goes out to its service and
//! comes back in, the same way that players take.

use crate::server::{Env, State, Status};
use crate::{autopilot, fsutil, net, public};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

/// Between two looks.
const EVERY: Duration = Duration::from_secs(60);
/// After one without an answer: a packet can get lost.
const SOON: Duration = Duration::from_secs(15);
/// For one answer. The way is long: out to the service and back in.
const PATIENCE: Duration = Duration::from_millis(1500);
const TRIES: usize = 3;
/// Seconds. What was found is written down again after that, and counts for
/// three times as long.
const NOTE: u64 = 300;

/// Where to get a tunnel: its program, and the page that lists one's tunnels
/// (it asks to sign in first).
pub const PROGRAM_PAGE: &str = "https://playit.gg/download/windows";
pub const TUNNELS_PAGE: &str = "https://playit.gg/account/tunnels";

/// How to get a tunnel to the server on this port. What is left after that is
/// to copy its address into this program.
pub fn steps(port: u16) -> [String; 2] {
    [
        "Get playit (free) for this PC, run it, and sign in with the link that it shows.".into(),
        format!(
            "Create a tunnel on its website: choose this PC and \"Custom UDP\", with {port} as the port of your \
             server."
        ),
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Answer {
    Works,
    Silent,
    /// The tunnel leads to another server.
    Another,
    /// Nobody knows the name in the address.
    NoSuchName,
}

impl Answer {
    /// What to do about it. `port`: the server's on this PC. None if all is well.
    pub fn why(self, address: &str, port: u16) -> Option<String> {
        let lead = format!("leads to 127.0.0.1, UDP port {port}");
        Some(match self {
            Answer::Works => return None,
            Answer::Silent => format!(
                "The server does not answer at your tunnel address {address}, so friends cannot get in. Look \
                 whether the tunnel's program runs on this PC and {lead}."
            ),
            Answer::Another => format!(
                "Another server answers at your tunnel address {address}, so friends get to the wrong one. See \
                 that the tunnel {lead}."
            ),
            Answer::NoSuchName => format!(
                "The name in your tunnel address {address} cannot be found, so friends cannot get in. Compare it \
                 with the one that the tunnel's program or website shows. If it is the same, this PC has no \
                 internet at the moment."
            ),
        })
    }
}

/// What the last look found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    pub address: String,
    pub answer: Answer,
    /// Seconds since 1970.
    pub when: u64,
}

impl Found {
    pub fn works(&self) -> bool {
        self.answer == Answer::Works
    }

    pub fn describe(&self, port: u16) -> String {
        self.answer.why(&self.address, port).unwrap_or_else(|| {
            format!("The server answers at your tunnel address, checked {}.", autopilot::moment(self.when))
        })
    }
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("tunnel.json")
}

/// What is known about the tunnel in use. None if nobody has looked lately.
pub fn known(env: &Env) -> Option<Found> {
    known_at(env, autopilot::now())
}

fn known_at(env: &Env, now: u64) -> Option<Found> {
    let address = env.settings.tunnel_address()?;
    let found: Found = fsutil::parse_json(&fsutil::read(&file(&env.data_dir)).ok()?).ok()?;
    (found.address == address && now.abs_diff(found.when) < 3 * NOTE).then_some(found)
}

/// Why friends cannot get in through the tunnel, for a server that runs.
pub fn trouble(env: &Env, port: u16) -> Option<String> {
    known(env).filter(|found| !found.works()).map(|found| found.describe(port))
}

pub(crate) fn note(data_dir: &Path, address: &str, answer: Answer) {
    let found = Found { address: address.into(), answer, when: autopilot::now() };
    if let Ok(text) = serde_json::to_string(&found) {
        let _ = fsutil::write_whole(&file(data_dir), &text);
    }
}

/// `here`: what the server says on this PC.
fn ask(address: &str, here: &BTreeMap<String, String>) -> Answer {
    // BOIII knows no other kind of address.
    let to = address.to_socket_addrs().ok().and_then(|mut all| all.find(SocketAddr::is_ipv4));
    let Some(to) = to else { return Answer::NoSuchName };
    for _ in 0..TRIES {
        if let Some(there) = net::query(to.ip(), to.port(), PATIENCE) {
            return if public::same_server(here, &there) { Answer::Works } else { Answer::Another };
        }
    }
    Answer::Silent
}

/// Looks now, which can take a few seconds. None without a tunnel, and while no
/// map is up.
pub fn check(env: &Env, status: &Status) -> Option<Answer> {
    let address = env.settings.tunnel_address().filter(|_| status.state == State::Running)?;
    let answer = ask(address, &status.info);
    note(&env.data_dir, address, answer);
    Some(answer)
}

/// Looks again and again while the server runs.
#[derive(Debug, Default)]
pub(crate) struct Watch {
    address: String,
    /// Somebody is waiting for the answer.
    asking: Option<Receiver<Answer>>,
    next: Option<Instant>,
    /// Looks in a row that found it does not work.
    failed: u32,
    /// Whether it works, as it was said last.
    told: Option<bool>,
    noted: Option<Instant>,
}

impl Watch {
    /// Gives what is worth telling.
    pub fn look(&mut self, env: &Env, status: &Status, now: Instant) -> Option<String> {
        let address = env.settings.tunnel_address().filter(|_| status.state != State::Stopped);
        let Some(address) = address else {
            *self = Watch::default();
            return None;
        };
        if self.address != address {
            // Another part of this program may have said it already.
            let told = known(env).map(|found| found.works());
            *self = Watch { address: address.into(), told, ..Watch::default() };
        }
        // From one map to the next, the server is silent on every way.
        let up = status.state == State::Running;
        if let Some(asking) = &self.asking {
            let answer = asking.try_recv();
            if answer == Err(TryRecvError::Empty) {
                return None;
            }
            self.asking = None;
            let answer = answer.ok().filter(|_| up)?;
            return self.heard(&env.data_dir, answer, status.port, now);
        }
        if up && self.next.is_none_or(|next| now >= next) {
            let (tell, asking) = channel();
            let (address, here) = (self.address.clone(), status.info.clone());
            std::thread::spawn(move || tell.send(ask(&address, &here)));
            (self.asking, self.next) = (Some(asking), Some(now + SOON));
        }
        None
    }

    fn heard(&mut self, data_dir: &Path, answer: Answer, port: u16, now: Instant) -> Option<String> {
        let works = answer == Answer::Works;
        self.failed = if works { 0 } else { self.failed + 1 };
        if self.failed == 1 {
            self.next = Some(now + SOON);
            return None;
        }
        self.next = Some(now + EVERY);
        let news = self.told != Some(works);
        let old = |at: Instant| now.saturating_duration_since(at).as_secs() >= NOTE;
        if news || self.noted.is_none_or(old) {
            note(data_dir, &self.address, answer);
            self.noted = Some(now);
        }
        self.told = Some(works);
        news.then(|| match answer.why(&self.address, port) {
            Some(why) => format!("ERROR: {why}"),
            None => "The tunnel works: the server answers at its address, so friends can join.".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use std::net::{Ipv4Addr, UdpSocket};

    /// A server with this name that answers at the address which is returned.
    fn server(name: &'static str) -> String {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = format!("localhost:{}", socket.local_addr().unwrap().port());
        std::thread::spawn(move || {
            let mut buffer = [0u8; 512];
            while let Ok((n, from)) = socket.recv_from(&mut buffer) {
                let question = String::from_utf8_lossy(&buffer[4..n]).to_string();
                let challenge = question.trim_start_matches("getInfo ");
                let mut answer = vec![0xFFu8; 4];
                let text =
                    format!("infoResponse\n\\challenge\\{challenge}\\hostname\\{name}\\sv_maxclients\\4");
                answer.extend(text.bytes());
                let _ = socket.send_to(&answer, from);
            }
        });
        address
    }

    fn status(state: State) -> Status {
        let info = [("hostname", "Mine"), ("sv_maxclients", "4")];
        Status {
            state,
            pid: Some(1),
            port: 27017,
            managed: true,
            info: info.map(|(key, value)| (key.to_string(), value.to_string())).into(),
            log: None,
            stopped_by: None,
            warnings: Vec::new(),
        }
    }

    fn env(folder: &Path, address: &str) -> Env {
        let settings = Settings { playit_address: address.into(), use_playit: true, ..Default::default() };
        Env::new(settings, folder.to_path_buf(), Vec::new())
    }

    #[test]
    fn a_tunnel_is_tried_from_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let up = status(State::Running);
        let mine = env(tmp.path(), &server("Mine"));
        assert_eq!(known(&mine), None);
        assert_eq!(check(&mine, &up), Some(Answer::Works));
        let found = known(&mine).unwrap();
        assert!(found.works() && found.describe(27017).starts_with("The server answers at your tunnel"));
        assert_eq!(known_at(&mine, found.when + 3 * NOTE), None, "nobody has looked lately");
        assert_eq!(check(&mine, &status(State::Starting)), None, "no map, no answer anywhere");

        let other = env(tmp.path(), &server("Another"));
        assert_eq!(known(&other), None, "that was another address");
        assert_eq!(check(&other, &up), Some(Answer::Another));
        assert!(known(&other).unwrap().describe(27017).contains("wrong one"));

        // `.invalid` is never given out.
        assert_eq!(ask("no-such-tunnel.invalid:1234", &up.info), Answer::NoSuchName);
        let without = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        assert_eq!((check(&without, &up), known(&without)), (None, None));
    }

    #[test]
    fn the_way_to_a_tunnel_names_the_port_of_the_server() {
        assert!(steps(27020)[1].contains("\"Custom UDP\", with 27020 as the port"));
    }

    #[test]
    fn it_is_said_when_the_tunnel_stops_and_when_it_is_back() {
        let tmp = tempfile::tempdir().unwrap();
        let start = Instant::now();
        let mut watch = Watch { address: "x.joinmc.link:1".into(), ..Watch::default() };
        let mut heard = |answer, seconds| {
            let now = start + Duration::from_secs(seconds);
            (watch.heard(tmp.path(), answer, 27017, now), watch.next.unwrap() - now)
        };
        let (said, next) = heard(Answer::Works, 0);
        assert!(said.unwrap().starts_with("The tunnel works") && next == EVERY);
        assert_eq!(heard(Answer::Works, 60).0, None);
        assert_eq!(heard(Answer::Silent, 120), (None, SOON), "a packet can get lost");
        assert_eq!(heard(Answer::Works, 135).0, None);
        assert_eq!(heard(Answer::Silent, 195).0, None);
        let (said, next) = heard(Answer::Silent, 210);
        let said = said.unwrap();
        assert!(said.starts_with("ERROR: ") && said.contains("127.0.0.1, UDP port 27017"), "{said}");
        assert_eq!(next, EVERY);
        assert_eq!(heard(Answer::Silent, 270).0, None, "once is enough");
        assert!(heard(Answer::Works, 330).0.unwrap().contains("friends can join"));
    }

    #[test]
    fn the_server_is_asked_in_the_background_while_it_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let env = env(tmp.path(), &server("Mine"));
        let mut watch = Watch::default();
        let start = Instant::now();
        assert_eq!(watch.look(&env, &status(State::Starting), start), None);
        assert!(watch.asking.is_none(), "no map is up yet");
        let mut said = None;
        while said.is_none() && start.elapsed() < Duration::from_secs(10) {
            said = watch.look(&env, &status(State::Running), Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(said.unwrap().starts_with("The tunnel works"));
        assert!(known(&env).unwrap().works() && trouble(&env, 27017).is_none());
        // The next one to look after the server does not say it again.
        let mut next = Watch::default();
        next.look(&env, &status(State::Running), Instant::now());
        assert_eq!(next.told, Some(true));
        next.look(&env, &status(State::Stopped), Instant::now());
        assert!(next.address.is_empty());
    }
}

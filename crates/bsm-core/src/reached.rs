//! Whether friends get in over the internet. This PC cannot try that itself:
//! many routers do not lead back to their own public address. The proof is
//! somebody who came from there, and BOIII says of every player where they
//! connect from. Only the time is kept, no address of anybody.

use crate::public::Opening;
use crate::rcon::Player;
use crate::router::is_internet_address;
use crate::{autopilot, fsutil};
use serde::{Deserialize, Serialize};
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};

/// Seconds between two notes while somebody is there.
const NOTE: u64 = 60;
/// First numbers that Hamachi, Radmin VPN and older ZeroTier networks give to
/// their members. They look like addresses of the internet and are none.
const OF_FRIENDS_NETWORKS: [u8; 5] = [25, 26, 28, 29, 30];

/// While nobody has shown it.
pub const NOT_YET: &str =
    "Not proven yet that friends get in. Ask one on the internet to try: the first who joins is the proof.";

/// `reached.json` in the data folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Reached {
    /// The router's port and the server's that it leads to.
    way: String,
    /// When somebody was seen who came that way, in seconds since 1970.
    when: u64,
}

fn file(data_dir: &Path) -> PathBuf {
    data_dir.join("reached.json")
}

/// None for a tunnel: from there, everybody seems to be on this PC. The address
/// may change from day to day, that says nothing about the port.
fn way(open: &Opening) -> Option<(Ipv4Addr, String)> {
    let address: SocketAddrV4 = open.address.parse().ok()?;
    Some((*address.ip(), format!("{} to {}", address.port(), open.port)))
}

/// `own`: the public address of this home. Who has the same is at home too, and
/// went only as far as the router.
fn came_from_outside(player: &Player, own: Ipv4Addr) -> bool {
    let from = player.from.filter(|_| !player.is_bot() && player.ping.is_some());
    from.is_some_and(|ip| {
        ip != own && is_internet_address(ip) && !OF_FRIENDS_NETWORKS.contains(&ip.octets()[0])
    })
}

/// Looks where the players come from. True if somebody shows for the first time
/// that this way works.
pub(crate) fn look(data_dir: &Path, open: &Opening, players: &[Player], now: u64) -> bool {
    let Some((own, way)) = way(open) else { return false };
    if !players.iter().any(|player| came_from_outside(player, own)) {
        return false;
    }
    let known: Reached = fsutil::load_json(&file(data_dir));
    let first = known.way != way;
    if first || now.abs_diff(known.when) >= NOTE {
        if let Ok(text) = serde_json::to_string(&Reached { way, when: now }) {
            // Without the note it would be said each time.
            return fsutil::write_whole(&file(data_dir), &text).is_ok() && first;
        }
    }
    false
}

/// When somebody was last seen who came this way.
pub fn last(data_dir: &Path, open: &Opening) -> Option<u64> {
    let (_, way) = way(open)?;
    let known: Reached = fsutil::load_json(&file(data_dir));
    (known.way == way).then_some(known.when)
}

/// `Friends get in: somebody from the internet was here at 21:07.`
pub fn proof(when: u64) -> String {
    format!("Friends get in: somebody from the internet was here {}.", autopilot::moment(when))
}

/// What is known about it, for a terminal. None if it cannot be known.
pub fn describe(data_dir: &Path, open: &Opening) -> Option<String> {
    open.is_direct().then(|| last(data_dir, open).map_or(NOT_YET.into(), proof))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open(address: &str, port: u16) -> Opening {
        Opening { address: address.into(), port, mapping: None, vpn: false }
    }

    fn player(from: &str) -> Player {
        Player { slot: 0, id: "aa".into(), name: "Nova".into(), ping: Some(40), from: from.parse().ok() }
    }

    #[test]
    fn only_somebody_from_outside_is_a_proof() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, home) = (tmp.path(), open("51.235.8.110:27017", 27017));
        for from in ["192.168.1.7", "127.0.0.1", "100.72.1.9", "25.10.1.2", "26.3.4.5", "51.235.8.110", "bot"]
        {
            assert!(!look(data, &home, &[player(from)], 1000), "{from}");
        }
        let connecting = Player { ping: None, ..player("8.8.8.8") };
        let bot = Player { id: "bot0".into(), ..player("8.8.8.8") };
        assert!(!look(data, &home, &[connecting, bot], 1000));
        assert_eq!(last(data, &home), None);
        assert!(!file(data).exists());

        assert!(look(data, &home, &[player("192.168.1.7"), player("8.8.8.8")], 1000));
        assert_eq!(last(data, &home), Some(1000));
        let kept = std::fs::read_to_string(file(data)).unwrap();
        assert!(!kept.contains("8.8.8.8") && !kept.contains("51.235"), "{kept}");
    }

    #[test]
    fn it_is_said_once_for_each_way() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, friend) = (tmp.path(), [player("8.8.8.8")]);
        let today = open("51.235.8.110:27017", 27017);
        assert!(look(data, &today, &friend, 1000));
        assert!(!look(data, &today, &friend, 1010));
        assert_eq!(last(data, &today), Some(1000), "not written every few seconds");
        assert!(!look(data, &today, &friend, 1100));
        assert_eq!(last(data, &today), Some(1100));

        // The provider gives out another address: the port is still open.
        let tomorrow = open("51.235.9.4:27017", 27017);
        assert_eq!(last(data, &tomorrow), Some(1100));
        // Another port has to show it again.
        let other = open("51.235.9.4:27018", 27017);
        assert_eq!(last(data, &other), None);
        assert_eq!(describe(data, &other).as_deref(), Some(NOT_YET));
        assert!(look(data, &other, &friend, 2000));

        let tunnel = open("name.joinmc.link:31337", 27017);
        assert!(!look(data, &tunnel, &friend, 3000));
        assert_eq!((last(data, &tunnel), describe(data, &tunnel)), (None, None));
    }
}

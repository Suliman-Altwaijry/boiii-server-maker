//! Asks a router for a port with NAT-PMP (RFC 6886): the other way next to
//! UPnP, for routers that only know this one or have UPnP switched off.
//!
//! One small packet each way, to the router this PC uses for the internet.

use crate::net;
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const PORT: u16 = 5351;
/// How long to wait for an answer before asking again, and at last giving up.
const TRIES: [Duration; 4] =
    [Duration::from_millis(250), Duration::from_millis(500), Duration::from_secs(1), Duration::from_secs(1)];

const ASK_ADDRESS: u8 = 0;
const MAP_UDP: u8 = 1;
/// Added to the request's number in the answer.
const ANSWER: u8 = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    Silent,
    /// The router's reason, for people.
    Refused(String),
}

pub struct NatPmp {
    /// Connected to the router: only its answers come through.
    socket: UdpSocket,
}

impl NatPmp {
    /// The router this PC uses for the internet, if it knows NAT-PMP.
    pub fn find() -> Option<(NatPmp, Ipv4Addr)> {
        let local_ip = net::default_local_ip()?;
        Some((NatPmp::at((net::default_gateway()?, PORT).into(), local_ip)?, local_ip))
    }

    pub fn at(router: SocketAddr, local_ip: Ipv4Addr) -> Option<NatPmp> {
        let socket = UdpSocket::bind((local_ip, 0)).ok()?;
        socket.connect(router).ok()?;
        let found = NatPmp { socket };
        match found.ask(&[0, ASK_ADDRESS]) {
            Err(Failure::Silent) => None,
            _ => Some(found),
        }
    }

    /// The router's address on its internet side.
    pub fn outside_address(&self) -> Option<Ipv4Addr> {
        let answer = self.ask(&[0, ASK_ADDRESS]).ok()?;
        let ip = Ipv4Addr::from(<[u8; 4]>::try_from(answer.get(8..12)?).ok()?);
        (!ip.is_unspecified()).then_some(ip)
    }

    /// Forwards UDP port `wanted` of the router, or another one if that is
    /// taken, to `port` on this PC. Returns the port and the seconds it lasts.
    pub fn open(&self, port: u16, wanted: u16, seconds: u32) -> Result<(u16, u32), Failure> {
        let answer = self.map(port, wanted, seconds)?;
        let number = |at: usize| u16::from_be_bytes([answer[at], answer[at + 1]]);
        let lasts = u32::from_be_bytes([answer[12], answer[13], answer[14], answer[15]]);
        if number(10) == 0 || lasts == 0 {
            return Err(Failure::Refused("it gave no port".into()));
        }
        Ok((number(10), lasts))
    }

    /// Stops forwarding to `port` on this PC. Fine if the router no longer did.
    pub fn close(&self, port: u16) -> Result<(), Failure> {
        self.map(port, 0, 0).map(drop)
    }

    fn map(&self, port: u16, wanted: u16, seconds: u32) -> Result<Vec<u8>, Failure> {
        let mut request = vec![0, MAP_UDP, 0, 0];
        request.extend(port.to_be_bytes());
        request.extend(wanted.to_be_bytes());
        request.extend(seconds.to_be_bytes());
        self.ask(&request)
    }

    fn ask(&self, request: &[u8]) -> Result<Vec<u8>, Failure> {
        for wait in TRIES {
            // An error here is the answer to the packet before: nobody listens there.
            if self.socket.send(request).is_err() {
                return Err(Failure::Silent);
            }
            let until = Instant::now() + wait;
            while let Some(left) = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
                let _ = self.socket.set_read_timeout(Some(left));
                let mut buffer = [0u8; 64];
                match self.socket.recv(&mut buffer) {
                    Ok(length) if answers(request, &buffer[..length]) => {
                        return match reason(u16::from_be_bytes([buffer[2], buffer[3]])) {
                            None => Ok(buffer[..length].to_vec()),
                            Some(why) => Err(Failure::Refused(why.into())),
                        };
                    }
                    Ok(_) => {} // a late answer to an earlier question
                    Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => break,
                    Err(_) => return Err(Failure::Silent),
                }
            }
        }
        Err(Failure::Silent)
    }
}

/// True if this is the whole answer to that request.
fn answers(request: &[u8], answer: &[u8]) -> bool {
    if answer.len() < 8 || answer[0] != 0 || answer[1] != request[1] + ANSWER {
        return false;
    }
    let refused = answer[2..4] != [0, 0];
    match request[1] {
        MAP_UDP => refused || (answer.len() >= 16 && answer[8..10] == request[4..6]),
        _ => refused || answer.len() >= 12,
    }
}

/// What the router's result number means; None = done.
fn reason(code: u16) -> Option<&'static str> {
    match code {
        0 => None,
        2 => Some("it does not allow this"),
        3 => Some("it has no internet connection"),
        4 => Some("it has no more ports to give"),
        _ => Some("it does not know this request"),
    }
}

/// A stand-in for a router that knows NAT-PMP, on this PC, for tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::{Arc, Mutex};

    #[derive(Default, Clone)]
    pub struct Behaviour {
        pub outside: [u8; 4],
        /// External ports that belong to another device.
        pub taken: Vec<u16>,
        /// Answers every request for a port with this number.
        pub refuse: u16,
        /// Longest time it forwards a port, in seconds.
        pub longest: u32,
        /// Drops this many packets first.
        pub lose: usize,
    }

    /// Port on this PC -> (external port, lease).
    pub type Ports = Arc<Mutex<BTreeMap<u16, (u16, u32)>>>;

    pub fn start(how: Behaviour) -> (SocketAddr, Ports) {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let (at, ports) = (socket.local_addr().unwrap(), Ports::default());
        let theirs = ports.clone();
        std::thread::spawn(move || {
            let mut lost = 0;
            let mut buffer = [0u8; 64];
            while let Ok((length, from)) = socket.recv_from(&mut buffer) {
                if lost < how.lose {
                    lost += 1;
                    continue;
                }
                let request = &buffer[..length];
                let mut answer = vec![0, request[1] + ANSWER, 0, 0, 0, 0, 0, 9];
                if request[1] == ASK_ADDRESS {
                    assert_eq!(length, 2);
                    answer.extend(how.outside);
                } else if how.refuse != 0 {
                    answer[2..4].copy_from_slice(&how.refuse.to_be_bytes());
                } else {
                    assert_eq!((request[1], length), (MAP_UDP, 12));
                    let number = |at: usize| u16::from_be_bytes([request[at], request[at + 1]]);
                    let seconds = u32::from_be_bytes(request[8..12].try_into().unwrap()).min(how.longest);
                    let (port, mut external) = (number(4), number(6));
                    while how.taken.contains(&external) {
                        external += 1;
                    }
                    if seconds == 0 {
                        theirs.lock().unwrap().remove(&port);
                    } else {
                        theirs.lock().unwrap().insert(port, (external, seconds));
                    }
                    answer.extend(port.to_be_bytes());
                    answer.extend(external.to_be_bytes());
                    answer.extend(seconds.to_be_bytes());
                }
                // A stray packet first: it must not be taken for the answer.
                let _ = socket.send_to(&[0, 200, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4], from);
                let _ = socket.send_to(&answer, from);
            }
        });
        (at, ports)
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{start, Behaviour};
    use super::*;

    const WEEK: u32 = 7 * 24 * 3600;

    #[test]
    fn opens_and_closes_a_port() {
        let how = Behaviour { outside: [51, 235, 8, 110], longest: 7200, lose: 1, ..Default::default() };
        let (at, ports) = start(how);
        let router = NatPmp::at(at, Ipv4Addr::LOCALHOST).expect("answers the second time it is asked");
        assert_eq!(router.outside_address(), Some(Ipv4Addr::new(51, 235, 8, 110)));
        assert_eq!(router.open(27017, 27017, WEEK), Ok((27017, 7200)), "the time is the router's choice");
        assert_eq!(router.open(27017, 27017, WEEK), Ok((27017, 7200)), "again");
        assert_eq!(ports.lock().unwrap().get(&27017), Some(&(27017, 7200)));
        router.close(27017).unwrap();
        router.close(27017).unwrap();
        assert!(ports.lock().unwrap().is_empty());
    }

    #[test]
    fn another_port_a_refusal_and_no_router() {
        let how = Behaviour { taken: vec![27017], longest: WEEK, ..Default::default() };
        let router = NatPmp::at(start(how).0, Ipv4Addr::LOCALHOST).unwrap();
        assert_eq!(router.open(27017, 27017, WEEK), Ok((27018, WEEK)));
        assert_eq!(router.outside_address(), None, "0.0.0.0 is no address");

        let how = Behaviour { refuse: 2, ..Default::default() };
        let router = NatPmp::at(start(how).0, Ipv4Addr::LOCALHOST).unwrap();
        assert_eq!(router.open(27017, 27017, WEEK), Err(Failure::Refused("it does not allow this".into())));

        // Nobody listens on that port.
        let free = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap().local_addr().unwrap();
        assert!(NatPmp::at(free, Ipv4Addr::LOCALHOST).is_none());
    }
}

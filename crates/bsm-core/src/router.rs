//! Asks the home router to send players on the internet to this PC (UPnP
//! port mapping), and to stop doing so.
//!
//! Only used by "Go public" (see [`crate::public`]). Everything here talks to
//! the router on the local network, never to the internet.

use crate::net::{self, AddrKind};
use igd_next::PortMappingProtocol::UDP;
use igd_next::{AddPortError, Gateway, RemovePortError, SearchOptions};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

/// Routers may take up to three seconds to answer a search.
const SEARCH_TIME: Duration = Duration::from_secs(4);
/// How the entry is named in the router's own list.
const DESCRIPTION: &str = "Boiii Server Maker";
/// The router forgets the port after a week, in case nobody presses Stop.
/// This is also the longest time the UPnP standard allows.
pub const LEASE_SECONDS: u32 = 7 * 24 * 3600;
/// Ports tried after the server's own when another device already uses it.
const OTHER_PORTS: u16 = 10;

/// A router that accepts port requests.
pub struct Router {
    gateway: Gateway,
    /// This PC's address on the router's network.
    local_ip: Ipv4Addr,
}

/// A port the router now forwards to this PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenPort {
    /// The port players connect to. Usually the server's own port.
    pub external: u16,
    /// Seconds until the router drops it by itself. 0 = never.
    pub lease: u32,
}

/// An address of the public internet: not private, shared (carrier-grade
/// NAT), loopback or otherwise reserved.
pub fn is_internet_address(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    let shared = o[0] == 100 && (64..128).contains(&o[1]);
    !(shared
        || o[0] == 0
        || o[0] >= 224
        || ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation())
}

/// Where the search is sent: everything on the local network, or the address
/// in `BSM_UPNP_ADDRESS` (tests use a stand-in router on this PC).
fn search_target() -> Option<SocketAddr> {
    std::env::var("BSM_UPNP_ADDRESS").ok()?.parse().ok()
}

impl Router {
    /// Looks for the router on every home network this PC is in. Takes up to
    /// [`SEARCH_TIME`] when there is none that answers.
    pub fn find() -> Option<Router> {
        if let Some(target) = search_target() {
            return Router::find_from(Ipv4Addr::LOCALHOST, Some(target), SEARCH_TIME);
        }
        // The network that leads to the internet first, then the others.
        let mut from: Vec<Ipv4Addr> = net::default_local_ip().into_iter().collect();
        for a in net::addresses().iter().filter(|a| a.kind == AddrKind::Lan) {
            if !from.contains(&a.ip) {
                from.push(a.ip);
            }
        }
        std::thread::scope(|scope| {
            let searches: Vec<_> =
                from.iter().map(|ip| scope.spawn(|| Router::find_from(*ip, None, SEARCH_TIME))).collect();
            searches.into_iter().filter_map(|s| s.join().ok().flatten()).next()
        })
    }

    fn find_from(local_ip: Ipv4Addr, target: Option<SocketAddr>, time: Duration) -> Option<Router> {
        let mut options = SearchOptions::default();
        options.bind_addr = (local_ip, 0).into();
        options.timeout = Some(time);
        options.single_search_timeout = Some(time);
        if let Some(target) = target {
            options.broadcast_address = target;
            // A router at this PC's own address is refused unless it is named.
            options.allowed_gateway_ips = vec![target.ip()];
        }
        let gateway = igd_next::search_gateway(options).ok()?;
        Some(Router { gateway, local_ip })
    }

    pub fn local_ip(&self) -> Ipv4Addr {
        self.local_ip
    }

    /// The router's own address on its internet side. Behind carrier-grade NAT
    /// or a second router this is not an internet address.
    pub fn outside_address(&self) -> Option<Ipv4Addr> {
        match self.gateway.get_external_ip().ok()? {
            IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
            _ => None,
        }
    }

    /// Forwards a UDP port of the router to `port` on this PC: `first`, or
    /// the next one no other device has. Asking again for a port this PC
    /// already has renews it. The error is the router's reason, for people.
    pub fn open(&self, port: u16, first: u16) -> Result<OpenPort, String> {
        let mut last = String::new();
        for external in (first..=u16::MAX).take(1 + usize::from(OTHER_PORTS)) {
            match self.add(external, port) {
                Ok(lease) => return Ok(OpenPort { external, lease }),
                // Another PC or console in the house has it: try the next one.
                Err(AddPortError::PortInUse) => last = format!("UDP port {first} is used by another device"),
                Err(AddPortError::SamePortValuesRequired) => break,
                Err(AddPortError::ActionNotAuthorized) => return Err("it does not allow this".into()),
                Err(e) => return Err(e.to_string()),
            }
        }
        Err(last)
    }

    /// Adds one mapping; returns the lease the router agreed to.
    fn add(&self, external: u16, port: u16) -> Result<u32, AddPortError> {
        let to: SocketAddr = (self.local_ip, port).into();
        match self.gateway.add_port(UDP, external, to, LEASE_SECONDS, DESCRIPTION) {
            Ok(()) => Ok(LEASE_SECONDS),
            // Many home routers only know "until removed", and not all of them
            // use the right error for it.
            Err(AddPortError::OnlyPermanentLeasesSupported | AddPortError::RequestError(_)) => {
                self.gateway.add_port(UDP, external, to, 0, DESCRIPTION).map(|()| 0)
            }
            Err(e) => Err(e),
        }
    }

    /// Stops forwarding a port. Fine if the router no longer had it.
    pub fn close(&self, external: u16) -> Result<(), String> {
        match self.gateway.remove_port(UDP, external) {
            Ok(()) | Err(RemovePortError::NoSuchPortMapping) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// A stand-in for a home router, on this PC, for tests.
#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::collections::BTreeMap;
    use std::io::{Read, Write};
    use std::net::{TcpListener, UdpSocket};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    pub struct Behaviour {
        /// Address on the internet side.
        pub outside: String,
        /// Answers error 725 to a mapping with an end time.
        pub permanent_only: bool,
        /// External ports that belong to another device.
        pub taken: Vec<u16>,
        /// Refuses every request with this UPnP error code.
        pub refuse: Option<u16>,
    }

    /// External port -> (address, port, lease) of the mappings it has.
    pub type Mappings = Arc<Mutex<BTreeMap<u16, (String, u16, u32)>>>;

    pub struct FakeRouter {
        pub mappings: Mappings,
        search: SocketAddr,
    }

    const SERVICE: &str = "urn:schemas-upnp-org:service:WANIPConnection:1";

    fn tag(body: &str, name: &str) -> String {
        let (open, close) = (format!("<{name}>"), format!("</{name}>"));
        let from = body.find(&open).map(|i| i + open.len());
        let text = from.and_then(|f| body[f..].find(&close).map(|e| body[f..f + e].to_string()));
        text.unwrap_or_default()
    }

    fn action_xml(name: &str, arguments: &[&str]) -> String {
        let list: String = arguments
            .iter()
            .map(|a| format!("<argument><name>{a}</name><direction>in</direction></argument>"))
            .collect();
        format!("<action><name>{name}</name><argumentList>{list}</argumentList></action>")
    }

    fn soap(status: &str, inner: &str) -> (String, String) {
        let xml = format!(
            "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\"><s:Body>{inner}</s:Body></s:Envelope>"
        );
        (status.into(), xml)
    }

    fn fault(code: u16) -> (String, String) {
        soap(
            "500 Internal Server Error",
            &format!("<s:Fault><faultcode>s:Client</faultcode><faultstring>UPnPError</faultstring><detail><UPnPError xmlns=\"urn:schemas-upnp-org:control-1-0\"><errorCode>{code}</errorCode><errorDescription>no</errorDescription></UPnPError></detail></s:Fault>"),
        )
    }

    fn answer(request: &str, how: &Behaviour, mappings: &Mappings) -> (String, String) {
        if request.starts_with("GET /desc.xml") {
            let xml = format!("<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><deviceType>urn:schemas-upnp-org:device:InternetGatewayDevice:1</deviceType><serviceList><service><serviceType>{SERVICE}</serviceType><serviceId>x</serviceId><controlURL>/control</controlURL><eventSubURL>/event</eventSubURL><SCPDURL>/scpd.xml</SCPDURL></service></serviceList></device></root>");
            return ("200 OK".into(), xml);
        }
        if request.starts_with("GET /scpd.xml") {
            let add = action_xml(
                "AddPortMapping",
                &[
                    "NewRemoteHost",
                    "NewExternalPort",
                    "NewProtocol",
                    "NewInternalPort",
                    "NewInternalClient",
                    "NewEnabled",
                    "NewPortMappingDescription",
                    "NewLeaseDuration",
                ],
            );
            let delete =
                action_xml("DeletePortMapping", &["NewRemoteHost", "NewExternalPort", "NewProtocol"]);
            let ip = action_xml("GetExternalIPAddress", &[]);
            let xml = format!("<?xml version=\"1.0\"?><scpd xmlns=\"urn:schemas-upnp-org:service-1-0\"><actionList>{add}{delete}{ip}</actionList></scpd>");
            return ("200 OK".into(), xml);
        }
        let reply = |action: &str, inner: &str| {
            soap("200 OK", &format!("<u:{action}Response xmlns:u=\"{SERVICE}\">{inner}</u:{action}Response>"))
        };
        if request.contains("#GetExternalIPAddress") {
            let inner = format!("<NewExternalIPAddress>{}</NewExternalIPAddress>", how.outside);
            return reply("GetExternalIPAddress", &inner);
        }
        if let Some(code) = how.refuse {
            return fault(code);
        }
        assert_eq!(tag(request, "NewProtocol"), "UDP");
        let external: u16 = tag(request, "NewExternalPort").parse().unwrap();
        if request.contains("#AddPortMapping") {
            let lease: u32 = tag(request, "NewLeaseDuration").parse().unwrap();
            if how.taken.contains(&external) {
                return fault(718);
            }
            if how.permanent_only && lease != 0 {
                return fault(725);
            }
            let port = tag(request, "NewInternalPort").parse().unwrap();
            mappings.lock().unwrap().insert(external, (tag(request, "NewInternalClient"), port, lease));
            return reply("AddPortMapping", "");
        }
        match mappings.lock().unwrap().remove(&external) {
            Some(_) => reply("DeletePortMapping", ""),
            None => fault(714),
        }
    }

    /// Reads one request, headers and body.
    fn read_request(stream: &mut std::net::TcpStream) -> String {
        let mut data = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            let n = stream.read(&mut buf).unwrap_or(0);
            data.extend_from_slice(&buf[..n]);
            let text = String::from_utf8_lossy(&data).to_string();
            if n == 0 {
                return text;
            }
            let Some(end) = text.find("\r\n\r\n") else { continue };
            let length = text[..end]
                .lines()
                .find_map(|l| l.to_lowercase().strip_prefix("content-length:").map(|v| v.trim().to_string()))
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0);
            if data.len() >= end + 4 + length {
                return text;
            }
        }
    }

    impl FakeRouter {
        pub fn start(how: Behaviour) -> FakeRouter {
            let mappings = Mappings::default();
            let http = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let http_port = http.local_addr().unwrap().port();
            let ssdp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let search = ssdp.local_addr().unwrap();
            std::thread::spawn(move || {
                let mut buf = [0u8; 2048];
                while let Ok((_, from)) = ssdp.recv_from(&mut buf) {
                    let reply = format!("HTTP/1.1 200 OK\r\nST: {SERVICE}\r\nLOCATION: http://127.0.0.1:{http_port}/desc.xml\r\n\r\n");
                    let _ = ssdp.send_to(reply.as_bytes(), from);
                }
            });
            let table = mappings.clone();
            std::thread::spawn(move || {
                for stream in http.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let request = read_request(&mut stream);
                    let (status, body) = answer(&request, &how, &table);
                    let _ = write!(
                        stream,
                        "HTTP/1.1 {status}\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                }
            });
            FakeRouter { mappings, search }
        }

        /// The router as the program sees it.
        pub fn find(&self) -> Router {
            let time = Duration::from_secs(5);
            Router::find_from(Ipv4Addr::LOCALHOST, Some(self.search), time).expect("the stand-in answers")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::{Behaviour, FakeRouter};
    use super::*;
    use std::net::UdpSocket;

    #[test]
    fn opens_renews_and_closes_a_port() {
        let fake = FakeRouter::start(Behaviour { outside: "51.235.8.110".into(), ..Default::default() });
        let router = fake.find();
        assert_eq!(router.local_ip(), Ipv4Addr::LOCALHOST);
        assert_eq!(router.outside_address(), Some(Ipv4Addr::new(51, 235, 8, 110)));

        let open = OpenPort { external: 27017, lease: LEASE_SECONDS };
        assert_eq!(router.open(27017, 27017), Ok(open));
        assert_eq!(router.open(27017, 27017), Ok(open), "asking again renews it");
        let to_this_pc = ("127.0.0.1".to_string(), 27017, LEASE_SECONDS);
        assert_eq!(fake.mappings.lock().unwrap().get(&27017), Some(&to_this_pc));

        assert_eq!(router.close(27017), Ok(()));
        assert!(fake.mappings.lock().unwrap().is_empty());
        assert_eq!(router.close(27017), Ok(()), "closing twice is fine");
    }

    #[test]
    fn copes_with_what_routers_answer() {
        let permanent = FakeRouter::start(Behaviour { permanent_only: true, ..Default::default() });
        assert_eq!(permanent.find().open(27017, 27017), Ok(OpenPort { external: 27017, lease: 0 }));

        // Two ports belong to another device: the next free one leads to the server.
        let busy = FakeRouter::start(Behaviour { taken: vec![27017, 27018], ..Default::default() });
        assert_eq!(busy.find().open(27017, 27017), Ok(OpenPort { external: 27019, lease: LEASE_SECONDS }));
        assert_eq!(busy.mappings.lock().unwrap().get(&27019).map(|m| m.1), Some(27017));

        let full = FakeRouter::start(Behaviour { taken: (27017..27050).collect(), ..Default::default() });
        assert!(full.find().open(27017, 27017).unwrap_err().contains("another device"));

        let strict = FakeRouter::start(Behaviour { refuse: Some(606), ..Default::default() });
        assert!(strict.find().open(27017, 27017).is_err());
        assert!(strict.mappings.lock().unwrap().is_empty());
    }

    #[test]
    fn no_router_is_no_answer() {
        // Nobody listens there.
        let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let target = silent.local_addr().unwrap();
        assert!(Router::find_from(Ipv4Addr::LOCALHOST, Some(target), Duration::from_millis(300)).is_none());
    }

    #[test]
    fn internet_addresses() {
        for ip in [[51, 235, 8, 110], [8, 8, 8, 8], [100, 63, 0, 1], [172, 32, 0, 1]] {
            assert!(is_internet_address(ip.into()), "{ip:?}");
        }
        for ip in [
            [10, 0, 0, 1],
            [192, 168, 1, 1],
            [172, 16, 0, 1],
            [100, 64, 0, 1],
            [100, 127, 255, 1],
            [127, 0, 0, 1],
            [169, 254, 1, 1],
            [0, 0, 0, 0],
            [239, 1, 1, 1],
        ] {
            assert!(!is_internet_address(ip.into()), "{ip:?}");
        }
    }
}

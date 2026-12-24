//! Server query, port checks and the addresses friends can use to join.

pub use crate::adapters::Together;
use crate::adapters::{self, Adapter};
use crate::content::Needed;
use crate::script_errors::without_colours;
use crate::settings::Settings;
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, NO_ERROR};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    GetExtendedUdpTable, MIB_UDPROW_OWNER_PID, UDP_TABLE_OWNER_PID,
};
use windows_sys::Win32::Networking::WinSock::AF_INET;

/// Splits a `getInfo` answer (`....infoResponse\n\key\value\key\value`) into pairs.
pub fn parse_info(response: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(start) = response.find('\\') else {
        return out;
    };
    let body = response[start + 1..].trim_end_matches(['\0', '\r', '\n']);
    let parts: Vec<&str> = body.split('\\').collect();
    for pair in parts.chunks(2) {
        if let [k, v] = pair {
            out.insert((*k).to_string(), (*v).to_string());
        }
    }
    out
}

/// Asks a server for its info. None if nothing valid answers within `timeout`.
pub fn query(addr: IpAddr, port: u16, timeout: Duration) -> Option<BTreeMap<String, String>> {
    let any: IpAddr = match addr {
        IpAddr::V4(_) => Ipv4Addr::UNSPECIFIED.into(),
        IpAddr::V6(_) => std::net::Ipv6Addr::UNSPECIFIED.into(),
    };
    let sock = UdpSocket::bind((any, 0)).ok()?;
    sock.set_read_timeout(Some(timeout)).ok()?;
    let challenge =
        format!("bsm{:x}", SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let mut packet = vec![0xFFu8; 4];
    packet.extend_from_slice(format!("getInfo {challenge}").as_bytes());
    sock.send_to(&packet, (addr, port)).ok()?;
    let mut buf = [0u8; 4096];
    let (n, _) = sock.recv_from(&mut buf).ok()?;
    let text = String::from_utf8_lossy(&buf[..n]).to_string();
    if !text.contains("infoResponse") || !text.contains(&challenge) {
        return None;
    }
    Some(parse_info(&text))
}

/// True if nothing on this PC is using the UDP port, on whichever address:
/// Windows lets a server have a port that another program holds on just one,
/// such as 127.0.0.1, and then gives that one the packets.
///
/// Windows' list tells. Taking the port to see whether that works would make
/// the firewall ask the user about this program, which nobody has to reach.
/// It does not ask about 127.0.0.1, and that refuses a port Windows keeps.
pub fn port_free(port: u16) -> bool {
    let used = udp_table().is_some_and(|table| table.iter().any(|row| port_of(row) == port));
    !used && UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
}

fn port_of(row: &MIB_UDPROW_OWNER_PID) -> u16 {
    u16::from_be(row.dwLocalPort as u16)
}

/// File name of the program that uses the UDP port, if Windows tells.
pub fn port_user(port: u16) -> Option<String> {
    let pid = udp_table()?.iter().find(|row| port_of(row) == port)?.dwOwningPid;
    Some(crate::proc::info(pid)?.exe.file_name()?.to_string_lossy().to_string())
}

/// Every UDP port in use on this PC, with its program.
fn udp_table() -> Option<Vec<MIB_UDPROW_OWNER_PID>> {
    let mut size = 0u32;
    // It can grow between asking for its size and asking for it.
    for _ in 0..5 {
        let mut table = vec![0u32; (size as usize).div_ceil(4) + 1];
        size = (table.len() * 4) as u32;
        // SAFETY: the buffer is as large as `size` says and aligned for the
        // table, which is made of u32. Windows writes no more than that.
        let answer = unsafe {
            GetExtendedUdpTable(
                table.as_mut_ptr().cast(),
                &mut size,
                0,
                u32::from(AF_INET),
                UDP_TABLE_OWNER_PID,
                0,
            )
        };
        match answer {
            ERROR_INSUFFICIENT_BUFFER => continue,
            NO_ERROR => {
                let rows = table[1..].as_chunks::<3>().0.iter().take(table[0] as usize);
                return Some(
                    rows.map(|r| MIB_UDPROW_OWNER_PID {
                        dwLocalAddr: r[0],
                        dwLocalPort: r[1],
                        dwOwningPid: r[2],
                    })
                    .collect(),
                );
            }
            _ => return None,
        }
    }
    None
}

/// First free UDP port at or after `start`, but none of `others`: those are
/// kept for somebody who does not use them just now.
pub fn next_free_port(start: u16, others: &[u16]) -> Option<u16> {
    (start.max(1024)..=65535).find(|p| !others.contains(p) && port_free(*p))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddrKind {
    /// Home or office network: works for players on the same network.
    Lan,
    /// Works for friends in the same network of this VPN.
    Together(Together),
    /// Any other VPN. Also 100.64.0.0/10, for providers with carrier-grade NAT.
    Vpn,
    /// Looks like a real internet address on this PC.
    Public,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Addr {
    pub adapter: String,
    pub ip: Ipv4Addr,
    pub kind: AddrKind,
}

pub fn classify(adapter: &str, ip: Ipv4Addr) -> Option<AddrKind> {
    let o = ip.octets();
    if ip.is_loopback() || ip.is_unspecified() || ip.is_link_local() {
        return None;
    }
    if adapter.to_lowercase().contains("radmin") || o[0] == 26 {
        return Some(AddrKind::Together(Together::Radmin));
    }
    if ip.is_private() {
        return Some(AddrKind::Lan);
    }
    if o[0] == 100 && (64..128).contains(&o[1]) {
        return Some(AddrKind::Vpn);
    }
    Some(AddrKind::Public)
}

fn kind_of(adapter: &Adapter, ip: Ipv4Addr) -> Option<AddrKind> {
    let kind = classify(&adapter.name, ip)?;
    Some(match adapter.together() {
        Some(vpn) => AddrKind::Together(vpn),
        None if matches!(kind, AddrKind::Lan | AddrKind::Public) && adapter.is_vpn(ip) => AddrKind::Vpn,
        None => kind,
    })
}

/// The VPN on this PC that its way to the internet leads through. Nobody gets
/// in from there: the public address is the one of the VPN's provider.
pub fn vpn_in_the_way() -> Option<String> {
    let main = default_local_ip()?;
    let all = adapters::list();
    all.into_iter().find(|a| a.addresses.contains(&main) && a.is_vpn(main)).map(|a| a.name)
}

pub fn why_vpn_is_in_the_way(name: &str) -> String {
    format!(
        "This PC goes to the internet through a VPN (\"{name}\"), so friends out there cannot reach it. Switch the \
         VPN off, or let it leave out boiii.exe if it can do that"
    )
}

/// This PC's address on the way to the internet. Nothing is sent: choosing
/// the target of a UDP socket only looks up the route.
pub fn default_local_ip() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(1, 1, 1, 1), 53)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => Some(ip),
        _ => None,
    }
}

/// The router on this PC's way to the internet.
pub fn default_gateway() -> Option<Ipv4Addr> {
    use windows_sys::Win32::NetworkManagement::IpHelper::{GetBestRoute, MIB_IPFORWARDROW};
    let to = u32::from_ne_bytes([1, 1, 1, 1]);
    let mut route: MIB_IPFORWARDROW = unsafe { std::mem::zeroed() };
    if unsafe { GetBestRoute(to, 0, &mut route) } != 0 {
        return None;
    }
    let next = Ipv4Addr::from(route.dwForwardNextHop.to_ne_bytes());
    (!next.is_unspecified() && Some(next) != default_local_ip()).then_some(next)
}

/// Adapters that only connect this PC to programs on itself (virtual machines,
/// WSL, containers). Nobody else can reach their addresses.
fn is_virtual(adapter: &str) -> bool {
    let name = adapter.to_lowercase();
    ["vethernet", "virtualbox", "vmware", "docker", "wsl", "hyper-v"].iter().any(|v| name.contains(v))
}

/// Puts the address that leads to the internet first and drops those nobody
/// can reach. The first kind can be on a virtual adapter: Hyper-V moves the
/// real one there for a shared network.
fn reachable(mut found: Vec<Addr>, main: Option<Ipv4Addr>) -> Vec<Addr> {
    found.retain(|a| Some(a.ip) == main || !is_virtual(&a.adapter));
    found.sort_by_key(|a| Some(a.ip) != main);
    found
}

/// IPv4 addresses of this PC that another player could connect to, the most
/// useful one first.
pub fn addresses() -> Vec<Addr> {
    let mut out: Vec<Addr> = Vec::new();
    for adapter in adapters::list() {
        for ip in &adapter.addresses {
            if let Some(kind) = kind_of(&adapter, *ip).filter(|_| !out.iter().any(|a| a.ip == *ip)) {
                out.push(Addr { adapter: adapter.name.clone(), ip: *ip, kind });
            }
        }
    }
    reachable(out, default_local_ip())
}

/// Opens the game's console. Many keyboards have another sign there.
pub const CONSOLE_KEY: &str = "~ (the key under Esc)";

/// Text a player pastes into the BOIII console.
pub fn connect_command(ip: &str, port: u16, password: &str) -> String {
    connect_to(&format!("{ip}:{port}"), password)
}

/// The same for an address that already names its port (`host:port`).
pub fn connect_to(address: &str, password: &str) -> String {
    if password.is_empty() {
        format!("connect {address}")
    } else {
        format!("password {password}; connect {address}")
    }
}

/// How to join a server that is in BOIII's server list, without the console.
pub fn in_the_browser(s: &Settings) -> String {
    let password =
        if s.password.is_empty() { String::new() } else { format!(" The password is: {}", s.password) };
    format!(
        "open the server browser in BOIII, choose Zombies, look for \"{}\" and join.{password}",
        without_colours(&s.server_name)
    )
}

/// What to send to somebody who has never joined: what they need, and how.
/// `listed`: BOIII's server list shows the server.
pub fn message_for_friends(s: &Settings, map: &str, command: &str, needed: &Needed, listed: bool) -> String {
    let server = without_colours(&s.server_name);
    let mut text = format!(
        "Join my Black Ops III Zombies server \"{server}\" ({map})\r\n\r\n\
         1. You need Black Ops III on Steam and the BOIII client: {}\r\n",
        crate::download::CLIENT_PAGE
    );
    let mut step = 2;
    if !needed.add_ons.is_empty() {
        let these = if needed.add_ons.len() == 1 { "this add-on" } else { "these add-ons" };
        text.push_str(&format!(
            "{step}. You need {these} (DLC) of the game from Steam, or BOIII does not let you in:\r\n"
        ));
        for add_on in &needed.add_ons {
            text.push_str(&format!("   {} (for {})\r\n", add_on.name, add_on.maps.join(", ")));
        }
        step += 1;
    }
    if !needed.workshop.is_empty() {
        text.push_str(&format!(
            "{step}. Get this in the Steam Workshop (BOIII also offers it when you join):\r\n"
        ));
        for (title, id) in &needed.workshop {
            text.push_str(&format!(
                "   {title}: https://steamcommunity.com/sharedfiles/filedetails/?id={id}\r\n"
            ));
        }
        step += 1;
    }
    text.push_str(&format!(
        "{step}. Start BOIII, press {CONSOLE_KEY} in the main menu, paste this and press Enter:\r\n\r\n{command}\r\n"
    ));
    if listed {
        text.push_str(&format!("\r\nOr without the console: {}\r\n", in_the_browser(s)));
    }
    text
}

/// Console command that puts the mod menu on the arrow keys. The game script
/// can only see the four action-slot buttons (D-pad, or keys 1 2 3 4), so the
/// arrow keys are bound to those. Typed once per player; the game remembers it.
pub const ARROW_KEYS_COMMAND: &str = "bind UPARROW \"+actionslot 1\"; bind DOWNARROW \"+actionslot 2\"; bind LEFTARROW \"+actionslot 3\"; bind RIGHTARROW \"+actionslot 4\"";

/// Address to hand out first: one in a VPN for playing together (works across
/// the internet), otherwise the home network, otherwise whatever there is.
/// Tailscale mostly connects somebody's own devices, and nobody else may be in
/// any other VPN.
pub fn preferred(addrs: &[Addr]) -> Option<&Addr> {
    let rank = |a: &&Addr| match a.kind {
        AddrKind::Together(vpn) if vpn != Together::Tailscale => (0, Some(vpn)),
        AddrKind::Lan => (1, None),
        AddrKind::Public => (2, None),
        AddrKind::Together(_) => (3, None),
        AddrKind::Vpn => (4, None),
    };
    // The first of those that are alike.
    addrs.iter().min_by_key(rank)
}

macro_rules! only_in {
    ($vpn:literal) => {
        concat!("It works for friends in your ", $vpn, " network only. For all others, go public first.")
    };
}

/// Who the invite is of no use to, with an address of this PC in it. None: it
/// works for everybody.
pub fn limit_of_invite(kind: AddrKind) -> Option<&'static str> {
    match kind {
        AddrKind::Lan => {
            Some("It works in your home network only. For friends on the internet, go public first.")
        }
        AddrKind::Together(vpn) => Some(match vpn {
            Together::Radmin => only_in!("Radmin VPN"),
            Together::Hamachi => only_in!("Hamachi"),
            Together::ZeroTier => only_in!("ZeroTier"),
            Together::Tailscale => only_in!("Tailscale"),
        }),
        AddrKind::Vpn => {
            Some("It works for others in the same VPN only. For friends on the internet, go public first.")
        }
        AddrKind::Public => None,
    }
}

/// Plain-language explanation of how friends reach the server, and what to
/// allow by hand when "Go public" (see [`crate::public`]) is not used.
pub fn join_help(port: u16, password: &str, addrs: &[Addr]) -> String {
    let mut s = String::new();
    s.push_str("HOW FRIENDS JOIN\r\n\r\n");
    s.push_str("In BOIII they press ~ (the key under Esc) in the main menu and type one of these:\r\n\r\n");
    if addrs.is_empty() {
        s.push_str("  (no network address found on this PC)\r\n");
    }
    for a in addrs {
        let note = match a.kind {
            AddrKind::Lan => "same home network (LAN)",
            AddrKind::Together(vpn) => &format!("friends in your {} network", vpn.name()),
            AddrKind::Vpn => "address in a VPN, or shared by your provider",
            AddrKind::Public => "public internet address of this PC",
        };
        s.push_str(&format!(
            "  {}    <- {} [{}]\r\n",
            connect_command(&a.ip.to_string(), port, password),
            note,
            a.adapter
        ));
    }
    s.push_str(&format!("  {}    <- from this same PC\r\n", connect_command("127.0.0.1", port, password)));
    s.push_str(&format!(
        "\r\nWINDOWS FIREWALL\r\nThe first time the server starts, Windows may ask whether boiii.exe may \
         communicate on the network. Choose Allow (private networks, and public if you use a VPN adapter). \
         If you never saw the question and friends time out, press \"Let friends in\" in the window app or run \
         bsm firewall, which add a rule, as \"Go public\" does. By hand: \
         Windows Security > Firewall > Advanced settings > Inbound Rules > New Rule > Port > UDP {port} > Allow.\r\n"
    ));
    s.push_str(&format!(
        "\r\nOVER THE INTERNET WITHOUT A VPN\r\n\"Go public\" does this in one step: it asks your router to open the \
         port and gives you the invite. By hand: forward UDP port {port} in your router to this PC, then friends use \
         your public IP address. This cannot work when the provider shares one public address between customers \
         (carrier-grade NAT, common on 4G/5G routers): the address shown in the router's WAN status then starts \
         with 100.64-100.127 or 10., or differs from what a \"what is my IP\" website shows. In that case use \
         Radmin VPN (everyone joins the same Radmin network and connects to the 26.x.x.x address above; Hamachi and ZeroTier work the same way) or a \
         UDP tunnel service such as playit.gg.\r\n"
    ));
    s.push_str(&format!(
        "\r\nPLAYING ON THIS PC TOO\r\nThe game client needs its own port. The server uses {port}; start your game \
         normally and it will pick another one (usually {}).\r\n",
        port.saturating_add(1)
    ));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn friends_get_all_they_need() {
        let command = connect_to("1.2.3.4:27017", "brains");
        let mut s =
            Settings { server_name: "^1Ali's".into(), password: "brains".into(), ..Default::default() };
        let plain = message_for_friends(&s, "The Giant", &command, &Needed::default(), false);
        assert!(plain.contains("\"Ali's\" (The Giant)") && plain.contains("\r\n2. Start BOIII"), "{plain}");
        assert!(plain.ends_with("\r\npassword brains; connect 1.2.3.4:27017\r\n"));
        let mut needed =
            Needed { workshop: vec![("TOWN".into(), "1624257987".into())], ..Default::default() };
        let more = message_for_friends(&s, "TOWN", &command, &needed, false);
        assert!(more.contains("TOWN: https://steamcommunity.com/sharedfiles/filedetails/?id=1624257987\r\n"));
        assert!(more.contains("\r\n2. Get this") && more.contains("\r\n3. Start BOIII"), "{more}");
        let maps = vec!["Moon", "Origins"];
        needed.add_ons.push(crate::content::AddOn { name: "Zombies Chronicles", maps });
        let all = message_for_friends(&s, "Moon", &command, &needed, true);
        assert!(all.contains("\r\n2. You need this add-on"), "{all}");
        assert!(all.contains("\r\n   Zombies Chronicles (for Moon, Origins)\r\n3. Get this"), "{all}");
        assert!(all.contains("\r\n4. Start BOIII"), "{all}");
        assert!(all.ends_with("look for \"Ali's\" and join. The password is: brains\r\n"), "{all}");
        s.password.clear();
        assert!(in_the_browser(&s).ends_with("and join."));
    }

    #[test]
    fn parses_info_response() {
        let r = "\u{fffd}\u{fffd}\u{fffd}\u{fffd}infoResponse\n\\challenge\\abc\\mapname\\zm_zod\\clients\\0\\sv_maxclients\\4\\hostname\\My Server\n";
        let m = parse_info(r);
        assert_eq!(m.get("mapname").map(String::as_str), Some("zm_zod"));
        assert_eq!(m.get("hostname").map(String::as_str), Some("My Server"));
        assert_eq!(m.len(), 5);
        assert!(parse_info("no backslashes").is_empty());
    }

    #[test]
    fn query_talks_to_a_fake_server_and_port_checks_work() {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = server.local_addr().unwrap().port();
        let t = std::thread::spawn(move || {
            let mut buf = [0u8; 512];
            let (n, from) = server.recv_from(&mut buf).unwrap();
            assert_eq!(&buf[..4], &[0xFF; 4]);
            let req = String::from_utf8_lossy(&buf[4..n]).to_string();
            let challenge = req.strip_prefix("getInfo ").unwrap().to_string();
            let mut reply = vec![0xFFu8; 4];
            reply.extend_from_slice(
                format!("infoResponse\n\\challenge\\{challenge}\\mapname\\zm_zod\\clients\\1").as_bytes(),
            );
            server.send_to(&reply, from).unwrap();
        });
        let info = query(Ipv4Addr::LOCALHOST.into(), port, Duration::from_secs(2)).expect("answer");
        t.join().unwrap();
        assert_eq!(info.get("mapname").map(String::as_str), Some("zm_zod"));

        // Nothing listening: no answer, no panic.
        let free = next_free_port(40000, &[]).unwrap();
        assert!(query(Ipv4Addr::LOCALHOST.into(), free, Duration::from_millis(200)).is_none());

        let held = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        let held_port = held.local_addr().unwrap().port();
        assert!(!port_free(held_port));
        let this_program = std::env::current_exe().unwrap();
        assert_eq!(port_user(held_port), Some(this_program.file_name().unwrap().to_string_lossy().into()));
        assert_eq!(port_user(1), None);
        assert_ne!(next_free_port(held_port, &[]), Some(held_port));
        // Held on one address only, of those that this PC has.
        for ip in [Some(Ipv4Addr::LOCALHOST), default_local_ip()].into_iter().flatten() {
            let one = UdpSocket::bind((ip, 0)).unwrap();
            assert!(!port_free(one.local_addr().unwrap().port()), "{ip}");
        }
    }

    /// Whoever takes a certain port on an address that others can reach makes
    /// Windows' firewall ask the user about this program, and every new test
    /// build as well. Port 0 (any that is free) and 127.0.0.1 are fine.
    #[test]
    fn nothing_makes_the_firewall_ask_about_this_program() {
        let mut looked_at = 0;
        let mut folders = vec![std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                // The page for the phone is to be reached, and its rule is made with the user's yes.
                if path.extension().is_none_or(|e| e != "rs") || path.ends_with("phone/web.rs") {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                let opens = |line: &&str| {
                    line.contains(concat!("Socket::", "bind("))
                        || line.contains(concat!("Listener::", "bind("))
                };
                for line in text.lines().filter(opens) {
                    looked_at += 1;
                    let fine =
                        [", 0)", ":0\"", "LOCALHOST", "\"127.0.0.1:"].iter().any(|part| line.contains(part));
                    assert!(fine, "{}: {}", path.display(), line.trim());
                }
            }
        }
        assert!(looked_at > 15, "{looked_at}");
    }

    #[test]
    fn invites_never_name_a_virtual_adapter() {
        let addr = |adapter: &str, ip: [u8; 4]| {
            let ip = Ipv4Addr::from(ip);
            Addr { adapter: adapter.into(), ip, kind: classify(adapter, ip).unwrap() }
        };
        let wsl = addr("vEthernet (WSL (Hyper-V firewall))", [172, 27, 128, 1]);
        let second = addr("Ethernet 2", [10, 0, 0, 5]);
        let wifi = addr("Wi-Fi", [192, 168, 8, 28]);
        let found = vec![wsl.clone(), second.clone(), wifi.clone()];
        let list = reachable(found.clone(), Some(wifi.ip));
        assert_eq!(list, [wifi.clone(), second.clone()]);
        assert_eq!(preferred(&list), Some(&wifi));

        // Without internet the order stays, still without the virtual one.
        assert_eq!(reachable(found.clone(), None), [second.clone(), wifi.clone()]);
        // A shared Hyper-V network: the virtual adapter carries the real address.
        assert_eq!(reachable(found, Some(wsl.ip)), [wsl, second, wifi]);
    }

    #[test]
    fn address_kinds() {
        let radmin = AddrKind::Together(Together::Radmin);
        assert_eq!(classify("Wi-Fi", Ipv4Addr::new(192, 168, 1, 20)), Some(AddrKind::Lan));
        assert_eq!(classify("Radmin VPN", Ipv4Addr::new(26, 10, 2, 3)), Some(radmin));
        assert_eq!(classify("Ethernet 3", Ipv4Addr::new(26, 1, 1, 1)), Some(radmin));
        assert_eq!(classify("x", Ipv4Addr::new(100, 100, 1, 1)), Some(AddrKind::Vpn));
        assert_eq!(classify("x", Ipv4Addr::new(8, 8, 8, 8)), Some(AddrKind::Public));
        assert_eq!(classify("lo", Ipv4Addr::LOCALHOST), None);
        assert_eq!(classify("x", Ipv4Addr::new(169, 254, 1, 1)), None);

        let addrs = vec![
            Addr { adapter: "Wi-Fi".into(), ip: Ipv4Addr::new(192, 168, 1, 20), kind: AddrKind::Lan },
            Addr { adapter: "Radmin VPN".into(), ip: Ipv4Addr::new(26, 1, 2, 3), kind: radmin },
        ];
        assert_eq!(preferred(&addrs).unwrap().kind, radmin);
        for (kind, who) in [
            (AddrKind::Lan, "home"),
            (radmin, "Radmin VPN"),
            (AddrKind::Together(Together::ZeroTier), "ZeroTier"),
            (AddrKind::Vpn, "VPN"),
        ] {
            assert!(limit_of_invite(kind).unwrap().contains(who), "{kind:?}");
        }
        // Hamachi and ZeroTier are there to play together, too.
        let here = |adapter: &str, driver: &str, ip: [u8; 4]| {
            let ip = Ipv4Addr::from(ip);
            let from = Adapter { name: adapter.into(), driver: driver.into(), ..Default::default() };
            Addr { adapter: adapter.into(), ip, kind: kind_of(&from, ip).unwrap() }
        };
        let wifi = here("Wi-Fi", "Intel(R) Wi-Fi 6", [192, 168, 1, 20]);
        let nord = here("NordLynx", "NordLynx Tunnel", [10, 5, 0, 2]);
        let tailscale = here("Tailscale", "Tailscale Tunnel", [100, 101, 102, 103]);
        let zerotier = here("ZeroTier One [8056c2e21c]", "ZeroTier Virtual Port", [10, 147, 17, 5]);
        let hamachi = here("Hamachi", "LogMeIn Hamachi Virtual Ethernet Adapter", [25, 1, 2, 3]);
        assert_eq!(zerotier.kind, AddrKind::Together(Together::ZeroTier));
        assert_eq!((nord.kind, wifi.kind), (AddrKind::Vpn, AddrKind::Lan));
        let mut all = vec![nord.clone(), tailscale.clone(), wifi.clone(), zerotier.clone(), hamachi.clone()];
        for expected in [&hamachi, &zerotier, &wifi, &tailscale] {
            assert_eq!(preferred(&all), Some(expected));
            all.retain(|a| a != expected);
        }
        assert_eq!(preferred(&all), Some(&nord));
        let help = join_help(27017, "", &[hamachi, tailscale]);
        assert!(help.contains("connect 25.1.2.3:27017    <- friends in your Hamachi network"), "{help}");
        assert!(help.contains("friends in your Tailscale network"), "{help}");
        assert_eq!(limit_of_invite(AddrKind::Public), None);
        assert_eq!(connect_command("1.2.3.4", 27017, ""), "connect 1.2.3.4:27017");
        assert_eq!(connect_command("1.2.3.4", 27030, "pw"), "password pw; connect 1.2.3.4:27030");
        let help = join_help(27030, "", &addrs);
        assert!(help.contains("connect 26.1.2.3:27030") && help.contains("UDP 27030"));
    }
}

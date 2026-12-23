//! "Can my friends reach me?" - a read-only look at this PC's network side:
//! addresses, the public address, the Windows firewall, and whether the
//! BOIII server list knows the server. Nothing is changed.

use crate::net::{self, Addr, AddrKind};
use crate::server::Env;
use crate::tunnel;
use std::net::{Ipv4Addr, ToSocketAddrs, UdpSocket};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::time::{Duration, Instant};

pub const MASTER_HOSTS: [&str; 2] = ["master.ezz.lol", "m.ezz.lol"];
pub const MASTER_PORT: u16 = 20810;
/// Answers with the caller's public IPv4 address as plain text.
pub const PUBLIC_IP_URL: &str = "https://api.ipify.org";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Checks and tidies a tunnel address such as `name.joinmc.link:12345` or
/// `147.185.221.20:31337`. None if it is not `host:port`.
pub fn normalize_tunnel(address: &str) -> Option<String> {
    let value = address.trim();
    if value.is_empty() || value.len() > 289 || value.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return None;
    }
    let (host, port) = value.rsplit_once(':')?;
    if host.contains(':') || host.is_empty() {
        return None; // URL schemes and IPv6 are not accepted
    }
    let port: u16 = port.parse().ok().filter(|p| *p > 0)?;
    if let Ok(ip) = host.parse::<Ipv4Addr>() {
        return Some(format!("{ip}:{port}"));
    }
    let host = host.trim_end_matches('.').to_lowercase();
    let label_ok = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    if host.len() > 253
        || host.chars().all(|c| c.is_ascii_digit() || c == '.')
        || !host.split('.').all(label_ok)
    {
        return None;
    }
    Some(format!("{host}:{port}"))
}

/// This PC's public IPv4 address as an outside service sees it.
pub fn public_ip(work_dir: &Path) -> Option<Ipv4Addr> {
    let file = work_dir.join("public-ip.txt");
    crate::download::download_within(PUBLIC_IP_URL, &file, Duration::from_secs(8)).ok()?;
    let text = std::fs::read_to_string(&file).ok()?;
    let _ = std::fs::remove_file(&file);
    text.trim().parse().ok()
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MasterResult {
    pub host: String,
    pub responded: bool,
    /// The server (public address and port) is in the list.
    pub listed: bool,
    /// Servers in the answer.
    pub entries: u32,
    pub error: String,
}

/// Reads one `getserversResponse` packet: entries are 4 address bytes, a
/// 2-byte port (high byte first) and a `\` separator. Returns (entries, listed).
pub fn parse_master_packet(data: &[u8], target: Ipv4Addr, port: u16) -> Option<(u32, bool)> {
    let marker = b"getserversResponse";
    let start = data.windows(marker.len()).position(|w| w == marker)?;
    let sep = data[start + marker.len()..].iter().position(|b| *b == b'\\')? + start + marker.len();
    let mut entries = 0;
    let mut listed = false;
    let mut i = sep + 1;
    while i + 6 < data.len() && data[i + 6] == b'\\' {
        entries += 1;
        let p = u16::from(data[i + 4]) * 256 + u16::from(data[i + 5]);
        if data[i..i + 4] == target.octets() && p == port {
            listed = true;
        }
        i += 7;
    }
    Some((entries, listed))
}

/// Asks one BOIII master server for its list and looks for this server in it.
pub fn query_master(host: &str, target: Ipv4Addr, port: u16, protocol: u32) -> MasterResult {
    let mut result = MasterResult { host: host.to_string(), ..Default::default() };
    let addr = match (host, MASTER_PORT).to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4())) {
        Some(a) => a,
        None => {
            result.error = "name not found".into();
            return result;
        }
    };
    let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else {
        result.error = "no socket".into();
        return result;
    };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(2500)));
    let mut request = vec![0xFFu8; 4];
    request.extend_from_slice(format!("getservers T7 {protocol} full empty").as_bytes());
    if sock.send_to(&request, addr).is_err() {
        result.error = "could not send".into();
        return result;
    }
    // A long list arrives in several packets.
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut buf = vec![0u8; 65536];
    while Instant::now() < deadline {
        let Ok((n, _)) = sock.recv_from(&mut buf) else { break };
        match parse_master_packet(&buf[..n], target, port) {
            Some((entries, listed)) => {
                result.responded = true;
                result.entries += entries;
                result.listed |= listed;
                let _ = sock.set_read_timeout(Some(Duration::from_millis(400)));
            }
            None => break,
        }
    }
    if !result.responded {
        result.error = "no answer".into();
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Firewall {
    /// Number of enabled inbound allow rules for the server program.
    Allowed(u32),
    /// The Windows Firewall is switched off for the network in use.
    Off,
    /// No allow rule for the program (Windows asks on first start, or blocks silently).
    NoRule,
    /// An enabled block rule for the program exists.
    Blocked,
    Unknown(String),
}

impl Firewall {
    /// Players on other PCs cannot reach the server, not even at home.
    pub fn keeps_players_out(&self) -> bool {
        matches!(self, Firewall::NoRule | Firewall::Blocked)
    }
}

/// Reads the firewall rules that name the server program. Read-only.
///
/// Only rules that matter to players are counted: inbound, for UDP, and for
/// the kind of network (private, public) this PC reaches the internet with.
/// Windows' own question often allows just one of the two kinds.
pub fn firewall_for(exe: &Path) -> Firewall {
    firewall_rules(exe, "UDP", "17")
}

/// The same for a program that serves the page for the phone.
pub(crate) fn firewall_for_page(exe: &Path) -> Firewall {
    firewall_rules(exe, "TCP", "6")
}

fn firewall_rules(exe: &Path, protocol: &str, number: &str) -> Firewall {
    let Some(ps) = crate::paths::system32()
        .map(|d| d.join("WindowsPowerShell").join("v1.0").join("powershell.exe"))
        .filter(|p| p.is_file())
    else {
        return Firewall::Unknown("PowerShell not found".into());
    };
    let program = crate::firewall::rule_path(exe).display().to_string().replace('\'', "''");
    let script = FIREWALL_SCRIPT.replace("{program}", &program);
    let script = script.replace("{protocol}", protocol).replace("{number}", number);
    let out = std::process::Command::new(ps)
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(script)
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) => parse_firewall(&String::from_utf8_lossy(&o.stdout)),
        Err(e) => Firewall::Unknown(e.to_string()),
    }
}

/// Prints `allow=<rules> block=<rules> off=<0 or 1>`.
const FIREWALL_SCRIPT: &str = r#"
$ErrorActionPreference = 'SilentlyContinue'
$nets = @(Get-NetConnectionProfile)
$online = @($nets | Where-Object { $_.IPv4Connectivity -eq 'Internet' })
if ($online.Count) { $nets = $online }
$kinds = @($nets | ForEach-Object { if ($_.NetworkCategory -eq 'DomainAuthenticated') { 'Domain' } else { [string]$_.NetworkCategory } } | Select-Object -Unique)
$off = 0
if ($kinds.Count) {
  $on = @(Get-NetFirewallProfile -PolicyStore ActiveStore -Name $kinds | Where-Object { $_.Enabled -ne 'False' })
  if ($? -and -not $on.Count) { $off = 1 }
}
$a = 0; $b = 0
Get-NetFirewallApplicationFilter -PolicyStore ActiveStore -Program '{program}' | ForEach-Object {
  $r = $_ | Get-NetFirewallRule
  if ($r.Enabled -ne 'True' -or $r.Direction -ne 'Inbound') { return }
  $protocol = [string]($r | Get-NetFirewallPortFilter).Protocol
  if ($protocol -and $protocol -ne '{protocol}' -and $protocol -ne 'Any' -and $protocol -ne '{number}') { return }
  $for = ([string]$r.Profile) -split ', '
  $here = (-not $kinds.Count) -or ($for -contains 'Any') -or @($kinds | Where-Object { $for -contains $_ }).Count
  if (-not $here) { return }
  if ($r.Action -eq 'Allow') { $a++ } else { $b++ }
}
Write-Output "allow=$a block=$b off=$off"
"#;

pub fn parse_firewall(output: &str) -> Firewall {
    let grab = |key: &str| -> Option<u32> {
        let rest = output.split(key).nth(1)?;
        rest.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().ok()
    };
    if grab("off=") == Some(1) {
        return Firewall::Off;
    }
    match (grab("allow="), grab("block=")) {
        (_, Some(b)) if b > 0 => Firewall::Blocked,
        (Some(a), _) if a > 0 => Firewall::Allowed(a),
        (Some(_), _) => Firewall::NoRule,
        _ => Firewall::Unknown("no answer from the firewall query".into()),
    }
}

#[derive(Debug, Clone)]
pub struct Report {
    pub server_port: u16,
    pub server_answers: bool,
    pub addresses: Vec<Addr>,
    /// The VPN that this PC's way to the internet leads through.
    pub vpn: Option<String>,
    pub public_ip: Option<Ipv4Addr>,
    pub firewall: Firewall,
    /// Asked only if the server announces itself.
    pub masters: Vec<MasterResult>,
    /// The switch for the server list.
    pub listed: bool,
    pub tunnel: Option<String>,
    /// What came back from there. None if it could not be tried.
    pub tunnel_answer: Option<tunnel::Answer>,
    /// Where players on the internet connect to, while the server is public.
    pub open: Option<String>,
    /// When somebody was last seen who came in from there.
    pub reached: Option<u64>,
}

/// Runs all checks. Takes several seconds (firewall query, master servers).
pub fn check(env: &Env, log: &dyn Fn(&str)) -> Report {
    let status = crate::server::status(env);
    let port = status.port;
    log("Looking at this PC's addresses...");
    let (addresses, vpn) = (net::addresses(), net::vpn_in_the_way());
    log("Asking for the public address...");
    let public_ip = public_ip(&env.data_dir.join("tmp"));
    log("Reading the Windows firewall rules for the server...");
    let firewall = firewall_for(&env.client_exe());
    if env.settings.tunnel_address().is_some() {
        log("Trying the tunnel...");
    }
    let tunnel_answer = tunnel::check(env, &status);
    let open = crate::public::current(env).filter(|_| status.state != crate::server::State::Stopped);
    let mut masters = Vec::new();
    let announced = crate::public::is_announced(env);
    if let Some(ip) = public_ip.filter(|_| announced) {
        log("Asking the BOIII server list...");
        // The list knows the router's port, which can differ from the server's.
        let listed = open.as_ref().and_then(|o| o.mapping.as_ref()).map_or(port, |m| m.external);
        let protocol = status.info.get("protocol").and_then(|p| p.parse().ok()).unwrap_or(8);
        for host in MASTER_HOSTS {
            masters.push(query_master(host, ip, listed, protocol));
        }
    }
    Report {
        server_port: port,
        server_answers: status.state == crate::server::State::Running,
        addresses,
        vpn,
        public_ip,
        firewall,
        masters,
        listed: env.settings.listed,
        tunnel: env.settings.tunnel_address().map(|s| s.to_string()),
        tunnel_answer,
        reached: open.as_ref().and_then(|open| crate::reached::last(&env.data_dir, open)),
        open: open.map(|o| o.address),
    }
}

/// One finding: good, a warning, or just information.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Good,
    Warn,
    Info,
}

/// The report as short findings in plain language, most useful first.
pub fn findings(r: &Report) -> Vec<(Level, String)> {
    let mut out = Vec::new();
    out.push(if r.server_answers {
        (Level::Good, format!("The server is running and answers on this PC (UDP port {}).", r.server_port))
    } else {
        (Level::Warn, "The server is not running, so only part of this check means something. Start it and check again.".into())
    });

    match &r.firewall {
        Firewall::Allowed(_) => out.push((Level::Good, "Windows Firewall has an allow rule for the server program.".into())),
        Firewall::Off => out.push((Level::Info, "Windows Firewall is switched off, so it does not keep players out.".into())),
        Firewall::NoRule => out.push((
            Level::Warn,
            format!("Windows Firewall has no allow rule for the server program on this network, so nobody else can join, not even at home. Press \"Let friends in\" (or: bsm firewall) to add it, or add an inbound rule for UDP port {} yourself.", r.server_port),
        )),
        Firewall::Blocked => out.push((Level::Warn, "Windows Firewall has a rule that BLOCKS the server program, so nobody else can join, not even at home. Press \"Let friends in\" (or: bsm firewall) to replace it, or change it in Windows Security > Firewall > Advanced settings > Inbound Rules.".into())),
        Firewall::Unknown(why) => out.push((Level::Info, format!("The firewall could not be read ({why})."))),
    }

    if let Some(t) = &r.tunnel {
        out.push(match r.tunnel_answer.map(|answer| answer.why(t, r.server_port)) {
            Some(None) => {
                (Level::Good, format!("The server answers at your tunnel address {t}, so friends get in."))
            }
            Some(Some(why)) => (Level::Warn, why),
            None => (
                Level::Info,
                format!(
                    "Invites use your tunnel address {t}. Keep the tunnel program running while you host."
                ),
            ),
        });
    }
    for a in &r.addresses {
        let AddrKind::Together(vpn) = a.kind else { continue };
        out.push((
            Level::Good,
            format!(
                "{0} is active ({1}). Friends in your {0} network can join with that address.",
                vpn.name(),
                a.ip
            ),
        ));
    }

    if let Some(name) = r.vpn.as_ref().filter(|_| r.tunnel.is_none()) {
        out.push((Level::Warn, format!("{}.", net::why_vpn_is_in_the_way(name))));
    }

    match r.public_ip {
        Some(ip) => {
            let o = ip.octets();
            let shared = (o[0] == 100 && (64..128).contains(&o[1])) || ip.is_private();
            out.push((Level::Info, format!("Your public address is {ip}.")));
            if let Some(address) = &r.open {
                out.push((Level::Good, format!("The server is public: players connect to {address}.")));
                if let Some(when) = r.reached {
                    out.push((Level::Good, crate::reached::proof(when)));
                } else if r.tunnel.is_none() {
                    out.push((Level::Info, crate::reached::NOT_YET.into()));
                }
            } else if shared {
                out.push((Level::Warn, "That is a shared provider address (carrier-grade NAT). Port forwarding cannot work; use a tunnel (Friends page), or Radmin VPN, Hamachi or ZeroTier.".into()));
            } else {
                out.push((
                    Level::Info,
                    format!(
                        "For friends over the internet without a VPN: press Go public, which asks your router to open the port, or forward UDP port {} in your router to this PC yourself and then press Go public. Compare the router's WAN/internet address with {ip}: if they differ, the provider shares the address (common on 4G/5G) and forwarding cannot work.",
                        r.server_port
                    ),
                ));
            }
        }
        None => out.push((
            Level::Info,
            "The public address could not be found (no internet, or the lookup service is unreachable)."
                .into(),
        )),
    }

    if !r.masters.is_empty() {
        let responded: Vec<&MasterResult> = r.masters.iter().filter(|m| m.responded).collect();
        if responded.is_empty() {
            out.push((Level::Info, "The BOIII server list did not answer.".into()));
        } else if responded.iter().any(|m| m.listed) {
            out.push((Level::Good, "The BOIII server list shows your server. This does not prove friends can reach it, only that the server announced itself.".into()));
        } else if r.server_answers {
            out.push((Level::Info, "The BOIII server list does not show your server (normal for a few minutes after a start, and behind a shared address).".into()));
        }
    } else if r.server_answers && r.public_ip.is_some() {
        let why = match (&r.tunnel, r.listed) {
            (Some(_), _) => "it can only show the address of this PC, not the tunnel",
            (None, false) => "that is switched off on the Friends page",
            (None, true) => "only a public server is announced there",
        };
        out.push((Level::Info, format!("Your server is not in BOIII's server list: {why}.")));
    }
    out
}

pub fn format(r: &Report) -> String {
    format_findings(&findings(r))
}

/// Findings as lines of text, for the log and the terminal.
pub fn format_findings(findings: &[(Level, String)]) -> String {
    findings
        .iter()
        .map(|(level, text)| {
            let mark = match level {
                Level::Good => "[ OK ]",
                Level::Warn => "[ !! ]",
                Level::Info => "[info]",
            };
            format!("{mark} {text}")
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_addresses() {
        assert_eq!(normalize_tunnel(" Name.JoinMC.link:12345 ").as_deref(), Some("name.joinmc.link:12345"));
        assert_eq!(normalize_tunnel("147.185.221.20:31337").as_deref(), Some("147.185.221.20:31337"));
        assert_eq!(normalize_tunnel("host.example.:27017").as_deref(), Some("host.example:27017"));
        for bad in [
            "",
            "host",
            "host:",
            ":123",
            "host:0",
            "host:70000",
            "http://host:123",
            "[::1]:123",
            "a b:123",
            "-bad.com:1",
            "1.2.3:55",
            "host:12 3",
            "ho\"st:1",
        ] {
            assert_eq!(normalize_tunnel(bad), None, "{bad}");
        }
    }

    #[test]
    fn master_packets() {
        let target = Ipv4Addr::new(51, 235, 8, 110);
        let mut packet = vec![0xFF; 4];
        packet.extend_from_slice(b"getserversResponse\n\0\\");
        packet.extend_from_slice(&[1, 2, 3, 4, 0x69, 0x89, b'\\']); // 1.2.3.4:27017
        packet.extend_from_slice(&[51, 235, 8, 110, 0x69, 0x8A, b'\\']); // target, port 27018
        packet.extend_from_slice(&[51, 235, 8, 110, 0x69, 0x89, b'\\']); // target, port 27017
        packet.extend_from_slice(b"EOT\0\0\0");
        assert_eq!(parse_master_packet(&packet, target, 27017), Some((3, true)));
        assert_eq!(parse_master_packet(&packet, target, 27030), Some((3, false)));
        assert_eq!(parse_master_packet(&packet, Ipv4Addr::new(9, 9, 9, 9), 27017), Some((3, false)));
        assert_eq!(parse_master_packet(b"\xff\xff\xff\xffsomethingElse", target, 27017), None);
        assert_eq!(parse_master_packet(b"getserversResponse", target, 27017), None);
    }

    #[test]
    fn firewall_answers() {
        assert_eq!(parse_firewall("allow=2 block=0\r\n"), Firewall::Allowed(2));
        assert_eq!(parse_firewall("allow=0 block=0"), Firewall::NoRule);
        assert_eq!(parse_firewall("allow=3 block=1"), Firewall::Blocked);
        assert_eq!(parse_firewall("allow=0 block=0 off=0"), Firewall::NoRule);
        assert_eq!(parse_firewall("allow=0 block=0 off=1"), Firewall::Off);
        // What cannot be read is no reason to send somebody to the firewall.
        for (said, out) in [
            ("allow=0 block=0", true),
            ("allow=3 block=1", true),
            ("allow=2 block=0", false),
            ("off=1", false),
            ("", false),
        ] {
            assert_eq!(parse_firewall(said).keeps_players_out(), out, "{said}");
        }
        assert!(matches!(parse_firewall("something went wrong"), Firewall::Unknown(_)));
    }

    #[test]
    fn findings_explain_the_common_cases() {
        let base = Report {
            server_port: 27017,
            server_answers: true,
            addresses: vec![Addr {
                adapter: "Radmin VPN".into(),
                ip: Ipv4Addr::new(26, 1, 2, 3),
                kind: AddrKind::Together(net::Together::Radmin),
            }],
            vpn: None,
            public_ip: Some(Ipv4Addr::new(100, 70, 1, 2)),
            firewall: Firewall::NoRule,
            masters: vec![MasterResult {
                host: "m".into(),
                responded: true,
                listed: false,
                entries: 100,
                error: String::new(),
            }],
            listed: true,
            tunnel: None,
            tunnel_answer: None,
            open: None,
            reached: None,
        };
        let text = format(&base);
        assert!(text.contains("[ OK ] The server is running"));
        assert!(text.contains("no allow rule") && text.contains("UDP port 27017"));
        assert!(text.contains("Radmin VPN is active (26.1.2.3)"));
        assert!(!text.contains("goes to the internet through"));
        let vpn = Some("NordLynx".to_string());
        let text = format(&Report { vpn: vpn.clone(), ..base.clone() });
        assert!(text.contains("through a VPN (\"NordLynx\")"), "{text}");
        let tunnel = Some("abc.playit.gg:1234".to_string());
        let text = format(&Report { vpn, tunnel, ..base.clone() });
        assert!(!text.contains("NordLynx"), "a tunnel works in a VPN too: {text}");
        assert!(text.contains("carrier-grade NAT"));
        assert!(text.contains("does not show your server"));

        let mut good = base.clone();
        good.public_ip = Some(Ipv4Addr::new(51, 235, 8, 110));
        good.firewall = Firewall::Allowed(1);
        good.masters[0].listed = true;
        good.tunnel = Some("x.joinmc.link:1".into());
        let text = format(&good);
        assert!(
            text.contains("forward UDP port 27017")
                && text.contains("shows your server")
                && text.contains("tunnel address x.joinmc.link:1")
        );
        assert!(!text.contains("carrier-grade"));
        good.tunnel_answer = Some(tunnel::Answer::Works);
        assert!(format(&good).contains("[ OK ] The server answers at your tunnel address x.joinmc.link:1"));
        good.tunnel_answer = Some(tunnel::Answer::Silent);
        assert!(format(&good).contains("does not answer at your tunnel address x.joinmc.link:1"));

        good.open = Some("51.235.8.110:27019".into());
        let text = format(&good);
        assert!(text.contains("players connect to 51.235.8.110:27019") && !text.contains("press Go public"));
        good.tunnel = None;
        assert!(format(&good).contains("Not proven yet that friends get in"));
        good.reached = Some(crate::autopilot::now());
        let text = format(&good);
        assert!(text.contains("[ OK ] Friends get in") && !text.contains("Not proven yet"), "{text}");

        let mut home = base.clone();
        home.masters.clear();
        assert!(format(&home).contains("only a public server is announced"));
        home.listed = false;
        assert!(format(&home).contains("switched off on the Friends page"));

        let mut off = base;
        off.server_answers = false;
        off.public_ip = None;
        off.masters.clear();
        let text = format(&off);
        assert!(text.contains("not running") && text.contains("could not be found"));
    }
}

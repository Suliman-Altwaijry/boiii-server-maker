//! "Go public": one step from a stopped server to one that players on the
//! internet can join, and back.
//!
//! 1. [`plan`] looks at what has to change, and [`Plan::question`] puts it
//!    in plain words for the user to agree to.
//! 2. [`go`] sets up and starts the server, lets it through the Windows
//!    Firewall, opens the router's port and works out the public address.
//! 3. [`keep_open`] follows router restarts and a new address. The
//!    [`Caretaker`](crate::caretaker::Caretaker) calls it.
//! 4. [`stop`] stops the server and closes the router's port again.

use crate::error::{io_ctx, Error, Result};
use crate::firewall::{self, Answer};
use crate::fsutil;
use crate::left_out;
use crate::net::{self, AddrKind};
use crate::netcheck::{self, Firewall, Level};
use crate::next_step::files_at_hand;
use crate::router::{self, is_internet_address, OpenPort, Router, Way};
use crate::server::{self, Env, SetupOptions, State, Status};
use crate::settings::Settings;
use crate::tunnel;
use crate::{reached, sent_invite};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A port the router forwards to this PC, as asked for by this program.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mapping {
    /// Port on the router's internet side.
    pub external: u16,
    /// Seconds since 1970.
    pub opened_at: u64,
    /// Seconds after which the router drops it by itself. 0 = never.
    pub lease: u32,
    /// How the router was asked.
    #[serde(default)]
    pub way: Way,
    /// The address of this PC at home that it leads to.
    #[serde(default)]
    pub to: Option<Ipv4Addr>,
}

impl Mapping {
    /// Seconds after which to ask again at the latest, so that it never runs out.
    pub fn renew_within(&self) -> Option<u64> {
        (self.lease > 0).then_some(u64::from(self.lease) / 2)
    }

    /// Whether the router agreed in that time.
    pub(crate) fn is_from_the_last(&self, time: Duration) -> bool {
        now().saturating_sub(self.opened_at) < time.as_secs()
    }

    /// False once the router has dropped it: the port may be another device's now.
    fn still_ours(&self, now: u64) -> bool {
        self.lease == 0 || now < self.opened_at.saturating_add(self.lease.into())
    }
}

/// The server is open to the internet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opening {
    /// What players connect to, `address:port`.
    pub address: String,
    /// The server's port on this PC that it leads to.
    pub port: u16,
    /// None when no port had to be opened (a tunnel, or forwarded by hand).
    pub mapping: Option<Mapping>,
    /// This PC went to the internet through a VPN then, and it works that way.
    #[serde(default)]
    pub vpn: bool,
}

impl Opening {
    /// False for a tunnel, which has a name and leads past every VPN.
    pub fn is_direct(&self) -> bool {
        self.address.parse::<SocketAddrV4>().is_ok()
    }

    /// False for what the router said while it was not known yet whether
    /// players can get in: its address may be one only the provider can reach.
    fn can_be_reached(&self) -> bool {
        // A tunnel has a name instead.
        self.address.parse::<SocketAddrV4>().map_or(true, |a| is_internet_address(*a.ip()))
    }
}

/// `public.json` in the data folder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// The user has agreed to going public before.
    agreed: bool,
    /// And to strangers who can open the mod menu.
    menu_for_strangers: bool,
    open: Option<Opening>,
}

/// Going public, closing and renewing never run at the same time, also not
/// between a window and `bsm`: a port that one has just closed would be open
/// again, with no server behind it.
static ROUTER_WORK: Mutex<()> = Mutex::new(());

fn router_work(env: &Env) -> fsutil::Alone {
    fsutil::one_at_a_time(&ROUTER_WORK, &env.data_dir.join("router.lock"))
}

fn file(env: &Env) -> PathBuf {
    env.data_dir.join("public.json")
}

fn load(env: &Env) -> Saved {
    fsutil::load_json(&file(env))
}

fn store(env: &Env, saved: &Saved) -> Result<()> {
    io_ctx(std::fs::create_dir_all(&env.data_dir), "create", &env.data_dir)?;
    fsutil::write_whole(&file(env), &serde_json::to_string_pretty(saved)?)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// How players on the internet reach the server, if it is public.
pub fn current(env: &Env) -> Option<Opening> {
    load(env).open.filter(Opening::can_be_reached)
}

/// What to say while it is so.
pub const STRANGERS_CAN_CHEAT: &str =
    "Strangers can join this server and use every cheat, kick players and end the \
    game: it is open to the internet, has no password, and its mod menu opens for everybody.";

/// Whether that is so with the running server, and the host has not agreed to
/// it. Any change of the settings can bring it about, long after going public.
pub fn strangers_can_cheat(env: &Env) -> bool {
    let saved = load(env);
    let open = saved.open.is_some_and(|open| open.can_be_reached());
    let met = || server::live::met(env);
    let free = |s: Settings| s.menu && s.password.is_empty() && s.menu_is_for_everybody();
    open && !saved.menu_for_strangers && free(met())
}

/// The host wants it that way.
pub fn let_strangers_cheat(env: &Env) -> Result<()> {
    let _one_at_a_time = router_work(env);
    store(env, &Saved { menu_for_strangers: true, ..load(env) })
}

/// Whether BOIII's server list, which everybody sees in the game, is told about
/// the server. It would show the address of this PC: of no use while others
/// cannot reach it there, and what somebody with a tunnel may want to hide.
pub fn is_announced(env: &Env) -> bool {
    env.settings.listed
        && env.settings.tunnel_address().is_none()
        && current(env).is_some_and(|open| open.is_direct())
}

/// Tells the running server the same, and the list at once. By itself the
/// server speaks up every five minutes.
pub fn announce(env: &Env) -> Result<()> {
    let console = server::console(env)?;
    let announced = is_announced(env);
    if announced {
        console.send("set sv_lanonly 0")?;
        console.send("heartbeat")?;
    } else {
        console.send("set sv_lanonly 1")?;
    }
    server::note_announced(env, announced)
}

// ----------------------------------------------------------------------------
// Before: what changes, and asking for it.

/// What going public takes on this PC.
#[derive(Debug, Clone)]
pub struct Plan {
    pub port: u16,
    pub firewall: Firewall,
    /// False: leave the Windows Firewall alone.
    pub change_firewall: bool,
    pub tunnel: Option<String>,
    pub agreed_before: bool,
    /// The user has forwarded the port in the router.
    by_hand: bool,
    listed: bool,
    has_password: bool,
    menu: bool,
    menu_for_everyone: bool,
    /// Somebody is let into the menu by a name, which others can take.
    menu_by_name: bool,
}

/// Looks at what has to change. Changes nothing. Takes a few seconds.
pub fn plan(env: &Env, change_firewall: bool, log: &dyn Fn(&str)) -> Plan {
    let settings = &env.settings;
    let change_firewall = change_firewall && !router::is_trial();
    let tunnel = settings.tunnel_address().map(str::to_string);
    let firewall = if tunnel.is_some() || !change_firewall {
        Firewall::Unknown("not looked at".into())
    } else {
        log("Reading the Windows firewall rules for the server...");
        netcheck::firewall_for(&env.client_exe())
    };
    let status = server::status(env);
    let met = server::live::met(env);
    Plan {
        port: status.port,
        firewall,
        change_firewall,
        tunnel,
        agreed_before: load(env).agreed,
        by_hand: settings.port_forwarded,
        listed: settings.listed,
        has_password: !met.password.is_empty(),
        menu: met.menu,
        menu_for_everyone: settings.menu_is_for_everybody(),
        menu_by_name: !settings.menu_players.is_empty(),
    }
}

impl Plan {
    /// The firewall keeps players out until a rule is added.
    fn needs_rule(&self) -> bool {
        self.firewall.keeps_players_out() && self.change_firewall && self.tunnel.is_none()
    }

    /// Strangers can join, open the mod menu and use every cheat in it.
    fn strangers_get_the_menu(&self) -> bool {
        self.menu && self.menu_for_everyone && !self.has_password
    }

    /// What to ask before going public. None when there is nothing new to
    /// agree to: then going public really is one click.
    pub fn question(&self) -> Option<String> {
        if self.agreed_before && !self.needs_rule() && !self.strangers_get_the_menu() {
            return None;
        }
        let mut s = String::from(
            "This starts the server and opens it to the internet, so people outside your home can join.\n\n\
             What changes:\n",
        );
        match (&self.tunnel, &self.firewall) {
            (Some(tunnel), _) => s.push_str(&format!(
                "- Nothing on this PC or your router: players use your tunnel {tunnel}.\n"
            )),
            (None, firewall) => {
                if self.needs_rule() {
                    s.push_str(match firewall {
                        Firewall::Blocked => {
                            "- Windows Firewall blocks boiii.exe at the moment. The rules for boiii.exe are \
                             replaced by one that lets players in. Windows asks for permission next.\n"
                        }
                        _ => "- Windows Firewall lets players reach boiii.exe. Windows asks for permission next.\n",
                    });
                }
                s.push_str(&if self.by_hand {
                    format!("- Nothing on your router: you sent UDP port {} to this PC there yourself.\n", self.port)
                } else {
                    format!(
                        "- Your router is asked to send UDP port {} to this PC. \"Stop server\" undoes that.\n",
                        self.port
                    )
                });
            }
        }
        s.push_str("\nGood to know:\n");
        if self.tunnel.is_none() {
            s.push_str("- Players can see your public internet address.\n");
            if self.listed {
                s.push_str(
                    "- BOIII's server list shows the server to everybody. A switch on the Friends page keeps \
                     it out of the list.\n",
                );
            }
        }
        if !self.has_password {
            s.push_str("- No password is set: anyone who finds the server can join.\n");
        }
        if self.strangers_get_the_menu() {
            s.push_str(
                "- The mod menu is open to EVERYONE: strangers could use every cheat, kick players and end \
                 the game. Set a password, switch the menu off, or choose who may open it (Mod menu page).\n",
            );
        } else if self.menu && self.menu_by_name && !self.has_password {
            s.push_str(
                "- The mod menu goes by names, and a stranger can use the same name. Choose your friends from \
                 those who have played here instead (Mod menu page), or set a password.\n",
            );
        }
        s.push_str("- This PC stays awake while the server is public.\n");
        Some(s)
    }
}

// ----------------------------------------------------------------------------
// Going public.

/// What came of it.
#[derive(Debug, Clone)]
pub struct Report {
    /// The server's port on this PC. Differs from the settings when that one was taken.
    pub port: u16,
    /// What players on the internet connect to. None if they cannot.
    pub address: Option<String>,
    /// The server answered at that address.
    pub confirmed: bool,
    pub findings: Vec<(Level, String)>,
}

impl Report {
    pub fn title(&self) -> &'static str {
        match (&self.address, self.confirmed) {
            (Some(_), true) => "Your server is public",
            (Some(_), false) => "Your server is open to the internet",
            (None, _) => "The server runs, but not for the internet yet",
        }
    }
}

/// What the router said.
#[derive(Debug, Clone, PartialEq, Eq)]
enum RouterAnswer {
    Silent,
    Refused(String),
    Open { external: u16, outside: Option<Ipv4Addr> },
}

/// Everything known about the way in from the internet.
#[derive(Debug, Clone)]
struct Facts {
    port: u16,
    /// This PC's address in the home network.
    local_ip: Option<Ipv4Addr>,
    /// This PC's address as a server on the internet sees it.
    public_ip: Option<Ipv4Addr>,
    /// That address belongs to this PC itself: there is no router in between.
    own_address: bool,
    router: RouterAnswer,
    /// The user has forwarded the port, so the router was not asked.
    by_hand: bool,
    /// The VPN that this PC's way to the internet leads through.
    vpn: Option<String>,
    /// The server answered at the public address.
    answered: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Verdict {
    Open {
        ip: Ipv4Addr,
        port: u16,
        confirmed: bool,
    },
    /// Players on the internet cannot get in; why, and what to do.
    Closed(String),
}

impl Facts {
    /// The address and port players would use, if there is a way in.
    fn candidate(&self) -> Option<(Ipv4Addr, u16)> {
        let (port, outside) = match &self.router {
            RouterAnswer::Open { external, outside } => (*external, *outside),
            _ => (self.port, None),
        };
        let ip = self.public_ip.or(outside).filter(|ip| is_internet_address(*ip))?;
        Some((ip, port))
    }

    fn verdict(&self) -> Verdict {
        const OTHER_WAYS: &str =
            "Use a tunnel instead, which is free (the Friends page and \"bsm tunnel\" show how), or Radmin VPN, \
             Hamachi or ZeroTier with friends you know: none of them needs the router.";
        let Some((ip, port)) = self.candidate() else {
            return Verdict::Closed(
                "Your public internet address could not be found. Is this PC online? Friends in your home \
                 network can join."
                    .into(),
            );
        };
        // An answer at the public address settles it, however the port got open.
        // This PC's own address always answers here, so that proves nothing.
        if self.own_address || self.answered {
            return Verdict::Open { ip, port, confirmed: !self.own_address };
        }
        // Many routers do not let this PC try it from inside.
        if self.by_hand {
            return Verdict::Open { ip, port, confirmed: false };
        }
        if let Some(name) = &self.vpn {
            let why = net::why_vpn_is_in_the_way(name);
            return Verdict::Closed(format!("{why}. Then press Go public again. {OTHER_WAYS}"));
        }
        let to = self.local_ip.map_or("this PC".to_string(), |local| local.to_string());
        let by_hand = format!(
            "forward UDP port {} to {to} there by hand and switch on \"I opened the port myself\" on the \
             Friends page",
            self.port
        );
        match &self.router {
            RouterAnswer::Open { outside: Some(outside), .. } if !is_internet_address(*outside) => {
                Verdict::Closed(format!(
                    "Your router's own address is {outside}, not a public one: your internet provider shares \
                     one address between customers (common on 4G/5G), or there is a second router in between. \
                     No port can be opened from here. {OTHER_WAYS}"
                ))
            }
            RouterAnswer::Open { outside: Some(outside), .. } if *outside != ip => Verdict::Closed(format!(
                "Your router's address is {outside}, but the internet sees this PC as {ip}. If a VPN is \
                 running on this PC, switch it off and press Go public again. Otherwise your provider shares \
                 the address. {OTHER_WAYS}"
            )),
            RouterAnswer::Open { .. } => Verdict::Open { ip, port, confirmed: false },
            RouterAnswer::Silent => Verdict::Closed(format!(
                "Your router did not answer the request to open the port. Switch on UPnP or NAT-PMP in the router's \
                 settings and press Go public again, or {by_hand}. {OTHER_WAYS}"
            )),
            RouterAnswer::Refused(why) => Verdict::Closed(format!(
                "Your router refused to open the port ({why}). Allow UPnP or NAT-PMP port forwarding in its settings, or \
                 {by_hand}. {OTHER_WAYS}"
            )),
        }
    }
}

/// Whether the Windows Firewall keeps everybody else away from the server, also
/// one that is for the home network only. Changes nothing. Takes a few seconds.
pub fn is_kept_from_players(env: &Env) -> bool {
    // A tunnel's program runs on this PC, where the firewall is not in the way.
    env.settings.tunnel_address().is_none() && netcheck::firewall_for(&env.client_exe()).keeps_players_out()
}

/// Lets players through the Windows Firewall, without going public. Windows
/// asks the user for permission, unless they get through already.
pub fn let_players_in(env: &Env, log: &dyn Fn(&str)) -> Result<Answer> {
    log("Reading the Windows firewall rules for the server...");
    match netcheck::firewall_for(&env.client_exe()) {
        Firewall::Allowed(_) | Firewall::Off => Ok(Answer::Added),
        Firewall::Unknown(why) => {
            Err(Error::Other(format!("The Windows Firewall could not be read ({why}).")))
        }
        closed @ (Firewall::NoRule | Firewall::Blocked) => add_rule(env, &closed, log),
    }
}

fn add_rule(env: &Env, now: &Firewall, log: &dyn Fn(&str)) -> Result<Answer> {
    log("Asking Windows to let players through the firewall (Windows wants your permission)...");
    let answer = firewall::allow(&env.client_exe(), *now == Firewall::Blocked)?;
    if answer == Answer::Added {
        log("Windows Firewall now lets players reach the server.");
    }
    Ok(answer)
}

/// Lets players through the Windows Firewall when the plan says so. Never
/// fails: a server without the rule still works at home.
fn open_firewall(env: &Env, plan: &Plan, log: &dyn Fn(&str)) -> Option<(Level, String)> {
    let hint =
        "Players may not get in. Press Go public again, or choose Allow if Windows asks about boiii.exe.";
    if plan.tunnel.is_some() || !plan.change_firewall {
        return None;
    }
    match &plan.firewall {
        Firewall::Unknown(why) => {
            return Some((Level::Info, format!("The Windows Firewall could not be read ({why}). {hint}")))
        }
        Firewall::Allowed(_) | Firewall::Off => return None,
        Firewall::NoRule | Firewall::Blocked => {}
    }
    match add_rule(env, &plan.firewall, log) {
        Ok(Answer::Added) => None,
        Ok(Answer::Declined) => Some((
            Level::Warn,
            format!("Windows Firewall was not changed, because permission was not given. {hint}"),
        )),
        Err(e) => Some((Level::Warn, format!("{e} {hint}"))),
    }
}

/// Starts the server if needed and opens it to the internet. The user has
/// agreed to [`Plan::question`] by now.
///
/// An error means the server does not run; then no port is left open either.
/// When it runs but players on the internet cannot get in, the [`Report`]
/// says why.
pub fn go(env: &Env, plan: &Plan, log: &dyn Fn(&str)) -> Result<Report> {
    let report = open_up(env, plan, log);
    if report.is_err() && server::status(env).state == State::Stopped {
        close(env, log);
    }
    report
}

fn open_up(env: &Env, plan: &Plan, log: &dyn Fn(&str)) -> Result<Report> {
    let mut env = env.clone();
    let mut saved = load(&env);
    saved.agreed = true;
    saved.menu_for_strangers = plan.strangers_get_the_menu();
    store(&env, &saved)?;

    let before = server::status(&env);
    if before.stopped_by.is_some() && before.state != State::Stopped {
        // Nobody can be on it: a mistake in a script or a crash has ended the map.
        server::stop(&env, log)?;
    }
    let running = before.state != State::Stopped && before.stopped_by.is_none();
    if !running {
        files_at_hand(&env)?;
    }
    // Early, while the user is still at the PC: setup can take a while.
    let mut findings: Vec<_> = open_firewall(&env, plan, log).into_iter().collect();
    if !running {
        server::run_setup(&env, SetupOptions::default(), log)?;
        server::start(&env, log)?;
        // Another one if that was taken.
        env.settings.port = server::started_with(&env).map_or(env.settings.port, |s| s.port);
    }
    let port = server::status(&env).port;
    let by_hand = env.settings.port_forwarded;
    if (by_hand || plan.tunnel.is_some()) && saved.open.as_ref().is_some_and(|o| o.mapping.is_some()) {
        // The router is not needed any more.
        close(&env, log);
        saved.open = None;
    }

    if let Some(tunnel) = &plan.tunnel {
        saved.open = Some(Opening { address: tunnel.clone(), port, mapping: None, vpn: false });
        store(&env, &saved)?;
        let status = load_map(&env, &mut findings, log)?;
        findings.extend(cut_off(&env, status.port));
        if status.state == State::Running {
            log("Trying the tunnel...");
        }
        let answer = tunnel::check(&env, &status);
        let why = answer.and_then(|answer| answer.why(tunnel, status.port));
        let address = why.is_none().then(|| tunnel.clone());
        findings.insert(
            0,
            match (why, answer) {
                (Some(why), _) => (
                    Level::Warn,
                    format!("{why} Nothing else is needed here: this program goes on trying, and says when it works."),
                ),
                (None, Some(_)) => (Level::Good, "The server answers at your tunnel address.".into()),
                (None, None) => (
                    Level::Info,
                    format!("Players use your tunnel address {tunnel}. Keep the tunnel program running, pointing to 127.0.0.1:{port}."),
                ),
            },
        );
        return Ok(Report { port, address, confirmed: answer.is_some(), findings });
    }

    // The map first: only then it is certain which port the server got.
    let status = load_map(&env, &mut findings, log)?;
    let port = status.port;
    findings.extend(cut_off(&env, port));
    log("Asking for the public address...");
    let public_ip = netcheck::public_ip(&env.data_dir.join("tmp"));
    let own_address = net::addresses().iter().any(|a| a.kind == AddrKind::Public && Some(a.ip) == public_ip);
    let (router, mapping, local_ip) = if own_address || by_hand {
        (RouterAnswer::Silent, None, public_ip)
    } else {
        open_router(&env, port, log)
    };

    let vpn = net::vpn_in_the_way();
    let mut facts = Facts { port, local_ip, public_ip, own_address, router, by_hand, vpn, answered: false };
    if let Some((ip, external)) = facts.candidate().filter(|_| !own_address && status.state == State::Running)
    {
        log("Trying the public address...");
        let try_once = || {
            net::query(ip.into(), external, Duration::from_millis(1500))
                .is_some_and(|there| same_server(&status.info, &there))
        };
        facts.answered = try_once() || try_once();
    }
    let (address, confirmed) = match facts.verdict() {
        Verdict::Open { ip, port: external, confirmed } => {
            let address = format!("{ip}:{external}");
            // Reachable although the router says nothing now: it may still have the port from before.
            let mapping = mapping.or_else(|| saved.open.take()?.mapping.filter(|m| m.still_ours(now())));
            let open = Opening { address: address.clone(), port, mapping, vpn: facts.vpn.is_some() };
            if sent_invite::outdated(&env, Some(&open)).is_some() {
                let text =
                    "Your internet address is not the same as the last time. Friends need this new invite: \
                            the old one, and the server in their Favorites, lead nowhere now.";
                findings.push((Level::Warn, text.into()));
            }
            sent_invite::note(&env.data_dir, &address, &server::live::met(&env).password);
            let proof = reached::last(&env.data_dir, &open);
            saved.open = Some(open);
            store(&env, &saved)?;
            findings.extend(tell_the_list(&env));
            findings.insert(
                0,
                if confirmed {
                    (Level::Good, "The server answers at its public address.".into())
                } else if let Some(when) = proof {
                    (Level::Good, reached::proof(when))
                } else {
                    (
                        Level::Info,
                        "This PC cannot test its own public address (many routers do not allow that), so ask \
                         one friend to join to be sure."
                            .into(),
                    )
                },
            );
            (Some(address), confirmed)
        }
        Verdict::Closed(why) => {
            // The port leads nowhere: do not leave it open.
            close(&env, log);
            findings.insert(0, (Level::Warn, why));
            (None, false)
        }
    };
    Ok(Report { port, address, confirmed, findings })
}

/// Another program can take the port while the server is still starting.
fn cut_off(env: &Env, port: u16) -> Option<(Level, String)> {
    let wanted = env.settings.port;
    let what = env.settings.leads_to_the_port().filter(|_| port != wanted)?;
    let text = format!(
        "Another program, perhaps the game, took UDP port {wanted} while the server was starting, so the server uses \
         {port}. But {what} leads to {wanted}. Close that program, restart the server, and open the game after that."
    );
    Some((Level::Warn, text))
}

/// The list hears of the server now that it can be reached, and with the port
/// that the router uses.
fn tell_the_list(env: &Env) -> Option<(Level, String)> {
    let told = announce(env);
    is_announced(env).then(|| {
        let text = match told {
            Ok(()) => "BOIII's server list shows it in a moment, so others can find it too. A switch on the Friends page keeps it out.",
            Err(_) => "BOIII's server list could not be told about it yet. An open window of this program tries again.",
        };
        (Level::Info, text.into())
    })
}

/// Waits until players can join. A script that ends the map is left out, and
/// the findings say so.
fn load_map(env: &Env, findings: &mut Vec<(Level, String)>, log: &dyn Fn(&str)) -> Result<Status> {
    log("Waiting for the map to load...");
    let status = server::wait_and_mend(env, server::LOADING_TIME, log)?;
    if let Some(culprit) = &status.stopped_by {
        close(env, log);
        return Err(Error::Other(format!("The map did not load, so nobody can join. {}", culprit.explain())));
    }
    if status.state == State::Stopped {
        let why = status.closed(true);
        return Err(Error::Other(
            why.unwrap_or_else(|| "The server was stopped before the map came up.".into()),
        ));
    }
    if status.state == State::Starting {
        let text = "The map is still loading. Players can join when the header says Running.";
        findings.push((Level::Info, text.into()));
        findings.extend(status.trouble(Duration::ZERO).map(|why| (Level::Warn, why)));
    }
    let out = left_out::describe(&left_out::list(&env.data_dir, &env.settings));
    findings.extend(out.into_iter().map(|out| (Level::Warn, out)));
    Ok(status)
}

/// Asks the router for the port and notes it straight away, so that a crash
/// of this program does not leave a port open that nobody knows of.
fn open_router(
    env: &Env,
    port: u16,
    log: &dyn Fn(&str),
) -> (RouterAnswer, Option<Mapping>, Option<Ipv4Addr>) {
    let _one_at_a_time = router_work(env);
    log("Looking for your router...");
    let Some(router) = Router::find() else {
        log("No router answered.");
        return (RouterAnswer::Silent, None, net::default_local_ip());
    };
    let local_ip = Some(router.local_ip());
    let mut saved = load(env);
    let before = saved.open.take().and_then(|o| Some((o.mapping?, o.port)));
    let before = before.filter(|(mapping, _)| mapping.still_ours(now()));
    let first = before.as_ref().map_or(port, |(mapping, _)| mapping.external);
    if let Some((mapping, led_to)) = &before {
        forget_old_address(&router, mapping, *led_to);
    }
    let natpmp = || Router::find_by(Way::NatPmp);
    let (router, opened) = open_with(router, natpmp, port, first);
    match opened {
        Ok(open) => {
            log(&format!("The router sends UDP port {} to this PC.", open.external));
            let mapping = Mapping {
                external: open.external,
                opened_at: now(),
                lease: open.lease,
                way: router.way(),
                to: Some(router.local_ip()),
            };
            let outside = router.outside_address();
            let address = format!("{}:{}", outside.unwrap_or(Ipv4Addr::UNSPECIFIED), open.external);
            saved.open = Some(Opening { address, port, mapping: Some(mapping.clone()), vpn: false });
            if let Err(e) = store(env, &saved) {
                log(&format!("Could not note the open port: {e}"));
            }
            (RouterAnswer::Open { external: open.external, outside }, Some(mapping), local_ip)
        }
        Err(why) => {
            log(&format!("The router did not open the port: {why}."));
            (RouterAnswer::Refused(why), None, local_ip)
        }
    }
}

/// A router that refuses with UPnP may still agree when asked with NAT-PMP.
fn open_with(
    router: Router,
    natpmp: impl FnOnce() -> Option<Router>,
    port: u16,
    first: u16,
) -> (Router, std::result::Result<OpenPort, String>) {
    let opened = router.open(port, first);
    if opened.is_err() && router.way() == Way::Upnp {
        if let Some(other) = natpmp() {
            if let Ok(open) = other.open(port, first) {
                return (other, Ok(open));
            }
        }
    }
    (router, opened)
}

/// Whether an answer from the public address came from this server. The port
/// may lead to another PC at home that hosts a server too.
pub(crate) fn same_server(here: &BTreeMap<String, String>, there: &BTreeMap<String, String>) -> bool {
    ["hostname", "sv_maxclients"].iter().all(|key| here.get(*key) == there.get(*key))
}

// ----------------------------------------------------------------------------
// While it is public.

/// Asks the router for the port again: it forgets it when it restarts, and
/// after a week. Also follows a changed server port or public address.
/// Does nothing when the server is not public or uses a tunnel.
pub fn keep_open(env: &Env, log: &dyn Fn(&str)) -> std::result::Result<(), String> {
    let _one_at_a_time = router_work(env);
    let Some(open) = load(env).open else { return Ok(()) };
    let status = server::status(env);
    if status.state == State::Stopped {
        return Ok(());
    }
    let renewed = match &open.mapping {
        Some(mapping) => {
            let router = Router::find_by(mapping.way).ok_or("The router does not answer")?;
            renew(&router, &open, mapping, status.port, now())?
        }
        None => {
            // A VPN that came later has an address of its own, where nobody gets in.
            let in_the_way = !open.vpn && net::vpn_in_the_way().is_some();
            let ask = || netcheck::public_ip(&env.data_dir.join("tmp")).filter(|_| !in_the_way);
            match moved_to(&open, status.port, ask) {
                Some(moved) => moved,
                None => return Ok(()),
            }
        }
    };
    if renewed.address != open.address {
        log(&format!("The public address of the server is now {}. Send a new invite.", renewed.address));
    }
    let moved = renewed.address != open.address;
    let mut saved = load(env);
    saved.open = Some(renewed);
    store(env, &saved).map_err(|e| e.to_string())?;
    if moved && is_announced(env) {
        let _ = announce(env); // within five minutes it does so by itself
    }
    Ok(())
}

/// A port that was forwarded by hand stays open, but the provider may give the
/// router another address. The server's own port is the one that players use.
/// None if nothing changed, and for a tunnel.
fn moved_to(open: &Opening, port: u16, public_ip: impl FnOnce() -> Option<Ipv4Addr>) -> Option<Opening> {
    let before: SocketAddrV4 = open.address.parse().ok()?;
    let ip = public_ip().filter(|ip| is_internet_address(*ip)).unwrap_or(*before.ip());
    let now = Opening { address: format!("{ip}:{port}"), port, ..open.clone() };
    (now != *open).then_some(now)
}

/// To the router, this PC with a new address at home is another device: the
/// port would count as taken, the server would move to the next one, and every
/// invite would be wrong. A router that does not allow it closes the port later.
fn forget_old_address(router: &Router, mapping: &Mapping, port: u16) {
    if mapping.to.is_some_and(|to| to != router.local_ip()) {
        let _ = router.close(mapping.external, port);
    }
}

fn renew(
    router: &Router,
    open: &Opening,
    mapping: &Mapping,
    port: u16,
    now: u64,
) -> std::result::Result<Opening, String> {
    let moved = port != open.port;
    if mapping.still_ours(now) {
        if moved {
            router.close(mapping.external, open.port)?;
        } else {
            forget_old_address(router, mapping, open.port);
        }
    }
    let got = router.open(port, if moved { port } else { mapping.external })?;
    let before = open.address.split(':').next().unwrap_or_default().to_string();
    let ip = router
        .outside_address()
        .filter(|ip| is_internet_address(*ip))
        .map(|ip| ip.to_string())
        .unwrap_or(before);
    Ok(Opening {
        address: format!("{ip}:{}", got.external),
        port,
        mapping: Some(Mapping {
            external: got.external,
            opened_at: now,
            lease: got.lease,
            way: router.way(),
            to: Some(router.local_ip()),
        }),
        vpn: open.vpn,
    })
}

/// Closes the router's port and forgets the public address. The server, if
/// it runs, stays reachable at home.
pub fn close(env: &Env, log: &dyn Fn(&str)) {
    if let Err(why) = try_close(env, log) {
        log(&why);
    }
}

/// An error says that the port is still open on the router.
fn try_close(env: &Env, log: &dyn Fn(&str)) -> std::result::Result<(), String> {
    let _one_at_a_time = router_work(env);
    let mut saved = load(env);
    let Some(open) = saved.open.take() else { return Ok(()) };
    if let Err(e) = store(env, &saved) {
        log(&format!("Could not save that the server is no longer public: {e}"));
    }
    if server::status(env).state == State::Running {
        let _ = announce(env);
    }
    let Some(mapping) = open.mapping.filter(|m| m.still_ours(now())) else { return Ok(()) };
    let router = Router::find_by(mapping.way).ok_or("it does not answer".to_string());
    let closed = router.and_then(|r| r.close(mapping.external, open.port));
    closed.map_err(|why| {
        format!(
            "UDP port {} could not be closed on the router ({why}). {}",
            mapping.external,
            if mapping.lease == 0 {
                "Remove \"Boiii Server Maker\" from the port forwarding or UPnP list in the router's settings."
            } else {
                "The router closes it by itself later, within a week at most."
            }
        )
    })?;
    log(&format!("Closed UDP port {} on the router.", mapping.external));
    Ok(())
}

/// Closes it for the internet while the server runs on. Returns what is still
/// open: this program closes only what it opened itself.
pub fn make_private(env: &Env, log: &dyn Fn(&str)) -> Option<String> {
    let open = current(env);
    if let Err(why) = try_close(env, log) {
        return Some(format!(
            "{why}\n\nUntil then, whoever knows the address can join. \"Stop server\" ends that."
        ));
    }
    let still = still_open(open.as_ref()).map(str::to_string);
    if still.is_none() {
        log("The server is no longer open to the internet. It keeps running for your home network.");
    }
    still
}

fn still_open(open: Option<&Opening>) -> Option<&'static str> {
    let open = open.filter(|open| open.mapping.is_none())?;
    Some(if open.address.parse::<SocketAddrV4>().is_ok() {
        "The port that you opened in your router yourself is STILL OPEN: whoever knows the address can join \
         until you remove it there or stop the server."
    } else {
        "Your tunnel is STILL OPEN: whoever knows its address can join until you close the tunnel program or \
         stop the server."
    })
}

/// A running server that was public the last time is public again, without
/// anybody at the PC: nothing is asked, and nothing happens that would have to
/// be. Returns false if there is something to ask.
pub fn go_unattended(env: &Env, log: &dyn Fn(&str)) -> Result<bool> {
    let plan = plan(env, false, log);
    if plan.question().is_some() {
        return Ok(false);
    }
    let report = go(env, &plan, log)?;
    match &report.address {
        Some(address) => {
            log(&format!("{}: {address}", report.title()));
            Ok(true)
        }
        None => {
            let bad = report.findings.iter().find(|(level, _)| *level == Level::Warn);
            let why = bad.map(|(_, text)| format!(" {text}")).unwrap_or_default();
            Err(Error::Other(format!("{}.{why}", report.title())))
        }
    }
}

/// Stops the server and starts it again. A public one stays public, also on
/// another port.
pub fn restart(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    server::restart(env, log)?;
    keep_open(env, log).map_err(|why| {
        Error::other(format!(
            "The server runs again, but the router could not be asked to keep its port open ({why})."
        ))
    })
}

/// Stops the server and closes what [`go`] opened on the router.
pub fn stop(env: &Env, log: &dyn Fn(&str)) -> Result<u32> {
    let stopped = server::stop(env, log);
    close(env, log);
    stopped
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::fake::{Behaviour, FakeRouter};
    use crate::router::LEASE_SECONDS;

    const PUBLIC: Ipv4Addr = Ipv4Addr::new(51, 235, 8, 110);

    fn facts() -> Facts {
        Facts {
            port: 27017,
            local_ip: Some(Ipv4Addr::new(192, 168, 1, 20)),
            public_ip: Some(PUBLIC),
            own_address: false,
            router: RouterAnswer::Open { external: 27017, outside: Some(PUBLIC) },
            by_hand: false,
            vpn: None,
            answered: false,
        }
    }

    fn reason(f: &Facts) -> String {
        match f.verdict() {
            Verdict::Closed(why) => why,
            open => panic!("expected no way in, got {open:?}"),
        }
    }

    #[test]
    fn an_open_port_is_public_and_an_answer_confirms_it() {
        let mut f = facts();
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: false });
        f.answered = true;
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: true });

        // Another device had the port: players use the router's port, not the server's.
        f.router = RouterAnswer::Open { external: 27019, outside: None };
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27019, confirmed: true });

        // Forwarded by hand, on a router without UPnP.
        f.router = RouterAnswer::Silent;
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: true });

        // The lookup service is down: the router knows its address too.
        let f = Facts { public_ip: None, ..facts() };
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: false });

        // No router at all. An answer to this PC's own address proves nothing.
        let f = Facts { own_address: true, router: RouterAnswer::Silent, answered: true, ..facts() };
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: false });
    }

    #[test]
    fn no_invite_is_handed_out_that_cannot_work() {
        let shared = Ipv4Addr::new(100, 70, 1, 2);
        let behind_nat = RouterAnswer::Open { external: 27017, outside: Some(shared) };
        let why = reason(&Facts { router: behind_nat, ..facts() });
        assert!(why.contains("100.70.1.2") && why.contains("shares") && why.contains("tunnel"), "{why}");

        let vpn = RouterAnswer::Open { external: 27017, outside: Some(Ipv4Addr::new(81, 2, 69, 142)) };
        let why = reason(&Facts { router: vpn, ..facts() });
        assert!(why.contains("VPN") && why.contains("81.2.69.142"), "{why}");

        let why = reason(&Facts { router: RouterAnswer::Silent, ..facts() });
        assert!(why.contains("UPnP") && why.contains("UDP port 27017 to 192.168.1.20"), "{why}");
        let why = reason(&Facts { router: RouterAnswer::Refused("not today".into()), ..facts() });
        assert!(why.contains("not today"), "{why}");

        // The router is not to blame if a VPN on this PC is in the way.
        let vpn = Some("NordLynx".to_string());
        let f = Facts { vpn, router: RouterAnswer::Silent, ..facts() };
        let why = reason(&f);
        assert!(why.contains("a VPN (\"NordLynx\")") && !why.contains("UPnP"), "{why}");
        assert!(matches!(Facts { by_hand: true, ..f.clone() }.verdict(), Verdict::Open { .. }));
        assert!(matches!(Facts { answered: true, ..f }.verdict(), Verdict::Open { .. }));

        let offline = Facts { public_ip: None, router: RouterAnswer::Silent, ..facts() };
        assert!(reason(&offline).contains("online"));
    }

    #[test]
    fn a_port_that_was_forwarded_by_hand() {
        // The router says nothing, and does not let this PC in from inside.
        let mut f = Facts { router: RouterAnswer::Silent, ..facts() };
        assert!(reason(&f).contains("192.168.1.20 there by hand and switch on"));
        f.by_hand = true;
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: false });
        f.answered = true;
        assert_eq!(f.verdict(), Verdict::Open { ip: PUBLIC, port: 27017, confirmed: true });
        let ask = Plan { agreed_before: false, by_hand: true, ..a_plan() }.question().unwrap();
        assert!(ask.contains("Nothing on your router") && !ask.contains("is asked to send"), "{ask}");

        // Closing it is not up to this program then.
        let own = Opening { address: "51.235.8.110:27017".into(), port: 27017, mapping: None, vpn: false };
        assert!(still_open(Some(&own)).unwrap().contains("in your router yourself is STILL OPEN"));
        let tunnel = Opening { address: "x.joinmc.link:1".into(), ..own.clone() };
        assert!(still_open(Some(&tunnel)).unwrap().contains("tunnel is STILL OPEN"));
        let mapping = Mapping { external: 27017, opened_at: 1, lease: 0, way: Way::Upnp, to: None };
        assert_eq!(still_open(Some(&Opening { mapping: Some(mapping), ..own })), None);

        // The provider gave the router another address.
        let open =
            |address: &str| Opening { address: address.into(), port: 27017, mapping: None, vpn: false };
        let other = Ipv4Addr::new(51, 235, 9, 7);
        let before = open("51.235.8.110:27017");
        assert_eq!(moved_to(&before, 27017, || Some(other)), Some(open("51.235.9.7:27017")));
        assert_eq!(moved_to(&before, 27017, || Some(PUBLIC)), None);
        assert_eq!(moved_to(&before, 27017, || None), None, "offline for a moment");
        // The server was started on another port since.
        let moved = Opening { port: 27020, ..open("51.235.8.110:27020") };
        assert_eq!(moved_to(&before, 27020, || Some(PUBLIC)), Some(moved));
        assert_eq!(moved_to(&open("x.joinmc.link:1"), 27020, || panic!("a tunnel has a name")), None);
    }

    fn a_plan() -> Plan {
        Plan {
            port: 27017,
            firewall: Firewall::Allowed(1),
            change_firewall: true,
            tunnel: None,
            agreed_before: true,
            by_hand: false,
            listed: true,
            has_password: true,
            menu: false,
            menu_for_everyone: true,
            menu_by_name: false,
        }
    }

    #[test]
    fn asks_only_when_there_is_something_new_to_agree_to() {
        assert_eq!(a_plan().question(), None, "after the first time it is one click");

        let first = Plan { agreed_before: false, ..a_plan() }.question().unwrap();
        assert!(first.contains("UDP port 27017") && first.contains("public internet address"));
        assert!(!first.contains("Firewall"), "the rule is there already: {first}");

        let rule = Plan { firewall: Firewall::NoRule, ..a_plan() };
        assert!(rule.question().unwrap().contains("lets players reach boiii.exe"));
        let blocked = Plan { firewall: Firewall::Blocked, ..a_plan() };
        assert!(blocked.question().unwrap().contains("replaced"));
        assert_eq!(Plan { change_firewall: false, ..rule.clone() }.question(), None);
        assert_eq!(Plan { firewall: Firewall::Off, ..a_plan() }.question(), None);

        let tunnel = Plan { tunnel: Some("x.joinmc.link:1".into()), ..rule };
        assert_eq!(tunnel.question(), None, "a tunnel needs neither firewall nor router");
        let first_tunnel = Plan { agreed_before: false, ..tunnel }.question().unwrap();
        assert!(first_tunnel.contains("x.joinmc.link:1") && !first_tunnel.contains("Firewall"));
    }

    #[test]
    fn warns_every_time_when_strangers_would_get_the_cheats() {
        let open_menu = Plan { menu: true, has_password: false, ..a_plan() };
        assert!(open_menu.question().unwrap().contains("open to EVERYONE"));
        assert_eq!(Plan { has_password: true, ..open_menu.clone() }.question(), None);
        let chosen = Plan { menu_for_everyone: false, ..open_menu };
        assert_eq!(chosen.question(), None);
        let first = Plan { agreed_before: false, ..chosen };
        assert!(!first.question().unwrap().contains("mod menu"), "nobody can copy an id");
        assert!(Plan { menu_by_name: true, ..first }.question().unwrap().contains("same name"));
    }

    fn env_in(dir: &std::path::Path, settings: Settings) -> Env {
        Env::new(settings, dir.to_path_buf(), Vec::new())
    }

    #[test]
    fn the_open_port_is_remembered_and_agreement_outlives_it() {
        let tmp = tempfile::tempdir().unwrap();
        let env = env_in(tmp.path(), Settings::default());
        assert_eq!((current(&env), load(&env).agreed), (None, false));

        // Forwarded by hand, so closing has nothing to ask the router.
        let open = Opening { address: "51.235.8.110:27017".into(), port: 27017, mapping: None, vpn: false };
        store(&env, &Saved { agreed: true, open: Some(open.clone()), ..Saved::default() }).unwrap();
        assert_eq!(current(&env), Some(open));
        close(&env, &|_| {});
        assert_eq!((current(&env), load(&env).agreed), (None, true));

        std::fs::write(file(&env), "{ broken").unwrap();
        assert_eq!(load(&env), Saved::default());
    }

    #[test]
    fn a_dropped_port_is_not_taken_from_someone_else() {
        let week =
            Mapping { external: 27017, opened_at: 1000, lease: LEASE_SECONDS, way: Way::Upnp, to: None };
        assert!(week.still_ours(1000 + u64::from(LEASE_SECONDS) - 1));
        assert!(!week.still_ours(1000 + u64::from(LEASE_SECONDS)));
        assert!(Mapping { lease: 0, ..week }.still_ours(u64::MAX));
    }

    #[test]
    fn renewing_follows_the_server_port_and_the_address() {
        let fake = FakeRouter::start(Behaviour { outside: PUBLIC.to_string(), ..Default::default() });
        let router = fake.find();
        let mapping = Mapping { external: 27019, opened_at: 0, lease: 0, way: Way::Upnp, to: None };
        let open = Opening {
            address: "9.9.9.9:27019".into(),
            port: 27017,
            mapping: Some(mapping.clone()),
            vpn: false,
        };

        // The router restarted and forgot the port; the provider gave out a new address.
        let renewed = renew(&router, &open, &mapping, 27017, 500).unwrap();
        assert_eq!(renewed.address, "51.235.8.110:27019", "players keep the same port");
        assert_eq!(fake.mappings.lock().unwrap().get(&27019).map(|m| m.1), Some(27017));

        // The server was restarted on another port.
        let mapping = renewed.mapping.clone().unwrap();
        assert_eq!((mapping.opened_at, mapping.lease), (500, LEASE_SECONDS));
        let moved = renew(&router, &renewed, &mapping, 27030, 600).unwrap();
        assert_eq!((moved.address.as_str(), moved.port), ("51.235.8.110:27030", 27030));
        let ports: Vec<u16> = fake.mappings.lock().unwrap().keys().copied().collect();
        assert_eq!(ports, [27030], "the old port is closed");
    }

    #[test]
    fn a_new_address_at_home_keeps_the_port() {
        let fake = FakeRouter::start(Behaviour { outside: PUBLIC.to_string(), ..Default::default() });
        let router = fake.find();
        let before = |to: Option<Ipv4Addr>| {
            // The router still sends the players to the address that this PC had.
            let there = ("192.168.1.5".to_string(), 27017, 0);
            *fake.mappings.lock().unwrap() = [(27017, there)].into();
            let mapping = Mapping { external: 27017, opened_at: 0, lease: 0, way: Way::Upnp, to };
            let address = format!("{PUBLIC}:27017");
            Opening { address, port: 27017, mapping: Some(mapping), vpn: false }
        };
        let open = before(Some(Ipv4Addr::new(192, 168, 1, 5)));
        let renewed = renew(&router, &open, open.mapping.as_ref().unwrap(), 27017, 500).unwrap();
        assert_eq!(renewed.address, open.address, "the invites are still right");
        assert_eq!(renewed.mapping.unwrap().to, Some(router.local_ip()));
        let to: Vec<_> = fake.mappings.lock().unwrap().iter().map(|(port, m)| (*port, m.0.clone())).collect();
        assert_eq!(to, [(27017, "127.0.0.1".to_string())]);

        // An entry that does not lead to an old address of this PC is another device's.
        let open = before(Some(router.local_ip()));
        let renewed = renew(&router, &open, open.mapping.as_ref().unwrap(), 27017, 500).unwrap();
        assert_eq!(renewed.address, format!("{PUBLIC}:27018"));
        assert_eq!(fake.mappings.lock().unwrap()[&27017].0, "192.168.1.5");
    }

    #[test]
    fn says_when_the_way_in_leads_to_another_port() {
        let tmp = tempfile::tempdir().unwrap();
        let mut env = env_in(tmp.path(), Settings::default());
        assert_eq!(cut_off(&env, 27018), None, "the router is asked for the port the server got");
        env.settings.port_forwarded = true;
        assert_eq!(cut_off(&env, 27017), None);
        let (level, text) = cut_off(&env, 27018).unwrap();
        assert!(level == Level::Warn && text.contains("your router leads to 27017"), "{text}");
    }

    #[test]
    fn another_program_at_the_router_is_waited_for() {
        let tmp = tempfile::tempdir().unwrap();
        let env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        let open = Opening { address: "abc.playit.gg:1234".into(), port: 27017, mapping: None, vpn: false };
        store(&env, &Saved { open: Some(open), ..Saved::default() }).unwrap();
        let theirs = fsutil::open_alone(&env.data_dir.join("router.lock")).unwrap();
        let closing = {
            let env = env.clone();
            std::thread::spawn(move || close(&env, &|_| ()))
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(current(&env).is_some() && !closing.is_finished(), "it is not our turn");
        drop(theirs);
        closing.join().unwrap();
        assert_eq!(current(&env), None);
    }

    #[test]
    fn a_menu_that_strangers_can_open_does_not_stay_unnoticed() {
        let tmp = tempfile::tempdir().unwrap();
        let with = |change: &dyn Fn(&mut Settings)| {
            let mut settings = Settings { menu: true, ..Settings::default() };
            settings.open_menu_for_everybody();
            change(&mut settings);
            Env::new(settings, tmp.path().to_path_buf(), Vec::new())
        };
        let env = with(&|_| ());
        assert!(!strangers_can_cheat(&env), "it is not public");
        let open = Opening { address: "51.235.8.110:27017".into(), port: 27017, mapping: None, vpn: false };
        store(&env, &Saved { agreed: true, open: Some(open), ..Saved::default() }).unwrap();
        assert!(strangers_can_cheat(&env));
        assert!(!strangers_can_cheat(&with(&|s| s.password = "brains".into())));
        assert!(!strangers_can_cheat(&with(&|s| s.menu = false)));
        assert!(!strangers_can_cheat(&with(&|s| s.menu_only = true)));
        let_strangers_cheat(&env).unwrap();
        assert!(!strangers_can_cheat(&env), "that is what the host wants");
        assert!(current(&env).is_some() && load(&env).agreed);
    }

    #[test]
    fn an_address_nobody_can_reach_is_never_shown() {
        let tmp = tempfile::tempdir().unwrap();
        let env = Env::new(Settings::default(), tmp.path().to_path_buf(), Vec::new());
        for (address, shown) in [
            ("51.235.8.110:27017", true),
            ("abc.playit.gg:1234", true),
            ("0.0.0.0:27017", false),
            ("100.72.1.9:27017", false),
            ("192.168.0.2:27017", false),
        ] {
            let mapping =
                Some(Mapping { external: 27017, opened_at: now(), lease: 0, way: Way::Upnp, to: None });
            let open = Some(Opening { address: address.into(), port: 27017, mapping, vpn: false });
            store(&env, &Saved { agreed: true, open: open.clone(), ..Saved::default() }).unwrap();
            assert_eq!(current(&env).is_some(), shown, "{address}");
            assert_eq!(load(&env).open, open, "still known, so that Stop closes the port");
        }
    }

    #[test]
    fn a_refusal_with_upnp_is_not_the_last_word() {
        use crate::natpmp::fake;
        let refuses = || FakeRouter::start(Behaviour { refuse: Some(606), ..Default::default() });
        let how = fake::Behaviour { longest: 7200, ..Default::default() };
        let (at, ports) = fake::start(how);
        let (router, opened) = open_with(refuses().find(), || Router::find_natpmp_at(at), 27017, 27017);
        assert_eq!((router.way(), opened.unwrap().external), (Way::NatPmp, 27017));
        assert_eq!(ports.lock().unwrap().len(), 1);

        // Neither: the first reason counts.
        let (router, opened) = open_with(refuses().find(), || None, 27017, 27017);
        assert_eq!((router.way(), opened.is_err()), (Way::Upnp, true));

        // UPnP agrees: nobody else is asked.
        let agrees = FakeRouter::start(Behaviour::default());
        let (router, opened) = open_with(agrees.find(), || panic!("not needed"), 27017, 27017);
        assert_eq!((router.way(), opened.is_ok()), (Way::Upnp, true));
    }

    #[test]
    fn the_answer_of_another_pc_is_not_this_server() {
        let info = |name: &str, players: &str| -> BTreeMap<String, String> {
            let pairs = [("hostname", name), ("sv_maxclients", "4"), ("clients", players)];
            pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
        };
        assert!(same_server(&info("Mine", "0"), &info("Mine", "1")), "somebody joined in between");
        assert!(!same_server(&info("Mine", "0"), &info("Theirs", "0")));
    }
}

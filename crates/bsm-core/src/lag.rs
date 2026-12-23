//! "It lags": looks for a few seconds at what can be the reason, from the
//! server's own processor time to the way to each player. Changes nothing.

use crate::error::{Error, Result};
use crate::netcheck::Level;
use crate::server::{self, Env, State};
use crate::{adapters, net, proc};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

const LOOK: Duration = Duration::from_secs(5);
/// Between two questions on the same way.
const EVERY: Duration = Duration::from_millis(250);
/// Longer than that, and the answer is as good as lost for a game.
const PATIENCE: Duration = Duration::from_millis(1000);
/// Cloudflare's name server: always there, and near to everybody.
const FAR: Ipv4Addr = Ipv4Addr::new(1, 1, 1, 1);
/// Milliseconds. From here on a game no longer feels right.
pub(crate) const SLOW: u32 = 180;

/// What was found, and when.
pub type Found = (u64, Vec<(Level, String)>);

/// How long answers took that were asked for again and again, in milliseconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Trips {
    /// The shortest first.
    times: Vec<u32>,
    lost: usize,
}

impl Trips {
    fn new(answers: impl IntoIterator<Item = Option<u32>>) -> Trips {
        let (mut times, mut lost) = (Vec::new(), 0);
        for answer in answers {
            match answer {
                Some(time) => times.push(time),
                None => lost += 1,
            }
        }
        times.sort_unstable();
        Trips { times, lost }
    }

    fn typical(&self) -> u32 {
        self.times.get(self.times.len() / 2).copied().unwrap_or(0)
    }

    fn worst(&self) -> u32 {
        self.times.last().copied().unwrap_or(0)
    }

    /// Now fast, now slow: that is what players feel as lag. A single one that
    /// is late or lost can happen on every way.
    fn is_unsteady(&self) -> bool {
        let late = self.times.iter().filter(|time| **time > self.typical() + 60).count();
        self.lost + late >= 2
    }

    fn describe(&self) -> String {
        let lost = match self.lost {
            0 => String::new(),
            lost => format!(", and {lost} of {} got lost", lost + self.times.len()),
        };
        format!("{} ms as a rule, {} ms at worst{lost}", self.typical(), self.worst())
    }
}

/// A program and how much of the whole processor it uses, in percent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hungry {
    pub name: String,
    pub share: u32,
    /// It is the game, which the host plays on this PC.
    pub game: bool,
}

/// What was seen.
#[derive(Debug, Clone, Default)]
pub struct Look {
    /// The server, asked on this PC.
    server: Trips,
    /// How much of one core the server uses, in percent.
    server_uses: u32,
    /// The setting "The server goes first".
    goes_first: bool,
    /// How much of the whole processor is in use, in percent.
    busy: u32,
    /// Who uses the most of it, besides the server.
    hungriest: Option<Hungry>,
    /// Free memory and all of it, in megabytes.
    memory: Option<(u64, u64)>,
    battery: bool,
    /// The Wi-Fi that leads to the internet, by its name in Windows.
    wifi: Option<String>,
    /// None if the router does not answer such questions.
    router: Option<Trips>,
    internet: Option<Trips>,
    /// Players with their ping.
    players: Vec<(String, u32)>,
    tunnel: bool,
}

impl Look {
    /// Something here slows everybody down.
    pub(crate) fn at_fault(&self) -> bool {
        !about_this_pc(self).is_empty()
    }
}

/// What is wrong with the server, this PC and its line.
fn about_this_pc(look: &Look) -> Vec<(Level, String)> {
    let mut out = Vec::new();
    let mut warn = |text: String| out.push((Level::Warn, text));
    let slow_server = look.server.typical() > 120 || look.server.is_unsteady();
    let full = look.busy >= 90;
    if full {
        // Windows does not tell the time of every program.
        let who = match look.hungriest.as_ref().filter(|hungry| hungry.share * 3 >= look.busy) {
            Some(Hungry { name, share, game: true }) => format!(
                "The game that you play here ({name}) uses {share}% of it. Set a limit for its frames per second \
                 and lower its graphics"
            ),
            Some(Hungry { name, share, .. }) => format!("\"{name}\" uses {share}% of it. Close it while you host"),
            None => "Close what you do not need while you host".into(),
        };
        warn(format!("The processor of this PC is busy: {}% in use. {who}.", look.busy));
    }
    if slow_server {
        let why = match () {
            _ if look.server_uses >= 90 => {
                "It uses a whole processor core, and it can hardly use more: this map or one of your mods asks too \
                 much of it. Try it without the script mods, with another map or with fewer players"
            }
            _ if full && !look.goes_first => {
                "It has to wait for the busy processor: switch on \"The server goes first\" on the Automation page"
            }
            _ if full => "It does not get enough of the busy processor",
            _ => {
                "The processor is not the reason: a slow or busy hard disk can be, an antivirus program, or a \
                 script mod"
            }
        };
        warn(format!("The server itself is late with its answers: {}. {why}.", look.server.describe()));
    }
    if let Some((free, all)) = look.memory.filter(|(free, all)| *free < 1024 && free * 10 < *all) {
        warn(format!(
            "Only {free} MB of {} GB memory are free, so Windows has to use the much slower disk instead. Close \
             what you do not need.",
            (all + 512) / 1024
        ));
    }
    if look.battery {
        warn("This PC runs on its battery, and Windows slows it down then. Plug it in.".into());
    }
    let bad_home = look.router.as_ref().filter(|trips| trips.is_unsteady() || trips.typical() > 30);
    let bad_line = look.internet.as_ref().filter(|trips| trips.is_unsteady() || trips.typical() > 120);
    match (bad_home, bad_line, &look.wifi) {
        (Some(trips), _, Some(wifi)) => warn(format!(
            "The Wi-Fi of this PC (\"{wifi}\") is not steady. To your router and back: {}. Connect the PC with a \
             cable, or go nearer to the router.",
            trips.describe()
        )),
        (Some(trips), _, None) => warn(format!(
            "The way to your router is not steady, there and back: {}. Try another cable, or restart the router.",
            trips.describe()
        )),
        (None, Some(trips), _) => warn(format!(
            "Your internet line is slow or busy, there and back: {}. Somebody at home may be uploading, \
             downloading or watching a film. A backup into the cloud does it too.",
            trips.describe()
        )),
        _ => {}
    }
    out
}

/// What it means, the likely reasons first.
pub fn findings(look: &Look) -> Vec<(Level, String)> {
    let mut out = about_this_pc(look);
    let at_fault = !out.is_empty();
    out.extend(about_players(look, at_fault));
    if !at_fault {
        let mut fine = vec![format!("the server answers in {} ms", look.server.typical())];
        fine.push(format!("the processor is {}% in use", look.busy));
        if let Some(trips) = &look.internet {
            fine.push(format!("the internet answers in {} ms", trips.typical()));
        }
        let text = format!(
            "Nothing on this PC or its line slows the server down at the moment: {}. If it lags only now and \
             then, look again while it does.",
            fine.join(", ")
        );
        out.push((Level::Good, text));
        if let Some(wifi) = &look.wifi {
            out.push((
                Level::Info,
                format!(
                    "This PC is on Wi-Fi (\"{wifi}\"). It is steady now, but a cable is safer for a server."
                ),
            ));
        }
    }
    out
}

/// `at_fault`: something here slows everybody down.
fn about_players(look: &Look, at_fault: bool) -> Option<(Level, String)> {
    let (slow, fast): (Vec<_>, Vec<_>) = look.players.iter().partition(|(_, ping)| *ping >= SLOW);
    if slow.is_empty() {
        return None;
    }
    let names = slow.iter().map(|(name, ping)| format!("{name} ({ping} ms)")).collect::<Vec<_>>().join(", ");
    Some(if at_fault {
        (Level::Info, format!("A slow connection at the moment: {names}. See to the points above first."))
    } else if look.tunnel {
        let text = "Everybody comes through your tunnel, which is a detour. Without one it is faster: press \
                    \"Go public\" with the tunnel switched off, or use Radmin VPN with friends you know.";
        (Level::Warn, format!("A slow connection: {names}. {text}"))
    } else if fast.is_empty() && slow.len() > 1 {
        let text = "That is everybody, though your line is fine: they may live far away from you.";
        (Level::Warn, format!("A slow connection: {names}. {text}"))
    } else {
        let text = "Nothing is wrong here, so the reason is at their end: Wi-Fi, a busy line, or they live \
                    far away.";
        (Level::Warn, format!("A slow connection: {names}. {text}"))
    })
}

/// Looks for a few seconds. For a server that is on a map.
pub fn look(env: &Env, log: &dyn Fn(&str)) -> Result<Vec<(Level, String)>> {
    Ok(findings(&seen(env, log)?))
}

pub(crate) fn seen(env: &Env, log: &dyn Fn(&str)) -> Result<Look> {
    let status = server::status(env);
    match (status.state, status.pid) {
        (State::Running, Some(pid)) => {
            log("Looking for five seconds at the server, this PC and its line...");
            let mut look = watch(pid, status.port);
            look.goes_first = env.settings.server_first;
            look.tunnel = env.settings.tunnel_address().is_some();
            let players = server::console(env).and_then(|console| console.players()).unwrap_or_default();
            let theirs = players.into_iter().filter(|p| !p.is_bot());
            look.players = theirs.filter_map(|p| Some((p.name, p.ping?))).collect();
            Ok(look)
        }
        (State::Stopped, _) => {
            Err(Error::other("The server is not running. Start it, and look again while it lags."))
        }
        _ => Err(Error::other("The map is still loading, which keeps the PC busy. Look again in a moment.")),
    }
}

fn watch(server: u32, port: u16) -> Look {
    let (used, times) = (proc::time_used(), proc::system_times());
    let since = Instant::now();
    let (answers, router, internet) = std::thread::scope(|threads| {
        let router = threads.spawn(|| again_and_again(net::default_gateway(), echo));
        let internet = threads.spawn(|| again_and_again(Some(FAR), echo));
        let answers =
            again_and_again(Some(Ipv4Addr::LOCALHOST), |to| net::query(to.into(), port, PATIENCE).is_some());
        (answers.unwrap_or_default(), router.join().ok().flatten(), internet.join().ok().flatten())
    });
    let time = since.elapsed();
    let here = net::default_local_ip();
    let wifi = adapters::list()
        .into_iter()
        .find(|a| a.is_wifi() && here.is_some_and(|ip| a.addresses.contains(&ip)));
    let shares = shares(&used, &proc::time_used(), time);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
    Look {
        server: answers,
        goes_first: true,
        server_uses: shares.get(&server).map_or(0, |(_, share)| *share),
        busy: proc::busy_between(times, proc::system_times()).unwrap_or(0),
        hungriest: hungriest(&shares, server, cores),
        memory: proc::free_memory(),
        battery: proc::on_battery(),
        wifi: wifi.map(|adapter| adapter.name),
        router: router.filter(|trips| !trips.times.is_empty()),
        internet: internet.filter(|trips| !trips.times.is_empty()),
        players: Vec::new(),
        tunnel: false,
    }
}

fn again_and_again(to: Option<Ipv4Addr>, ask: impl Fn(Ipv4Addr) -> bool) -> Option<Trips> {
    let to = to?;
    let end = Instant::now() + LOOK;
    let mut answers = Vec::new();
    while Instant::now() < end {
        let asked = Instant::now();
        let answered = ask(to);
        let took = asked.elapsed();
        answers.push(answered.then_some(took.as_millis() as u32));
        std::thread::sleep(EVERY.saturating_sub(took));
    }
    Some(Trips::new(answers))
}

/// What the program `ping` does, once.
fn echo(to: Ipv4Addr) -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY,
    };
    let question = [0u8; 32];
    // Room for the answer, what it brings back and an error, for all of which
    // Windows wants the alignment of a pointer.
    let mut answer = [0u64; 32];
    // SAFETY: Windows gets the true sizes, and the handle is closed.
    unsafe {
        let handle = IcmpCreateFile();
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        let count = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(to.octets()),
            question.as_ptr().cast(),
            question.len() as u16,
            std::ptr::null(),
            answer.as_mut_ptr().cast(),
            std::mem::size_of_val(&answer) as u32,
            PATIENCE.as_millis() as u32,
        );
        IcmpCloseHandle(handle);
        // 0: it arrived. Others: somebody on the way says that it did not.
        count > 0 && answer.as_ptr().cast::<ICMP_ECHO_REPLY>().read().Status == 0
    }
}

/// For each process its name and the percentage of one core that it used.
fn shares(before: &[proc::Used], after: &[proc::Used], time: Duration) -> HashMap<u32, (String, u32)> {
    let before: HashMap<_, _> = before.iter().map(|p| ((p.pid, p.created), p.time)).collect();
    let steps = (time.as_nanos() / 100).max(1) as u64;
    let share = |p: &proc::Used| {
        // One that is new has used all of its time since.
        let time = p.time.saturating_sub(before.get(&(p.pid, p.created)).copied().unwrap_or(0));
        (p.pid, (p.name.clone(), (time * 100 / steps) as u32))
    };
    after.iter().map(share).collect()
}

/// Browsers and others have many processes, so they are counted by their name.
fn hungriest(shares: &HashMap<u32, (String, u32)>, server: u32, cores: u32) -> Option<Hungry> {
    let mut by_name: HashMap<&str, u32> = HashMap::new();
    for (name, share) in shares.iter().filter(|(pid, _)| **pid != server).map(|(_, used)| used) {
        *by_name.entry(name).or_default() += share;
    }
    let (name, share) = by_name.into_iter().max_by_key(|(_, share)| *share)?;
    let share = share / cores.max(1);
    let game = ["boiii.exe", "BlackOps3.exe"].iter().any(|game| name.eq_ignore_ascii_case(game));
    let name = name.strip_suffix(".exe").unwrap_or(name).to_string();
    (share >= 5).then_some(Hungry { name, share, game })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn trips(times: &[u32], lost: usize) -> Trips {
        Trips::new(times.iter().map(|t| Some(*t)).chain(std::iter::repeat_n(None, lost)))
    }

    /// A PC on which all is well.
    fn fine() -> Look {
        Look {
            server: trips(&[20; 18], 0),
            server_uses: 30,
            goes_first: true,
            busy: 25,
            hungriest: Some(Hungry { name: "chrome".into(), share: 9, game: false }),
            memory: Some((8000, 16384)),
            router: Some(trips(&[1; 20], 0)),
            internet: Some(trips(&[14; 20], 0)),
            ..Look::default()
        }
    }

    /// A busy PC, one player with a bad line, and all well.
    pub(crate) fn for_the_watch() -> (Look, Look, Look) {
        let far = Look { players: vec![("Nova".into(), 40), ("Rex".into(), 250)], ..fine() };
        (Look { busy: 97, ..far.clone() }, far, fine())
    }

    fn warnings(look: &Look) -> Vec<String> {
        findings(look).into_iter().filter(|(l, _)| *l == Level::Warn).map(|(_, text)| text).collect()
    }

    #[test]
    fn a_way_is_unsteady_when_it_happens_more_than_once() {
        assert!(!trips(&[10, 11, 12, 300], 0).is_unsteady());
        assert!(trips(&[10, 11, 12, 13, 14, 200, 300], 0).is_unsteady());
        assert!(!trips(&[10; 19], 1).is_unsteady());
        assert!(trips(&[10; 18], 2).is_unsteady());
        assert_eq!(
            trips(&[10, 90, 12], 2).describe(),
            "12 ms as a rule, 90 ms at worst, and 2 of 5 got lost"
        );
        assert!(!Trips::default().is_unsteady());
    }

    #[test]
    fn nothing_is_made_up_when_all_is_well() {
        let found = findings(&fine());
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].0 == Level::Good && found[0].1.contains("the internet answers in 14 ms"));
        let wifi = findings(&Look { wifi: Some("Wi-Fi".into()), router: None, internet: None, ..fine() });
        assert!(wifi[1].0 == Level::Info && wifi[1].1.contains("a cable is safer"));
    }

    #[test]
    fn a_busy_processor_is_told_with_who_keeps_it_busy() {
        let chrome = Hungry { name: "chrome".into(), share: 60, game: false };
        let late = trips(&[20, 30, 200, 300, 400], 0);
        let busy = Look { busy: 97, server: late, hungriest: Some(chrome), ..fine() };
        let told = warnings(&busy);
        assert!(told[0].contains("97% in use. \"chrome\" uses 60% of it. Close it"));
        assert!(told[1].contains("does not get enough of the busy processor"));
        let game = Hungry { name: "boiii".into(), share: 80, game: true };
        assert!(warnings(&Look { hungriest: Some(game), ..busy.clone() })[0]
            .contains("Set a limit for its frames"));
        let queues = warnings(&Look { goes_first: false, ..busy.clone() });
        assert!(queues[1].contains("switch on \"The server goes first\""));
        let little = fine().hungriest;
        assert!(warnings(&Look { hungriest: little, ..busy })[0].contains("Close what you do not need"));
        let mods = Look { server_uses: 99, server: trips(&[250; 10], 0), ..fine() };
        assert!(warnings(&mods)[0].contains("one of your mods asks too much"));
    }

    #[test]
    fn the_nearest_part_of_the_way_gets_the_blame() {
        let bad = Some(trips(&[2, 2, 2, 2, 180, 240], 1));
        let home = Look { router: bad.clone(), internet: bad.clone(), ..fine() };
        let told = warnings(&home);
        assert!(told.len() == 1 && told[0].contains("Try another cable"));
        let told = warnings(&Look { wifi: Some("Wi-Fi 2".into()), ..home });
        assert!(told.len() == 1 && told[0].contains("The Wi-Fi of this PC (\"Wi-Fi 2\") is not steady"));
        let told = warnings(&Look { internet: bad, ..fine() });
        assert!(told.len() == 1 && told[0].starts_with("Your internet line"));
    }

    #[test]
    fn little_memory_and_the_battery_count() {
        let told = warnings(&Look { memory: Some((600, 16300)), battery: true, ..fine() });
        assert!(told[0].contains("Only 600 MB of 16 GB") && told[1].contains("Plug it in"));
        assert!(warnings(&Look { memory: Some((900, 4096)), ..fine() }).is_empty(), "that is a lot of 4 GB");
    }

    #[test]
    fn a_slow_player_is_told_from_a_slow_line() {
        let with = |pings: &[(&str, u32)]| Look {
            players: pings.iter().map(|(name, ping)| (name.to_string(), *ping)).collect(),
            ..fine()
        };
        assert!(warnings(&with(&[("Nova", 40)])).is_empty());
        let one = with(&[("Nova", 40), ("Rex", 250)]);
        assert!(
            warnings(&one)[0].contains("Rex (250 ms). Nothing is wrong here, so the reason is at their end")
        );
        assert!(warnings(&with(&[("Nova", 240), ("Rex", 250)]))[0].contains("That is everybody"));
        assert!(warnings(&Look { tunnel: true, ..one.clone() })[0].contains("a detour"));
        let busy = findings(&Look { busy: 95, ..one });
        assert!(busy[1].0 == Level::Info && busy[1].1.contains("points above first"));
    }

    #[test]
    fn the_time_of_a_program_is_added_up_over_its_processes() {
        let used = |pid, name: &str, time| proc::Used { pid, name: name.into(), created: 1, time };
        let second = 10_000_000;
        let before = [used(1, "boiii.exe", second), used(2, "chrome.exe", 0), used(3, "chrome.exe", 5)];
        let after = [
            used(1, "boiii.exe", 2 * second),
            used(2, "chrome.exe", second),
            used(3, "chrome.exe", 5 + second),
            used(4, "boiii.exe", second / 2),
        ];
        let shares = shares(&before, &after, Duration::from_secs(2));
        assert_eq!(shares[&1], ("boiii.exe".into(), 50));
        assert_eq!(hungriest(&shares, 1, 4), Some(Hungry { name: "chrome".into(), share: 25, game: false }));
        assert!(hungriest(&shares, 2, 1).unwrap().game, "the server is another one here");
        assert_eq!(hungriest(&shares, 1, 100), None, "next to nothing");
    }

    #[test]
    fn this_pc_can_be_looked_at() {
        assert!(echo(Ipv4Addr::LOCALHOST));
        let (used, times) = (proc::time_used(), proc::system_times());
        let me = std::process::id();
        assert!(used.iter().any(|p| p.pid == me));
        let until = Instant::now() + Duration::from_millis(300);
        while Instant::now() < until {
            std::hint::spin_loop();
        }
        let shares = shares(&used, &proc::time_used(), Duration::from_millis(300));
        assert!(shares[&me].1 >= 30, "{:?}", shares[&me]);
        assert!(proc::busy_between(times, proc::system_times()).is_some_and(|busy| busy <= 100));
        assert!(proc::free_memory().is_some_and(|(free, all)| free > 0 && free <= all));
        proc::on_battery();
    }
}

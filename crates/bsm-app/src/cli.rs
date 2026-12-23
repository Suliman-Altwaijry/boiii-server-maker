//! `bsm.exe`: the same actions as the window app, for a terminal or scripts.

mod unseen;

use bsm_core::background;
use bsm_core::backup::{self, Backup};
use bsm_core::caretaker::{self, Caretaker};
use bsm_core::firewall::Answer;
use bsm_core::hours::Clock;
use bsm_core::joining::{self, Reach};
use bsm_core::next_step::{files_at_hand, Step};
use bsm_core::server::live::{self, in_words};
use bsm_core::server::{self, Env, SetupOptions, State};
use bsm_core::settings::Settings;
use bsm_core::{
    automation, autostart, changes, content, crash, discord, event, hours, lag, left_out, net, netcheck,
    newer, paths, phone, presets, proc, public, rcon, reached, rules, saves, scores, script_mods,
    sent_invite, server_log, servers, steamcmd, trusted, tunnel, update, visits, week, Error,
};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// In `bsm start | findstr /m RUNNING` nobody reads on after the first match.
// Rust's own macros end the program then, in the middle of its work: with no
// server, or with a port of the router left open.
macro_rules! print {
    ($($text:tt)*) => {{ let _ = write!(std::io::stdout(), $($text)*); }};
}
macro_rules! println {
    ($($text:tt)*) => {{ let _ = writeln!(std::io::stdout(), $($text)*); }};
}
macro_rules! eprintln {
    ($($text:tt)*) => {{ let _ = writeln!(std::io::stderr(), $($text)*); }};
}

const HELP: &str = "\
Boiii Server Maker - command line

  bsm status                 Show what was found on this PC and whether the server runs
  bsm setup [options]        Prepare the server (files, BOIII client, Zombies files, config)
  bsm start [options]        Set up what is missing and start (add --wait 180 to wait until it answers)
  bsm public [options]       Start the server and open it to the internet: firewall,
                             router port and the invite in one step. Asks first.
                             It is looked after in the background until bsm stop;
                             an icon near the clock shows that it runs
  bsm firewall               Let players through the Windows Firewall, for a server at
                             home too (bsm public does it as well). Windows asks for
                             your permission
  bsm tunnel [ADDRESS|off]   For when bsm public finds no way in (4G/5G): how to get a
                             free tunnel, use its address, and does it work
  bsm phone [on|off|new]     A page for your phone, in your home network only: who is
                             playing, messages, kick, another map, restart and stop.
                             Shows the code to scan; new makes the old link worthless
  bsm watch                  Look after the running server until it is stopped (Ctrl+C
                             ends this, not the server): start it again after a crash,
                             keep the router port open, change workshop maps, keep
                             banned players out, and do what the Automation page of
                             the window app says. The window app does the same,
                             and so does bsm public.
                             --background: go on without this terminal
  bsm autostart [on|off]     Start the server again after a restart of Windows: once you
                             sign in, in the background, public if the server was
                             public. The same switch is in the window
  bsm apply                  Use changed settings in the running game, without a restart:
                             name, password, start options and game rules
  bsm play                   Start the game on this PC (on its own port) and show the
                             command that joins your server
  bsm test                   Test the running server: do changes reach the game at once,
                             do the scripts run, can games be saved, are players known
                             by their id? Best with somebody in the game.
  bsm lag                    Why does it lag? Looks for five seconds at the server, this
                             PC, the way to the internet and each player's ping
  bsm favorite               Add this server to the Favorites list of the game on this PC
  bsm restart                Stop the server and start it again, for changes that need
                             it. A public server stays public. Same options as start
  bsm stop                   Stop the server (and close the port on the router)
  bsm players                Show who is in the game (and who is banned)
  bsm kick NUMBER|NAME       Remove a player (the number is shown by: bsm players)
  bsm ban NUMBER|NAME        Remove a player for good; the window app or bsm watch
                             keeps them out while it runs. Also somebody who has left
                             (see: bsm visitors). Undo with: bsm unban NAME
  bsm trust [NAME|everybody] Who can open the mod menu in the game. Names somebody who
                             is or was here: they are known by the id of their game,
                             so nobody gets in with a copied name. Undo with:
                             bsm distrust NAME
  bsm say TEXT               Show a message to everybody in the game
  bsm maps                   List the maps this PC can host (official and workshop)
  bsm mods                   List the workshop mods found on this PC
  bsm rules [NAME=VALUE ...] Show or change the house rules: weapon sets, mystery box,
                             chat commands and others, e.g. bsm rules weapon_set=smg
  bsm preset                 List the presets: the map, mods, rules and cheats of a game
  bsm preset save|use|remove NAME
  bsm preset code NAME       Show one as a line of text, for another server, another PC
                             or a friend; there: bsm preset add CODE
  bsm automation [NAME=VALUE ...]
                             Show or change what happens by itself: a daily restart,
                             stopping when nobody plays, messages in the game and
                             Discord, e.g. bsm automation restart=5 stop_when_empty=60
                             Opening hours: bsm automation open=18:00-23:30 open_days=mon-fri
                             A preset for each day: bsm automation week=\"fri=NAME | sat,sun=NAME\"
  bsm changes                Show the last changes of the settings, with numbers
  bsm changes undo NUMBER    Set one of them back; everything else stays as it is
  bsm scripts                List the script mods. All that are on run together, and
                             players need no download
  bsm scripts add FILE       Take in a .gsc file, a folder or a .zip, and switch it on
  bsm scripts on|off|remove NAME
  bsm scripts again          Use again what was left out because it ended the map
  bsm next                   Rotation with workshop maps: restart on the next map
  bsm scores                 Show the best finished games
  bsm visitors               Show who played on the server in the last 30 days, and when
  bsm saves                  Show the saved games
  bsm backup [FILE]          Save settings, presets, scores, saved games, bans and
                             script mods in one file, for example for a new PC.
                             All servers of this PC are in it, or with --server
                             NAME only that one
  bsm restore FILE           Take it back. What was there is kept in a backup, too
  bsm servers                Show the servers of this PC. Several can run at once, each
                             with its own port, settings, scores and players:
                             bsm servers add NAME, bsm servers remove NAME.
                             Any command is for the first one, or for another with
                             --server NAME: bsm start --server NAME
  bsm join                   Show the connect commands for friends, and what to do if one cannot get in
  bsm log [LINES]            Show the last lines the server wrote (default 40); with
                             --follow also the next ones, until Ctrl+C.
                             --background: instead, what the part in the background
                             did: crashes, restarts, a new address
  bsm update [install]       Look for a newer version of this program, or install it
  bsm report                 Show what a bug report needs, without passwords, account
                             names, internet addresses and names of players
  bsm fetch-server --steam-user NAME
                             Download the server files with steamcmd (you type the
                             password in steamcmd itself; this tool never sees it)
  bsm import-data FILE.zip   Unpack a BOIII data archive into %LOCALAPPDATA%\\boiii

Options (saved for next time):
  --port N           UDP port of the server (default 27017)
  --map NAME         Zombies map, e.g. zm_zod
  --name TEXT        Server name
  --password TEXT    Join password (--password \"\" for none)
  --players N        Maximum players, 1-8 (a script on the server makes room for more
                     than 4; players need no mod)
  --mod ID           Workshop mod to load (see: bsm mods); \"none\" for no mod
  --rotation A,B,C   Maps played one after another (none = stay on --map)
  --scoreboard on|off  Record finished games (see: bsm scores)
  --listed on|off      Show a public server in BOIII's server list
  --forwarded on|off   You opened the port in your router yourself
  --autosave on|off  Save the game at the start of every round (slot auto), and go
                     on from there after a crash or a restart of the PC
  --continue SLOT    (start) Continue from saved game 1, 2, 3, auto, or old1 to old3
                     (the autosaves of the games before)
  --menu on|off      In-game mod menu (hold AIM and press MELEE)
  --menu-players L   Names allowed to open the menu, comma separated; \"all\" = everyone
  --god on|off       God mode for every player
  --ammo on|off      Infinite ammo for every player
  --start-points N   Points every player starts with (0 = normal)
  --start-perks on|off  Every player starts with all perks
  --server-dir DIR   Run the server from this folder (\"auto\" = default)
  --game-dir DIR     Black Ops III folder (\"auto\" = find through Steam)
  --share-files on|off  The server uses the game's own files instead of copies, if
                     both are on the same drive; --repair changes those there are
  --mend             (start --wait N) If a script ends the map, start again without it
  --follow           (log) Go on with what the server writes from now on
  --yes              (public, restore) Do not ask first
  --no-firewall      (public) Leave the Windows Firewall alone
  --no-download      Do not download boiii.exe if it is missing
  --repair           (setup) Compare every game file with its source and replace
                     damaged ones, for example after a power cut
";

struct Args {
    command: String,
    positional: Vec<String>,
    wait: Option<u64>,
    mend: bool,
    follow: bool,
    background: bool,
    unseen: bool,
    resume: bool,
    steam_user: Option<String>,
    no_download: bool,
    repair: bool,
    install_client: bool,
    yes: bool,
    no_firewall: bool,
    /// `--map`, applied once all options are read (see [`Settings::choose_map`]).
    map: Option<String>,
    rotation_given: bool,
}

fn parse(settings: &mut Settings) -> Result<Args, String> {
    let mut it = servers::arguments().into_iter();
    let command = it.next().unwrap_or_else(|| "help".into());
    let mut a = Args {
        command,
        positional: Vec::new(),
        wait: None,
        mend: false,
        follow: false,
        background: false,
        unseen: false,
        resume: false,
        steam_user: None,
        no_download: false,
        repair: false,
        install_client: false,
        yes: false,
        no_firewall: false,
        map: None,
        rotation_given: false,
    };
    while let Some(arg) = it.next() {
        // A value that looks like another option means the real value went missing
        // (some shells drop an empty ""), so say so instead of swallowing the next option.
        let mut value = |name: &str| match it.next() {
            Some(v) if v.starts_with("--") => {
                Err(format!("{name} needs a value, but the next word is the option {v}"))
            }
            Some(v) => Ok(v),
            None => Err(format!("{name} needs a value")),
        };
        match arg.as_str() {
            "--port" => {
                settings.port = value("--port")?
                    .parse()
                    .ok()
                    .filter(|p| *p >= 1024)
                    .ok_or("--port must be a number from 1024 to 65535")?
            }
            "--map" => a.map = Some(value("--map")?),
            "--name" => settings.server_name = value("--name")?,
            "--password" => settings.password = value("--password")?,
            "--players" => {
                settings.max_players = value("--players")?
                    .parse()
                    .ok()
                    .filter(|p| (1..=8).contains(p))
                    .ok_or("--players must be 1 to 8")?
            }
            "--mod" => {
                let v = value("--mod")?;
                settings.mod_id = if v.eq_ignore_ascii_case("none") { String::new() } else { v };
            }
            "--rotation" => {
                a.rotation_given = true;
                let v = value("--rotation")?;
                settings.rotation = if v.eq_ignore_ascii_case("none") {
                    Vec::new()
                } else {
                    v.split(',').map(|m| m.trim().to_string()).collect()
                };
            }
            "--autosave" => settings.autosave = on_off("--autosave", &value("--autosave")?)?,
            "--continue" => {
                let v = value("--continue")?;
                if !saves::valid_slot(&v) {
                    return Err("--continue takes 1, 2, 3, auto, old1, old2 or old3 (see: bsm saves)".into());
                }
                settings.continue_save = v;
            }
            "--forwarded" => settings.port_forwarded = on_off("--forwarded", &value("--forwarded")?)?,
            "--share-files" => settings.share_files = on_off("--share-files", &value("--share-files")?)?,
            "--listed" => settings.listed = on_off("--listed", &value("--listed")?)?,
            "--scoreboard" => settings.scoreboard = on_off("--scoreboard", &value("--scoreboard")?)?,
            "--menu" => settings.menu = on_off("--menu", &value("--menu")?)?,
            "--menu-players" => {
                let v = value("--menu-players")?;
                if ["all", "everyone"].iter().any(|all| v.eq_ignore_ascii_case(all)) {
                    settings.open_menu_for_everybody();
                } else {
                    settings.name_menu_players(&v);
                }
            }
            "--god" => settings.god_all = on_off("--god", &value("--god")?)?,
            "--ammo" => settings.ammo_all = on_off("--ammo", &value("--ammo")?)?,
            "--start-perks" => settings.start_perks = on_off("--start-perks", &value("--start-perks")?)?,
            "--start-points" => {
                settings.start_points =
                    value("--start-points")?.parse().map_err(|_| "--start-points needs a number")?
            }
            "--server-dir" => {
                let v = value("--server-dir")?;
                settings.server_dir = (v != "auto").then(|| PathBuf::from(v));
            }
            "--game-dir" => {
                let v = value("--game-dir")?;
                settings.game_dir = (v != "auto").then(|| PathBuf::from(v));
            }
            "--wait" => a.wait = Some(value("--wait")?.parse().map_err(|_| "--wait needs seconds")?),
            "--mend" => a.mend = true,
            "--follow" => a.follow = true,
            "--background" => a.background = true,
            background::UNSEEN => a.unseen = true,
            background::RESUME => a.resume = true,
            "--steam-user" => a.steam_user = Some(value("--steam-user")?),
            "--no-download" => a.no_download = true,
            "--repair" => a.repair = true,
            "--install-client" => a.install_client = true,
            "--yes" => a.yes = true,
            "--no-firewall" => a.no_firewall = true,
            other if other.starts_with("--") => return Err(format!("unknown option {other}")),
            other => a.positional.push(other.to_string()),
        }
    }
    if let Some(map) = &a.map {
        if a.rotation_given {
            // Both given: --rotation says what is played; --map only matters without one.
            settings.map = map.clone();
        } else if settings.choose_map(map) {
            println!("Note: the saved map rotation was switched off, so {map} is played. Use --rotation to set one again.");
        }
    }
    Ok(a)
}

fn on_off(name: &str, v: &str) -> Result<bool, String> {
    rules::on_or_off(v).ok_or_else(|| format!("{name} needs on or off"))
}

fn strangers_can_cheat() -> String {
    format!(
        "{}\n  Set a password: bsm apply --password WORD\n  or choose who may open it: bsm trust NAME",
        public::STRANGERS_CAN_CHEAT
    )
}

/// The tunnel that friends come through: `bsm tunnel`, and with its address or off.
fn through_a_tunnel(mut settings: Settings, data: &Path, what: Option<&str>) -> Result<i32, Error> {
    if let Some(what) = what {
        settings.use_playit = what != "off";
        if settings.use_playit {
            settings.playit_address = netcheck::normalize_tunnel(what).ok_or_else(|| {
                Error::other("The address of a tunnel has a name and a port, like name.joinmc.link:12345")
            })?;
        }
        settings.save(data)?;
        if !settings.use_playit {
            println!("The tunnel is not used any more. Use it again with: bsm tunnel ADDRESS");
            return Ok(0);
        }
    }
    let env = Env::discover(settings);
    let status = server::status(&env);
    let Some(address) = env.settings.tunnel_address() else {
        println!("No tunnel is in use. How to get one:\n");
        for (number, step) in (1..).zip(tunnel::steps(status.port)) {
            println!("  {number}. {step}");
        }
        println!("  3. Copy its address and type:  bsm tunnel ADDRESS\n");
        println!("{}\n{}", tunnel::PROGRAM_PAGE, tunnel::TUNNELS_PAGE);
        return Ok(0);
    };
    println!("Friends come through your tunnel {address}.");
    if status.state == State::Stopped {
        println!("The server is not running. Start it and try the tunnel with: bsm public");
        return Ok(0);
    }
    let Some(answer) = tunnel::check(&env, &status) else {
        println!("The map is still loading. Ask again in a moment.");
        return Ok(0);
    };
    println!("{}", answer.why(address, status.port).unwrap_or("The server answers there.".into()));
    Ok(if answer == tunnel::Answer::Works { 0 } else { 3 })
}

/// The page for the phone: `bsm phone`, and with on, off or new.
fn phone_page(mut settings: Settings, data: &Path, what: Option<&str>) -> Result<i32, Error> {
    match what {
        None => {}
        Some("on") => {
            if phone::let_in(&log)? == Answer::Declined {
                println!("Nothing was changed: Windows did not get your permission.");
                return Ok(2);
            }
            settings.phone = true;
            settings.save(data)?;
            if let Err(e) = background::make_sure(&paths::exe_dir(), data) {
                println!("Note: {e}");
            }
        }
        Some("off") => {
            settings.phone = false;
            settings.save(data)?;
        }
        Some("new") => drop(phone::new_key(data)?),
        Some(_) => {
            return Err(Error::other("Write it like this: bsm phone on, bsm phone off or bsm phone new"))
        }
    }
    if !settings.phone {
        println!("The page for your phone is off. Switch it on with: bsm phone on");
        return Ok(0);
    }
    let (code, link) = phone::code(data)?;
    // Two rows of the code in each line. Light squares are drawn, for a dark terminal.
    let dark = |x: i32, y: i32| {
        let row = usize::try_from(y).ok().and_then(|y| code.get(y));
        row.and_then(|row| row.get(usize::try_from(x).ok()?)).copied().unwrap_or(false)
    };
    let size = code.len() as i32;
    for y in (-2..size + 2).step_by(2) {
        let square = |x| match (dark(x, y), dark(x, y + 1)) {
            (false, false) => '\u{2588}',
            (false, true) => '\u{2580}',
            (true, false) => '\u{2584}',
            (true, true) => ' ',
        };
        println!("  {}", (-2..size + 2).map(square).collect::<String>());
    }
    println!("{link}");
    println!("Point your phone's camera at the code, or type the link there. The phone has to be in your home Wi-Fi.");
    println!("Whoever has this link and is in your home network can run the server. bsm phone new makes it worthless.");
    if !background::is_looked_after(data) {
        println!("The page opens with the window app, bsm public or bsm watch --background.");
    }
    Ok(0)
}

const UNDO_HINT: &str = "Set one back with: bsm changes undo NUMBER";

const NO_NOTES: &str =
    "Nothing yet, or the window app has it: it takes this over to its Log page when it opens.";

fn window_app() -> PathBuf {
    paths::exe_dir().join("BoiiiServerMaker.exe")
}

fn log(line: &str) {
    println!("{line}");
}

fn print_status(env: &Env) -> State {
    if let Some(version) = update::known(&env.data_dir) {
        println!("Note: version {version} of this program is out: {}", update::page());
    }
    if let Some(name) = servers::current() {
        println!("Server:        {name}");
    }
    println!("Data folder:   {}", env.data_dir.display());
    println!("Server folder: {}", env.server_dir.display());
    let checks = server::checks(env);
    println!("{}", server::format_checks(&checks));
    if let (_, Some(step)) = Step::first(env, &checks) {
        println!("Next step: {}. {}", step.title(), step.text());
        if let Some(command) = step.command() {
            println!("  {command}");
        }
        println!();
    }
    let st = server::status(env);
    for out in left_out::describe(&left_out::list(&env.data_dir, &env.settings)) {
        println!("{out}");
    }
    println!("{}", st.summary());
    if let Some(why) = st.trouble(Duration::ZERO) {
        println!("{why}");
    }
    if let Some(outlook) = hours::outlook(&env.settings, st.state != State::Stopped, Clock::now()) {
        println!("Opening hours: {outlook}");
        if st.state == State::Stopped && !background::is_looked_after(&env.data_dir) {
            println!("Nobody waits for that: open the window app, or run bsm watch --background.");
        }
    }
    if let Some(next) = week::outlook(&env.settings, Clock::now()) {
        println!("Next preset: {next}");
    }
    if st.state == State::Running {
        for newer in newer::now(env) {
            println!("Note: {}", newer.explain());
        }
    }
    if st.state != State::Stopped && st.managed {
        if let Some(mended) = server::load_run(env).and_then(|run| run.mended) {
            println!("{}", mended.explain());
        }
        println!("{}", background::who(&env.data_dir));
    }
    let lately = background::headlines(&env.data_dir, 3);
    if !lately.is_empty() {
        println!("Lately in the background (all of it: bsm log --background):");
        lately.iter().for_each(|line| println!("  {line}"));
    }
    if let Some(report) = st.stopped_by.as_ref().and_then(|culprit| culprit.report.as_ref()) {
        println!("BOIII's report about it: {}", report.display());
    }
    if let Some(open) = public::current(env).filter(|_| st.state != State::Stopped) {
        println!("Open to the internet at {}", open.address);
        if let Some(known) = reached::describe(&env.data_dir, &open) {
            println!("{known}");
        }
        if let Some(old) = sent_invite::outdated(env, Some(&open)) {
            println!("Note: the last invite had {old}. Send friends the new one: bsm join");
        }
    } else if st.state != State::Stopped {
        if let Some(old) = sent_invite::outdated_at_home(env, st.port, &net::addresses()) {
            println!("Note: the last invite for your home had {old}. Send friends the new one: bsm join");
        }
    }
    if let Some(found) = tunnel::known(env).filter(|_| st.state != State::Stopped) {
        println!("{}", found.describe(st.port));
    }
    if st.state != State::Stopped && sent_invite::has_old_password(env) {
        println!("Note: the last invite had another password. Send friends the new one: bsm join");
    }
    if st.state != State::Stopped && public::strangers_can_cheat(env) {
        println!("Note: {}", strangers_can_cheat());
    }
    if let Some(l) = &st.log {
        // BOIII prints little when headless; only point at the file if it has content.
        if st.state != State::Stopped && std::fs::metadata(l).map(|m| m.len() > 0).unwrap_or(false) {
            println!("Output: {}", l.display());
        }
    }
    st.state
}

/// "Something is missing" with the way to get it; other errors stay errors.
fn missing_files(e: Error) -> Result<i32, Error> {
    let Error::NeedFiles(step) = e else { return Err(e) };
    eprintln!("{e}");
    if let Some(command) = step.command() {
        eprintln!("\n  {command}");
    }
    Ok(2)
}

/// Exit codes: 0 open to the internet, 2 cancelled or files missing, 3 running but not reachable.
fn go_public(env: &Env, yes: bool, change_firewall: bool) -> Result<i32, Error> {
    if let Err(e) = files_at_hand(env) {
        return missing_files(e);
    }
    let plan = public::plan(env, change_firewall, &log);
    if let Some(question) = plan.question() {
        println!("\n{question}");
        if !yes {
            print!("Go public? [y/N] ");
            let _ = std::io::stdout().flush();
            let mut answer = String::new();
            let _ = std::io::stdin().lock().read_line(&mut answer);
            if !matches!(answer.trim().to_lowercase().as_str(), "y" | "yes") {
                println!("Nothing was changed.");
                return Ok(2);
            }
        }
    }
    let report = match public::go(env, &plan, &log) {
        Ok(report) => report,
        Err(e) => return missing_files(e),
    };
    println!("\n{}\n{}", report.title(), netcheck::format_findings(&report.findings).replace("\r\n", "\n"));
    if let Some(address) = &report.address {
        println!("\nInvite:  {}", net::connect_to(address, &live::met(env).password));
    }
    // Many routers close the port again after an hour or two when nobody asks.
    println!();
    match background::make_sure(&paths::exe_dir(), &env.data_dir) {
        Ok(()) => {
            println!("{} You can close this terminal. bsm stop ends it.", background::who(&env.data_dir));
            if !autostart::is_on(&window_app()) {
                println!(
                    "After a restart of Windows the server stays down, unless you say: bsm autostart on"
                );
            }
        }
        Err(e) => println!("{e}\n{} bsm stop ends the server.", background::who(&env.data_dir)),
    }
    Ok(if report.address.is_some() { 0 } else { 3 })
}

const NOTHING_TO_WATCH: &str = "The server is not running. Start it first: bsm start, or bsm public.";

/// Looks after the server until it is stopped on purpose.
fn watch(data: &Path) -> Result<i32, Error> {
    let load = || Env::new(Settings::load(data), data.to_path_buf(), Vec::new());
    let mut care = Caretaker::that_stays_up();
    if server::load_run(&load()).is_none() && !background::waits(&load().settings) {
        return Err(Error::other(NOTHING_TO_WATCH));
    }
    if !care.in_charge(data) && background::relieve(data) {
        println!("Taking over from the background...");
        let deadline = Instant::now() + Duration::from_secs(30);
        while !care.in_charge(data) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    if !care.in_charge(data) {
        println!("Another window of this program looks after the server already.");
        return Ok(0);
    }
    println!("Looking after the server. Ctrl+C ends this; the server keeps running.");
    let mut last = None;
    let mut game_log = scores::Follower::default();
    // A restart from somewhere else is a stop, and a start a moment later.
    let mut gone = 0;
    caretaker::keep_looking(log, || {
        let env = load();
        gone = if server::load_run(&env).is_some() { 0 } else { gone + 1 };
        let status = server::status(&env);
        if last != Some(status.state) {
            log(&status.summary());
            last = Some(status.state);
        }
        care.look(&env, &status, public::current(&env).as_ref(), false, &log);
        if env.settings.scoreboard {
            let _ = game_log.import(&env.server_dir, &env.data_dir);
        }
        gone < 10 || background::waits(&env.settings)
    });
    println!("The server was stopped.");
    Ok(0)
}

/// The last `most` lines the server wrote, and what it writes from now on.
/// An error: nobody reads this any more, as in `bsm log | more`.
fn server_output(logs: &Path, most: usize, follow: bool) -> std::io::Result<()> {
    let mut out = std::io::stdout();
    let mut follower = server_log::Follower::default();
    let lines = follower.look(logs);
    if lines.is_empty() {
        writeln!(out, "The server has not written anything yet.")?;
    }
    for line in &lines[lines.len().saturating_sub(most)..] {
        writeln!(out, "{}", line.text)?;
    }
    if !follow {
        return Ok(());
    }
    loop {
        std::thread::sleep(Duration::from_millis(250));
        for line in follower.look(logs) {
            writeln!(out, "{}", line.text)?;
        }
    }
}

fn message_for_friends(env: &Env, port: u16) -> String {
    let s = &live::met(env);
    let open = public::current(env).map(|open| open.address);
    let own = net::preferred(&net::addresses()).map(|a| format!("{}:{port}", a.ip));
    let address = s.tunnel_address().map(str::to_string).or(open).or(own);
    let command = net::connect_to(&address.unwrap_or_else(|| format!("127.0.0.1:{port}")), &s.password);
    let content = env.content();
    let title = content.maps.iter().find(|m| m.name == s.map).map_or(s.map.clone(), |m| m.title.clone());
    net::message_for_friends(s, &title, &command, &content.needed_by_players(s), public::is_announced(env))
}

/// How a server that runs gets to know what was just saved. Empty: none runs.
fn how_it_follows(settings: Settings) -> String {
    let env = Env::discover(settings);
    let Some(runs) = live::running(&env).filter(|_| server::console(&env).is_ok()) else {
        return String::new();
    };
    let (usable, waiting) = (runs.can_use(&env.settings), runs.waiting(&env.settings));
    let mut text = String::new();
    if !usable.is_empty() {
        text += &format!(" In the running game, without a restart: bsm apply ({}).", in_words(&usable));
    }
    if !waiting.is_empty() {
        text += &format!(" This waits for a restart: {}.", in_words(&waiting));
    }
    text
}

fn names_of(choices: &[rules::Choice]) -> String {
    choices.iter().skip(1).map(|(id, ..)| *id).collect::<Vec<_>>().join(", ")
}

fn run() -> Result<i32, Error> {
    let data = paths::data_dir();
    if let Some(damage) = Settings::damage(&data) {
        eprintln!("Note: {damage}\n");
    }
    let mut settings = Settings::load(&data);
    let args = parse(&mut settings).map_err(Error::other)?;
    settings.sanitize();

    match args.command.as_str() {
        "help" | "--help" | "-h" | "/?" => {
            print!("{HELP}");
            Ok(0)
        }
        "version" | "--version" => {
            println!("{} {}", bsm_core::APP_TITLE, bsm_core::VERSION);
            Ok(0)
        }
        "status" | "detect" => {
            let env = Env::discover(settings);
            print_status(&env);
            Ok(0)
        }
        "maps" => {
            let env = Env::discover(settings);
            let found = env.content();
            for m in &found.maps {
                println!("{}{}", m.label(), if m.name == env.settings.map { "   <- selected" } else { "" });
            }
            if found.maps.is_empty() {
                println!("No Zombies maps found. Is Black Ops III with Zombies installed?");
            }
            Ok(0)
        }
        "mods" => {
            let env = Env::discover(settings);
            let found = env.content();
            for m in &found.mods {
                println!(
                    "{:<11} {}{}",
                    m.id,
                    m.title,
                    if m.id == env.settings.mod_id { "   <- selected" } else { "" }
                );
            }
            if found.mods.is_empty() {
                println!("No workshop mods found. Subscribe to a mod in the Steam Workshop and let Steam download it.");
            }
            Ok(0)
        }
        "rules" => {
            for change in &args.positional {
                let (name, value) = change
                    .split_once('=')
                    .ok_or_else(|| Error::other("Write it like this: bsm rules counter=on start_round=10"))?;
                settings.rules.set(name.trim(), value)?;
            }
            if !args.positional.is_empty() {
                settings.save(&data)?;
            }
            for ((name, value), (_, help)) in settings.rules.values().iter().zip(rules::HELP) {
                let value = if value.is_empty() { "-" } else { value };
                println!("{:<15} {value:<10} {help}", name);
            }
            println!("\nweapon_set:   normal, {}", names_of(&rules::WEAPON_SETS));
            println!("box_contents: normal, {}", names_of(&rules::BOX_CONTENTS));
            if !args.positional.is_empty() {
                println!("\nSaved.{}", how_it_follows(settings));
            }
            Ok(0)
        }
        "preset" | "presets" => preset_command(&args.positional, settings, &data),
        "automation" => {
            for change in &args.positional {
                let (name, value) = change.split_once('=').ok_or_else(|| {
                    Error::other("Write it like this: bsm automation restart=5 stop_when_empty=60")
                })?;
                automation::set(&mut settings, name.trim(), value)?;
            }
            for (name, value, help) in automation::values(&settings) {
                let value = if value.is_empty() { "-" } else { &value };
                println!("{name:<16} {help:<55} {value}");
            }
            println!();
            for what in automation::missing(&settings) {
                println!("{what}");
            }
            if args.positional.is_empty() {
                return Ok(0);
            }
            settings.save(&data)?;
            println!("Saved. A running server needs no restart for it.");
            let env = Env::new(settings.clone(), data.clone(), Vec::new());
            let status = server::status(&env);
            if let Some(pid) = status.pid.filter(|_| status.managed) {
                // Perhaps nobody looks after it.
                proc::go_first(pid, settings.server_first);
            }
            let runs = server::load_run(&env).is_some();
            if let Some(outlook) = hours::outlook(&settings, runs, Clock::now()) {
                println!("Opening hours: {outlook}");
            }
            if let Some(outlook) = event::outlook(&settings, Clock::now()) {
                println!("Event: {outlook}");
            }
            if let Some(next) = week::outlook(&settings, Clock::now()) {
                println!("Next preset: {next}");
            }
            if let Some(why) = week::without_effect(&settings, Clock::now()) {
                println!("Note: {why}");
            }
            if args.positional.iter().any(|change| change.trim_start().starts_with("discord="))
                && !settings.discord_webhook.is_empty()
            {
                match discord::check(&settings.discord_webhook) {
                    Ok(name) => println!("Discord knows this webhook: {name}"),
                    Err(e) => println!("Note: {e}"),
                }
            }
            println!(
                "It is done while the window is open, after bsm public, and with bsm watch --background."
            );
            Ok(0)
        }
        "changes" => {
            let all = changes::list(&data);
            let title = |name: &str| content::official_title(name).unwrap_or(name).to_string();
            match args.positional.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                [] => {
                    for (number, change) in (1..).zip(&all) {
                        let undone = if change.is_undone(&settings) { "   (as before again)" } else { "" };
                        println!("{number:>3}  {}{undone}", saves::age_text(change.when));
                        for line in change.lines(&title) {
                            println!("       {line}");
                        }
                    }
                    println!("{}", if all.is_empty() { "Nothing was changed yet." } else { UNDO_HINT });
                }
                ["undo", number] => {
                    let change = number.parse::<usize>().ok().and_then(|n| all.get(n.checked_sub(1)?));
                    let change =
                        change.ok_or_else(|| Error::other("There is no such number. See: bsm changes"))?;
                    let started = settings.at_start();
                    if !change.undo(&mut settings) {
                        println!("It is like that already.");
                        return Ok(0);
                    }
                    server::validate_settings(&settings)?;
                    settings.save(&data)?;
                    println!("Undone:");
                    for line in change.lines(&title) {
                        println!("  {line}");
                    }
                    if settings.at_start() != started {
                        println!("{}", how_it_follows(settings).trim_start());
                    }
                }
                _ => return Err(Error::other("Write it like this: bsm changes undo 1")),
            }
            Ok(0)
        }
        "scripts" => {
            let rest = args.positional.get(1..).unwrap_or_default().join(" ");
            match (args.positional.first().map(String::as_str), rest.as_str()) {
                (None, _) => {}
                (Some("again"), "") => {
                    left_out::use_all_again(&data)?;
                    println!("Everything is used again. A running server follows after a restart.\n");
                }
                (Some(_), "") => return Err(Error::other("Say which one: bsm scripts add FILE")),
                (Some("add"), file) => {
                    let name = script_mods::import(&data, Path::new(file))?;
                    println!("Taken in and switched on: {name}\n");
                    settings.script_mods.push(name);
                }
                (Some(what @ ("on" | "off" | "remove")), name) => {
                    let known = script_mods::list(&data);
                    let found = known.iter().find(|m| m.name.eq_ignore_ascii_case(name));
                    let found =
                        found.ok_or_else(|| Error::Other(format!("No script mod is called {name}.")))?;
                    settings.script_mods.retain(|n| *n != found.name);
                    match what {
                        "on" => {
                            left_out::forget_mods(&data, |name| name == found.name)?;
                            settings.script_mods.push(found.name.clone());
                        }
                        "remove" => script_mods::remove(&data, &found.name)?,
                        _ => {}
                    }
                }
                (Some(other), _) => return Err(Error::Other(format!("unknown: bsm scripts {other}"))),
            }
            if !args.positional.is_empty() {
                settings.sanitize();
                settings.save(&data)?;
            }
            let mods = script_mods::list(&data);
            for m in &mods {
                let on = if settings.script_mods.contains(&m.name) { "on" } else { "off" };
                println!("{on:<4} {}   ({} file(s))", m.name, m.files.len());
            }
            let server_dir = Env::discover(settings.clone()).server_dir;
            for m in mods.iter().filter(|m| settings.script_mods.contains(&m.name)) {
                for file in script_mods::missing(m, &mods, &settings, &server_dir) {
                    println!("Note: {}: {file}", m.name);
                }
            }
            if mods.is_empty() {
                println!("No script mods yet. Add one with: bsm scripts add FILE.gsc");
            }
            for out in left_out::describe(&left_out::list(&data, &settings)) {
                println!("Note: {out} Use it again: bsm scripts again");
            }
            for conflict in script_mods::conflicts(&mods, &settings) {
                println!("Note: {conflict}");
            }
            for file in script_mods::placed_by_hand(&server_dir) {
                println!("Note: {file} was put into the server folder by hand and always runs.");
            }
            Ok(0)
        }
        "setup" => {
            server::validate_settings(&settings)?;
            settings.save(&data)?;
            let env = Env::discover(settings);
            match server::run_setup(
                &env,
                SetupOptions { download_client: !args.no_download, repair: args.repair },
                &log,
            ) {
                Ok(()) => Ok(0),
                Err(e) => missing_files(e),
            }
        }
        "autostart" => {
            let window = window_app();
            if let Some(choice) = args.positional.first() {
                let on = on_off("autostart", choice).map_err(Error::Other)?;
                if on && !window.is_file() {
                    return Err(Error::Other(format!("The window app is missing: {}", window.display())));
                }
                autostart::set(&window, on)?;
            }
            println!("{}", autostart::describe(&window));
            Ok(0)
        }
        "tunnel" => through_a_tunnel(settings, &data, args.positional.first().map(String::as_str)),
        "phone" => phone_page(settings, &data, args.positional.first().map(String::as_str)),
        "firewall" => {
            let env = Env::discover(settings);
            if let Err(e) = files_at_hand(&env) {
                return missing_files(e);
            }
            match public::let_players_in(&env, &log)? {
                Answer::Added => println!("The Windows Firewall lets players reach the server."),
                Answer::Declined => {
                    println!("Nothing was changed: Windows did not get your permission.");
                    return Ok(2);
                }
            }
            Ok(0)
        }
        "public" => {
            server::validate_settings(&settings)?;
            settings.save(&data)?;
            go_public(&Env::discover(settings), args.yes, !args.no_firewall)
        }
        "start" | "restart" => {
            server::validate_settings(&settings)?;
            let mut env = Env::discover(settings);
            let again = args.command == "restart";
            if again && server::status(&env).state == State::Stopped {
                return Err(Error::other("The server is not running. Start it with: bsm start"));
            }
            env.settings.save(&data)?;
            // Another port if that one was taken.
            env.settings.port = if again {
                public::restart(&env, &log)?;
                server::status(&env).port
            } else {
                if server::status(&env).state == State::Stopped {
                    // Quick when everything is in place, and the only step on a new PC.
                    if let Err(e) = server::run_setup(&env, SetupOptions::default(), &log) {
                        return missing_files(e);
                    }
                }
                public::close(&env, &log);
                server::start(&env, &log)?.port
            };
            let alone = || {
                if !background::is_looked_after(&data) {
                    println!(
                        "After a crash it stays down, unless somebody looks after it: bsm watch --background"
                    );
                }
            };
            if let Some(secs) = args.wait {
                let time = Duration::from_secs(secs);
                let st = if args.mend {
                    server::wait_and_mend(&env, time, &log)?
                } else {
                    server::wait_until_running(&env, time)
                };
                println!("{}", st.summary());
                if let Some(why) = st.trouble(time).or(st.closed(true)) {
                    println!("{why}");
                }
                let out = left_out::list(&env.data_dir, &env.settings);
                let parts = st.stopped_by.as_ref().map(|culprit| culprit.way_out(&out, &env.settings));
                if let Some(parts) = parts.filter(|parts| !parts.is_empty() && !args.mend) {
                    let without = left_out::names(&parts);
                    println!("Start without {without}: bsm start --wait {secs} --mend");
                }
                if st.state == State::Running {
                    alone();
                }
                return Ok(if st.state == State::Running { 0 } else { 3 });
            }
            alone();
            Ok(0)
        }
        "watch" if args.unseen => unseen::watch(&data, window_app(), args.resume),
        "watch" if args.background => {
            if server::load_run(&Env::new(settings.clone(), data.clone(), Vec::new())).is_none() {
                if !background::waits(&settings) {
                    return Err(Error::other(NOTHING_TO_WATCH));
                }
                background::start(&paths::exe_dir(), &data)?;
                match hours::outlook(&settings, false, Clock::now()) {
                    Some(outlook) => print!("{outlook} Until then it waits near the clock."),
                    None => print!("The server is stopped. Your phone can start it."),
                }
                println!(" The window app takes over when you open it.");
                return Ok(0);
            }
            background::start(&paths::exe_dir(), &data)?;
            println!("The server is looked after in the background until it is stopped: see the icon near the clock. The window app takes over when you open it.");
            Ok(0)
        }
        "watch" => watch(&data),
        "log" => {
            let most = match args.positional.first() {
                Some(n) => n.parse().map_err(|_| Error::other("usage: bsm log [LINES] [--follow]"))?,
                None => 40,
            };
            if args.background {
                if args.follow {
                    return Err(Error::other(
                        "--follow goes with the server's own log, not with --background",
                    ));
                }
                let notes = background::last_notes(&data, most);
                println!("{}", if notes.is_empty() { NO_NOTES } else { &notes });
                return Ok(0);
            }
            let _ = server_output(&Env::new(settings, data, Vec::new()).logs_dir(), most, args.follow);
            Ok(0)
        }
        "stop" => {
            let env = Env::discover(settings);
            public::stop(&env, &log)?;
            Ok(0)
        }
        "players" => {
            let env = Env::discover(settings);
            let players = server::console(&env)?.players()?;
            for p in &players {
                let ping = p.ping.map_or("connecting".into(), |ping| format!("{ping} ms"));
                println!("{:>3}  {:<20} {}", p.slot, p.name, if p.is_bot() { "bot".into() } else { ping });
            }
            if players.is_empty() {
                println!("Nobody is in the game.");
            }
            for b in rcon::banned(&data) {
                println!("Banned: {}   ({})", b.name, b.id);
            }
            Ok(0)
        }
        "kick" | "ban" => {
            let whom = args.positional.join(" ");
            if whom.is_empty() {
                return Err(Error::other(format!("usage: bsm {} NUMBER or NAME", args.command)));
            }
            let console = server::console(&Env::discover(settings));
            let here = console.as_ref().map_or(Vec::new(), |console| console.players().unwrap_or_default());
            let mut meant = here.iter().filter(|p| p.slot.to_string() == whom);
            let mut called = here.iter().filter(|p| p.name.eq_ignore_ascii_case(&whom));
            let player = meant.next().or(called.next());
            if called.next().is_some() {
                return Err(Error::other(format!(
                    "Two players are called {whom}. Give the number: bsm players"
                )));
            }
            match player {
                Some(player) => {
                    if args.command == "ban" {
                        rcon::ban(&data, player)?;
                    }
                    console?.kick(player)?;
                    println!("{} was removed from the game.", player.name);
                }
                None if args.command == "ban" => {
                    let guest = visits::find(&data, &whom)?;
                    rcon::ban_id(&data, &guest.id, &guest.name)?;
                    println!("{} is banned, and removed each time they join.", guest.name);
                }
                None => {
                    console?;
                    return Err(Error::other(format!("Nobody in the game is \"{whom}\". See: bsm players")));
                }
            }
            Ok(0)
        }
        "unban" => {
            let name = args.positional.join(" ");
            let found =
                rcon::banned(&data).into_iter().find(|b| b.name.eq_ignore_ascii_case(&name) || b.id == name);
            let found = found.ok_or_else(|| Error::other(format!("\"{name}\" is not banned.")))?;
            rcon::unban(&data, &found.id)?;
            println!("{} may join again.", found.name);
            Ok(0)
        }
        "trust" | "distrust" => {
            let whom = args.positional.join(" ");
            let trust = args.command == "trust";
            if ["all", "everyone", "everybody"].iter().any(|all| whom.eq_ignore_ascii_case(all)) && trust {
                settings.open_menu_for_everybody();
            } else if !whom.is_empty() && trust {
                let here = server::console(&Env::discover(settings.clone())).and_then(|c| c.players());
                let known = trusted::known(&here.unwrap_or_default(), visits::list(&data).iter());
                settings.trust(trusted::find(&known, &whom)?);
            } else if !whom.is_empty() {
                let id = trusted::find(&settings.trusted, &whom);
                let id = id.map_err(|_| Error::other(format!("\"{whom}\" is not on the list.")))?.id;
                settings.distrust(&id);
            } else if !trust {
                return Err(Error::other("usage: bsm distrust NAME"));
            }
            if !whom.is_empty() {
                settings.save(&data)?;
            }
            if !settings.menu {
                println!("The mod menu is switched off (bsm start --menu on).");
            }
            println!("Who can open the mod menu in the game: {}.", trusted::who(&settings));
            for one in &settings.trusted {
                println!("  {:<20} id {}", one.shown(), one.id);
            }
            if !settings.menu_players.is_empty() {
                println!("  By name, which anybody can take: {}", settings.menu_players);
            }
            if !whom.is_empty() {
                if background::is_looked_after(&data) {
                    println!("Saved. A running server knows it in a few seconds.");
                } else if trusted::tell(&Env::discover(settings))? {
                    println!("Saved, and the server knows it.");
                } else {
                    println!("Saved.");
                }
            }
            Ok(0)
        }
        "apply" => {
            if settings != Settings::load(&data) {
                server::validate_settings(&settings)?;
                settings.save(&data)?;
            }
            let env = Env::discover(settings);
            let used = live::use_now(&env, &log)?;
            let waiting = live::running(&env).map(|runs| runs.waiting(&env.settings)).unwrap_or_default();
            match (used.is_empty(), waiting.is_empty()) {
                (true, true) => println!("The running server uses these settings already."),
                (_, false) => println!("This waits for a restart: {}.", waiting.join(", ")),
                _ => {}
            }
            if public::strangers_can_cheat(&env) {
                println!("Note: {}", strangers_can_cheat());
            }
            Ok(0)
        }
        "test" => {
            let findings = server::probe::test_now(&Env::discover(settings), &log)?;
            println!("{}", netcheck::format_findings(&findings).replace("\r\n", "\n"));
            let well = findings.iter().all(|(level, _)| *level != netcheck::Level::Warn);
            Ok(if well { 0 } else { 2 })
        }
        "lag" => {
            let findings = lag::look(&Env::discover(settings), &log)?;
            println!("{}", netcheck::format_findings(&findings).replace("\r\n", "\n"));
            let well = findings.iter().all(|(level, _)| *level != netcheck::Level::Warn);
            Ok(if well { 0 } else { 2 })
        }
        "say" => {
            server::console(&Env::discover(settings))?.say(&args.positional.join(" "))?;
            println!("Sent.");
            Ok(0)
        }
        "favorite" => {
            let env = Env::discover(settings);
            let (added, endpoint) = bsm_core::game::add_favorite(&env)?;
            println!(
                "{endpoint} {} the game's Favorites.",
                if added { "was added to" } else { "is already in" }
            );
            Ok(0)
        }
        "next" => {
            let env = Env::discover(settings);
            if !server::next_map(&env, &log)? {
                println!("There is no rotation that this tool switches (none set, or official maps only: the game changes those itself).");
            }
            Ok(0)
        }
        "update" => {
            let installed = update::can_install(&paths::exe_dir());
            match args.positional.first().map(String::as_str) {
                None => match update::look(&data)? {
                    Some(version) if installed => println!(
                        "Version {version} is out: {}\nInstall it: bsm update install\n{}",
                        update::page(),
                        update::WHAT_HAPPENS
                    ),
                    Some(version) => {
                        println!("Version {version} is out. {}\n{}", update::HOW, update::page())
                    }
                    None => println!("Version {} is the newest.", bsm_core::VERSION),
                },
                Some("install") if installed => {
                    let (version, setup) = update::fetch(&data, &log)?;
                    update::install(&setup, &paths::exe_dir())?;
                    println!("Version {version} is installed.");
                }
                Some("install") => {
                    return Err(Error::other(format!(
                        "The setup program did not install this copy. {}\n{}",
                        update::HOW,
                        update::page()
                    )))
                }
                Some(other) => return Err(Error::other(format!("unknown: bsm update {other}"))),
            }
            Ok(0)
        }
        "report" => {
            println!("{}", bsm_core::report::text(&Env::discover(settings), &[]));
            Ok(0)
        }
        "saves" => {
            let env = Env::discover(settings);
            let saves = bsm_core::saves::list(&env.server_dir);
            if saves.is_empty() {
                println!(
                    "No saved games. Save from the mod menu in the game (Save / Load), or use --autosave on."
                );
            }
            for s in &saves {
                println!(
                    "slot {:<5} round {:<3} {:<22} {}{}",
                    s.slot,
                    s.round,
                    s.map,
                    bsm_core::saves::age_text(s.when),
                    if s.power { "   power on" } else { "" }
                );
                for p in &s.players {
                    let weapons = if p.weapons.len() == 1 { "weapon" } else { "weapons" };
                    let perks = if p.perks == 1 { "perk" } else { "perks" };
                    println!(
                        "      {:<20} {} points, {} {weapons}, {} {perks}",
                        p.name,
                        p.points,
                        p.weapons.len(),
                        p.perks
                    );
                }
            }
            Ok(0)
        }
        "backup" => {
            let here = PathBuf::from(args.positional.first().map_or(".", String::as_str));
            let file = if here.is_dir() { here.join(backup::file_name()) } else { here };
            let env = Env::discover(settings);
            let made = backup::make(&env, &file)?;
            println!("Saved in {}: {}.", file.display(), made.describe());
            backup::left_behind(&env).iter().for_each(|line| println!("{line}"));
            println!("{}", backup::KEEP_IT);
            Ok(0)
        }
        "restore" => {
            let file = args
                .positional
                .first()
                .ok_or_else(|| Error::other("Write it like this: bsm restore FILE"))?;
            let backup = Backup::read(Path::new(file))?;
            println!("The backup was made {}.", backup.when());
            if let Some(note) = backup.is_of_another().filter(|_| !args.yes) {
                println!("{note}\nTo do that all the same: bsm restore FILE --yes");
                return Ok(2);
            }
            backup::restore(&Env::discover(settings), &backup, &log)?;
            Ok(0)
        }
        "servers" => servers_command(&args.positional, &Env::discover(settings), &log),
        "visitors" => {
            let visits = visits::list(&data);
            if visits.is_empty() {
                println!(
                    "Nobody yet. The window app, bsm watch or the part in the background notes who plays."
                );
            }
            for visit in visits {
                println!("  {:<20} {}", visit.name, visit.when());
            }
            Ok(0)
        }
        "scores" => {
            let env = Env::discover(settings);
            let added = bsm_core::scores::import(&env.server_dir, &env.data_dir)?;
            if added > 0 {
                println!("{added} new game(s) added.");
            }
            let games = bsm_core::scores::best(bsm_core::scores::load(&env.data_dir));
            if games.is_empty() {
                println!("No finished games yet.");
            }
            for (i, g) in games.iter().take(20).enumerate() {
                println!(
                    "#{:<2} round {:<3} {:<22} {}",
                    i + 1,
                    g.round,
                    g.map,
                    bsm_core::autopilot::day(g.when)
                );
                for p in g.ranked() {
                    let counted = bsm_core::scores::counted;
                    println!(
                        "      {:<20} {}, {}, {}",
                        p.name,
                        counted(p.kills, "kill"),
                        counted(p.points, "point"),
                        counted(p.downs, "down")
                    );
                }
            }
            Ok(0)
        }
        "play" => {
            let env = Env::discover(settings);
            let launched = match bsm_core::game::launch(&env, args.install_client, &log) {
                Err(Error::NeedClient(m)) => {
                    eprintln!(
                        "{}\n\nTo let this tool copy it there, run:  bsm play --install-client",
                        m.replace("\r\n", "\n")
                    );
                    return Ok(2);
                }
                other => other?,
            };
            let running = server::status(&env).state != State::Stopped;
            println!("{}", bsm_core::game::how_to_join(&launched, running).replace("\r\n", "\n"));
            Ok(0)
        }
        "join" => {
            let env = Env::discover(settings);
            let status = server::status(&env);
            let port = status.port;
            let met = live::met(&env);
            if let Some(open) = public::current(&env).filter(|_| status.state != State::Stopped) {
                println!("OPEN TO THE INTERNET\n\n  {}\n", net::connect_to(&open.address, &met.password));
                sent_invite::note(&env.data_dir, &open.address, &met.password);
            } else if let Some(here) = net::preferred(&net::addresses()) {
                sent_invite::note_at_home(&env.data_dir, here, port, &met.password);
            }
            println!("{}", net::join_help(port, &met.password, &net::addresses()).replace("\r\n", "\n"));
            println!("TO SEND TO FRIENDS\n\n{}", message_for_friends(&env, port).replace("\r\n", "\n"));
            let running = status.state != State::Stopped;
            let reach = Reach::of(&env.settings, running, running && public::current(&env).is_some());
            if !matches!(reach, Reach::Internet | Reach::Tunnel) {
                let addresses = net::addresses();
                if let Some(limit) = net::preferred(&addresses).and_then(|a| net::limit_of_invite(a.kind)) {
                    println!("Note: {} (bsm public)\n", limit);
                }
            }
            if running && public::is_kept_from_players(&env) {
                println!("Note: the Windows Firewall keeps everybody else out, also friends in your home. (bsm firewall)\n");
            }
            let needed = env.content().needed_by_players(&met);
            // A tunnel is tried now; who came in over the internet is known.
            let tunnel = tunnel::check(&env, &status).and_then(|_| tunnel::known(&env));
            let tunnel = tunnel.map(|found| (found.works(), found.describe(port)));
            if let Some((false, why)) = &tunnel {
                println!("Note: {why}\n");
            }
            let open = public::current(&env);
            let reached = open.and_then(|open| reached::last(&env.data_dir, &open)).map(reached::proof);
            let proof = tunnel.filter(|(works, _)| *works).map(|(_, text)| text).or(reached);
            let obstacles = joining::obstacles(&met, port, reach, proof.as_deref(), &needed);
            println!("{}", joining::text(&obstacles));
            Ok(0)
        }
        "fetch-server" => {
            if let Some(u) = args.steam_user {
                settings.steam_user = u;
            }
            settings.save(&data)?;
            let env = Env::discover(settings);
            if env.settings.server_dir.is_some() {
                return Err(Error::other(
                    "fetch-server installs into the default server folder. Run with --server-dir auto.",
                ));
            }
            let exe = steamcmd::ensure(&env.data_dir, &log)?;
            let root = env.data_dir.join("server");
            println!("\n{}\n", steamcmd::LOGIN_HELP.replace("\r\n", "\n"));
            loop {
                if let Some(dir) = steamcmd::run_once(&exe, &root, &env.settings.steam_user, false)? {
                    println!("\nServer files downloaded to {}. Now run: bsm setup", dir.display());
                    return Ok(0);
                }
                println!("\nThe server files are not complete yet. {}", steamcmd::what_went_wrong(&root));
                print!("Try again? [Y/n] ");
                let _ = std::io::stdout().flush();
                let mut answer = String::new();
                if std::io::stdin().lock().read_line(&mut answer).is_err()
                    || answer.trim().eq_ignore_ascii_case("n")
                {
                    return Ok(2);
                }
            }
        }
        "debug-proc" => {
            let env = Env::discover(settings);
            println!("client exe: {}", env.client_exe().display());
            for pid in bsm_core::proc::pids_by_name("boiii.exe") {
                println!("pid {pid}: {:?}", bsm_core::proc::info(pid));
            }
            println!("running_from: {:?}", bsm_core::proc::running_from(&env.client_exe()));
            Ok(0)
        }
        "import-data" => {
            let zip =
                args.positional.first().ok_or_else(|| Error::other("usage: bsm import-data FILE.zip"))?;
            let n = server::import_boiii_data(
                std::path::Path::new(zip),
                &paths::boiii_data_dir(),
                &data.join("tmp"),
            )?;
            println!("{n} files unpacked into {}", paths::boiii_data_dir().display());
            Ok(0)
        }
        other => Err(Error::other(format!("unknown command \"{other}\". Run: bsm help"))),
    }
}

fn preset_command(words: &[String], mut settings: Settings, data: &Path) -> Result<i32, Error> {
    let what = words.first().map(String::as_str);
    let rest = words.get(1..).unwrap_or_default().join(" ");
    let named = |settings: &Settings| {
        let all = settings.presets.iter();
        let mut found = all.filter(|(name, _)| name.to_lowercase() == rest.to_lowercase());
        found
            .next()
            .map(|(name, preset)| (name.clone(), preset.clone()))
            .ok_or_else(|| Error::Other(format!("There is no preset \"{rest}\". See: bsm preset")))
    };
    match (what, rest.as_str()) {
        (None, _) => {
            for (name, preset) in &settings.presets {
                let map = content::official_title(&preset.map).unwrap_or(&preset.map);
                let with = presets::in_words(preset, &settings).join(", ");
                println!("{name:<24} {map}{}{with}", if with.is_empty() { "" } else { ": " });
            }
            if settings.presets.is_empty() {
                println!("There is no preset yet.");
            }
            println!("\nKeep the map, mods, rules and cheats of now:  bsm preset save NAME");
            println!("Take one:                                     bsm preset use NAME");
            println!("One as a line of text for somebody else:      bsm preset code NAME");
            println!("Take in such a line:                          bsm preset add CODE");
            return Ok(0);
        }
        (Some("code"), _) => {
            let (name, preset) = named(&settings)?;
            // Nothing else, for: bsm preset code NAME | clip
            println!("{}", presets::code(&name, &preset, &Env::discover(settings).content()));
            return Ok(0);
        }
        (Some("save"), _) => {
            if !settings.save_preset(&rest) {
                return Err(Error::other("Write it like this: bsm preset save NAME (up to 60 letters)"));
            }
            settings.save(data)?;
            println!("Saved as the preset \"{rest}\".");
        }
        (Some("use"), _) => {
            let (name, preset) = named(&settings)?;
            settings.apply_preset(&preset);
            settings.save(data)?;
            println!("The preset \"{name}\" is used now.{}", how_it_follows(settings));
        }
        (Some("remove"), _) => {
            let (name, _) = named(&settings)?;
            settings.presets.remove(&name);
            settings.save(data)?;
            println!("Removed: \"{name}\". To take that back: bsm changes");
        }
        (Some("add"), _) => {
            let shared = presets::read(&rest)?;
            let name = shared.add_to(&mut settings);
            settings.save(data)?;
            println!("Added: \"{name}\". To play it: bsm preset use \"{name}\"");
            let with = presets::in_words(&settings.presets[&name], &settings);
            println!("In it: {}", if with.is_empty() { "the normal game".into() } else { with.join(", ") });
            let missing = shared.missing(&Env::discover(settings).content(), &script_mods::list(data));
            if !missing.is_empty() {
                println!("\nThis PC does not have everything for it:");
                missing.iter().for_each(|line| println!("  {line}"));
            }
        }
        _ => return Err(Error::other("Write it like this: bsm preset save|use|code|add|remove NAME")),
    }
    Ok(0)
}

fn servers_command(words: &[String], env: &Env, log: &dyn Fn(&str)) -> Result<i32, Error> {
    let first = paths::first_data_dir();
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words[..] {
        [] => {
            for server in servers::list(&first) {
                let (name, port) = (server.name.as_deref().unwrap_or(servers::FIRST), server.port);
                let state = server.state.word();
                println!("{name:<24} port {port:<6} {state:<9} {}  ({})", server.map, server.title);
            }
            println!("\nA command for one of them:  bsm start --server NAME");
            println!("Another one:                bsm servers add NAME");
        }
        ["add", name] => {
            let data = servers::add(&first, name, env)?;
            let settings = Settings::load(&data);
            println!(
                "The server \"{name}\" is there, with the settings of this one and port {}.",
                settings.port
            );
            println!("Its game rules, map and name are its own from now on. Start it with:");
            println!("  bsm start --server \"{name}\"");
        }
        ["remove", name] => drop(servers::remove(&first, name, log)?),
        _ => {
            return Err(Error::other(
                "Write it like this: bsm servers, bsm servers add NAME or bsm servers remove NAME",
            ))
        }
    }
    Ok(0)
}

/// For somebody who double-clicked this program: without a word, its console
/// would only flash up.
fn show_the_way() {
    let window = window_app();
    println!("This is the command-line tool of {}.\n", bsm_core::APP_TITLE);
    println!("For its commands, open PowerShell or a terminal in this folder and type:  .\\bsm help\n");
    match window.is_file() {
        true => println!("The app with a window is BoiiiServerMaker.exe. Press Enter to open it."),
        false => println!("Press Enter to close this."),
    }
    // Closing the console ends this program here.
    if std::io::stdin().read_line(&mut String::new()).is_ok_and(|n| n > 0) && window.is_file() {
        if let Err(e) = std::process::Command::new(&window).current_dir(paths::exe_dir()).spawn() {
            eprintln!("error: {e}");
        }
    }
}

fn main() {
    server::keep_output_if_asked();
    if let Err(e) = servers::choose_from_arguments() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
    crash::write_down(paths::data_dir());
    if std::env::args_os().len() == 1 && bsm_core::proc::has_own_console() {
        return show_the_way();
    }
    match run() {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("error: {}", e.to_string().replace("\r\n", "\n"));
            std::process::exit(1);
        }
    }
}

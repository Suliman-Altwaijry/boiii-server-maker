//! Changes that a running server takes over without a restart, so that nobody
//! is dropped: its name and password, the start options and the game rules.
//!
//! The new values go into a small config file that the server is told to read:
//! the remote console itself would lose spaces and empty values. The scripts
//! look again when `bsm_change` has another value.

use super::*;
use crate::changes;

/// Lies next to the server's config for a moment.
const LIVE_CFG_NAME: &str = "servermaker_live.cfg";

/// Which parts of the running server listen to changes. All false: an older
/// version started it, whose scripts would not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listens {
    pub server: bool,
    pub menu: bool,
    pub rules: bool,
}

impl Listens {
    /// Those of a server that starts now: a script that no option needs is
    /// not there.
    pub(super) fn at_start(env: &Env) -> Listens {
        let left_out = left_out::list(&env.data_dir, &env.settings);
        let scripts = config::own_scripts(&env.settings);
        let there =
            |part| scripts.iter().any(|s| s.part == part && s.wanted && !config::is_out(&left_out, &part));
        Listens { server: true, menu: there(Part::Menu), rules: there(Part::Rules) }
    }
}

/// What the running server plays with.
#[derive(Debug, Clone, PartialEq)]
pub struct Running {
    pub settings: Settings,
    pub listens: Listens,
}

/// None: no server runs that this program has started.
pub fn running(env: &Env) -> Option<Running> {
    let listens = load_run(env)?.listens;
    started_with(env).map(|settings| Running { settings, listens })
}

impl Running {
    /// What it plays with once it was told about the settings of `now`.
    fn told(&self, now: &Settings) -> Settings {
        let now = now.at_start();
        let mut s = self.settings.clone();
        if self.listens.server {
            s.server_name = now.server_name;
            s.password = now.password;
            s.event = now.event;
        }
        let give_back = if self.listens.menu { now.rules.give_back } else { s.rules.give_back };
        if self.listens.menu {
            s.menu = now.menu;
            s.god_all = now.god_all;
            s.ammo_all = now.ammo_all;
            s.start_points = now.start_points;
            s.start_perks = now.start_perks;
            s.instakill_all = now.instakill_all;
            s.double_points = now.double_points;
            s.keep_perks = now.keep_perks;
            s.scoreboard = now.scoreboard;
            s.autosave = now.autosave;
        }
        if self.listens.rules {
            s.rules = now.rules;
        }
        s.rules.give_back = give_back;
        s
    }

    /// What it plays with, but with the password of `now`.
    fn with_password_of(&self, now: &Settings) -> Settings {
        let new = if self.listens.server { now } else { &self.settings };
        Settings { password: new.password.clone(), ..self.settings.clone() }
    }

    /// What it plays with, but with an event or without, as `now` has it.
    fn with_event_of(&self, now: &Settings) -> Settings {
        let now = now.at_start();
        let mut s = Settings { event: now.event, ..self.settings.clone() };
        if self.listens.menu {
            s.double_points = now.double_points;
        }
        if self.listens.rules {
            s.rules.box_cheap = now.rules.box_cheap;
            s.rules.no_perk_limit = now.rules.no_perk_limit;
            s.rules.welcome = now.rules.welcome;
        }
        s
    }

    /// The names of the changed settings that it can use at once.
    pub fn can_use(&self, now: &Settings) -> Vec<String> {
        changes::titles(&self.settings, &self.told(now))
    }

    /// The names of those that wait for a restart.
    pub fn waiting(&self, now: &Settings) -> Vec<String> {
        changes::titles(&self.told(now), &now.at_start())
    }
}

impl Running {
    /// The settings of `now` as somebody who joins meets them: what the server
    /// has not taken over yet does not count.
    pub fn met(&self, now: &Settings) -> Settings {
        let old = &self.settings;
        Settings {
            server_name: old.server_name.clone(),
            password: old.password.clone(),
            max_players: old.max_players,
            map: old.map.clone(),
            rotation: old.rotation.clone(),
            mod_id: old.mod_id.clone(),
            menu: old.menu,
            script_mods: old.script_mods.clone(),
            rules: old.rules.clone(),
            ..now.clone()
        }
    }
}

/// The same for this moment. Without a server, the next one has all of them.
pub fn met(env: &Env) -> Settings {
    let runs = load_run(env).is_some_and(|run| managed_process(&run).is_some());
    match running(env).filter(|_| runs) {
        Some(running) => running.met(&env.settings),
        None => env.settings.clone(),
    }
}

/// "God mode, Weapon set and 2 more".
pub fn in_words(titles: &[String]) -> String {
    match titles {
        [one, two, three, _, ..] => format!("{one}, {two}, {three} and {} more", titles.len() - 3),
        _ => titles.join(", "),
    }
}

fn lines(s: &Settings, found: &content::Content) -> Result<Vec<String>> {
    let text = [config::server_lines(s)?, config::menu_lines(s), s.rules.config_lines()?];
    let text = text.concat() + &vote::config_lines(found, s);
    Ok(text.lines().filter(|line| line.starts_with("set ")).map(String::from).collect())
}

/// What a line of a config sets.
fn dvar(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    let is_set = words.next().is_some_and(|word| word.eq_ignore_ascii_case("set"));
    words.next().filter(|_| is_set).map(str::to_lowercase)
}

/// The user's own config has the last word, at a start as well as here.
fn is_in(own: &str, dvar: &str) -> bool {
    let code = own.lines().map(|line| line.split("//").next().unwrap_or_default().to_lowercase());
    code.into_iter()
        .any(|line| line.split(|c: char| c != '_' && !c.is_alphanumeric()).any(|word| word == dvar))
}

/// The config with the new lines in the place of the old ones.
fn renewed(config: &str, news: &[String]) -> String {
    let mut left: Vec<&String> = news.iter().collect();
    let mut text = String::new();
    for line in config.lines() {
        let new = dvar(line).and_then(|name| left.iter().position(|new| dvar(new).as_ref() == Some(&name)));
        text += new.map_or(line, |at| left.remove(at).as_str());
        text += "\n";
    }
    for line in left {
        text += line;
        text += "\n";
    }
    text
}

/// Tells the running server about everything it can use without a restart.
/// Returns the names of these settings; none if there was nothing to tell.
pub fn use_now(env: &Env, log: &dyn Fn(&str)) -> Result<Vec<String>> {
    let titles = change(env, |before| before.told(&env.settings))?;
    if !titles.is_empty() {
        log(&format!("The running server uses this now, without a restart: {}.", titles.join(", ")));
    }
    Ok(titles)
}

/// Tells the running server about what `after` makes of its settings.
fn change(env: &Env, after: impl Fn(&Running) -> Settings) -> Result<Vec<String>> {
    validate_settings(&env.settings)?;
    let console = console(env)?;
    let (Some(run), Some(before)) = (load_run(env), running(env)) else {
        return Err(Error::other("The server is not running."));
    };
    let after = after(&before);
    let titles = changes::titles(&before.settings, &after);
    if titles.is_empty() {
        return Ok(titles);
    }
    if after.menu || after.rules.kick_vote {
        // Before the menu is there for everybody, or a vote against anybody.
        crate::trusted::tell(env)?;
    }
    let found = if after.rules.map_vote { env.content() } else { Default::default() };
    let known = lines(&before.settings, &found)?;
    let mut news = lines(&after, &found)?;
    let own = fs::read(env.zone_dir().join(CUSTOM_CFG_NAME)).unwrap_or_default();
    let own = String::from_utf8_lossy(&own);
    news.retain(|line| !known.contains(line) && !dvar(line).is_some_and(|name| is_in(&own, &name)));
    if !news.is_empty() {
        tell(env, &console, &news)?;
    }
    let _one = one_at_a_time(env);
    if load_run(env).is_some_and(|now| now.is(&run)) {
        // BOIII reads its config again after an update of itself.
        let path = env.cfg_path();
        let config = io_ctx(fs::read_to_string(&path), "read", &path)?;
        io_ctx(fs::write(&path, renewed(&config, &news)), "write", &path)?;
        fsutil::write_whole(&started_file(env), &serde_json::to_string_pretty(&after)?)?;
    }
    Ok(titles)
}

/// Begins an event in the running server, or ends it. Returns what it does
/// not give, because the script for that was not there at its start.
pub(crate) fn follow_the_event(env: &Env) -> Result<Vec<&'static str>> {
    change(env, |before| before.with_event_of(&env.settings))?;
    let now = running(env).filter(|runs| runs.settings.event);
    Ok(now.map(|runs| crate::event::missing(&env.settings, &runs.settings)).unwrap_or_default())
}

/// Gives the running server the password of the settings, and nothing else
/// that may still wait.
pub fn use_password(env: &Env, log: &dyn Fn(&str)) -> Result<()> {
    if change(env, |before| before.with_password_of(&env.settings))?.is_empty() {
        return Err(Error::other("Only a restart of the server uses the new password."));
    }
    log("The running server uses the new password now, without a restart.");
    Ok(())
}

pub(super) fn tell(env: &Env, console: &Rcon, news: &[String]) -> Result<()> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let mark = now.as_millis().to_string();
    let path = env.zone_dir().join(LIVE_CFG_NAME);
    let text = format!("{}\nset bsm_change \"{mark}\"\n", news.join("\n"));
    io_ctx(fs::write(&path, text), "write", &path)?;
    let answer = console.send(&format!("exec {LIVE_CFG_NAME}")).and_then(|_| {
        // Its name alone makes the console show the value.
        let answer = console.send("bsm_change")?;
        if answer.contains(&mark) {
            Ok(answer)
        } else {
            console.send("bsm_change")
        }
    });
    // It may hold the password.
    let _ = fs::remove_file(&path);
    if answer?.contains(&mark) {
        return Ok(());
    }
    Err(Error::other("The server has not confirmed the changes. A restart of the server uses them for sure."))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::UdpSocket;

    fn runs(settings: &Settings, menu: bool, rules: bool) -> Running {
        Running { settings: settings.at_start(), listens: Listens { server: true, menu, rules } }
    }

    #[test]
    fn what_can_be_used_at_once_and_what_waits() {
        let before = Settings { menu: true, ..Settings::default() };
        let mut now = before.clone();
        now.server_name = "Night of the undead".into();
        now.god_all = true;
        now.rules.weapon_set = "sniper".into();
        now.rules.give_back = true;
        now.max_players = 3;
        now.discord_call = !now.discord_call;

        let all = runs(&before, true, true);
        let usable = ["God mode", "Give back what players had", "Weapon set", "Name of the server"];
        assert_eq!(all.can_use(&now), usable);
        assert_eq!(all.waiting(&now), ["Room for players"], "Discord has nothing to do with the server");
        assert_eq!(all.told(&now).max_players, before.max_players);

        // The script of the game rules is not there: no rule was on.
        let some = runs(&before, true, false);
        assert_eq!(some.can_use(&now), ["God mode", "Give back what players had", "Name of the server"]);
        assert_eq!(some.waiting(&now), ["Room for players", "Weapon set"]);
        let rules_only = runs(&before, false, true);
        assert_eq!(rules_only.can_use(&now), ["Weapon set", "Name of the server"]);

        // An older version started it.
        let old = Running { listens: Listens::default(), ..all.clone() };
        assert!(old.can_use(&now).is_empty());
        assert_eq!(old.waiting(&now).len(), 5);
        assert!(all.can_use(&before).is_empty() && all.waiting(&before).is_empty());
    }

    #[test]
    fn a_password_alone_can_be_used() {
        let before = Settings { menu: true, ..Settings::default() };
        let mut now = Settings { password: "brains".into(), god_all: true, ..before.clone() };
        now.server_name = "Not yet".into();
        let mut runs = runs(&before, true, true);
        assert!(runs.can_use(&now).len() > 1);
        let told = runs.with_password_of(&now);
        assert_eq!(changes::titles(&runs.settings, &told), ["Password"]);
        assert_eq!((told.password.as_str(), told.god_all), ("brains", false));
        runs.listens = Listens::default();
        assert_eq!(runs.with_password_of(&now), runs.settings, "an older server does not listen");
    }

    #[test]
    fn an_event_begins_and_ends_and_leaves_the_rest_alone() {
        let before = Settings { menu: true, ..Settings::default() };
        let always = Settings {
            event: true,
            event_days: 0b111_1111,
            event_from: 0,
            event_box: true,
            ..before.clone()
        };
        // What was changed since the start still waits for its host.
        let mut now = Settings { god_all: true, ..always.clone() };
        now.rules.start_round = 5;
        let begun = runs(&before, true, true).with_event_of(&now);
        assert!(begun.event && begun.double_points && begun.rules.box_cheap && !begun.god_all);
        assert_eq!(begun.rules.start_round, 0);
        assert!(begun.rules.welcome.starts_with("Event: double points"), "{}", begun.rules.welcome);
        assert_eq!(runs(&always, true, true).settings, begun, "a start in the middle of it is the same");

        // A password does not end it.
        let during =
            Running { settings: begun.clone(), listens: Listens { server: true, menu: true, rules: true } };
        assert_eq!(
            during.with_password_of(&Settings { password: "x".into(), ..now.clone() }).rules,
            begun.rules
        );
        let over = during.with_event_of(&before);
        assert_eq!(over, before.at_start());

        // No script was there that could give the points.
        let without = runs(&before, false, true).with_event_of(&now);
        assert!(without.event && !without.double_points && without.rules.box_cheap);
        assert_eq!(crate::event::missing(&now, &without), ["double points"]);
    }

    #[test]
    fn whoever_joins_meets_the_old_password() {
        let before = Settings { password: "old".into(), map: "zm_zod".into(), ..Settings::default() };
        let mut now = before.clone();
        now.password = "new".into();
        now.choose_map("zm_moon");
        now.listed = !now.listed;
        let met = runs(&before, true, true).met(&now);
        assert_eq!((met.password.as_str(), met.map.as_str(), met.listed), ("old", "zm_zod", now.listed));

        // The process of this test stands in for the server.
        let folder = tempfile::tempdir().unwrap();
        let env = Env::new(now.clone(), folder.path().to_path_buf(), Vec::new());
        assert_eq!(super::met(&env).password, "new", "none runs");
        let me = proc::info(std::process::id()).unwrap();
        let run = |created: u64, exe: &std::path::Path| {
            let run = serde_json::json!({
                "pid": std::process::id(), "created": created, "exe": exe, "port": 27017, "map": "zm_zod", "log": ""
            });
            fs::write(env.run_file(), run.to_string()).unwrap();
        };
        fs::write(started_file(&env), serde_json::to_string(&before.at_start()).unwrap()).unwrap();
        run(me.created, &me.exe);
        assert_eq!(super::met(&env).password, "old");
        // Of another program: other tests start this one once more, and that
        // would be the server after an update of itself.
        run(1, &folder.path().join("boiii.exe"));
        assert_eq!(super::met(&env).password, "new", "it is gone, and the next one has the new password");
    }

    #[test]
    fn a_long_list_is_cut_short() {
        let titles = |count: usize| (1..=count).map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(in_words(&titles(3)), "1, 2, 3");
        assert_eq!(in_words(&titles(5)), "1, 2, 3 and 2 more");
        assert_eq!(in_words(&[]), "");
    }

    #[test]
    fn the_config_gets_the_new_lines() {
        let config = "// A comment\nset g_password \"old\"\nset bsm_god \"0\"\nexec servermaker_custom.cfg\n";
        let news = ["set g_password \"\"".to_string(), "set bsm_vote_1 \"zm_zod|Shadows of Evil\"".into()];
        assert_eq!(
            renewed(config, &news),
            "// A comment\nset g_password \"\"\nset bsm_god \"0\"\nexec servermaker_custom.cfg\n\
             set bsm_vote_1 \"zm_zod|Shadows of Evil\"\n"
        );
    }

    #[test]
    fn the_own_config_has_the_last_word() {
        let own = "// set g_password \"no\"\r\nseta BSM_God \"1\" // always\r\n";
        assert!(is_in(own, "bsm_god"));
        assert!(!is_in(own, "g_password") && !is_in(own, "bsm") && !is_in(own, "always"));
    }

    #[test]
    fn everything_that_can_change_has_a_line() {
        let before = Settings::default();
        let found = content::Content::default();
        let mut now = before.clone();
        now.server_name = "Other".into();
        now.password = "secret".into();
        now.menu = !now.menu;
        now.god_all = true;
        now.ammo_all = true;
        now.start_points = 1000;
        now.start_perks = true;
        now.instakill_all = true;
        now.double_points = true;
        now.keep_perks = true;
        now.scoreboard = !now.scoreboard;
        now.rules.give_back = true;
        now.rules.weapon_set = "smg".into();
        now.rules.afk_minutes = 5;
        now.rules.welcome = "Hello there".into();
        now.rules.map_vote = true;
        let told = runs(&before, true, true).told(&now);
        assert_eq!(told, now.at_start());
        let (old, new) = (lines(&before, &found).unwrap(), lines(&told, &found).unwrap());
        let news: Vec<String> =
            new.iter().filter(|line| !old.contains(line)).filter_map(|l| dvar(l)).collect();
        for name in
            "live_steam_server_name live_steam_server_description g_password bsm_menu bsm_god bsm_ammo \
                     bsm_start_points bsm_start_perks bsm_instakill bsm_double_points bsm_keep_perks \
                     bsm_scoreboard bsm_give_back bsm_set bsm_afk_minutes bsm_welcome bsm_map_vote"
                .split_whitespace()
        {
            assert!(news.iter().any(|n| n == name), "{name} is missing in {news:?}");
        }
    }

    /// A server that reads the file, or does not.
    fn trial(name: &str, reads: bool) -> (Result<()>, String, bool) {
        let folder = std::env::temp_dir().join(format!("bsm-live-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let mut env = Env::new(Settings::default(), folder.clone(), Vec::new());
        env.server_dir = folder.clone();
        let zone = env.zone_dir();
        fs::create_dir_all(&zone).unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let console = Rcon::new(socket.local_addr().unwrap().port(), "pw");
        let server = std::thread::spawn(move || {
            let (mut read, mut buffer) = (String::new(), [0; 1024]);
            for _ in 0..3 {
                let Ok((length, from)) = socket.recv_from(&mut buffer) else { break };
                let text = String::from_utf8_lossy(&buffer[4..length]).to_string();
                let mark =
                    read.lines().find_map(|line| line.strip_prefix("set bsm_change ")).unwrap_or("\"\"");
                let mut answer = format!("\"bsm_change\" is: {mark} default: \"\"");
                if let Some((_, file)) = text.split_once(" exec ") {
                    if reads {
                        read = fs::read_to_string(zone.join(file)).unwrap();
                    }
                    answer = String::new();
                }
                let done = answer.contains("17");
                socket
                    .send_to(&[&[0xFF; 4], b"print ".as_slice(), answer.as_bytes()].concat(), from)
                    .unwrap();
                if done {
                    break;
                }
            }
            read
        });
        let told =
            tell(&env, &console, &["set g_password \"\"".into(), "set bsm_welcome \"Hello  there\"".into()]);
        let read = server.join().unwrap();
        let left = env.zone_dir().join(LIVE_CFG_NAME).exists();
        let _ = fs::remove_dir_all(&folder);
        (told, read, left)
    }

    #[test]
    fn the_server_reads_a_file_and_confirms_it() {
        let (told, read, left) = trial("reads", true);
        told.unwrap();
        assert!(read.starts_with("set g_password \"\"\nset bsm_welcome \"Hello  there\"\nset bsm_change \"1"));
        assert!(!left, "it may hold the password");

        let (told, _, left) = trial("deaf", false);
        assert!(told.unwrap_err().to_string().contains("has not confirmed"));
        assert!(!left);
    }
}

use crate::error::{io_ctx, Result};
use crate::hours::Clock;
use crate::{event, fsutil};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// The most maps in a rotation.
pub const MAX_ROTATION: usize = 30;

/// User choices. Folders are only stored when the user picked one by hand;
/// otherwise they are discovered again on every run, so the settings file
/// stays valid when Steam or the tool is moved.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Black Ops III folder chosen by the user (None = find it through Steam).
    pub game_dir: Option<PathBuf>,
    /// Server folder chosen by the user (None = `<data>\server\UnrankedServer`).
    pub server_dir: Option<PathBuf>,
    /// UDP port of the server. A game client on the same PC needs a different one.
    pub port: u16,
    pub map: String,
    pub server_name: String,
    /// Empty = anyone with the address can join.
    pub password: String,
    pub max_players: u8,
    /// Steam account name for the steamcmd fallback. The password is never stored.
    pub steam_user: String,
    /// Workshop id of the mod to load. Empty = no mod.
    pub mod_id: String,
    /// In-game mod menu (hold AIM and press MELEE).
    pub menu: bool,
    /// Only those in the next two lists may open it (see [`crate::trusted`]).
    /// Always so if one of them has somebody in it.
    pub menu_only: bool,
    /// Player names, separated by commas.
    pub menu_players: String,
    pub trusted: Vec<crate::trusted::Trusted>,
    /// God mode for every player.
    pub god_all: bool,
    /// Infinite ammo for every player.
    pub ammo_all: bool,
    /// Points every player has at least on first spawn. 0 = normal start.
    pub start_points: u32,
    /// Every player starts with all perks of the map.
    pub start_perks: bool,
    /// Every zombie dies in one hit, for the whole game.
    pub instakill_all: bool,
    /// Every player earns double points, for the whole game.
    pub double_points: bool,
    /// Players keep their perks when they go down.
    pub keep_perks: bool,
    /// Public address of a Playit (or other) UDP tunnel, `host:port`. Empty = none.
    pub playit_address: String,
    /// Hand out the tunnel address in invites instead of this PC's address.
    pub use_playit: bool,
    /// Saved combinations of map, mod and cheats, by name.
    pub presets: BTreeMap<String, Preset>,
    /// Maps played one after another. Empty = only `map`. When a game ends
    /// the server loads the next one and starts again at the top after the last.
    pub rotation: Vec<String>,
    /// The user has forwarded the port in the router. Often this PC cannot see
    /// that, and the router is not asked.
    pub port_forwarded: bool,
    /// Show the server in BOIII's server list while it is public.
    pub listed: bool,
    /// Write each finished game (round, kills, points per player) to the scoreboard.
    pub scoreboard: bool,
    /// Save the game to the slot "auto" at the start of every round.
    pub autosave: bool,
    /// Slot to continue from at the next server start (1, 2, 3 or auto). Empty = new game.
    /// Used once: the server start clears it.
    pub continue_save: String,
    /// Address of a Discord webhook that shows the server's state. Whoever
    /// knows it can write into that channel, so it is private like a password.
    pub discord_webhook: String,
    /// Also show how to join there: the address and the server password.
    pub discord_invite: bool,
    /// Calls the others there when somebody starts playing.
    pub discord_call: bool,
    /// Ask GitHub once a day whether there is a newer version of this program.
    pub look_for_updates: bool,
    /// Show a notification when somebody joins while no window is open.
    pub tell_joins: bool,
    /// The server gets the processor before other programs on this PC, such as
    /// the game that the host plays.
    pub server_first: bool,
    /// The server uses the game's own files where it can, instead of copies.
    /// For files that are there already, "Repair files" follows this.
    pub share_files: bool,
    /// Restart the server once a day, at `restart_hour`, when nobody plays.
    pub daily_restart: bool,
    /// Hour of the day on this PC's clock, 0 to 23.
    pub restart_hour: u8,
    /// A preset for each day, see [`crate::week`].
    pub week: crate::week::Week,
    /// Stop the server after this many minutes without players. 0 = never.
    pub stop_when_empty: u16,
    /// The server opens and closes by itself, see [`crate::hours`].
    pub opening_hours: bool,
    /// In minutes since midnight on this PC's clock. Closing is on the next
    /// day if it is not later than opening.
    pub opens_at: u16,
    pub closes_at: u16,
    /// One bit for each day of the week, Monday first.
    pub open_days: u8,
    /// Wake this PC from sleep for it.
    pub wake_pc: bool,
    /// At certain hours everybody gets something extra, see [`crate::event`].
    /// Of a running server: it is on now.
    pub event: bool,
    /// Like the opening hours.
    pub event_from: u16,
    pub event_until: u16,
    pub event_days: u8,
    pub event_points: bool,
    pub event_box: bool,
    pub event_perks: bool,
    /// Messages shown to the players in turn, one per line.
    pub announcements: String,
    /// Minutes between two of them. 0 = none.
    pub announce_minutes: u16,
    /// Weapon sets, mystery box and comforts for the players.
    pub rules: crate::rules::Rules,
    /// Script mods that are switched on, by the name of their folder (see
    /// [`crate::script_mods`]). All of them run together.
    pub script_mods: Vec<String>,
    /// A page for the host's phone in the home network, see [`crate::phone`].
    pub phone: bool,
    /// Where that page is. Each server on this PC has its own.
    pub phone_port: u16,
    /// The first steps on the Host page are not needed any more.
    pub guide_done: bool,
}

/// What a preset remembers: the game to host, not the server's identity
/// (name, password, port stay as they are).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Preset {
    pub map: String,
    pub mod_id: String,
    pub menu: bool,
    pub menu_only: bool,
    pub menu_players: String,
    pub god_all: bool,
    pub ammo_all: bool,
    pub start_points: u32,
    pub start_perks: bool,
    pub instakill_all: bool,
    pub double_points: bool,
    pub keep_perks: bool,
    pub rotation: Vec<String>,
    pub rules: crate::rules::Rules,
    pub script_mods: Vec<String>,
}

impl Settings {
    /// The maps the server plays, in order: the rotation, or just the chosen map.
    pub fn play_list(&self) -> Vec<String> {
        if self.rotation.is_empty() {
            vec![self.map.clone()]
        } else {
            self.rotation.clone()
        }
    }

    /// Makes `map` the map to host. A rotation always starts on its first map,
    /// so a rotation that starts on another one is dropped: picking a map
    /// means playing that map. Returns true if a rotation was dropped.
    pub fn choose_map(&mut self, map: &str) -> bool {
        let map = map.trim().to_lowercase();
        let dropped = self.rotation.first().is_some_and(|first| first.trim().to_lowercase() != map);
        if dropped {
            self.rotation.clear();
        }
        self.map = map;
        dropped
    }

    /// Only what a server reads when it starts. If this is not the same any
    /// more, a running server needs a restart to follow.
    pub fn at_start(&self) -> Settings {
        let clock = Clock::now();
        let mut s = event::as_played(self, clock);
        s.sanitize();
        let d = Settings::default();
        Settings {
            game_dir: None,
            server_dir: None,
            steam_user: d.steam_user,
            playit_address: d.playit_address,
            use_playit: d.use_playit,
            port_forwarded: d.port_forwarded,
            // The running server is told at once.
            listed: d.listed,
            menu_only: d.menu_only,
            menu_players: d.menu_players,
            trusted: d.trusted,
            presets: d.presets,
            continue_save: d.continue_save,
            discord_webhook: d.discord_webhook,
            discord_invite: d.discord_invite,
            discord_call: d.discord_call,
            look_for_updates: d.look_for_updates,
            tell_joins: d.tell_joins,
            server_first: d.server_first,
            share_files: d.share_files,
            daily_restart: d.daily_restart,
            restart_hour: d.restart_hour,
            week: d.week,
            stop_when_empty: d.stop_when_empty,
            opening_hours: d.opening_hours,
            opens_at: d.opens_at,
            closes_at: d.closes_at,
            open_days: d.open_days,
            wake_pc: d.wake_pc,
            event: event::is_on(self, clock),
            event_from: d.event_from,
            event_until: d.event_until,
            event_days: d.event_days,
            event_points: d.event_points,
            event_box: d.event_box,
            event_perks: d.event_perks,
            announcements: d.announcements,
            announce_minutes: d.announce_minutes,
            phone: d.phone,
            phone_port: d.phone_port,
            guide_done: d.guide_done,
            ..s
        }
    }

    /// The current game choices as a preset.
    pub fn to_preset(&self) -> Preset {
        Preset {
            map: self.map.clone(),
            mod_id: self.mod_id.clone(),
            menu: self.menu,
            menu_only: self.menu_only && self.trusted.is_empty(),
            menu_players: self.menu_players.clone(),
            god_all: self.god_all,
            ammo_all: self.ammo_all,
            start_points: self.start_points,
            start_perks: self.start_perks,
            instakill_all: self.instakill_all,
            double_points: self.double_points,
            keep_perks: self.keep_perks,
            rotation: self.rotation.clone(),
            rules: self.rules.clone(),
            script_mods: self.script_mods.clone(),
        }
    }

    pub fn apply_preset(&mut self, p: &Preset) {
        self.map = p.map.clone();
        self.mod_id = p.mod_id.clone();
        self.menu = p.menu;
        self.menu_only = p.menu_only;
        self.menu_players = p.menu_players.clone();
        self.god_all = p.god_all;
        self.ammo_all = p.ammo_all;
        self.start_points = p.start_points;
        self.start_perks = p.start_perks;
        self.instakill_all = p.instakill_all;
        self.double_points = p.double_points;
        self.keep_perks = p.keep_perks;
        self.rotation = p.rotation.clone();
        self.rules = p.rules.clone();
        self.script_mods = p.script_mods.clone();
        self.sanitize();
    }

    /// Saves the current game choices under `name`. Returns false for an empty name.
    pub fn save_preset(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || name.len() > 60 {
            return false;
        }
        let preset = self.to_preset();
        self.presets.insert(name.to_string(), preset);
        true
    }
}

/// `" Ali , BOB,, "` becomes `"ali,bob"`: the form the menu script compares names with.
pub fn normalize_players(list: &str) -> String {
    list.split(',').map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()).collect::<Vec<_>>().join(",")
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            game_dir: None,
            server_dir: None,
            port: 27017,
            map: "zm_zod".into(),
            server_name: "BOIII Zombies Server".into(),
            password: String::new(),
            max_players: 4,
            steam_user: String::new(),
            mod_id: String::new(),
            menu: false,
            menu_only: false,
            menu_players: String::new(),
            trusted: Vec::new(),
            god_all: false,
            ammo_all: false,
            start_points: 0,
            start_perks: false,
            instakill_all: false,
            double_points: false,
            keep_perks: false,
            playit_address: String::new(),
            use_playit: false,
            presets: BTreeMap::new(),
            rotation: Vec::new(),
            port_forwarded: false,
            listed: true,
            scoreboard: true,
            autosave: false,
            continue_save: String::new(),
            discord_webhook: String::new(),
            discord_invite: false,
            discord_call: false,
            look_for_updates: true,
            tell_joins: true,
            server_first: true,
            share_files: true,
            daily_restart: false,
            restart_hour: 5,
            week: Default::default(),
            stop_when_empty: 0,
            opening_hours: false,
            opens_at: 18 * 60,
            closes_at: 23 * 60,
            open_days: crate::hours::EVERY_DAY,
            wake_pc: true,
            event: false,
            event_from: 18 * 60,
            event_until: 0,
            event_days: 0b111_0000,
            event_points: true,
            event_box: false,
            event_perks: false,
            announcements: String::new(),
            announce_minutes: 0,
            rules: crate::rules::Rules::default(),
            script_mods: Vec::new(),
            phone: false,
            phone_port: crate::phone::PORT,
            guide_done: false,
        }
    }
}

/// See [`Settings::take_over`]. The game rules and the presets are compared
/// one by one.
fn merge(
    mine: &mut Map<String, Value>,
    saved: &Map<String, Value>,
    before: &Map<String, Value>,
    now: &Map<String, Value>,
) {
    for key in before.keys().chain(now.keys()).collect::<BTreeSet<_>>() {
        let (was, is) = (before.get(key), now.get(key));
        if was == is {
            continue;
        }
        if let (
            Some(Value::Object(mine)),
            Some(Value::Object(saved)),
            Some(Value::Object(was)),
            Some(Value::Object(is)),
        ) = (mine.get_mut(key), saved.get(key), was, is)
        {
            merge(mine, saved, was, is);
        } else if mine.get(key) == saved.get(key) {
            match is {
                Some(value) => drop(mine.insert(key.clone(), value.clone())),
                None => drop(mine.remove(key)),
            }
        }
    }
}

impl Settings {
    pub fn file(data_dir: &Path) -> PathBuf {
        data_dir.join("settings.json")
    }

    /// The settings as they were the last time that the file could be read.
    fn last_good(data_dir: &Path) -> PathBuf {
        data_dir.join("settings-last-good.json")
    }

    /// A missing file gives the defaults. A damaged one is kept as
    /// `settings.json.corrupt`, and the settings from before that are used: a
    /// server that is started again must not lose its password.
    pub fn load(data_dir: &Path) -> Settings {
        let (path, last_good) = (Self::file(data_dir), Self::last_good(data_dir));
        let mut settings: Settings = match fsutil::read(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => Settings::default(),
            Err(_) => fsutil::load_json(&last_good),
            Ok(text) => match fsutil::parse_json(&text) {
                Ok(settings) => {
                    if !fsutil::read(&last_good).is_ok_and(|before| before == text) {
                        let _ = fsutil::write_whole(&last_good, &String::from_utf8_lossy(&text));
                    }
                    settings
                }
                Err(_) => {
                    fsutil::keep_damaged(&path, &text);
                    fsutil::load_json(&last_good)
                }
            },
        };
        settings.sanitize();
        settings
    }

    /// What is wrong with the file, if it cannot be read.
    pub fn damage(data_dir: &Path) -> Option<String> {
        let why = match fsutil::read(&Self::file(data_dir)) {
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(e) => e.to_string(),
            Ok(text) => fsutil::parse_json::<Settings>(&text).err()?.to_string(),
        };
        Some(format!(
            "settings.json cannot be read ({why}). The settings from before that are used, and the next change \
             writes the file again. What is in it now is kept in settings.json.corrupt."
        ))
    }

    /// What is in the file now. None if there is none, or if it cannot be read,
    /// for example because somebody is just editing it.
    pub fn read(data_dir: &Path) -> Option<Settings> {
        let text = fsutil::read(&Self::file(data_dir)).ok()?;
        let mut settings: Settings = fsutil::parse_json(&text).ok()?;
        settings.sanitize();
        Some(settings)
    }

    /// Takes over what somebody else has written into the file: `bsm` in a
    /// terminal, a second window, or the server when it moves to another port.
    /// The file was `before` and is `now`. What was changed here since `saved`
    /// stays as it is.
    pub fn take_over(&mut self, saved: &Settings, before: &Settings, now: &Settings) {
        let as_map = |settings: &Settings| match serde_json::to_value(settings) {
            Ok(Value::Object(map)) => map,
            _ => Map::new(),
        };
        let mut mine = as_map(self);
        merge(&mut mine, &as_map(saved), &as_map(before), &as_map(now));
        if let Ok(merged) = serde_json::from_value(Value::Object(mine)) {
            *self = merged;
        }
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        io_ctx(fs::create_dir_all(data_dir), "create", data_dir)?;
        let before = Self::read(data_dir);
        let text = serde_json::to_string_pretty(self)?;
        fsutil::write_whole(&Self::file(data_dir), &text)?;
        // Only for "Undo": the settings are safe without it.
        if let Some(before) = before {
            let _ = crate::changes::note(data_dir, &before, self, crate::autopilot::now());
        }
        Ok(())
    }

    pub fn sanitize(&mut self) {
        if self.port < 1024 {
            self.port = 27017;
        }
        if self.phone_port < 1024 {
            self.phone_port = crate::phone::PORT;
        }
        if self.max_players == 0 || self.max_players > 8 {
            self.max_players = 4;
        }
        if self.map.trim().is_empty() {
            self.map = "zm_zod".into();
        }
        if self.server_name.trim().is_empty() {
            self.server_name = "BOIII Zombies Server".into();
        }
        self.restart_hour = self.restart_hour.min(23);
        for name in &mut self.week {
            if !self.presets.contains_key(name) {
                name.clear();
            }
        }
        self.stop_when_empty = self.stop_when_empty.min(24 * 60);
        self.opens_at %= crate::hours::MINUTES_OF_A_DAY;
        self.closes_at %= crate::hours::MINUTES_OF_A_DAY;
        self.open_days &= crate::hours::EVERY_DAY;
        self.event_from %= crate::hours::MINUTES_OF_A_DAY;
        self.event_until %= crate::hours::MINUTES_OF_A_DAY;
        self.event_days &= crate::hours::EVERY_DAY;
        self.announce_minutes = self.announce_minutes.min(24 * 60);
        // Anything else is dropped, so that nothing is ever sent elsewhere.
        self.discord_webhook = crate::discord::normalize(&self.discord_webhook).unwrap_or_default();
        self.rules.sanitize();
        self.script_mods.retain(|name| crate::script_mods::valid_name(name));
        self.script_mods.sort();
        self.script_mods.dedup();
        self.map = self.map.trim().to_lowercase();
        self.mod_id = self.mod_id.trim().to_string();
        self.menu_players = normalize_players(&self.menu_players);
        crate::trusted::clean(&mut self.trusted);
        self.menu_only = !self.menu_is_for_everybody();
        self.start_points = self.start_points.min(10_000_000);
        if !crate::saves::valid_slot(self.continue_save.trim()) {
            self.continue_save.clear();
        }
        self.rotation = self
            .rotation
            .iter()
            .map(|m| m.trim().to_lowercase())
            .filter(|m| !m.is_empty())
            .take(MAX_ROTATION)
            .collect();
        // With a rotation, the first map is the one the server starts on.
        if let Some(first) = self.rotation.first() {
            self.map = first.clone();
        }
        // A tunnel address that is not host:port is dropped rather than handed to friends.
        self.playit_address = crate::netcheck::normalize_tunnel(&self.playit_address).unwrap_or_default();
        if self.playit_address.is_empty() {
            self.use_playit = false;
        }
    }

    /// True if the menu script has anything to do.
    pub fn any_script_option(&self) -> bool {
        self.menu
            || self.god_all
            || self.ammo_all
            || self.start_perks
            || self.start_points > 0
            || self.instakill_all
            || self.double_points
            || self.keep_perks
            || self.reports_finished_games()
            || self.autosave
            || self.rules.give_back
            || !self.continue_save.is_empty()
    }

    /// True if the menu script must write each finished game into the server's
    /// log: for the scoreboard, to know whether an autosave belongs to a game
    /// that is over (see `server::restart_crashed`), or because the rotation has a Workshop map and
    /// this program changes the map itself when a game ends (see
    /// `server::tool_rotates`). Official map names are never Workshop maps.
    pub fn reports_finished_games(&self) -> bool {
        let workshop_rotation = self.rotation.len() > 1
            && self.rotation.iter().any(|m| !crate::content::OFFICIAL_MAPS.iter().any(|(name, _)| name == m));
        self.scoreboard || self.autosave || workshop_rotation
    }

    /// What brings players to one UDP port only, so that the server cannot
    /// simply use another one.
    pub fn leads_to_the_port(&self) -> Option<&'static str> {
        match self.tunnel_address() {
            Some(_) => Some("your tunnel"),
            None => self.port_forwarded.then_some("your router"),
        }
    }

    /// Address to hand to friends through the tunnel, if one is set and switched on.
    pub fn tunnel_address(&self) -> Option<&str> {
        (self.use_playit && !self.playit_address.is_empty()).then_some(self.playit_address.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        let s = Settings { port: 27030, map: "zm_factory".into(), ..Default::default() };
        s.save(dir.path()).unwrap();
        assert_eq!(Settings::load(dir.path()), s);
    }

    #[test]
    fn changes_from_elsewhere_are_taken_over_and_edits_stay() {
        let dir = tempfile::tempdir().unwrap();
        assert!(Settings::read(dir.path()).is_none());
        let mut before = Settings { password: "old".into(), ..Default::default() };
        before.presets.insert("Friday".into(), Preset::default());
        before.presets.insert("Hard".into(), Preset::default());
        before.save(dir.path()).unwrap();

        // Somebody types in the window, and `bsm` writes the file meanwhile.
        let mut window = Settings { server_name: "Half a na".into(), ..before.clone() };
        window.rules.counter = true;
        window.presets.insert("Mine".into(), Preset::default());
        let mut now = Settings { password: "new".into(), server_name: "Theirs".into(), ..before.clone() };
        now.rules.weapon_set = "smg".into();
        now.game_dir = Some("D:\\Games".into());
        now.presets.remove("Hard");
        now.presets.insert("Theirs".into(), Preset::default());
        now.save(dir.path()).unwrap();
        assert_eq!(Settings::read(dir.path()).as_ref(), Some(&now));

        let mut merged = window.clone();
        merged.take_over(&before, &before, &now);
        assert_eq!((merged.password.as_str(), merged.server_name.as_str()), ("new", "Half a na"));
        assert!(merged.rules.counter && merged.rules.weapon_set == "smg");
        assert_eq!(merged.game_dir, now.game_dir);
        assert_eq!(merged.presets.keys().collect::<Vec<_>>(), ["Friday", "Mine", "Theirs"]);

        // What was the same before is not touched, although the window has something else.
        let mut same = window.clone();
        same.take_over(&before, &before, &before);
        assert_eq!(same, window);
        // Without an edit it is simply the file.
        let mut idle = before.clone();
        idle.take_over(&before, &before, &now);
        assert_eq!(idle, now);

        // An editor that is not done with the file.
        fs::write(Settings::file(dir.path()), "{\"port\": 27").unwrap();
        assert!(Settings::read(dir.path()).is_none());
    }

    #[test]
    fn corrupt_file_falls_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(Settings::file(dir.path()), "{ not json").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        assert!(dir.path().join("settings.json.corrupt").exists());
    }

    #[test]
    fn a_damaged_file_does_not_cost_the_password() {
        let dir = tempfile::tempdir().unwrap();
        let (data, file) = (dir.path(), Settings::file(dir.path()));
        assert!(Settings::damage(data).is_none(), "there is none yet");
        let good = Settings { password: "zombies".into(), port: 27030, ..Default::default() };
        good.save(data).unwrap();
        assert_eq!(Settings::load(data), good);
        assert!(Settings::damage(data).is_none());

        // Edited by hand, and a comma is gone.
        let text = fs::read_to_string(&file).unwrap().replacen(',', "", 1);
        fs::write(&file, &text).unwrap();
        assert_eq!(Settings::load(data), good);
        let why = Settings::damage(data).unwrap();
        assert!(why.contains("line 3") && why.contains("settings.json.corrupt"), "{why}");
        assert_eq!(fs::read_to_string(data.join("settings.json.corrupt")).unwrap(), text);

        // The next save is good again, and is what counts from then on.
        let new = Settings { port: 27031, ..good };
        new.save(data).unwrap();
        assert_eq!(Settings::load(data), new);
        fs::write(&file, "").unwrap();
        assert_eq!(Settings::load(data), new);
        // Whoever deletes the file wants to begin anew.
        fs::remove_file(&file).unwrap();
        assert_eq!(Settings::load(data), Settings::default());
    }

    #[test]
    fn bad_values_are_repaired() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(Settings::file(dir.path()), r#"{"port": 80, "max_players": 99, "map": ""}"#).unwrap();
        let s = Settings::load(dir.path());
        assert_eq!((s.port, s.max_players, s.map.as_str()), (27017, 4, "zm_zod"));
    }

    #[test]
    fn presets_remember_the_game_but_not_the_server_identity() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings {
            map: "zm_town".into(),
            mod_id: "123".into(),
            menu: true,
            double_points: true,
            start_points: 5000,
            ..Default::default()
        };
        assert!(!s.save_preset("  "));
        assert!(s.save_preset(" Town with cheats "));

        s.apply_preset(&Preset { map: "ZM_ZOD ".into(), ..Preset::default() });
        s.server_name = "My server".into();
        s.port = 27030;
        assert_eq!(
            (s.map.as_str(), s.mod_id.as_str(), s.menu, s.double_points, s.start_points),
            ("zm_zod", "", false, false, 0)
        );

        s.save(dir.path()).unwrap();
        let mut loaded = Settings::load(dir.path());
        let preset = loaded.presets.get("Town with cheats").cloned().expect("preset survives save and load");
        loaded.apply_preset(&preset);
        assert_eq!(
            (
                loaded.map.as_str(),
                loaded.mod_id.as_str(),
                loaded.menu,
                loaded.double_points,
                loaded.start_points
            ),
            ("zm_town", "123", true, true, 5000)
        );
        assert_eq!(
            (loaded.server_name.as_str(), loaded.port),
            ("My server", 27030),
            "name and port are not part of a preset"
        );
        assert!(loaded.any_script_option());
    }

    #[test]
    fn choosing_a_map_wins_over_a_rotation_that_starts_elsewhere() {
        let rotation = vec!["zm_town".to_string(), "zm_zod".to_string()];
        let mut s = Settings { rotation: rotation.clone(), ..Default::default() };
        s.sanitize();
        assert!(!s.choose_map(" ZM_Town "), "the rotation's own first map keeps the rotation");
        assert_eq!((s.map.as_str(), &s.rotation), ("zm_town", &rotation));

        assert!(s.choose_map("zm_factory"));
        s.sanitize();
        assert_eq!(
            s.play_list(),
            vec!["zm_factory".to_string()],
            "the picked map is played, not the rotation"
        );

        assert!(!s.choose_map("zm_zod"), "no rotation, nothing dropped");
        assert_eq!(s.map, "zm_zod");
    }

    fn s_rotation_check() {
        let mut s =
            Settings { rotation: vec![" ZM_Town ".into(), "".into(), "zm_zod".into()], ..Default::default() };
        s.sanitize();
        assert_eq!(s.play_list(), vec!["zm_town".to_string(), "zm_zod".to_string()]);
        assert_eq!(s.map, "zm_town", "the server starts on the first map of the rotation");
    }

    #[test]
    fn tunnel_address_is_validated() {
        let mut s = Settings {
            playit_address: " Some-Name.joinmc.link:12345 ".into(),
            use_playit: true,
            ..Default::default()
        };
        s.sanitize();
        assert_eq!(s.tunnel_address(), Some("some-name.joinmc.link:12345"));
        s.use_playit = false;
        assert_eq!(s.tunnel_address(), None);
        s.use_playit = true;
        s.playit_address = "not an address".into();
        s.sanitize();
        assert_eq!((s.playit_address.as_str(), s.use_playit, s.tunnel_address()), ("", false, None));
    }

    #[test]
    fn old_settings_files_still_load_and_new_fields_are_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        // A file written before maps/mods/menu existed.
        fs::write(Settings::file(dir.path()), r#"{"port": 27030, "map": "zm_zod", "server_name": "Old"}"#)
            .unwrap();
        let s = Settings::load(dir.path());
        assert_eq!((s.port, s.menu, s.mod_id.as_str(), s.start_points), (27030, false, "", 0));
        assert!(s.scoreboard && s.any_script_option(), "the scoreboard is on by default");
        let mut off = s.clone();
        off.scoreboard = false;
        assert!(!off.any_script_option());
        let autosave = Settings { autosave: true, ..off.clone() };
        assert!(autosave.reports_finished_games(), "or a crash would end the game all the same");
        off.rotation = vec!["zm_zod".into(), "zm_factory".into()];
        assert!(!off.reports_finished_games(), "the game rotates official maps itself");
        off.rotation = vec!["zm_town".into()];
        assert!(!off.reports_finished_games(), "one map is no rotation");
        off.rotation = vec!["zm_zod".into(), "zm_town".into()];
        assert!(
            off.reports_finished_games() && off.any_script_option(),
            "a Workshop rotation needs the game-over report"
        );
        assert_eq!(s.play_list(), vec!["zm_zod".to_string()]);
        s_rotation_check();

        fs::write(Settings::file(dir.path()), r#"{"map": " ZM_Town ", "menu_players": " Ali , BOB,, ", "start_points": 4000000000, "menu": true}"#).unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(
            (s.map.as_str(), s.menu_players.as_str(), s.start_points),
            ("zm_town", "ali,bob", 10_000_000)
        );
        assert!(s.any_script_option());
    }
}

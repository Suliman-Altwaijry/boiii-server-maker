//! House rules of a server: weapon sets, the mystery box and comforts for the
//! players. All of it runs in a script on the server (`servermaker_rules.gsc`),
//! so players need no mod.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A choice of the script: its name there, the name on the screen, and what it does.
pub type Choice = (&'static str, &'static str, &'static str);

/// The weapons every player gets. They come from the map that is played.
pub const WEAPON_SETS: [Choice; 11] = [
    ("", "Normal", "Everybody starts with the pistol of the map."),
    ("mixed", "Lucky dip", "Two weapons by chance each time a player comes in."),
    ("ar", "Assault rifles", "Two assault rifles for everybody."),
    ("smg", "Submachine guns", "Two submachine guns for everybody."),
    ("lmg", "Machine guns", "Two light machine guns for everybody."),
    ("shotgun", "Shotguns", "Two shotguns for everybody."),
    ("sniper", "Sniper rifles", "Two sniper rifles for everybody."),
    ("pistol", "Pistols", "Two pistols for everybody."),
    ("launcher", "Launchers", "Rocket launchers, where the map has them."),
    ("roulette", "Roulette", "Everybody gets another weapon at the start of every round."),
    ("gungame", "Gun game", "The next weapon after every 15 kills, the same way for everybody."),
];

/// What comes out of the mystery box.
pub const BOX_CONTENTS: [Choice; 4] = [
    ("", "Normal", "What the map puts into it."),
    ("all", "Every gun", "Also the guns that are only sold on the walls."),
    ("set", "The weapon set", "Only weapons of the set chosen above."),
    ("wonder", "Wonder weapons", "Only the Ray Gun and its like."),
];

/// Every rule by its name in the settings file, for `bsm rules`.
pub const HELP: [(&str, &str); 18] = [
    ("weapon_set", "weapons every player gets"),
    ("set_upgraded", "the weapons of the set are Pack-a-Punched"),
    ("box_contents", "what comes out of the mystery box"),
    ("box_upgraded", "weapons from the box are Pack-a-Punched"),
    ("box_cheap", "the box costs 10 points"),
    ("box_stays", "the box never moves away"),
    ("no_perk_limit", "players can buy every perk"),
    ("start_round", "round a new game starts at"),
    ("counter", "show how many zombies are left"),
    ("join_at_once", "who joins a running game plays at once"),
    ("catch_up", "who joins later gets points for the rounds missed"),
    ("give_back", "who drops out and joins again gets back points, weapons and perks"),
    ("chat_commands", "chat commands for players (!help)"),
    ("map_vote", "players choose the next map together (!map)"),
    ("kick_vote", "players can vote somebody out (!kick NAME)"),
    ("fresh_game", "start over when everybody has left"),
    ("afk_minutes", "remove players who do nothing for that long (0 = never)"),
    ("welcome", "text for players who join"),
];

/// Longest welcome text; the game cuts longer ones off.
pub const WELCOME_LENGTH: usize = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Rules {
    /// One of [`WEAPON_SETS`].
    pub weapon_set: String,
    /// The weapons of the set are Pack-a-Punched.
    pub set_upgraded: bool,
    /// One of [`BOX_CONTENTS`].
    pub box_contents: String,
    /// Weapons from the box are Pack-a-Punched.
    pub box_upgraded: bool,
    /// The box costs 10 points instead of 950.
    pub box_cheap: bool,
    /// The box never moves to another place.
    pub box_stays: bool,
    /// Players can buy every perk instead of four.
    pub no_perk_limit: bool,
    /// Round a new game starts at. 0 and 1 = normal.
    pub start_round: u8,
    /// Show how many zombies are left in the round.
    pub counter: bool,
    /// Who joins a running game plays at once instead of from the next round.
    pub join_at_once: bool,
    /// Who joins later gets points for the rounds missed.
    pub catch_up: bool,
    /// Who drops out and joins again gets back what they had. The menu's script
    /// does it: it can do the same for saved games.
    pub give_back: bool,
    /// Chat commands for players: `!help`, `!round`, `!give`, `!stuck` and others.
    pub chat_commands: bool,
    /// Players vote for the next map in the chat: `!map`.
    pub map_vote: bool,
    /// Players can vote somebody out in the chat: `!kick`.
    pub kick_vote: bool,
    /// Start over in round 1 when everybody has left.
    pub fresh_game: bool,
    /// Remove players who do nothing for that many minutes. 0 = never.
    pub afk_minutes: u16,
    /// Text for players who join.
    pub welcome: String,
}

impl Rules {
    /// True if it is not the normal game.
    pub fn any(&self) -> bool {
        *self != Rules::default()
    }

    /// True if the rules script has anything to do.
    pub fn need_the_script(&self) -> bool {
        Rules { give_back: false, ..self.clone() }.any()
    }

    pub fn sanitize(&mut self) {
        let known = |choices: &[Choice], value: &str| choices.iter().any(|(id, ..)| *id == value);
        if !known(&WEAPON_SETS, &self.weapon_set) {
            self.weapon_set.clear();
        }
        if !known(&BOX_CONTENTS, &self.box_contents) {
            self.box_contents.clear();
        }
        if self.weapon_set.is_empty() {
            self.set_upgraded = false;
            // There is no set the box could be filled with.
            if self.box_contents == "set" {
                self.box_contents.clear();
            }
        }
        if self.start_round <= 1 {
            self.start_round = 0;
        }
        self.start_round = self.start_round.min(100);
        // Shorter would throw out people who read a message.
        if self.afk_minutes > 0 {
            self.afk_minutes = self.afk_minutes.clamp(2, 24 * 60);
        }
        // The text is written into the server config between quotes.
        self.welcome = self
            .welcome
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .filter(|c| !matches!(c, '"' | '\\' | ';'))
            .take(WELCOME_LENGTH)
            .collect::<String>()
            .trim()
            .to_string();
    }

    /// Every rule by its name with its value, in the order of [`HELP`].
    pub fn values(&self) -> Vec<(&'static str, String)> {
        let all = serde_json::to_value(self).unwrap_or_default();
        let text = |name: &str| match &all[name] {
            Value::Bool(on) => if *on { "on" } else { "off" }.to_string(),
            Value::String(text) => text.clone(),
            other => other.to_string(),
        };
        HELP.iter().map(|(name, _)| (*name, text(name))).collect()
    }

    /// Changes one rule by its name.
    pub fn set(&mut self, name: &str, value: &str) -> Result<()> {
        let mut all = serde_json::to_value(&*self)?;
        let Some(place) = all.get_mut(name) else {
            return Err(Error::Other(format!("There is no rule called \"{name}\". See: bsm rules")));
        };
        let value = value.trim();
        *place = match place {
            Value::Bool(_) => match on_or_off(value) {
                Some(on) => on.into(),
                None => return Err(Error::Other(format!("{name} is on or off."))),
            },
            Value::Number(_) => match value.parse::<u16>() {
                Ok(number) => number.into(),
                Err(_) => return Err(Error::Other(format!("{name} needs a number."))),
            },
            _ => value.into(),
        };
        for (key, choices) in [("weapon_set", &WEAPON_SETS[..]), ("box_contents", &BOX_CONTENTS[..])] {
            if name != key {
                continue;
            }
            let normal = value.is_empty() || matches!(value, "none" | "normal");
            let choice = if normal { "" } else { value };
            if !choices.iter().any(|(id, ..)| *id == choice) {
                let known: Vec<&str> = choices.iter().skip(1).map(|(id, ..)| *id).collect();
                return Err(Error::Other(format!("{name} is normal or one of: {}", known.join(", "))));
            }
            all[name] = choice.into();
        }
        *self = serde_json::from_value(all)
            .map_err(|_| Error::Other(format!("{value} is too much for {name}.")))?;
        self.sanitize();
        Ok(())
    }

    /// The lines for the server config.
    pub fn config_lines(&self) -> Result<String> {
        let on = |b: bool| if b { "1".to_string() } else { "0".to_string() };
        let values = [
            ("bsm_set", self.weapon_set.clone()),
            ("bsm_set_upgraded", on(self.set_upgraded)),
            ("bsm_box", self.box_contents.clone()),
            ("bsm_box_upgraded", on(self.box_upgraded)),
            ("bsm_box_cheap", on(self.box_cheap)),
            ("bsm_box_stays", on(self.box_stays)),
            ("bsm_no_perk_limit", on(self.no_perk_limit)),
            ("bsm_start_round", self.start_round.to_string()),
            ("bsm_counter", on(self.counter)),
            ("bsm_join_at_once", on(self.join_at_once)),
            ("bsm_catch_up", on(self.catch_up)),
            ("bsm_chat", on(self.chat_commands)),
            ("bsm_map_vote", on(self.map_vote)),
            ("bsm_kick_vote", on(self.kick_vote)),
            ("bsm_fresh_game", on(self.fresh_game)),
            ("bsm_afk_minutes", self.afk_minutes.to_string()),
            ("bsm_welcome", self.welcome.clone()),
        ];
        let mut lines = String::new();
        for (dvar, value) in values {
            let value = crate::server::cfg_quote(&value, "The welcome text")?;
            lines.push_str(&format!("set {dvar} {value}\n"));
        }
        Ok(lines)
    }

    /// What is switched on, in a few words each.
    pub fn summary(&self) -> Vec<String> {
        let name = |choices: &[Choice], value: &str| {
            choices.iter().find(|(id, ..)| *id == value).map(|(_, name, _)| name.to_lowercase())
        };
        let mut out = Vec::new();
        if !self.weapon_set.is_empty() {
            let upgraded = if self.set_upgraded { ", Pack-a-Punched" } else { "" };
            out.push(format!(
                "weapon set: {}{upgraded}",
                name(&WEAPON_SETS, &self.weapon_set).unwrap_or_default()
            ));
        }
        if !self.box_contents.is_empty() {
            out.push(format!("mystery box: {}", name(&BOX_CONTENTS, &self.box_contents).unwrap_or_default()));
        }
        for (on, text) in [
            (self.box_upgraded, "Pack-a-Punched box"),
            (self.box_cheap, "box for 10 points"),
            (self.box_stays, "box stays in place"),
            (self.no_perk_limit, "no perk limit"),
            (self.counter, "zombie counter"),
            (self.join_at_once, "join at once"),
            (self.catch_up, "points for late joiners"),
            (self.give_back, "things back after dropping out"),
            (self.chat_commands, "chat commands"),
            (self.map_vote, "players vote for the map"),
            (self.kick_vote, "players can vote somebody out"),
            (self.fresh_game, "new game when empty"),
            (!self.welcome.is_empty(), "welcome text"),
        ] {
            if on {
                out.push(text.to_string());
            }
        }
        if self.start_round > 1 {
            out.push(format!("start in round {}", self.start_round));
        }
        if self.afk_minutes > 0 {
            out.push(format!("away players removed after {} min", self.afk_minutes));
        }
        out
    }
}

/// What somebody means who types `on`, `no` or `1`.
pub fn on_or_off(value: &str) -> Option<bool> {
    match value.to_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCRIPT: &str = crate::server::RULES_SCRIPT;

    #[test]
    fn nothing_is_on_at_first() {
        let mut rules = Rules::default();
        assert!(!rules.any() && rules.summary().is_empty());
        rules.sanitize();
        assert!(!rules.any());
        rules.give_back = true;
        assert!(rules.any() && !rules.need_the_script(), "that is in the menu's script");
        rules = Rules { counter: true, ..Rules::default() };
        assert!(rules.any() && rules.need_the_script());
        assert_eq!(rules.summary(), ["zombie counter"]);
    }

    #[test]
    fn odd_values_are_repaired() {
        let mut rules = Rules {
            weapon_set: "bazooka".into(),
            set_upgraded: true,
            box_contents: "set".into(),
            start_round: 1,
            afk_minutes: 1,
            welcome: " Hi \"you\"; quit\nnow\\ ".into(),
            ..Rules::default()
        };
        rules.sanitize();
        let expected = Rules { afk_minutes: 2, welcome: "Hi you quit now".into(), ..Rules::default() };
        assert_eq!(rules, expected);

        let mut long = Rules { welcome: "x".repeat(500), start_round: 255, ..Rules::default() };
        long.sanitize();
        assert_eq!((long.welcome.len(), long.start_round), (WELCOME_LENGTH, 100));
    }

    /// Every option is written, read by the script, and explained at its top.
    #[test]
    fn the_script_reads_every_line() {
        let lines = Rules { welcome: "Hello".into(), ..Rules::default() }.config_lines().unwrap();
        assert!(lines.contains("set bsm_welcome \"Hello\"\n"));
        let mut count = 0;
        for line in lines.lines() {
            let dvar = line.split_whitespace().nth(1).unwrap();
            assert!(SCRIPT.contains(&format!("(\"{dvar}\")")), "the script does not read {dvar}");
            assert!(SCRIPT.contains(&format!("//   {dvar} ")), "{dvar} is not explained");
            count += 1;
        }
        assert_eq!(count, 17);
        // Somebody could edit the settings file by hand.
        let bad = Rules { welcome: "x\" ; quit".into(), ..Rules::default() };
        assert!(bad.config_lines().is_err());
    }

    #[test]
    fn rules_by_name() {
        let mut rules = Rules::default();
        assert_eq!(rules.values().len(), serde_json::to_value(&rules).unwrap().as_object().unwrap().len());
        rules.set("counter", "on").unwrap();
        rules.set("start_round", "10").unwrap();
        rules.set("weapon_set", "sniper").unwrap();
        rules.set("welcome", " Hi there ").unwrap();
        let expected = Rules {
            counter: true,
            start_round: 10,
            weapon_set: "sniper".into(),
            welcome: "Hi there".into(),
            ..Rules::default()
        };
        assert_eq!(rules, expected);
        assert!(rules.values().contains(&("counter", "on".into())));
        rules.set("weapon_set", "normal").unwrap();
        assert!(rules.weapon_set.is_empty());
        for (name, value) in [
            ("nothing", "1"),
            ("counter", "maybe"),
            ("start_round", "x"),
            ("start_round", "900"),
            ("weapon_set", "bow"),
        ] {
            assert!(rules.set(name, value).is_err(), "{name}={value}");
        }
    }

    #[test]
    fn the_script_knows_every_choice() {
        for (id, ..) in
            WEAPON_SETS.iter().chain(&BOX_CONTENTS).filter(|(id, ..)| !matches!(*id, "" | "mixed"))
        {
            assert!(SCRIPT.contains(&format!("\"{id}\"")), "the script does not know {id}");
        }
    }
}

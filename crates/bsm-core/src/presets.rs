//! A preset as one line of text, for another server, another PC or a friend:
//! `bsm-preset.212.q83vEjRW...`. The number says how many letters follow, so a
//! code is found inside a longer message, and one that was cut off is noticed.
//!
//! Nothing in it tells whose it is: no server name, password, welcome text or
//! player. And as it can come from anybody, it cannot decide who may open the
//! mod menu, and everything in it is checked like settings edited by hand.

use crate::content::{self, Content, Kind};
use crate::error::{Error, Result};
use crate::script_mods::ScriptMod;
use crate::server;
use crate::settings::{Preset, Settings};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Every code begins with it. Neither a terminal nor a chat changes any of the
/// letters that a code has.
pub const START: &str = "bsm-preset.";
/// Longer than any code this program makes.
const MOST_LETTERS: usize = 12_000;
/// Longest name of a preset, in bytes.
const NAME_LENGTH: usize = 60;
const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Bytes in front that show whether the rest is as it was.
const CHECK: usize = 3;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shared {
    pub name: String,
    pub preset: Preset,
    /// Where to get the maps that do not come with the game: name and Workshop id.
    pub workshop: BTreeMap<String, String>,
}

/// The code for a preset. `found` tells where its maps come from.
pub fn code(name: &str, preset: &Preset, found: &Content) -> String {
    let maps = std::iter::once(&preset.map).chain(&preset.rotation);
    let from_workshop = maps.filter_map(|map| found.map(map)).filter(|map| map.kind == Kind::WorkshopMap);
    let shared = Shared {
        name: name.to_string(),
        preset: without_people(preset.clone()),
        workshop: from_workshop.map(|map| (map.name.to_lowercase(), map.id.clone())).collect(),
    };
    // Only what is not as usual, or the line would be ten times as long.
    let text = match (serde_json::to_value(&shared), serde_json::to_value(Shared::default())) {
        (Ok(all), Ok(usual)) => differences(all, &usual).to_string(),
        _ => String::new(),
    };
    let mut bytes = Sha256::digest(&text)[..CHECK].to_vec();
    bytes.extend(text.into_bytes());
    let letters = to_letters(&bytes);
    format!("{START}{}.{letters}", letters.len())
}

/// True if there is a code in the text, whole or not.
pub fn is_in(text: &str) -> bool {
    text.contains(START)
}

/// Finds the code in a text, for example in a whole message with one.
pub fn read(text: &str) -> Result<Shared> {
    let cut_off = || Error::other("The end of this code is missing. Copy the whole line again.");
    let (_, rest) = text
        .split_once(START)
        .ok_or_else(|| Error::Other(format!("There is no preset code here. It begins with {START}")))?;
    let (count, rest) = rest.split_once('.').ok_or_else(cut_off)?;
    let count = count.trim().parse().ok().filter(|count| *count <= MOST_LETTERS).ok_or_else(changed)?;
    // Some programs break a long line.
    let letters: Vec<u8> = rest
        .chars()
        .filter(|c| !c.is_whitespace())
        .map_while(|c| u8::try_from(c).ok().filter(|c| LETTERS.contains(c)))
        .take(count)
        .collect();
    if letters.len() < count {
        return Err(cut_off());
    }
    let bytes = from_letters(&letters);
    let (check, text) = bytes.split_at_checked(CHECK).ok_or_else(changed)?;
    if &Sha256::digest(text)[..CHECK] != check {
        return Err(changed());
    }
    serde_json::from_slice::<Shared>(text)
        .map_err(|_| {
            Error::other("This code is from another version of this program. Update both to the newest.")
        })
        .and_then(Shared::checked)
}

fn changed() -> Error {
    Error::other("Something in this code changed on its way. Copy the whole line again.")
}

fn without_people(mut preset: Preset) -> Preset {
    preset.menu_only = false;
    preset.menu_players.clear();
    preset.rules.welcome.clear();
    preset
}

impl Shared {
    /// It can come from anybody.
    fn checked(self) -> Result<Shared> {
        let mut preset = without_people(self.preset);
        let map = preset.map.trim().to_lowercase();
        if !server::valid_map(&map) {
            return Err(Error::Other(format!("The map in this code, \"{}\", cannot be right.", plain(&map))));
        }
        preset.rotation.retain(|map| server::valid_map(&map.trim().to_lowercase()));
        if !is_id(&preset.mod_id) {
            preset.mod_id.clear();
        }
        preset.script_mods.truncate(50);
        let mut settings = Settings::default();
        settings.apply_preset(&preset);
        let name = plain(&self.name);
        let workshop = self.workshop.into_iter().filter(|(map, id)| server::valid_map(map) && is_id(id));
        Ok(Shared {
            name: if name.is_empty() { "Preset".into() } else { name },
            preset: settings.to_preset(),
            workshop: workshop.collect(),
        })
    }

    /// Adds it to the presets and returns the name it has there. Who may open
    /// the menu and how players are welcomed stays as it is on this server.
    pub fn add_to(&self, settings: &mut Settings) -> String {
        let mut preset = self.preset.clone();
        let own = settings.to_preset();
        preset.menu_only = own.menu_only;
        preset.menu_players = own.menu_players;
        preset.rules.welcome = own.rules.welcome;
        let names = std::iter::once(self.name.clone()).chain((2..).map(|n| {
            let end = format!(" {n}");
            format!("{}{end}", shortened(&self.name, NAME_LENGTH - end.len()).trim_end())
        }));
        let same = |there: &Preset| without_people(there.clone()) == self.preset;
        let fits = |name: &String| settings.presets.get(name).is_none_or(same);
        let name = names.into_iter().find(fits).unwrap_or_default();
        settings.presets.entry(name.clone()).or_insert(preset);
        name
    }

    /// What this PC does not have, with the way to get it, a sentence each.
    pub fn missing(&self, found: &Content, mods: &[ScriptMod]) -> Vec<String> {
        let page = |id: &str| format!("https://steamcommunity.com/sharedfiles/filedetails/?id={id}");
        let mut out = Vec::new();
        let mut maps: Vec<&String> = std::iter::once(&self.preset.map).chain(&self.preset.rotation).collect();
        maps.sort();
        maps.dedup();
        for map in maps.into_iter().filter(|map| found.map(map).is_none()) {
            out.push(match (self.workshop.get(map), content::official_title(map)) {
                (_, Some(title)) => format!("The map {title}: it is an add-on (DLC) of the game."),
                (Some(id), _) => format!("The map {map}: {}", page(id)),
                _ => format!("The map {map}: look for it in the Steam Workshop."),
            });
        }
        let id = &self.preset.mod_id;
        if !id.is_empty() && found.mod_by_id(id).is_none() {
            out.push(format!("The mod {id}: {}", page(id)));
        }
        for name in &self.preset.script_mods {
            if !mods.iter().any(|m| m.name.eq_ignore_ascii_case(name)) {
                out.push(format!("The script mod \"{name}\": ask for the file where the code comes from."));
            }
        }
        out
    }
}

/// What is in a preset, in a few words each, as it would be on this server.
pub fn in_words(preset: &Preset, settings: &Settings) -> Vec<String> {
    let mut with_it = Settings { max_players: 4, ..settings.clone() };
    with_it.apply_preset(preset);
    let mut words = Vec::new();
    if with_it.rotation.len() > 1 {
        words.push(format!("{} maps in turn", with_it.rotation.len()));
    }
    if !with_it.mod_id.is_empty() {
        words.push("a Workshop mod".into());
    }
    words.extend(server::options_in_words(&with_it));
    words
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit())
}

fn plain(text: &str) -> String {
    shortened(content::clean_title(text).trim(), NAME_LENGTH).trim().to_string()
}

fn shortened(text: &str, bytes: usize) -> &str {
    let end = (0..=bytes.min(text.len())).rev().find(|end| text.is_char_boundary(*end));
    &text[..end.unwrap_or(0)]
}

/// `all` without everything that is the same in `usual`.
fn differences(all: Value, usual: &Value) -> Value {
    let Value::Object(all) = all else { return all };
    let differs = all.into_iter().filter(|(name, value)| usual.get(name) != Some(value));
    differs.map(|(name, value)| (name.clone(), differences(value, &usual[&name]))).collect()
}

/// Base64 without the filling at its end.
fn to_letters(bytes: &[u8]) -> String {
    let mut out = String::new();
    for three in bytes.chunks(3) {
        let bits = three.iter().chain(&[0, 0]).take(3).fold(0u32, |bits, byte| bits << 8 | u32::from(*byte));
        for place in 0..=three.len() {
            out.push(char::from(LETTERS[(bits >> (18 - 6 * place) & 63) as usize]));
        }
    }
    out
}

fn from_letters(letters: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let value = |letter: &u8| LETTERS.iter().position(|l| l == letter).unwrap_or(0) as u32;
    for four in letters.chunks(4) {
        let bits = four.iter().chain(b"AAA").take(4).fold(0u32, |bits, letter| bits << 6 | value(letter));
        out.extend(&bits.to_be_bytes()[1..four.len()]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Item;
    use crate::rules::Rules;

    fn found() -> Content {
        let map = |kind, name: &str, id: &str| Item {
            kind,
            id: id.into(),
            name: name.into(),
            title: name.into(),
            path: Default::default(),
        };
        Content {
            maps: vec![map(Kind::OfficialMap, "zm_zod", ""), map(Kind::WorkshopMap, "zm_town", "1624257987")],
            mods: Vec::new(),
        }
    }

    fn preset() -> Preset {
        Preset {
            map: "zm_town".into(),
            rotation: vec!["zm_town".into(), "zm_zod".into()],
            menu: true,
            menu_only: true,
            menu_players: "nova".into(),
            double_points: true,
            rules: Rules {
                weapon_set: "gungame".into(),
                welcome: "At Nova's".into(),
                counter: true,
                ..Rules::default()
            },
            script_mods: vec!["Better box".into()],
            ..Preset::default()
        }
    }

    /// A code that says what `json` says.
    fn made_by_hand(json: &str) -> String {
        let bytes = [&Sha256::digest(json)[..CHECK], json.as_bytes()].concat();
        let letters = to_letters(&bytes);
        format!("{START}{}.{letters}", letters.len())
    }

    #[test]
    fn letters_and_bytes() {
        for (bytes, letters) in [("", ""), ("M", "TQ"), ("Ma", "TWE"), ("Man", "TWFu"), ("Many", "TWFueQ")] {
            assert_eq!(to_letters(bytes.as_bytes()), letters);
            assert_eq!(from_letters(letters.as_bytes()), bytes.as_bytes());
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(from_letters(to_letters(&all).as_bytes()), all);
    }

    #[test]
    fn a_code_brings_the_game_and_nobody_with_it() {
        let code = code("Gun game", &preset(), &found());
        assert!(code.len() < 400, "{} letters: {code}", code.len());
        assert!(!code.contains(|c: char| !c.is_ascii_alphanumeric() && !"-.+/".contains(c)), "{code}");
        let shared = read(&code).unwrap();
        let mut expected = without_people(preset());
        expected.map = "zm_town".into();
        assert_eq!((shared.name.as_str(), &shared.preset), ("Gun game", &expected));
        assert_eq!(shared.workshop["zm_town"], "1624257987");
        // In the middle of a message, and with a line that was broken.
        let (a, b) = code.split_at(code.len() / 2);
        assert_eq!(read(&format!("Try this: {a}\r\n {b} have fun")).unwrap(), shared);
        assert_eq!(read(&format!("`{code}`")).unwrap(), shared);
    }

    #[test]
    fn a_damaged_code_is_not_taken() {
        let whole = code("Gun game", &preset(), &found());
        let error = |text: &str| read(text).unwrap_err().to_string();
        assert!(error("zm_zod").contains("begins with bsm-preset."));
        for end in [START.len(), START.len() + 2, whole.len() - 1] {
            assert!(error(&whole[..end]).contains("is missing"), "{end}");
        }
        let swapped = whole.replacen(&whole[60..61], if &whole[60..61] == "A" { "B" } else { "A" }, 1);
        assert!(swapped != whole && read(&swapped).is_err());
        assert!(error("bsm-preset.99999999999999999999.AAAA").contains("changed on its way"));
        assert!(error("bsm-preset.0.").contains("changed on its way"));
        assert!(error(&made_by_hand("{\"preset\":7}")).contains("another version"));
    }

    /// Somebody could make a code by hand.
    #[test]
    fn a_code_cannot_ask_for_everything() {
        let shared = read(&made_by_hand(
            r#"{"name":" ^1Fun\n\"x\" ","preset":{"map":"ZM_ZOD","mod_id":"..\\..","menu":true,
                "menu_players":"mallory","start_points":4000000000,"rotation":["zm_zod","a\";quit","zm_moon"],
                "script_mods":["..\\evil","ok"],"rules":{"weapon_set":"bazooka","welcome":"x","afk_minutes":1}},
                "workshop":{"zm_town":"1&x=2","zm_moon":"12"},"new_in_a_later_version":1}"#,
        ))
        .unwrap();
        let p = &shared.preset;
        assert_eq!(shared.name, "Fun\"x\"");
        assert_eq!((p.map.as_str(), p.mod_id.as_str(), p.menu_players.as_str()), ("zm_zod", "", ""));
        assert_eq!(
            (p.rotation.join(" ").as_str(), p.script_mods.join(" ").as_str()),
            ("zm_zod zm_moon", "ok")
        );
        assert_eq!((p.start_points, p.rules.afk_minutes), (10_000_000, 2));
        assert!(p.rules.weapon_set.is_empty() && p.rules.welcome.is_empty());
        assert_eq!(shared.workshop.into_iter().collect::<Vec<_>>(), [("zm_moon".into(), "12".into())]);
        assert!(read(&made_by_hand(r#"{"preset":{"map":"zm_zod\" ; quit"}}"#)).is_err());
        assert!(read(&made_by_hand("{}")).is_err(), "no map");
    }

    #[test]
    fn it_joins_the_presets_that_are_there() {
        let shared = read(&code("Gun game", &preset(), &found())).unwrap();
        let mut s = Settings { menu_players: "moth".into(), ..Settings::default() };
        s.rules.welcome = "Hello".into();
        s.sanitize();
        assert_eq!(shared.add_to(&mut s), "Gun game");
        assert_eq!(shared.add_to(&mut s), "Gun game", "it is there already");
        let added = s.presets["Gun game"].clone();
        assert_eq!((added.menu_players.as_str(), added.rules.welcome.as_str()), ("moth", "Hello"));
        s.presets.get_mut("Gun game").unwrap().rules.welcome = "Only this is not the same".into();
        assert_eq!((shared.add_to(&mut s).as_str(), s.presets.len()), ("Gun game", 1));
        s.presets.get_mut("Gun game").unwrap().god_all = true;
        assert_eq!(shared.add_to(&mut s), "Gun game 2");
        assert!(s.presets["Gun game"].god_all && s.presets.len() == 2);
        // Used, it is the same as when it was saved here.
        s.apply_preset(&added);
        assert_eq!(s.to_preset(), added);
        let words = in_words(&Preset { mod_id: "77".into(), ..added }, &s).join(", ");
        assert!(words.starts_with("2 maps in turn, a Workshop mod, menu for "), "{words}");
        assert!(words.contains(", double points, "), "{words}");

        let long = Shared { name: "ä".repeat(30), ..shared };
        s.presets.insert(long.name.clone(), Preset::default());
        assert_eq!(long.add_to(&mut s), format!("{} 2", "ä".repeat(29)));
    }

    #[test]
    fn says_what_this_pc_does_not_have() {
        let mut shared = read(&code("Gun game", &preset(), &found())).unwrap();
        assert_eq!(shared.missing(&found(), &[]).len(), 1, "only the script mod");
        shared.preset.mod_id = "77".into();
        shared.preset.rotation.push("zm_tomb".into());
        shared.preset.rotation.push("zm_odd".into());
        let missing = shared.missing(&Content::default(), &[]).join("\n");
        for part in [
            "zm_town: https://steamcommunity.com/sharedfiles/filedetails/?id=1624257987",
            "The mod 77: https://",
            "Origins: it is an add-on",
            "zm_odd: look for it",
            "\"Better box\"",
        ] {
            assert!(missing.contains(part), "{part} is not in: {missing}");
        }
    }
}

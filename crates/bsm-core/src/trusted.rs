//! Who may open the mod menu in the game: everybody, or only chosen people.
//!
//! A name is whatever somebody types into their game, so anybody can have the
//! one of the host. The id of a player is different: BOIII checks it against a
//! signature when they join. So people are best chosen from those who are or
//! were here. A running server is told at once.

use crate::autopilot;
use crate::error::{Error, Result};
use crate::rcon::Player;
use crate::script_errors::strip_colours;
use crate::server::{self, cfg_quote, Env};
use crate::settings::{normalize_players, Settings};
use crate::visits::Visit;
use serde::{Deserialize, Serialize};

/// So many people can be chosen.
pub const MOST: usize = 32;
const LONGEST_NAME: usize = 40;

/// Somebody who may open the mod menu, whatever they call themselves.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trusted {
    pub id: String,
    /// How they were called when they were chosen. Only to be read.
    pub name: String,
}

impl Trusted {
    /// None for a bot: all of them have the same id.
    pub fn new(id: &str, name: &str) -> Option<Trusted> {
        let id = id.trim().trim_start_matches('0').to_lowercase();
        number(&id)?;
        let name = strip_colours(name.trim());
        let name: String = name.chars().filter(|c| !c.is_control()).take(LONGEST_NAME).collect();
        Some(Trusted { id, name })
    }

    /// The name, or the id of somebody without one.
    pub fn shown(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }

    /// Every way in which the game may write the id: nothing says in which one
    /// its scripts get it.
    pub(crate) fn forms(&self) -> String {
        let Some(id) = number(&self.id) else { return String::new() };
        let mut forms =
            vec![format!("{id:x}"), format!("{id:016x}"), id.to_string(), (id as i64).to_string()];
        forms.dedup();
        forms.join("|")
    }
}

/// The number that an id is.
fn number(id: &str) -> Option<u64> {
    let hex = !id.is_empty() && id.len() <= 16 && id.bytes().all(|b| b.is_ascii_hexdigit());
    u64::from_str_radix(id, 16).ok().filter(|number| hex && *number != 0)
}

/// Whether two ids are of the same player, also if only one has zeros in front.
pub fn is_same(id: &str, other: &str) -> bool {
    id == other || number(id).is_some_and(|id| number(other) == Some(id))
}

/// Drops what is no id, and whoever is there twice.
pub(crate) fn clean(list: &mut Vec<Trusted>) {
    let mut clean: Vec<Trusted> = Vec::new();
    for one in list.iter().filter_map(|one| Trusted::new(&one.id, &one.name)) {
        if clean.len() < MOST && !clean.iter().any(|other| other.id == one.id) {
            clean.push(one);
        }
    }
    *list = clean;
}

impl Settings {
    /// Whoever is on the server may open the mod menu.
    pub fn menu_is_for_everybody(&self) -> bool {
        !self.menu_only && self.trusted.is_empty() && normalize_players(&self.menu_players).is_empty()
    }

    /// Forgets who was chosen.
    pub fn open_menu_for_everybody(&mut self) {
        self.menu_only = false;
        self.menu_players.clear();
        self.trusted.clear();
    }

    pub fn is_trusted(&self, id: &str) -> bool {
        self.trusted.iter().any(|one| number(&one.id) == number(id))
    }

    /// Lets somebody open the mod menu, and only those who were chosen. Their
    /// name comes off the list of names: there, others can use it too.
    pub fn trust(&mut self, one: Trusted) {
        self.menu_only = true;
        let name = one.name.to_lowercase();
        let names = normalize_players(&self.menu_players);
        self.menu_players = names.split(',').filter(|other| *other != name).collect::<Vec<_>>().join(",");
        self.trusted.retain(|other| other.id != one.id);
        self.trusted.push(one);
    }

    /// Where only names can be typed: without any, the menu is for everybody,
    /// unless people were chosen in the window.
    pub fn name_menu_players(&mut self, names: &str) {
        let had_some = !normalize_players(&self.menu_players).is_empty();
        self.menu_players = names.to_string();
        if had_some && normalize_players(names).is_empty() && self.trusted.is_empty() {
            self.menu_only = false;
        }
    }

    /// The others keep it; with nobody left it is open to nobody.
    pub fn distrust(&mut self, id: &str) {
        self.menu_only = true;
        self.trusted.retain(|one| number(&one.id) != number(id));
    }
}

/// `everybody`, `nobody`, or the names.
pub fn who(s: &Settings) -> String {
    if s.menu_is_for_everybody() {
        return "everybody".into();
    }
    let names = normalize_players(&s.menu_players);
    let names = names.split(',').filter(|name| !name.is_empty());
    let all: Vec<&str> = s.trusted.iter().map(Trusted::shown).chain(names).collect();
    if all.is_empty() {
        "nobody".into()
    } else {
        all.join(", ")
    }
}

/// People to choose from: those who are here, and then those who were here,
/// the last one first. `visits` begins with the newest.
pub fn known<'a>(here: &[Player], visits: impl Iterator<Item = &'a Visit>) -> Vec<Trusted> {
    let mut all = Vec::new();
    let here = here.iter().map(|player| (&player.id, &player.name));
    for (id, name) in here.chain(visits.map(|visit| (&visit.id, &visit.name))) {
        if let Some(one) = Trusted::new(id, name).filter(|one| !one.name.is_empty()) {
            if !all.iter().any(|other: &Trusted| other.id == one.id) {
                all.push(one);
            }
        }
    }
    all
}

/// The name, with the end of the id if somebody else in `all` has the same.
pub fn label(one: &Trusted, all: &[Trusted]) -> String {
    let same = |other: &Trusted| other.id != one.id && other.name.eq_ignore_ascii_case(&one.name);
    if one.name.is_empty() || !all.iter().any(same) {
        return one.shown().to_string();
    }
    format!("{} (id ...{})", one.name, &one.id[one.id.len().saturating_sub(6)..])
}

/// Who is meant by a name or an id. `known`: see [`known`].
pub fn find(known: &[Trusted], text: &str) -> Result<Trusted> {
    let text = text.trim();
    let by_id = Trusted::new(text, "");
    if let Some(one) = by_id.as_ref().and_then(|id| known.iter().find(|one| one.id == id.id)) {
        return Ok(one.clone());
    }
    let mut same: Vec<&Trusted> = known.iter().filter(|one| one.name.eq_ignore_ascii_case(text)).collect();
    match (same.pop(), same.is_empty(), by_id) {
        (Some(one), true, _) => Ok(one.clone()),
        (Some(one), false, _) => {
            let ids: Vec<&str> = same.iter().map(|one| one.id.as_str()).chain([one.id.as_str()]).collect();
            Err(Error::Other(format!(
                "More than one player here was called {text}. Give the id instead: {}",
                ids.join(" or ")
            )))
        }
        // Every real one is that long.
        (None, _, Some(id)) if id.id.len() > 12 => Ok(id),
        _ => Err(Error::Other(format!(
            "Nobody called \"{text}\" has played here in the last 30 days. See: bsm visitors"
        ))),
    }
}

/// What the menu's script has to know, as lines for the server config. None of
/// the values is empty or has a space: the remote console would lose that. A ~
/// stands for a space; BOIII lets nobody in who has one in the name.
pub(crate) fn config_lines(s: &Settings) -> Result<Vec<String>> {
    let names = normalize_players(&s.menu_players);
    cfg_quote(&names, "The list of menu players")?;
    let names: Vec<String> =
        names.split(',').map(|name| name.split_whitespace().collect::<Vec<_>>().join("~")).collect();
    let names = Some(names.join(",")).filter(|names| !names.is_empty()).unwrap_or(",".into());
    let mut lines = vec![
        format!("set bsm_menu_only \"{}\"", u8::from(!s.menu_is_for_everybody())),
        format!("set bsm_menu_players \"{names}\""),
        format!("set bsm_trusted \"{}\"", s.trusted.len()),
    ];
    let people = s.trusted.iter().zip(1..);
    lines.extend(people.map(|(one, number)| format!("set bsm_trusted_{number} \"{}\"", one.forms())));
    Ok(lines)
}

/// What the running server knows, and what it should. None: they are the same,
/// nothing asks for it, or no server runs that would listen. The menu asks who
/// may open it, and the vote against a player whom nobody can vote out.
pub(crate) fn news(env: &Env) -> Option<(Vec<String>, Vec<String>)> {
    if !env.settings.menu && !env.settings.rules.kick_vote {
        return None;
    }
    let told = server::load_run(env).filter(|run| !run.menu.is_empty())?.menu;
    let wanted = config_lines(&env.settings).ok()?;
    (told != wanted).then_some((told, wanted))
}

/// Tells the running server whom the host trusts now. False: it knows that,
/// or none runs that would listen.
pub fn tell(env: &Env) -> Result<bool> {
    let (Some((told, wanted)), Ok(console)) = (news(env), server::console(env)) else { return Ok(false) };
    for line in wanted.iter().filter(|line| !told.contains(line)) {
        console.send(&line.replace('"', ""))?;
    }
    // The script looks again when this changes.
    console.send(&format!("set bsm_menu_change {}", autopilot::now()))?;
    server::note_menu(env, &told, &wanted).map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nova() -> Trusted {
        Trusted::new("11000010A2B3C4D", " Nova ").unwrap()
    }

    #[test]
    fn an_id_is_told_in_every_form() {
        assert_eq!((nova().id.as_str(), nova().name.as_str()), ("11000010a2b3c4d", "Nova"));
        assert_eq!(nova().forms(), "11000010a2b3c4d|011000010a2b3c4d|76561198130871373");
        let high = Trusted::new("fedcba9876543210", "").unwrap();
        assert_eq!(high.forms(), "fedcba9876543210|18364758544493064720|-81985529216486896");
        assert_eq!(high.shown(), "fedcba9876543210");
        for no_id in ["", "0", "bot0", "12345678901234567", "+5", "a b"] {
            assert_eq!(Trusted::new(no_id, "Nova"), None, "{no_id}");
        }
    }

    #[test]
    fn nobody_gets_the_menu_by_mistake() {
        let mut s = Settings::default();
        assert!(s.menu_is_for_everybody());
        s.trust(nova());
        assert!(!s.menu_is_for_everybody() && s.is_trusted("11000010a2b3c4d"));
        s.trust(Trusted { name: "Nova2".into(), ..nova() });
        assert_eq!(who(&s), "Nova2", "once, with the name of now");
        // The last one is taken off the list: then it is open to nobody.
        assert!(s.is_trusted("011000010A2B3C4D") && !s.is_trusted(""), "however it is written");
        s.distrust("11000010a2b3c4d");
        s.sanitize();
        assert_eq!(who(&s), "nobody");
        s.open_menu_for_everybody();
        assert_eq!(who(&s), "everybody");
        // Older versions only know names, and an empty list was for everybody.
        s.menu_players = " Ali ,Bob".into();
        s.sanitize();
        assert!(s.menu_only && !s.menu_is_for_everybody());
        s.trust(nova());
        assert_eq!(who(&s), "Nova, ali, bob");
        // In place of the name, which others can use, too.
        s.trust(Trusted::new("a1", "ALI").unwrap());
        assert_eq!(who(&s), "Nova, ALI, bob");
        s.name_menu_players("");
        assert_eq!(who(&s), "Nova, ALI", "those who were chosen stay");
        let mut old = Settings { menu_players: "ali".into(), menu_only: true, ..Settings::default() };
        old.name_menu_players("bob");
        assert_eq!(who(&old), "bob");
        old.name_menu_players(" ");
        assert_eq!(who(&old), "everybody");
        let mut nobody = Settings { menu_only: true, ..Settings::default() };
        nobody.name_menu_players("");
        assert_eq!(who(&nobody), "nobody", "nothing was changed there");
    }

    #[test]
    fn a_preset_leaves_the_menu_to_those_who_were_chosen() {
        let mut s = Settings { menu: true, ..Settings::default() };
        let for_everybody = s.to_preset();
        s.menu_only = true;
        let for_nobody = s.to_preset();
        s.trust(nova());
        s.apply_preset(&for_everybody);
        assert_eq!(who(&s), "Nova");
        s.trusted.clear();
        s.apply_preset(&for_everybody);
        assert_eq!(who(&s), "everybody");
        s.apply_preset(&for_nobody);
        assert_eq!(who(&s), "nobody");
    }

    #[test]
    fn what_the_script_is_told_survives_the_remote_console() {
        let mut s = Settings::default();
        let lines = config_lines(&s).unwrap();
        assert_eq!(lines, ["set bsm_menu_only \"0\"", "set bsm_menu_players \",\"", "set bsm_trusted \"0\""]);
        s.menu_players = "Ali, Player  One".into();
        s.trust(nova());
        let lines = config_lines(&s).unwrap();
        assert_eq!(
            lines[..3],
            ["set bsm_menu_only \"1\"", "set bsm_menu_players \"ali,player~one\"", "set bsm_trusted \"1\""]
        );
        assert!(lines[3].starts_with("set bsm_trusted_1 \"11000010a2b3c4d|"));
        assert!(lines.iter().all(|line| line.split(' ').count() == 3), "{lines:?}");
        s.menu_players = "ali\"; quit".into();
        assert!(config_lines(&s).is_err());
    }

    #[test]
    fn those_who_played_here_can_be_chosen() {
        let player = |id: &str, name: &str| Player {
            slot: 0,
            id: id.into(),
            name: name.into(),
            ping: None,
            from: None,
        };
        let visit = |id: &str, name: &str| Visit { id: id.into(), name: name.into(), from: 1, to: Some(2) };
        let visits = [visit("a2", "Moth"), visit("a1", "Nova, last week"), visit("a3", "")];
        let known = known(&[player("a1", "Nova"), player("bot0", "Bot")], visits.iter());
        assert_eq!(known.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["Nova", "Moth"]);

        let text = |found: Result<Trusted>| found.map_or_else(|e| e.to_string(), |one| one.id);
        assert_eq!(text(find(&known, "moth ")), "a2");
        assert_eq!(text(find(&known, "0A1")), "a1");
        assert_eq!(text(find(&known, "11000010A2B3C4D")), "11000010a2b3c4d");
        assert!(text(find(&known, "beef")).starts_with("Nobody called"));
        let mut copied = known.clone();
        copied.push(Trusted::new("1234567", "^1nova").unwrap());
        assert!(text(find(&copied, "Nova")).ends_with("Give the id instead: a1 or 1234567"));
        assert_eq!(
            copied.iter().map(|one| label(one, &copied)).collect::<Vec<_>>(),
            ["Nova (id ...a1)", "Moth", "nova (id ...234567)"]
        );

        let mut list = vec![nova(), Trusted { id: "x".into(), ..nova() }, nova()];
        clean(&mut list);
        assert_eq!(list, [nova()]);
    }
}

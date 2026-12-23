//! Maps and mods the server can run: the official Zombies maps that are
//! installed, plus Steam Workshop maps and mods found on this PC.

use crate::error::{Error, Result};
use crate::fsutil;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

pub const OFFICIAL_MAPS: [(&str, &str); 14] = [
    ("zm_zod", "Shadows of Evil"),
    ("zm_factory", "The Giant"),
    ("zm_castle", "Der Eisendrache"),
    ("zm_island", "Zetsubou No Shima"),
    ("zm_stalingrad", "Gorod Krovi"),
    ("zm_genesis", "Revelations"),
    ("zm_cosmodrome", "Ascension"),
    ("zm_theater", "Kino der Toten"),
    ("zm_moon", "Moon"),
    ("zm_prototype", "Nacht der Untoten"),
    ("zm_tomb", "Origins"),
    ("zm_temple", "Shangri-La"),
    ("zm_sumpf", "Shi No Numa"),
    ("zm_asylum", "Verruckt"),
];

/// The title of a map that belongs to the game.
pub fn official_title(name: &str) -> Option<&'static str> {
    OFFICIAL_MAPS.iter().find(|(map, _)| *map == name).map(|(_, title)| *title)
}

/// The add-on (DLC) of the game that a map belongs to. BOIII does not let
/// anybody join who does not have the map. None: everybody with the game has
/// it, or it is no map of the game.
pub fn add_on(map: &str) -> Option<&'static str> {
    Some(match map {
        "zm_factory" => "The Giant Zombies Map",
        "zm_castle" => "Awakening",
        "zm_island" => "Eclipse",
        "zm_stalingrad" => "Descent",
        "zm_genesis" => "Salvation",
        "zm_cosmodrome" | "zm_theater" | "zm_moon" | "zm_prototype" | "zm_tomb" | "zm_temple"
        | "zm_sumpf" | "zm_asylum" => "Zombies Chronicles",
        _ => return None,
    })
}

/// An add-on of the game that players of a server need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddOn {
    pub name: &'static str,
    /// The titles of the maps that need it.
    pub maps: Vec<&'static str>,
}

impl AddOn {
    /// `the add-on "Awakening" (for Der Eisendrache)`
    pub fn words(&self) -> String {
        format!("the add-on \"{}\" (for {})", self.name, self.maps.join(", "))
    }
}

/// What players need to join a server, besides the game and BOIII.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Needed {
    pub add_ons: Vec<AddOn>,
    /// Workshop maps and the mod, as title and id.
    pub workshop: Vec<(String, String)>,
}

/// What players of a server with these settings need. `maps` and `mods` are
/// the ones on this PC.
pub fn needed(maps: &[Item], mods: &[Item], s: &crate::settings::Settings) -> Needed {
    let mut add_ons: Vec<AddOn> = Vec::new();
    for map in s.play_list() {
        let (Some(name), Some(title)) = (add_on(&map), official_title(&map)) else { continue };
        match add_ons.iter_mut().find(|known| known.name == name) {
            Some(known) if known.maps.contains(&title) => {}
            Some(known) => known.maps.push(title),
            None => add_ons.push(AddOn { name, maps: vec![title] }),
        }
    }
    let workshop = played(maps, mods, s).into_iter().map(|item| (item.title.clone(), item.id.clone()));
    Needed { add_ons, workshop: workshop.collect() }
}

/// The Workshop maps and the mod of a server with these settings.
fn played<'a>(maps: &'a [Item], mods: &'a [Item], s: &crate::settings::Settings) -> Vec<&'a Item> {
    let play_list = s.play_list();
    let maps = play_list
        .iter()
        .filter_map(|name| maps.iter().find(|m| m.kind == Kind::WorkshopMap && m.name == *name));
    let mods = mods.iter().filter(|m| !s.mod_id.is_empty() && m.id == s.mod_id);
    let mut items: Vec<&Item> = Vec::new();
    for item in maps.chain(mods) {
        if !items.iter().any(|known| known.id == item.id) {
            items.push(item);
        }
    }
    items
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    OfficialMap,
    WorkshopMap,
    Mod,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub kind: Kind,
    /// Steam Workshop id; empty for official maps.
    pub id: String,
    /// Name the game uses: the map name (`zm_town`) or the mod's folder name.
    pub name: String,
    /// Title for people.
    pub title: String,
    /// Folder holding the item's files (`workshop.json`, `.ff`, ...). For
    /// official maps: the `zone` folder the map was found in.
    pub path: PathBuf,
}

impl Item {
    /// Text for lists: `zm_town - TOWN REIMAGINED (workshop)`.
    pub fn label(&self) -> String {
        match self.kind {
            Kind::OfficialMap => format!("{} - {}", self.name, self.title),
            Kind::WorkshopMap => format!("{} - {} (workshop)", self.name, self.title),
            Kind::Mod => format!("{} [{}]", self.title, self.id),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Content {
    pub maps: Vec<Item>,
    pub mods: Vec<Item>,
}

impl Content {
    pub fn map(&self, name: &str) -> Option<&Item> {
        self.maps.iter().find(|m| m.name.eq_ignore_ascii_case(name))
    }
    pub fn mod_by_id(&self, id: &str) -> Option<&Item> {
        self.mods.iter().find(|m| m.id == id)
    }
    pub fn workshop_items(&self) -> impl Iterator<Item = &Item> {
        self.maps.iter().filter(|m| m.kind == Kind::WorkshopMap).chain(self.mods.iter())
    }
}

/// Removes the game's colour codes (`^1`, `^7`, ...) from a title.
pub fn clean_title(raw: &str) -> String {
    let mut out = String::new();
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '^' && chars.peek().map(|d| d.is_ascii_digit()).unwrap_or(false) {
            chars.next();
            continue;
        }
        if !c.is_control() {
            out.push(c);
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn valid_folder_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn json_text(v: &serde_json::Value, key: &str) -> String {
    match v.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

/// Reads one workshop item folder. None if it is not a usable Zombies map or mod.
fn read_workshop_item(dir: &Path) -> Option<Item> {
    let (json_path, content_dir) = [dir.join("workshop.json"), dir.join("zone").join("workshop.json")]
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| {
            let d = p.parent().unwrap_or(dir).to_path_buf();
            (p, d)
        })?;
    // Whoever made it may have written the title in the letters of their PC.
    let text = fsutil::read(&json_path).ok()?;
    let v: serde_json::Value = fsutil::parse_json(String::from_utf8_lossy(&text).as_bytes()).ok()?;
    let id = json_text(&v, "PublisherID");
    let name = json_text(&v, "FolderName");
    let kind = json_text(&v, "Type").to_lowercase();
    if !valid_folder_name(&name) || id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut title = clean_title(&json_text(&v, "Title"));
    if title.is_empty() {
        title = name.clone();
    }
    match kind.as_str() {
        // Only Zombies maps: this tool starts the zclassic game type.
        "map"
            if name.to_lowercase().starts_with("zm_") && content_dir.join(format!("{name}.ff")).is_file() =>
        {
            Some(Item { kind: Kind::WorkshopMap, id, name: name.to_lowercase(), title, path: content_dir })
        }
        "mod" if content_dir.join("core_mod.ff").is_file() => {
            Some(Item { kind: Kind::Mod, id, name, title, path: content_dir })
        }
        _ => None,
    }
}

/// Everything the server could run.
///
/// * Official maps whose `.ff` is in the server's or the game's `zone` folder.
/// * Workshop maps and mods in the game's `usermaps` / `mods` folders and in
///   the workshop folder of every Steam library.
pub fn scan(game_dir: Option<&Path>, server_zone: &Path, libraries: &[PathBuf]) -> Content {
    let mut content = Content::default();

    let mut zones = vec![server_zone.to_path_buf()];
    if let Some(g) = game_dir {
        zones.push(g.join("zone"));
    }
    for (name, title) in OFFICIAL_MAPS {
        if let Some(zone) = zones.iter().find(|z| z.join(format!("{name}.ff")).is_file()) {
            content.maps.push(Item {
                kind: Kind::OfficialMap,
                id: String::new(),
                name: name.into(),
                title: title.into(),
                path: zone.clone(),
            });
        }
    }

    let mut roots = Vec::new();
    if let Some(g) = game_dir {
        roots.push(g.join("usermaps"));
        roots.push(g.join("mods"));
    }
    // The library the game is in, also when Steam itself was not found.
    let own_library = game_dir.and_then(|g| g.parent()?.parent()?.parent());
    for lib in libraries.iter().map(PathBuf::as_path).chain(own_library) {
        roots.push(
            lib.join("steamapps").join("workshop").join("content").join(crate::steam::APP_BO3.to_string()),
        );
    }
    let mut seen = HashSet::new();
    let mut workshop = Vec::new();
    for root in roots {
        let Ok(rd) = fs::read_dir(&root) else { continue };
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for dir in dirs {
            if let Some(item) = read_workshop_item(&dir) {
                if seen.insert(item.id.clone()) && !content.maps.iter().any(|m| m.name == item.name) {
                    workshop.push(item);
                }
            }
        }
    }
    workshop.sort_by_key(|a| a.title.to_lowercase());
    for item in workshop {
        match item.kind {
            Kind::Mod => content.mods.push(item),
            _ => content.maps.push(item),
        }
    }
    content
}

/// Where a workshop item is linked inside the server folder:
/// `usermaps\<id>\zone` or `mods\<id>\zone`.
pub fn server_link(server_dir: &Path, item: &Item) -> PathBuf {
    let parent = if item.kind == Kind::Mod { "mods" } else { "usermaps" };
    server_dir.join(parent).join(&item.id).join("zone")
}

/// Makes every workshop map and mod reachable from the server folder through
/// a link. The content itself stays where Steam put it; nothing is copied.
/// A link left pointing at a folder that no longer exists (the Steam library
/// was moved, or the item was reinstalled elsewhere) is replaced.
/// Returns how many links were created or replaced.
pub fn link_workshop(server_dir: &Path, content: &Content, log: &dyn Fn(&str)) -> u32 {
    let mut created = 0;
    for item in content.workshop_items() {
        let link = server_link(server_dir, item);
        if fs::symlink_metadata(&link).is_ok() {
            // Already there: a working link, a link to another folder that
            // still exists, or a real folder the user made. Those stay.
            match fsutil::remove_dangling_link(&link) {
                Ok(true) => {}
                Ok(false) => continue,
                Err(e) => {
                    log(&format!("  note: could not replace a broken link: {e}"));
                    continue;
                }
            }
            log(&format!(
                "  Replaced a broken link for \"{}\" (its old folder no longer exists).",
                item.title
            ));
        }
        match fsutil::make_junction(&item.path, &link) {
            Ok(()) => created += 1,
            Err(e) => log(&format!("  note: could not link \"{}\": {e}", item.title)),
        }
    }
    created
}

/// What the server is asked to run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    /// The map the server starts on.
    pub map: Item,
    pub mod_item: Option<Item>,
    /// Further maps of the rotation, played after `map`.
    pub more: Vec<Item>,
    /// Maps of the rotation that are not on this PC any more. Left out.
    pub missing: Vec<String>,
}

impl Content {
    /// What players of a server with these settings need.
    pub fn needed_by_players(&self, s: &crate::settings::Settings) -> Needed {
        needed(&self.maps, &self.mods, s)
    }

    /// The Workshop maps and the mod of a server with these settings.
    pub fn played_by(&self, s: &crate::settings::Settings) -> Vec<Item> {
        played(&self.maps, &self.mods, s).into_iter().cloned().collect()
    }
}

impl Selection {
    /// Value of `fs_game` on the command line.
    pub fn all_maps(&self) -> impl Iterator<Item = &Item> {
        std::iter::once(&self.map).chain(self.more.iter())
    }

    /// `gametype zclassic map a map b`: the value of `sv_maprotation`.
    pub fn rotation_text(&self) -> String {
        let maps: Vec<String> = self.all_maps().map(|m| format!("map {}", m.name)).collect();
        format!("gametype zclassic {}", maps.join(" "))
    }

    /// Begins with this map, and goes on from there. False if it is not there.
    pub fn begin_with(&mut self, name: &str) -> bool {
        let mut all: Vec<Item> = self.all_maps().cloned().collect();
        let Some(at) = all.iter().position(|m| m.name == name) else { return false };
        all.rotate_left(at);
        self.map = all.remove(0);
        self.more = all;
        true
    }

    /// The maps still to come after the first one, in the same form. The
    /// server starts on the first map directly, so its rotation pointer has
    /// to begin at the second; otherwise the first map is played twice.
    pub fn rotation_rest(&self) -> Option<String> {
        if self.more.is_empty() {
            return None;
        }
        let maps: Vec<String> = self.more.iter().map(|m| format!("map {}", m.name)).collect();
        Some(format!("gametype zclassic {}", maps.join(" ")))
    }

    pub fn fs_game(&self) -> String {
        match &self.mod_item {
            Some(m) => m.id.clone(),
            None if self.all_maps().any(|m| m.kind == Kind::WorkshopMap) => "usermaps".into(),
            None => String::new(),
        }
    }
    /// Value of the `workshop_id` dvar, which tells joining players what to download.
    /// (One id only: with several workshop maps in a rotation it names the first.
    /// The BOIII of today does not need it: it tells players the id of the map
    /// that is being played.)
    pub fn workshop_id(&self) -> String {
        match &self.mod_item {
            Some(m) => m.id.clone(),
            None => self
                .all_maps()
                .find(|m| m.kind == Kind::WorkshopMap)
                .map(|m| m.id.clone())
                .unwrap_or_default(),
        }
    }
}

/// Looks up the chosen map and mod. Errors name what is installed instead.
pub fn select(content: &Content, map: &str, mod_id: &str) -> Result<Selection> {
    let Some(map_item) = content.map(map) else {
        let have: Vec<&str> = content.maps.iter().map(|m| m.name.as_str()).collect();
        return Err(Error::Other(format!(
            "The map {map} is not installed (no {map}.ff). Installed maps: {}.",
            if have.is_empty() { "none".to_string() } else { have.join(", ") }
        )));
    };
    let mod_item = if mod_id.is_empty() {
        None
    } else {
        Some(content.mod_by_id(mod_id).cloned().ok_or_else(|| {
            let have: Vec<String> = content.mods.iter().map(|m| format!("{} ({})", m.id, m.title)).collect();
            Error::Other(format!(
                "The mod {mod_id} is not installed. Installed mods: {}.",
                if have.is_empty() { "none".to_string() } else { have.join(", ") }
            ))
        })?)
    };
    Ok(Selection { map: map_item.clone(), mod_item, more: Vec::new(), missing: Vec::new() })
}

/// Like [`select`], for a list of maps played in order. A map that is not
/// there is left out, as long as there is another one to play.
pub fn select_list(content: &Content, maps: &[String], mod_id: &str) -> Result<Selection> {
    let (there, missing): (Vec<&String>, Vec<&String>) =
        maps.iter().partition(|name| select(content, name, "").is_ok());
    let first = there.first().or(missing.first()).map_or("", |name| name.as_str());
    let mut sel = select(content, first, mod_id)?;
    for name in there.iter().skip(1) {
        sel.more.push(select(content, name, "")?.map);
    }
    sel.missing = missing.into_iter().cloned().collect();
    Ok(sel)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::norm;

    fn workshop_item(
        root: &Path,
        id: &str,
        kind: &str,
        folder: &str,
        title: &str,
        complete: bool,
    ) -> PathBuf {
        let dir = root.join(id);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("workshop.json"),
            format!(r#"{{"Description":"x","FolderName":"{folder}","PublisherID":"{id}","Title":"{title}","Type":"{kind}"}}"#),
        )
        .unwrap();
        if complete {
            let ff = if kind == "mod" { "core_mod.ff".to_string() } else { format!("{folder}.ff") };
            fs::write(dir.join(ff), b"ff").unwrap();
        }
        dir
    }

    #[test]
    fn a_title_in_old_letters_hides_no_map() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = workshop_item(tmp.path(), "123", "map", "zm_cafe", "Caf~", true);
        let file = dir.join("workshop.json");
        let text = fs::read(&file).unwrap();
        // As a German or French PC writes it, and with a mark in front.
        let old: Vec<u8> = text.iter().map(|b| if *b == b'~' { 0xE9 } else { *b }).collect();
        fs::write(&file, [b"\xEF\xBB\xBF", old.as_slice()].concat()).unwrap();
        let found = read_workshop_item(&dir).unwrap();
        assert_eq!((found.name.as_str(), found.title.as_str()), ("zm_cafe", "Caf\u{FFFD}"));
    }

    #[test]
    fn titles_lose_colour_codes() {
        assert_eq!(
            clean_title("^1[ZM] ^3All-around  Enhancement v4.1.7 ^7Lite"),
            "[ZM] All-around Enhancement v4.1.7 Lite"
        );
        assert_eq!(clean_title("2^10 is big"), "20 is big");
        assert_eq!(clean_title("a^b"), "a^b");
    }

    #[test]
    fn players_need_the_add_ons_of_all_maps_of_a_server() {
        for (map, title) in OFFICIAL_MAPS {
            assert_eq!(add_on(map).is_none(), map == "zm_zod", "{title}");
        }
        assert_eq!(add_on("zm_town"), None, "a Workshop map");

        let mut s = crate::settings::Settings { map: "zm_zod".into(), ..Default::default() };
        assert_eq!(needed(&[], &[], &s), Needed::default());
        s.rotation = ["zm_moon", "zm_castle", "zm_zod", "zm_tomb", "zm_moon"].map(String::from).to_vec();
        let words: Vec<String> = needed(&[], &[], &s).add_ons.iter().map(AddOn::words).collect();
        assert_eq!(
            words,
            [
                "the add-on \"Zombies Chronicles\" (for Moon, Origins)",
                "the add-on \"Awakening\" (for Der Eisendrache)"
            ]
        );
    }

    #[test]
    fn finds_official_and_workshop_content() {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp.path().join("game");
        let lib = tmp.path().join("lib");
        let server_zone = tmp.path().join("server").join("zone");
        fs::create_dir_all(game.join("zone")).unwrap();
        fs::create_dir_all(&server_zone).unwrap();
        fs::write(game.join("zone").join("zm_zod.ff"), b"x").unwrap();
        fs::write(server_zone.join("zm_factory.ff"), b"x").unwrap();
        let ws = lib.join("steamapps").join("workshop").join("content").join("311210");
        let town = workshop_item(&ws, "1624257987", "map", "zm_town", "TOWN REIMAGINED", true);
        workshop_item(
            &ws,
            "2631943123",
            "mod",
            "all_around_enhancement",
            "^1[ZM] ^3All-around Enhancement",
            true,
        );
        workshop_item(&ws, "111", "map", "mp_arena", "A multiplayer map", true);
        workshop_item(&ws, "222", "map", "zm_broken", "Download not finished", false);
        workshop_item(&ws, "333", "map", "zm_bad name;x", "Bad folder name", true);
        workshop_item(&ws, "abc", "map", "zm_bad_id", "Bad id", true);
        fs::create_dir_all(ws.join("444")).unwrap(); // no workshop.json
                                                     // The same item again in the game's usermaps folder must not be listed twice.
        workshop_item(&game.join("usermaps"), "1624257987", "map", "zm_town", "TOWN REIMAGINED", true);
        // Layout with the files in a "zone" subfolder.
        let nested = game.join("mods").join("555").join("zone");
        fs::create_dir_all(&nested).unwrap();
        fs::write(
            nested.join("workshop.json"),
            r#"{"FolderName":"nested_mod","PublisherID":555,"Title":"Nested","Type":"MOD"}"#,
        )
        .unwrap();
        fs::write(nested.join("core_mod.ff"), b"x").unwrap();

        let c = scan(Some(&game), &server_zone, std::slice::from_ref(&lib));
        let maps: Vec<&str> = c.maps.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(maps, vec!["zm_zod", "zm_factory", "zm_town"]);
        let mods: Vec<&str> = c.mods.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(mods, vec!["2631943123", "555"]);
        assert_eq!(c.mods[0].title, "[ZM] All-around Enhancement");
        assert_eq!(c.mod_by_id("555").unwrap().path, nested);
        assert_eq!(c.map("ZM_TOWN").unwrap().label(), "zm_town - TOWN REIMAGINED (workshop)");
        assert_eq!(c.map("zm_zod").unwrap().label(), "zm_zod - Shadows of Evil");
        assert_eq!(c.mods[0].label(), "[ZM] All-around Enhancement [2631943123]");
        // The copy in the game's usermaps folder was seen first.
        assert_ne!(c.map("zm_town").unwrap().path, town);

        // Nothing found anywhere is fine.
        let empty = scan(None, &tmp.path().join("nope"), &[]);
        assert!(empty.maps.is_empty() && empty.mods.is_empty());
    }

    #[test]
    fn links_without_copying_and_only_once() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("ws");
        let town = workshop_item(&ws, "10", "map", "zm_town", "Town", true);
        let modd = workshop_item(&ws, "20", "mod", "my_mod", "My mod", true);
        let c = Content {
            maps: vec![Item {
                kind: Kind::WorkshopMap,
                id: "10".into(),
                name: "zm_town".into(),
                title: "Town".into(),
                path: town.clone(),
            }],
            mods: vec![Item {
                kind: Kind::Mod,
                id: "20".into(),
                name: "my_mod".into(),
                title: "My mod".into(),
                path: modd.clone(),
            }],
        };
        let server = tmp.path().join("server");
        assert_eq!(link_workshop(&server, &c, &|_| {}), 2);
        let map_link = server.join("usermaps").join("10").join("zone");
        let mod_link = server.join("mods").join("20").join("zone");
        assert!(fsutil::is_reparse_point(&map_link) && fsutil::is_reparse_point(&mod_link));
        assert!(map_link.join("zm_town.ff").is_file() && mod_link.join("core_mod.ff").is_file());
        assert_eq!(link_workshop(&server, &c, &|_| {}), 0, "existing links are left alone");
    }

    #[test]
    fn broken_links_are_replaced_and_other_folders_kept() {
        let tmp = tempfile::tempdir().unwrap();
        let old_lib = tmp.path().join("old");
        let new_lib = tmp.path().join("new");
        let item = |id: &str, path: PathBuf| Item {
            kind: Kind::WorkshopMap,
            id: id.into(),
            name: format!("zm_{id}"),
            title: format!("Map {id}"),
            path,
        };
        let server = tmp.path().join("server");

        // The Steam library moved: the old link now points nowhere.
        let old = workshop_item(&old_lib, "10", "map", "zm_10", "Map 10", true);
        let c = Content { maps: vec![item("10", old.clone())], mods: Vec::new() };
        assert_eq!(link_workshop(&server, &c, &|_| {}), 1);
        fs::remove_dir_all(&old_lib).unwrap();
        let moved = workshop_item(&new_lib, "10", "map", "zm_10", "Map 10", true);

        // A link to another folder that still exists, and a real folder the user made.
        let other = workshop_item(&tmp.path().join("other"), "20", "map", "zm_20", "Map 20", true);
        fsutil::make_junction(&other, &server.join("usermaps").join("20").join("zone")).unwrap();
        let real = server.join("usermaps").join("30").join("zone");
        fs::create_dir_all(&real).unwrap();
        fs::write(real.join("keep.txt"), b"mine").unwrap();

        let c = Content {
            maps: vec![
                item("10", moved.clone()),
                item("20", workshop_item(&new_lib, "20", "map", "zm_20", "Map 20", true)),
                item("30", workshop_item(&new_lib, "30", "map", "zm_30", "Map 30", true)),
            ],
            mods: Vec::new(),
        };
        let lines = std::cell::RefCell::new(Vec::<String>::new());
        assert_eq!(link_workshop(&server, &c, &|l| lines.borrow_mut().push(l.to_string())), 1);
        let link = server.join("usermaps").join("10").join("zone");
        assert_eq!(norm(&fsutil::link_target(&link).unwrap()), norm(&moved));
        assert!(link.join("zm_10.ff").is_file());
        assert!(lines.borrow().iter().any(|l| l.contains("broken link") && l.contains("Map 10")));
        let kept = fsutil::link_target(&server.join("usermaps").join("20").join("zone")).unwrap();
        assert_eq!(norm(&kept), norm(&other), "a link to a folder that exists is the user's choice");
        assert_eq!(fs::read(real.join("keep.txt")).unwrap(), b"mine", "real folders are never touched");
        assert!(!fsutil::is_reparse_point(&real));
    }

    #[test]
    fn selection_rules() {
        let official = Item {
            kind: Kind::OfficialMap,
            id: String::new(),
            name: "zm_zod".into(),
            title: "Shadows of Evil".into(),
            path: PathBuf::new(),
        };
        let custom = Item {
            kind: Kind::WorkshopMap,
            id: "10".into(),
            name: "zm_town".into(),
            title: "Town".into(),
            path: PathBuf::new(),
        };
        let modd = Item {
            kind: Kind::Mod,
            id: "20".into(),
            name: "m".into(),
            title: "M".into(),
            path: PathBuf::new(),
        };
        let c = Content { maps: vec![official, custom], mods: vec![modd] };

        let s = select(&c, "zm_zod", "").unwrap();
        assert_eq!((s.fs_game().as_str(), s.workshop_id().as_str()), ("", ""));
        let s = select(&c, "zm_town", "").unwrap();
        assert_eq!((s.fs_game().as_str(), s.workshop_id().as_str()), ("usermaps", "10"));
        let s = select(&c, "zm_zod", "20").unwrap();
        assert_eq!((s.fs_game().as_str(), s.workshop_id().as_str()), ("20", "20"));
        let s = select(&c, "zm_town", "20").unwrap();
        assert_eq!((s.fs_game().as_str(), s.workshop_id().as_str()), ("20", "20"));

        let e = select(&c, "zm_moon", "").unwrap_err().to_string();
        assert!(e.contains("zm_moon") && e.contains("zm_zod") && e.contains("zm_town"), "{e}");
        let s = select_list(&c, &["zm_zod".to_string(), "zm_town".to_string(), "zm_zod".to_string()], "")
            .unwrap();
        assert_eq!(s.rotation_text(), "gametype zclassic map zm_zod map zm_town map zm_zod");
        assert_eq!(s.rotation_rest().as_deref(), Some("gametype zclassic map zm_town map zm_zod"));
        assert_eq!(select(&c, "zm_zod", "").unwrap().rotation_rest(), None);
        assert_eq!(
            (s.fs_game().as_str(), s.workshop_id().as_str()),
            ("usermaps", "10"),
            "a workshop map anywhere in the rotation"
        );
        let list = |maps: &[&str], mod_id: &str| {
            select_list(&c, &maps.iter().map(|m| m.to_string()).collect::<Vec<_>>(), mod_id)
        };
        // One that was removed does not keep the others from being played.
        let s = list(&["zm_moon", "zm_town", "zm_zod"], "").unwrap();
        assert_eq!((s.map.name.as_str(), s.more[0].name.as_str(), s.more.len()), ("zm_town", "zm_zod", 1));
        assert_eq!(s.missing, ["zm_moon"]);
        assert!(list(&["zm_moon"], "").unwrap_err().to_string().contains("zm_moon"));
        assert!(list(&["zm_moon", "zm_sun"], "").is_err(), "nothing to play");
        assert!(list(&["zm_zod", "zm_moon"], "99").is_err(), "the mod is needed for every map");
        let e = select(&c, "zm_zod", "99").unwrap_err().to_string();
        assert!(e.contains("99") && e.contains("20 (M)"), "{e}");
    }
}

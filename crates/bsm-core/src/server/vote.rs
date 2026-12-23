//! Players choose the next map together: they type `!map` in the chat, and the
//! house rules script counts the votes. When the server can change to the map
//! by itself, the script does the rest too. For a rotation that this program
//! drives (see [`tool_rotates`]) the script leaves the name of the map in a
//! file, and [`next_map`] goes there.

use super::*;

/// Longest title in the list; three of them share a line on the screen.
const TITLE_LENGTH: usize = 24;

fn answer_file(env: &Env) -> PathBuf {
    crate::saves::dir(&env.server_dir).join("next_map.txt")
}

/// The maps to vote for: those of the rotation, or without one every map of
/// the game on this PC. None for a single Workshop map, which the server
/// cannot leave without a crash.
fn maps(found: &content::Content, s: &Settings) -> Vec<content::Item> {
    let Ok(sel) = content::select_list(found, &s.play_list(), "") else { return Vec::new() };
    let official = |m: &&content::Item| m.kind == content::Kind::OfficialMap;
    let mut maps: Vec<content::Item> = if !sel.more.is_empty() {
        sel.all_maps().cloned().collect()
    } else if official(&&sel.map) {
        found.maps.iter().filter(official).cloned().collect()
    } else {
        Vec::new()
    };
    let mut seen = std::collections::HashSet::new();
    maps.retain(|m| valid_map(&m.name) && seen.insert(m.name.clone()));
    maps
}

/// What the script has to know, as lines for the server config.
pub(super) fn config_lines(found: &content::Content, s: &Settings) -> String {
    if !s.rules.map_vote {
        return String::new();
    }
    let maps = maps(found, s);
    let by_tool = maps.iter().any(|m| m.kind == content::Kind::WorkshopMap);
    let mut lines = format!(
        "\n// Maps the players can vote for\nset bsm_vote_maps \"{}\"\nset bsm_vote_by_tool \"{}\"\n",
        maps.len(),
        u8::from(by_tool)
    );
    for (i, map) in maps.iter().enumerate() {
        // A title comes from whoever made the map.
        let plain = content::clean_title(&map.title).replace(['"', '\\', ';', '|', '^'], " ");
        let title: String = content::clean_title(&plain).chars().take(TITLE_LENGTH).collect();
        let title = if title.trim().is_empty() { map.name.as_str() } else { title.trim() };
        lines.push_str(&format!("set bsm_vote_{} \"{}|{title}\"\n", i + 1, map.name));
    }
    lines
}

/// The map the players have chosen, once.
pub(super) fn take_answer(env: &Env) -> Option<String> {
    let file = answer_file(env);
    let answer = fs::read_to_string(&file).ok()?;
    let _ = fs::remove_file(&file);
    Some(answer.trim().to_string()).filter(|name| valid_map(name))
}

/// Whom the players have voted out, and who they were, once:
/// `Rook was voted out by Nova, Moth`.
pub fn voted_out(env: &Env) -> Option<String> {
    let file = crate::saves::dir(&env.server_dir).join("voted_out.txt");
    let text = fsutil::read(&file).ok()?;
    let _ = fs::remove_file(&file);
    let text = String::from_utf8_lossy(&text);
    // Names of players, who can call themselves anything.
    let mut lines = text.lines().map(content::clean_title).filter(|line| !line.trim().is_empty());
    let (who, by) = (lines.next()?, lines.next()?);
    Some(format!("{} was voted out by {}", who.trim(), by.trim()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use content::{Content, Item, Kind};

    fn found() -> Content {
        let map = |kind, name: &str, title: &str| Item {
            kind,
            id: String::new(),
            name: name.into(),
            title: title.into(),
            path: PathBuf::new(),
        };
        Content {
            maps: vec![
                map(Kind::OfficialMap, "zm_zod", "Shadows of Evil"),
                map(Kind::OfficialMap, "zm_castle", "Der Eisendrache"),
                map(Kind::WorkshopMap, "zm_town", "^1Town\"; quit | the very best remake of all"),
                map(Kind::WorkshopMap, "zm_odd", "\";|"),
            ],
            ..Default::default()
        }
    }

    fn lines(map: &str, rotation: &[&str], on: bool) -> String {
        let mut s = Settings { map: map.into(), ..Settings::default() };
        s.rotation = rotation.iter().map(|m| m.to_string()).collect();
        s.rules.map_vote = on;
        config_lines(&found(), &s)
    }

    #[test]
    fn offers_the_maps_the_server_can_change_to() {
        assert_eq!(lines("zm_zod", &[], false), "");
        let all = lines("zm_zod", &[], true);
        assert!(all.contains("set bsm_vote_maps \"2\"\nset bsm_vote_by_tool \"0\"\n"), "{all}");
        assert!(all.contains("set bsm_vote_2 \"zm_castle|Der Eisendrache\"\n"), "{all}");
        assert!(!all.contains("zm_town"), "players would need a download: {all}");
        // One map twice in a rotation is one choice.
        let rotation = lines("zm_zod", &["zm_castle", "zm_zod", "zm_castle", "zm_gone"], true);
        assert!(
            rotation.contains("vote_maps \"2\"") && rotation.contains("vote_1 \"zm_castle|"),
            "{rotation}"
        );
        assert!(lines("zm_town", &[], true).contains("vote_maps \"0\""), "the server cannot leave it");
    }

    #[test]
    fn the_host_reads_once_who_was_voted_out() {
        let folder = tempfile::tempdir().unwrap();
        let mut env = Env::new(Settings::default(), folder.path().join("data"), Vec::new());
        env.server_dir = folder.path().join("server");
        assert_eq!(voted_out(&env), None);
        let dir = crate::saves::dir(&env.server_dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("voted_out.txt"), "^1Rook\nNova, Moth").unwrap();
        assert_eq!(voted_out(&env).as_deref(), Some("Rook was voted out by Nova, Moth"));
        assert_eq!(voted_out(&env), None);
        fs::write(dir.join("voted_out.txt"), "Rook").unwrap();
        assert_eq!(voted_out(&env), None, "not written to its end");
    }

    #[test]
    fn a_title_cannot_get_out_of_its_line() {
        let text = lines("zm_zod", &["zm_town", "zm_odd"], true);
        assert!(text.contains("set bsm_vote_by_tool \"1\"\n"), "{text}");
        assert!(text.contains("set bsm_vote_1 \"zm_town|Town quit the very best\"\n"), "{text}");
        assert!(text.contains("set bsm_vote_2 \"zm_odd|zm_odd\"\n"), "{text}");
        assert_eq!(text.lines().count(), 6, "{text}");
    }
}

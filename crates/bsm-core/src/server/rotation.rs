//! Map rotations that this program drives itself (see [`tool_rotates`]).

use super::*;

/// True if the map changes of this rotation have to be done by this tool.
///
/// Measured on BOIII 3.0.0: the dedicated server crashes when it leaves a
/// workshop map for another map ("sound bank ... failed to load"), while
/// reloading the same map and going from an official map to a workshop map
/// both work. Rotations of official maps only are left to the game.
pub fn tool_rotates(sel: &Selection) -> bool {
    !sel.more.is_empty() && sel.all_maps().any(|m| m.kind == content::Kind::WorkshopMap)
}

pub(super) fn rotation_file(env: &Env) -> PathBuf {
    env.data_dir.join("rotation-position.txt")
}

/// Which map of a tool-driven rotation is up (counts on; taken modulo the length).
pub fn rotation_index(env: &Env) -> usize {
    let noted = fsutil::read(&rotation_file(env)).unwrap_or_default();
    String::from_utf8_lossy(&noted).trim().parse().unwrap_or(0)
}

pub fn set_rotation_index(env: &Env, index: usize) -> Result<()> {
    io_ctx(fs::create_dir_all(&env.data_dir), "create", &env.data_dir)?;
    fsutil::write_whole(&rotation_file(env), &index.to_string())
}

fn last_game_file(env: &Env) -> PathBuf {
    env.data_dir.join("rotation-last-game.txt")
}

/// The last finished game the server wrote into its log, as `<id>;<map>`.
/// This is asked every two seconds and the log grows for weeks, so only its
/// end is read.
fn last_game_in_log(env: &Env) -> Option<String> {
    let end = fsutil::read_end(&crate::scores::log_file(&env.server_dir), 256 * 1024).ok()?;
    let games = crate::scores::parse_log(&end);
    games.last().map(|g| format!("{};{}", g.id, g.map))
}

/// Notes the last finished game in the log, so that [`game_ended`] only
/// reports games that end after this point. Called on every server start.
pub(super) fn remember_last_game(env: &Env) -> Result<()> {
    io_ctx(fs::create_dir_all(&env.data_dir), "create", &env.data_dir)?;
    fsutil::write_whole(&last_game_file(env), &last_game_in_log(env).unwrap_or_default())
}

/// True once for each game that finished since the last call (or since the
/// server started). This is the signal for [`next_map`], and works whether
/// or not the finished games are recorded on the scoreboard.
pub fn game_ended(env: &Env) -> bool {
    let Ok(seen) = fsutil::read(&last_game_file(env)) else {
        // Nothing noted yet (the server was started by an older version):
        // take the log as it is now, so an old game never counts as new.
        let _ = remember_last_game(env);
        return false;
    };
    match last_game_in_log(env) {
        Some(last) if last != String::from_utf8_lossy(&seen).trim() => remember_last_game(env).is_ok(),
        _ => false,
    }
}

/// The autosave of the game that is on, or was when the server crashed: not
/// one of a game that had ended already. None if that cannot be told, which
/// takes the server's reports of finished games. Whether the settings ask for
/// autosaves does not matter: the menu in the game can switch them on too.
///
/// `map` is the one that starts now. After a vote, the last save can be of the
/// map before, and the game does not load that.
pub(super) fn autosave_of_this_game(env: &Env, map: &str) -> Option<crate::saves::Save> {
    if !env.settings.reports_finished_games() {
        return None;
    }
    // Written at every server start and at every end of a game.
    let noted = fs::metadata(last_game_file(env)).and_then(|m| m.modified()).ok()?;
    let noted = noted.duration_since(UNIX_EPOCH).ok()?.as_secs();
    crate::saves::list(&env.server_dir)
        .into_iter()
        .find(|s| s.slot == "auto" && s.when > noted && s.map == map)
}

/// A server that starts with the autosave plays the same game again. So the
/// game counts from that save on: if this server ends too before a round is
/// over (nobody was back yet, and the PC restarted once more), the save is
/// still the one to go on from. Called after [`remember_last_game`].
pub(super) fn same_game_again(env: &Env) {
    if env.settings.continue_save != "auto" || menu_is_out(env) {
        return;
    }
    let saves = crate::saves::list(&env.server_dir);
    let Some(save) = saves.iter().find(|save| save.slot == "auto") else { return };
    let before = UNIX_EPOCH + Duration::from_secs(save.when.saturating_sub(1));
    let noted = fs::File::options().write(true).open(last_game_file(env));
    // Without it the players begin a new game, as before.
    let _ = noted.and_then(|file| file.set_modified(before));
}

/// The round of the saved game that this start goes on from.
pub(super) fn saved_round(env: &Env) -> Option<u32> {
    let slot = &env.settings.continue_save;
    if slot.is_empty() || menu_is_out(env) {
        return None;
    }
    crate::saves::list(&env.server_dir).iter().find(|save| save.slot == *slot).map(|save| save.round)
}

/// Goes through the rotation from the map after `now`, until one starts. A
/// map with a damaged or missing file is skipped: at night nobody is there
/// to press a button.
pub(super) fn first_that_starts(
    now: usize,
    count: usize,
    log: &dyn Fn(&str),
    mut start: impl FnMut(usize) -> Result<()>,
) -> Result<()> {
    let mut failed = Error::other("The rotation is empty.");
    for step in 1..=count {
        match start((now + step) % count) {
            Ok(()) => return Ok(()),
            Err(e) => {
                log(&format!("This map could not be started: {e}"));
                failed = e;
            }
        }
    }
    Err(failed)
}

/// The maps of a rotation that this program drives, by name. None if the game
/// rotates by itself or there is no rotation.
pub(super) fn tool_rotation(env: &Env) -> Result<Option<Vec<String>>> {
    let sel = content::select_list(&env.content(), &env.settings.play_list(), &env.settings.mod_id)?;
    Ok(tool_rotates(&sel).then(|| sel.all_maps().map(|m| m.name.clone()).collect()))
}

/// Whoever starts the server gets the first map of the rotation. Only a new
/// map, or a crash, goes on from where it was.
pub(super) fn begin_with_the_first(env: &Env) {
    let _ = fs::remove_file(rotation_file(env));
}

/// The place of the map that is `on` in the rotation `maps`, which may be
/// another one than `before`, with which the server started: there, the map
/// was at `noted`. Err if it was taken out: the place of the map after it.
fn place(maps: &[String], before: &[String], noted: usize, on: &str) -> std::result::Result<usize, usize> {
    let find = |all: &[String], map: &str| {
        // The same map can be in a rotation more than once.
        let same = Some(noted % all.len().max(1)).filter(|at| all.get(*at).is_some_and(|m| m == map));
        same.or_else(|| all.iter().position(|m| m == map))
    };
    if let Some(at) = find(maps, on) {
        return Ok(at);
    }
    let was = find(before, on).ok_or(0usize)?;
    let after = before.iter().cycle().skip(was + 1).take(before.len());
    Err(after.filter_map(|map| maps.iter().position(|m| m == map)).next().unwrap_or(0))
}

/// Goes by the map that is `on`, not by its number: the rotation may have been
/// changed since the server started. `next`: the map after it is to come.
pub(super) fn find_place(env: &Env, maps: &[String], on: &str, next: bool, log: &dyn Fn(&str)) {
    let before = started_with(env).map(|started| started.play_list()).unwrap_or_default();
    let noted = rotation_index(env);
    let at = match place(maps, &before, noted, on) {
        Err(after) if next => (after + maps.len() - 1) % maps.len(),
        Ok(at) | Err(at) => at,
    };
    if at == noted {
        return;
    }
    // The server is down, or about to be: whatever is wrong, it has to go on.
    if let Err(e) = set_rotation_index(env, at) {
        log(&format!("The rotation may go on with another map: {e}"));
    }
}

/// If the players voted for a map, the rotation goes on there.
pub(super) fn follow_the_vote(env: &Env, maps: &[String], log: &dyn Fn(&str)) {
    let Some(name) = vote::take_answer(env) else { return };
    let Some(index) = maps.iter().position(|map| *map == name) else { return };
    log(&format!("The players voted for {name}."));
    // The server is down at this moment: whatever is wrong, it has to go on.
    if let Err(e) = set_rotation_index(env, (index + maps.len() - 1) % maps.len()) {
        log(&format!("The rotation goes on as usual: {e}"));
    }
}

/// Starts the stopped server on the next of so many maps.
pub(super) fn start_next_map(env: &Env, maps: usize, log: &dyn Fn(&str)) -> Result<()> {
    first_that_starts(rotation_index(env), maps, log, |index| {
        set_rotation_index(env, index)?;
        start_now(env, log).map(drop)
    })
}

/// For a tool-driven rotation: moves to the next map by restarting the
/// server. Returns false (and does nothing) when the game rotates by itself
/// or there is no rotation.
pub fn next_map(env: &Env, log: &dyn Fn(&str)) -> Result<bool> {
    let Some(maps) = tool_rotation(env)? else { return Ok(false) };
    let _one = one_at_a_time(env);
    let before = load_run(env);
    stop_now(env, log)?;
    if let Some(before) = &before {
        find_place(env, &maps, &before.map, true, log);
    }
    follow_the_vote(env, &maps, log);
    let started = start_next_map(env, maps.len(), log);
    match (&started, &before) {
        (Ok(()), Some(before)) => goes_on_for(env, before),
        // As after a crash: nobody stopped this server on purpose, so whoever
        // looks after it tries again in a moment.
        (Err(_), Some(before)) => save_run(env, before)?,
        _ => {}
    }
    started.map(|()| true)
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_rotation_that_was_changed_goes_on_behind_the_map_that_is_on() {
        let of = |maps: &str| maps.chars().map(String::from).collect::<Vec<_>>();
        let place = |maps: &str, before: &str, noted, on: &str| place(&of(maps), &of(before), noted, on);
        assert_eq!(place("abcd", "abcd", 2, "c"), Ok(2));
        assert_eq!(place("bcd", "abcd", 2, "c"), Ok(1), "one before it was taken out");
        assert_eq!(place("dcba", "abcd", 0, "a"), Ok(3), "in another order");
        assert_eq!(place("abacd", "abac", 2, "a"), Ok(2), "it is there twice");
        assert_eq!(place("abacd", "abac", 7, "c"), Ok(3), "the number is too high");
        // Taken out: the one after it is next.
        assert_eq!(place("acd", "abcd", 1, "b"), Err(1));
        assert_eq!(place("ad", "abcd", 1, "b"), Err(1));
        assert_eq!(place("abc", "abcd", 3, "d"), Err(0));
        // Another rotation begins with its first map.
        assert_eq!(place("xyz", "abcd", 2, "c"), Err(0));
        assert_eq!(place("xyz", "", 2, "c"), Err(0));
        // One of a vote, which was in no rotation.
        assert_eq!(place("abc", "abc", 1, "v"), Err(0));
    }
}

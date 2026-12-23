//! The checklist: what is in place and what is still missing.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckState {
    Ok,
    /// Not done yet, but Setup can do it by itself.
    Todo,
    /// Needs the user (install something, choose a folder).
    Missing,
    /// Steam is at it.
    Coming,
    Info,
}

#[derive(Debug, Clone)]
pub struct Check {
    pub name: &'static str,
    pub state: CheckState,
    pub detail: String,
}

pub(super) fn zm_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.contains("zm_") && (n.ends_with(".ff") || n.ends_with(".fd"))
}

pub(super) fn list_zm_files(zone: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(zone)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|n| zm_file(n))
        .collect();
    v.sort();
    v
}

pub(super) fn missing_required(zone: &Path) -> Vec<&'static str> {
    ZM_REQUIRED.iter().copied().filter(|f| !zone.join(f).is_file()).collect()
}

/// The Zombies files that every map needs are in this folder of the game or the server.
pub fn has_zombies(folder: &Path) -> bool {
    missing_required(&folder.join("zone")).is_empty()
}

/// Official Zombies maps whose files are in `zone`, as (name, title).
pub fn installed_maps(zone: &Path) -> Vec<(&'static str, &'static str)> {
    OFFICIAL_MAPS.iter().copied().filter(|(n, _)| zone.join(format!("{n}.ff")).is_file()).collect()
}

pub(super) fn client_source(env: &Env) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(g) = &env.game_dir {
        candidates.push(g.join(CLIENT_EXE));
    }
    if let Some(s) = &env.steam_server_dir {
        candidates.push(s.join(CLIENT_EXE));
    }
    candidates.into_iter().find(|p| p.is_file() && norm(p) != norm(&env.client_exe()))
}

/// What is ready and what is not. Shown by the window app and `bsm status`.
pub fn checks(env: &Env) -> Vec<Check> {
    use CheckState::*;
    let mut out = Vec::new();

    out.push(match env.libraries.len() {
        0 => Check { name: "Steam", state: Info, detail: "not found on this PC".into() },
        n => Check {
            name: "Steam",
            state: Ok,
            detail: format!(
                "{n} librar{}: {}",
                if n == 1 { "y" } else { "ies" },
                env.libraries.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ")
            ),
        },
    });

    let game_comes = steam::unfinished_app(&env.libraries, steam::APP_BO3).is_some();
    out.push(match &env.game_dir {
        _ if game_comes => Check {
            name: "Black Ops III",
            state: Coming,
            detail: "Steam has not finished installing it yet (see Downloads in Steam)".into(),
        },
        Some(g) => Check { name: "Black Ops III", state: Ok, detail: g.display().to_string() },
        None => Check {
            name: "Black Ops III",
            state: Missing,
            detail: "not found. Install it in Steam, or choose its folder.".into(),
        },
    });

    out.push(if env.has_server_files() {
        Check { name: "Server files", state: Ok, detail: env.server_dir.display().to_string() }
    } else if env.steamcmd_stopped_early() && env.steam_server_dir.is_none() {
        Check {
            name: "Server files",
            state: Missing,
            detail: "the download did not finish. Press \"Download with steamcmd\" again: it goes on where it stopped."
                .into(),
        }
    } else if steam::unfinished_app(&env.libraries, steam::APP_BO3_SERVER).is_some() {
        Check {
            name: "Server files",
            state: Coming,
            detail: "Steam has not finished installing them yet (see Downloads in Steam)".into(),
        }
    } else if let Some(s) = &env.steam_server_dir {
        Check {
            name: "Server files",
            state: Todo,
            detail: format!("will be taken from {} at {}", env.source_name(), s.display()),
        }
    } else {
        Check {
            name: "Server files",
            state: Missing,
            detail: "not on this PC. Use \"Install through Steam\" or \"Download with steamcmd\".".into(),
        }
    });

    // While BOIII updates itself, its program has another name.
    out.push(if env.client_exe().is_file() || outdated_exe(env).is_file() {
        Check { name: "BOIII client", state: Ok, detail: env.client_exe().display().to_string() }
    } else if client_is_gone(env) {
        let detail = "was in the server folder and is gone. An antivirus program may have removed it.";
        Check { name: "BOIII client", state: Todo, detail: detail.into() }
    } else if let Some(src) = client_source(env) {
        Check { name: "BOIII client", state: Todo, detail: format!("will be copied from {}", src.display()) }
    } else {
        Check {
            name: "BOIII client",
            state: Todo,
            detail: "will be downloaded from the BOIII project's release page".into(),
        }
    });

    let zone = env.zone_dir();
    let have = list_zm_files(&zone).len();
    let missing = missing_required(&zone);
    let damaged = damaged_files(env, None);
    out.push(if !damaged.is_empty() {
        Check {
            name: "Zombies files",
            state: Missing,
            detail: format!(
                "damaged: {}. Press \"Repair files\".",
                damaged
                    .iter()
                    .map(|p| p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    } else if have > 0 && missing.is_empty() {
        let maps: Vec<&str> = installed_maps(&zone).iter().map(|(_, t)| *t).collect();
        Check {
            name: "Zombies files",
            state: Ok,
            detail: format!(
                "{have} files; maps: {}",
                if maps.is_empty() { "none".into() } else { maps.join(", ") }
            ),
        }
    } else if env.game_dir.as_ref().is_some_and(|game| !game_comes && !has_zombies(game)) {
        Check {
            name: "Zombies files",
            state: Missing,
            detail: "not in your Black Ops III. Switch Zombies on in the game's properties in Steam (DLC)."
                .into(),
        }
    } else if game_comes || env.game_dir.is_some() {
        Check {
            name: "Zombies files",
            state: Todo,
            detail: "will be copied from your Black Ops III install".into(),
        }
    } else {
        Check {
            name: "Zombies files",
            state: Missing,
            detail: format!("missing ({}) and Black Ops III was not found", missing.join(", ")),
        }
    });

    let found = env.content();
    let workshop_maps = found.maps.iter().filter(|m| m.kind == content::Kind::WorkshopMap).count();
    out.push(Check {
        name: "Workshop",
        state: Info,
        detail: format!(
            "{workshop_maps} Zombies map{} and {} mod{} found",
            if workshop_maps == 1 { "" } else { "s" },
            found.mods.len(),
            if found.mods.len() == 1 { "" } else { "s" }
        ),
    });
    out.push(match content::select_list(&found, &env.settings.play_list(), &env.settings.mod_id) {
        Result::Ok(sel) => Check {
            name: "Selected",
            state: if sel.missing.is_empty() { Ok } else { Info },
            detail: format!(
                "{}{}{}{}",
                sel.map.label(),
                if sel.more.is_empty() {
                    String::new()
                } else {
                    format!(
                        " then {}",
                        sel.more.iter().map(|m| m.name.as_str()).collect::<Vec<_>>().join(", ")
                    )
                },
                sel.mod_item.as_ref().map(|m| format!(" + mod {}", m.label())).unwrap_or_default(),
                match sel.missing.join(", ") {
                    none if none.is_empty() => none,
                    missing => format!(" (without {missing}: not on this PC any more)"),
                }
            ),
        },
        Err(e) if env.has_server_files() || env.game_dir.is_some() => {
            Check { name: "Selected", state: Missing, detail: e.to_string() }
        }
        Err(_) => Check {
            name: "Selected",
            state: Todo,
            detail: format!("{} (checked after the files are in place)", env.settings.map),
        },
    });

    out.push(if env.cfg_path().is_file() {
        Check { name: "Server config", state: Ok, detail: env.cfg_path().display().to_string() }
    } else {
        Check { name: "Server config", state: Todo, detail: "will be written".into() }
    });

    let extras = options_in_words(&env.settings);
    out.push(Check {
        name: "Extras",
        state: Info,
        detail: if extras.is_empty() { "off (normal game)".into() } else { extras.join(", ") },
    });

    out.push(if boiii_files::missing(&env.boiii_dir) {
        Check {
            name: "BOIII data",
            state: Info,
            detail: "not there yet. Setup and the first start download it (8 MB).".into(),
        }
    } else {
        Check { name: "BOIII data", state: Ok, detail: env.boiii_dir.join("data").display().to_string() }
    });
    if let Some(little) = crate::room::little(env).filter(|_| env.has_server_files()) {
        out.push(Check { name: "Free space", state: Missing, detail: little });
    }
    out
}

/// What is not as in the normal game, in a few words each.
pub fn options_in_words(s: &Settings) -> Vec<String> {
    let mut extras = Vec::new();
    if s.menu {
        extras.push(format!("menu for {}", crate::trusted::who(s)));
    }
    if s.god_all {
        extras.push("god mode for all".into());
    }
    if s.ammo_all {
        extras.push("infinite ammo for all".into());
    }
    if s.start_points > 0 {
        extras.push(format!("{} start points", s.start_points));
    }
    if s.start_perks {
        extras.push("all perks at start".into());
    }
    if s.instakill_all {
        extras.push("insta-kill".into());
    }
    if s.double_points {
        extras.push("double points".into());
    }
    if s.keep_perks {
        extras.push("perks kept when down".into());
    }
    extras.extend(s.rules.summary());
    if s.max_players > 4 {
        extras.push(format!("up to {} players", s.max_players));
    }
    if !s.script_mods.is_empty() {
        extras.push(format!("script mods: {}", s.script_mods.join(", ")));
    }
    extras
}

pub fn format_checks(checks: &[Check]) -> String {
    checks
        .iter()
        .map(|c| {
            let mark = match c.state {
                CheckState::Ok => "[ OK ]",
                CheckState::Todo => "[todo]",
                CheckState::Coming => "[wait]",
                CheckState::Missing => "[ !! ]",
                CheckState::Info => "[info]",
            };
            format!("{mark} {:<14} {}", c.name, c.detail)
        })
        .collect::<Vec<_>>()
        .join("\r\n")
}

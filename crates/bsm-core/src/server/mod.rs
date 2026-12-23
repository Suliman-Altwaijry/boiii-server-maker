//! Prepares the server folder, writes the config and starts/stops the server.
//!
//! * [`env`]: where things are on this PC ([`Env`]).
//! * [`checks`]: the checklist shown on the Setup page and by `bsm status`.
//! * [`setup`]: getting every file in place ([`run_setup`]).
//! * [`config`]: the generated `.cfg` and the in-game scripts.
//! * [`rotation`]: map rotations this program drives itself.
//! * [`lifecycle`]: start, status and stop of the server process.
//! * [`seen`]: what a window remembers of the server that it watches.
//!
//! Everything public is re-exported here, so callers just use `server::start`.

use crate::content::{self, Content, Selection};
use crate::error::{io_ctx, Error, Result};
use crate::fsutil::{self, size_text};
use crate::game_crash::{self, GameCrash};
use crate::game_error::{self, GameError};
use crate::left_out::{self, Cause, LeftOut, Part};
use crate::next_step::{files_at_hand, Step};
use crate::paths::norm;
use crate::rcon::Rcon;
use crate::script_errors::{self, ScriptError};
use crate::settings::Settings;
use crate::steam::{self, SERVER_EXE, SERVER_SUBDIR};
use crate::{antivirus, autopilot, boiii_files, net, proc, script_mods, server_log, servers};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::net::Ipv4Addr;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CLIENT_EXE: &str = "boiii.exe";
/// Config written by this tool. Overwritten on every setup/start.
pub const CFG_NAME: &str = "servermaker_zm.cfg";
/// The user's own extra settings. Created once, never overwritten.
pub const CUSTOM_CFG_NAME: &str = "servermaker_custom.cfg";
/// Files every Zombies map needs.
pub const ZM_REQUIRED: [&str; 4] = ["zm_patch.ff", "zm_common.ff", "zm_levelcommon.ff", "zm_common.fd"];

pub use crate::content::OFFICIAL_MAPS;

/// The in-game mod menu and start options (written into the server folder
/// only while one of its options is switched on).
pub const MENU_SCRIPT: &str = include_str!("../../assets/servermaker_menu.gsc");
pub const MENU_SCRIPT_REL: &str = r"boiii\custom_scripts\zm\servermaker_menu.gsc";
/// House rules (see [`crate::rules`]); in place while one of them is on.
pub const RULES_SCRIPT: &str = include_str!("../../assets/servermaker_rules.gsc");
pub const RULES_SCRIPT_REL: &str = r"boiii\custom_scripts\zm\servermaker_rules.gsc";
/// What Zombies needs for five to eight players; in place while the server has
/// room for that many.
pub const PLAYERS_SCRIPT: &str = include_str!("../../assets/servermaker_players.gsc");
pub const PLAYERS_SCRIPT_REL: &str = r"boiii\custom_scripts\zm\servermaker_players.gsc";
/// The same for functions that only one map has; other maps go on without them.
pub const PLAYERS_MAPS_SCRIPT: &str = include_str!("../../assets/servermaker_players_maps.gsc");
pub const PLAYERS_MAPS_SCRIPT_REL: &str = r"boiii\custom_scripts\zm\servermaker_players_maps.gsc";
/// It calls functions of Shangri-La, so it lies in the folder of that map: on
/// any other map BOIII could not load it.
pub const PLAYERS_TEMPLE_SCRIPT: &str = include_str!("../../assets/servermaker_players_temple.gsc");
pub const PLAYERS_TEMPLE_SCRIPT_REL: &str = r"boiii\custom_scripts\zm_temple\servermaker_players_temple.gsc";
/// Community lobby script from the BOIII server configuration: it makes
/// `sv_skip_lobby` load the map from `sv_maprotation`. Written only if the
/// server folder has none.
pub const LOBBY_SCRIPT: &str = include_str!("../../assets/server_lobby_selector.lua");
pub const LOBBY_SCRIPT_REL: &str = r"boiii\lobby_scripts\server_lobby_selector\__init__.lua";

pub(super) const CREATE_NO_WINDOW: u32 = 0x0800_0000;
pub(super) const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

mod checks;
mod config;
mod env;
mod lifecycle;
pub mod live;
mod output;
pub mod probe;
mod rotation;
mod seen;
mod setup;
#[cfg(test)]
mod tests;
mod vote;
pub use vote::voted_out;

pub use checks::*;
pub(crate) use config::own_scripts;
pub use config::*;
pub use env::*;
pub use lifecycle::*;
pub use output::{keep_output_if_asked, remove_output_helper};
pub use rotation::*;
pub use seen::Seen;
pub use setup::*;

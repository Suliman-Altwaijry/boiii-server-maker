//! Core logic of Boiii Server Maker: find Steam and Black Ops III, prepare a
//! BOIII dedicated server folder, write its config, and start/stop/query it.
//!
//! Nothing in here contains a fixed drive letter, user name or Steam library
//! path. Locations are discovered at run time (registry, `libraryfolders.vdf`)
//! and the tool's own data lives in the per-user app data folder.

mod adapters;
pub mod antivirus;
pub mod automation;
pub mod autopilot;
pub mod autostart;
pub mod background;
pub mod backup;
pub mod boiii_files;
pub mod boiii_version;
pub mod caretaker;
pub mod changes;
pub mod content;
pub mod crash;
pub mod departures;
pub mod discord;
pub mod download;
pub mod error;
pub mod event;
pub mod firewall;
pub mod fsutil;
pub mod game;
pub mod game_crash;
pub mod game_error;
pub mod hours;
pub mod icon;
pub mod install;
pub mod joining;
pub mod lag;
pub mod lag_watch;
pub mod left_out;
mod natpmp;
pub mod net;
pub mod netcheck;
pub mod newer;
pub mod next_step;
pub mod paths;
pub mod payload;
pub mod phone;
pub mod plain_path;
pub mod presets;
pub mod proc;
pub mod public;
pub mod rcon;
pub mod reached;
pub mod records;
pub(crate) mod renewal;
pub mod report;
pub mod room;
pub mod router;
pub mod rules;
pub mod saves;
pub mod scores;
pub mod script_errors;
pub mod script_mods;
pub mod sent_invite;
pub mod server;
pub mod server_log;
pub mod servers;
pub mod settings;
pub mod signal;
pub mod steam;
pub mod steamcmd;
pub mod tray;
pub mod trusted;
pub mod tunnel;
pub mod update;
pub mod vdf;
pub mod visits;
mod vpn;
pub mod week;
pub mod window_icon;

pub use error::{Error, Result};

pub const APP_NAME: &str = "BoiiiServerMaker";
pub const APP_TITLE: &str = "Boiii Server Maker";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

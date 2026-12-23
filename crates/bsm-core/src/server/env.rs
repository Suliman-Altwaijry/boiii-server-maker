//! [`Env`]: where everything is on this PC, together with the user's settings.

use super::*;

/// Everything discovered about this PC plus the user's settings.
#[derive(Debug, Clone)]
pub struct Env {
    pub settings: Settings,
    pub data_dir: PathBuf,
    pub libraries: Vec<PathBuf>,
    /// Black Ops III folder (source of the Zombies files).
    pub game_dir: Option<PathBuf>,
    /// Dedicated server installed through the Steam client, if any. For a
    /// further server on this PC also the files that the first one has.
    pub steam_server_dir: Option<PathBuf>,
    /// Folder the server runs from.
    pub server_dir: PathBuf,
    /// Folder where BOIII itself keeps its files.
    pub boiii_dir: PathBuf,
    /// After a crash: the map to begin with, instead of the first one of the
    /// settings. The rotation goes on from there.
    pub first_map: Option<String>,
}

impl Env {
    /// Looks at the real PC.
    pub fn discover(settings: Settings) -> Env {
        Env::new(settings, crate::paths::data_dir(), steam::libraries())
    }

    pub fn new(settings: Settings, data_dir: PathBuf, libraries: Vec<PathBuf>) -> Env {
        let game_dir = settings
            .game_dir
            .clone()
            .filter(|p| steam::is_game_dir(p))
            .or_else(|| steam::find_game(&libraries));
        let steam_server_dir =
            steam::find_steam_server(&libraries).or_else(|| crate::servers::files_of_the_first(&data_dir));
        let server_dir = settings.server_dir.clone().unwrap_or_else(|| default_server_dir(&data_dir));
        let boiii_dir = crate::paths::boiii_data_dir();
        Env {
            settings,
            data_dir,
            libraries,
            game_dir,
            steam_server_dir,
            server_dir,
            boiii_dir,
            first_map: None,
        }
    }

    pub fn client_exe(&self) -> PathBuf {
        self.server_dir.join(CLIENT_EXE)
    }
    pub fn zone_dir(&self) -> PathBuf {
        self.server_dir.join("zone")
    }
    pub fn cfg_path(&self) -> PathBuf {
        self.zone_dir().join(CFG_NAME)
    }
    pub fn run_file(&self) -> PathBuf {
        self.data_dir.join("server-run.json")
    }
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }
    pub fn has_server_files(&self) -> bool {
        steam::is_server_dir(&self.server_dir) && !self.steamcmd_stopped_early()
    }
    /// The source is the first server of this PC, not Steam.
    pub fn has_files_of_the_first(&self) -> bool {
        self.steam_server_dir.is_some()
            && self.steam_server_dir == crate::servers::files_of_the_first(&self.data_dir)
    }
    pub(crate) fn source_name(&self) -> &'static str {
        if self.has_files_of_the_first() {
            "the first server"
        } else {
            "the Steam install"
        }
    }
    /// steamcmd began to download the server files and did not get to the end.
    pub fn steamcmd_stopped_early(&self) -> bool {
        self.server_dir.parent().is_some_and(crate::steamcmd::stopped_early)
    }
    /// Official and workshop maps, and mods, found on this PC.
    pub fn content(&self) -> Content {
        content::scan(self.game_dir.as_deref(), &self.zone_dir(), &self.libraries)
    }
}

/// `<data>\server\UnrankedServer`: the same layout steamcmd produces.
pub fn default_server_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("server").join(SERVER_SUBDIR)
}

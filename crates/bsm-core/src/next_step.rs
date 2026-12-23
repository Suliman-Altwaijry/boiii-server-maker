//! What a new PC still needs before a server can run: only the first thing,
//! so that nobody has to find out the order from a list.

use crate::error::{Error, Result};
use crate::server::{self, Check, CheckState, Env};
use crate::steam::{self, Install};
use std::path::{Path, PathBuf};

/// How far Steam is with what a server needs.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    /// The Steam program itself is on this PC.
    pub client: bool,
    pub game: Install,
    /// The game has its Zombies files; they can be left out in Steam.
    pub zombies: bool,
    /// The dedicated server tool.
    pub tool: Install,
}

impl Look {
    /// Asks Steam's own notes only, and no other drives: quick enough to be
    /// repeated all the time.
    pub fn now(game_dir: Option<&Path>) -> Look {
        Look::at(&steam::noted_libraries(), game_dir)
    }

    fn at(libraries: &[PathBuf], game_dir: Option<&Path>) -> Look {
        let game = match Install::of_the_game(libraries) {
            // In a folder that Steam does not know of.
            Install::NotThere if game_dir.is_some() => Install::Installed,
            game => game,
        };
        let game_dir = game_dir.map(Path::to_path_buf).or_else(|| steam::find_game(libraries));
        Look {
            client: steam::has_client(),
            game,
            zombies: game_dir.is_some_and(|dir| server::has_zombies(&dir)),
            tool: Install::of_the_server(libraries),
        }
    }

    /// Something has come to its end since the look before.
    pub fn has_come(self, before: Option<Look>) -> bool {
        before.is_some_and(|before| {
            let done = |now: Install, before: Install| now == Install::Installed && before != now;
            done(self.tool, before.tool)
                || self.game_has_come(Some(before))
                || (self.game == Install::Installed && self.zombies && !before.zombies)
        })
    }

    pub fn game_has_come(self, before: Option<Look>) -> bool {
        self.game == Install::Installed && before.is_some_and(|before| before.game != self.game)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Neither the game nor Steam is there.
    Steam,
    Game,
    /// Steam is not done with the game.
    GameComes,
    /// The game is there without them.
    Zombies,
    ServerFiles,
    /// The same without Steam, or the rest of a download that was stopped.
    Steamcmd,
    ServerFilesCome,
    /// The rest is this program's work.
    Setup,
}

/// What the server folder has already.
#[derive(Debug, Default, Clone, Copy)]
struct Here {
    ready: bool,
    server_files: bool,
    zombies: bool,
    stopped_early: bool,
}

impl Here {
    fn of(env: &Env) -> Here {
        Here {
            ready: false,
            server_files: env.has_server_files() || env.has_files_of_the_first(),
            zombies: server::has_zombies(&env.server_dir),
            stopped_early: env.steamcmd_stopped_early(),
        }
    }
}

/// An error with the next step if setup cannot get everything into place,
/// because something is nowhere on this PC, or not completely.
pub fn files_at_hand(env: &Env) -> Result<()> {
    let here = Here::of(env);
    if here.server_files && here.zombies {
        return Ok(());
    }
    match Step::to_get(Look::at(&env.libraries, env.game_dir.as_deref()), here) {
        Some(step) => Err(Error::NeedFiles(step)),
        None => Ok(()),
    }
}

impl Step {
    /// What was found, and the first step; none if a server can start.
    pub fn first(env: &Env, checks: &[Check]) -> (Look, Option<Step>) {
        let needed = |c: &&Check| matches!(c.name, "Server files" | "BOIII client" | "Zombies files");
        let look = Look::at(&env.libraries, env.game_dir.as_deref());
        let ready = checks.iter().filter(needed).all(|c| c.state == CheckState::Ok);
        (look, Step::after(look, Here { ready, ..Here::of(env) }))
    }

    /// The step that setup cannot do by itself, because its files are nowhere on this PC.
    fn to_get(mut look: Look, here: Here) -> Option<Step> {
        // They can be copied, whatever else Steam is still doing with the game.
        if look.zombies {
            look.game = Install::Installed;
        }
        Step::after(look, here).filter(|step| *step != Step::Setup)
    }

    fn after(look: Look, here: Here) -> Option<Step> {
        if here.ready {
            return None;
        }
        // The game is needed for them only.
        if !here.zombies {
            match look.game {
                Install::Installing => return Some(Step::GameComes),
                Install::NotThere if look.client => return Some(Step::Game),
                Install::NotThere => return Some(Step::Steam),
                Install::Installed if !look.zombies => return Some(Step::Zombies),
                Install::Installed => {}
            }
        }
        Some(match look.tool {
            _ if here.server_files => Step::Setup,
            Install::Installed => Step::Setup,
            Install::Installing => Step::ServerFilesCome,
            _ if here.stopped_early || !look.client => Step::Steamcmd,
            Install::NotThere => Step::ServerFiles,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Step::Steam => "Get Steam and Black Ops III",
            Step::Game => "Install Black Ops III in Steam",
            Step::GameComes => "Steam is installing Black Ops III",
            Step::Zombies => "Add Zombies to Black Ops III",
            Step::ServerFiles | Step::Steamcmd => "Get the server files",
            Step::ServerFilesCome => "Steam is getting the server files",
            Step::Setup => "Put everything in its place",
        }
    }

    pub fn text(self) -> &'static str {
        match self {
            Step::Steam => {
                "The server plays with the Zombies files of your own copy of the game. Install Steam, sign in, and \
                 install Black Ops III there."
            }
            Step::Game => "The server plays with the Zombies files of your own copy of the game.",
            Step::GameComes => "It is a big game, so that takes a while.",
            Step::Zombies => {
                "The game is on this PC, but its Zombies files are not. In Steam, right-click Black Ops III in \
                 your library, choose Properties, then DLC, and switch Zombies on. If it is on already, let Steam \
                 verify the files of the game: Properties, then Installed Files."
            }
            Step::ServerFiles => "A free tool on Steam, about 5 GB. It is needed once.",
            Step::Steamcmd => {
                "A free tool on Steam, about 5 GB. It is needed once. steamcmd fetches it with your Steam login \
                 name, and goes on where it stopped if it was interrupted."
            }
            Step::ServerFilesCome => "About 5 GB. After that, setup does the rest.",
            Step::Setup => {
                "Run setup: it copies the files to where the server needs them, and gets the BOIII client from its \
                 own release page."
            }
        }
    }

    /// The way to it from a terminal, if there is one.
    pub fn command(self) -> Option<String> {
        match self {
            Step::Game => Some(format!("start steam://install/{}", steam::APP_BO3)),
            Step::ServerFiles => Some(format!("start steam://install/{}", steam::APP_BO3_SERVER)),
            Step::Steamcmd => Some("bsm fetch-server --steam-user YOUR_STEAM_LOGIN".into()),
            Step::Setup => Some("bsm setup".into()),
            _ => None,
        }
    }

    /// Nothing to do but wait: Steam is at it.
    pub fn is_waiting(self) -> bool {
        matches!(self, Step::GameComes | Step::ServerFilesCome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Install::{Installed, Installing};

    #[test]
    fn a_new_pc_gets_one_step_after_the_other() {
        let (mut pc, mut here) = (Look::default(), Here::default());
        assert_eq!(Step::after(pc, here), Some(Step::Steam));
        pc.client = true;
        assert_eq!(Step::after(pc, here), Some(Step::Game));
        pc.game = Installing;
        assert_eq!(Step::after(pc, here), Some(Step::GameComes));
        pc.game = Installed;
        assert_eq!(Step::after(pc, here), Some(Step::Zombies), "setup would find nothing to copy");
        pc.zombies = true;
        assert_eq!(Step::after(pc, here), Some(Step::ServerFiles));
        pc.tool = Installing;
        assert_eq!(Step::after(pc, here), Some(Step::ServerFilesCome));
        pc.tool = Installed;
        assert_eq!(Step::after(pc, here), Some(Step::Setup), "setup copies them");
        here = Here { server_files: true, zombies: true, ..here };
        assert_eq!(Step::after(pc, here), Some(Step::Setup), "the client is still missing");
        here.ready = true;
        assert_eq!(Step::after(pc, here), None);
    }

    #[test]
    fn a_server_with_its_own_files_does_not_need_the_game() {
        let here = Here { zombies: true, server_files: true, ..Default::default() };
        assert_eq!(Step::after(Look::default(), here), Some(Step::Setup));
        let here = Here { ready: true, ..here };
        assert_eq!(Step::after(Look { game: Installing, ..Default::default() }, here), None);
    }

    #[test]
    fn without_steam_the_files_come_with_steamcmd() {
        let pc = Look { game: Installed, zombies: true, ..Default::default() };
        assert_eq!(Step::after(pc, Here::default()), Some(Step::Steamcmd));
        let stopped = Here { stopped_early: true, ..Default::default() };
        assert_eq!(Step::after(Look { client: true, ..pc }, stopped), Some(Step::Steamcmd));
        let steam_has_them = Look { client: true, tool: Installed, ..pc };
        assert_eq!(Step::after(steam_has_them, stopped), Some(Step::Setup), "no need to download them again");
    }

    #[test]
    fn a_start_is_only_held_up_by_what_is_nowhere() {
        let pc = Look { client: true, game: Installing, zombies: false, tool: Installed };
        assert_eq!(Step::to_get(pc, Here::default()), Some(Step::GameComes));
        // Steam can be busy with other parts of the game.
        assert_eq!(Step::to_get(Look { zombies: true, ..pc }, Here::default()), None);
        let both = Look { zombies: true, tool: Installing, ..pc };
        assert_eq!(Step::to_get(both, Here::default()), Some(Step::ServerFilesCome));
        let here = Here { server_files: true, zombies: true, ..Default::default() };
        assert_eq!(Step::to_get(Look::default(), here), None, "a server that has all needs neither");
    }

    #[test]
    fn what_has_come_is_said_once() {
        let none = Look::default();
        let tool = Look { tool: Installed, ..none };
        assert!(tool.has_come(Some(Look { tool: Installing, ..none })));
        assert!(tool.has_come(Some(none)), "between two looks");
        assert!(!tool.has_come(Some(tool)), "said already");
        assert!(!tool.has_come(None), "it was there before this window");
        assert!(!Look { tool: Installing, ..none }.has_come(Some(none)));

        let game = Look { game: Installed, ..none };
        assert!(game.has_come(Some(none)) && game.game_has_come(Some(none)));
        let zombies = Look { zombies: true, ..game };
        assert!(zombies.has_come(Some(game)) && !zombies.game_has_come(Some(game)));
        assert!(!Look { game: Installing, zombies: true, ..none }.has_come(Some(none)), "not done yet");
    }
}

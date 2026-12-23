//! Setup tab: the checklist, getting the server files, and folder choices.

use crate::actions::Action;
use crate::pages::{server_name, state_dot};
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::fsutil::size_text;
use bsm_core::next_step::Step;
use bsm_core::saves;
use bsm_core::server::{Check, CheckState, State};
use bsm_core::servers;
use bsm_core::steam::{Install, APP_BO3};
use bsm_core::update;
use eframe::egui::{self, RichText};

const REPAIR_HINT: &str = "Compares every game file with its source and replaces damaged ones. \
    Use it if the server stays at \"loading the map\".";

const SHARE_HINT: &str = "If both folders are on the same drive, the server uses the game's own files: no waiting \
    for copies, and many GB less. After a change, \"Repair files\" above does the same with those already there.";

const SERVER_TOOL: &str =
    "The free Steam tool \"Call of Duty: Black Ops III - Unranked Dedicated Server\". Needed once.";

const STEAM_PAGE: &str = "https://store.steampowered.com/about/";

const EASIEST: &str = "Easiest. This window tells you when Steam has finished.";

const INSTALLING: &str =
    "Steam has not finished yet: see Downloads in Steam. This window tells you when it has.";

const STEAMCMD_HINT: &str = "Without the Steam client: steamcmd. Only your login name goes here; \
    the password is typed in steamcmd's own window.";

const CHANGES_HINT: &str =
    "Changed something by mistake? Undo sets it back, and leaves everything else as it is.";

const TEST_HINT: &str = "Takes ten seconds, and nobody in the game notices it: do changes reach the game at \
    once, do the scripts run, can games be saved, are players known by their id?";

const BACKUP_HINT: &str = "One file with your settings, presets, scores, saved games, bans and script mods: for a \
    new PC, or for the day when Windows is installed again. The game and the server files are not in it; they come \
    from Steam.";

const SERVERS_HINT: &str = "For example one with mods and one without. Each has a port, settings, scores and players of \
    its own, and a window of its own; they can run at the same time. The files of the game are shared, so another one \
    takes little room.";

const ALL_IN_IT: &str = "All servers of this PC are in it.";
const THIS_IN_IT: &str = "Only this server is in it. In the window of the first server, all of them are.";

/// So many changes are shown at first, and so many lines of each.
const FEW_CHANGES: usize = 5;
const FEW_LINES: usize = 3;

/// Icon, colour and short label for a checklist entry.
fn check_badge(state: CheckState) -> (char, egui::Color32, &'static str) {
    match state {
        CheckState::Ok => (icons::DONE, GOOD, "OK"),
        CheckState::Todo => (icons::TODO, ACCENT, "Setup does it"),
        CheckState::Coming => (icons::DOWNLOAD, ACCENT, "Steam does it"),
        CheckState::Missing => (icons::ERROR, BAD, "Needs you"),
        CheckState::Info => (icons::INFO, MUTED, "Info"),
    }
}

/// A path in a grid cell, cut off with "..." when it does not fit.
fn path_label(ui: &mut egui::Ui, text: String) {
    ui.add(egui::Label::new(RichText::new(text).monospace().size(13.0)).truncate());
}

impl App {
    pub(crate) fn setup_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if let Some(step) = self.discovery.next.filter(|_| self.discovered) {
            card(ui, icons::CONTINUE, "Next step", |ui| self.next_step_card(ui, step, actions));
        }
        card(ui, icons::DONE, "Checklist", |ui| self.checklist_card(ui, actions));
        if !self.changes.is_empty() {
            card(ui, icons::HISTORY, "Last changes", |ui| self.changes_card(ui, actions));
        }
        card(ui, icons::DOWNLOAD, "Server files", |ui| self.server_files_card(ui, actions));
        card(ui, icons::FOLDER, "Folders", |ui| self.folders_card(ui, actions));
        card(ui, icons::SAVE, "Backup", |ui| self.backup_card(ui, actions));
        card(ui, icons::HOST, "Several servers on this PC", |ui| self.servers_card(ui, actions));
        card(ui, icons::REFRESH, "New versions of this app", |ui| self.update_card(ui, actions));
    }

    /// The first thing that is missing, and the button for it.
    fn next_step_card(&mut self, ui: &mut egui::Ui, step: Step, actions: &mut Vec<Action>) {
        ui.label(RichText::new(step.title()).size(16.0).strong().color(egui::Color32::WHITE));
        muted(ui, step.text());
        // The way for people without Steam is shown further down.
        let meanwhile = step == Step::GameComes
            && self.discovery.steam.client
            && self.discovery.steam.tool == Install::NotThere;
        if meanwhile {
            muted(ui, "The server files, a free tool of about 5 GB, can come at the same time.");
        }
        if step != Step::Setup {
            muted(ui, "This window notices by itself when it is done.");
        }
        ui.add_space(6.0);
        let idle = self.busy.is_none();
        let main =
            |ui: &mut egui::Ui, icon, label| big_button(ui, icon, label, ACCENT_BUTTON, idle).clicked();
        ui.horizontal(|ui| {
            match step {
                Step::Steam if main(ui, icons::OPEN, "Open Steam's website") => {
                    actions.push(Action::OpenUrl(STEAM_PAGE.into()));
                }
                Step::Game if main(ui, icons::DOWNLOAD, "Install in Steam") => {
                    actions.push(Action::OpenUrl(format!("steam://install/{APP_BO3}")));
                }
                Step::ServerFiles if main(ui, icons::DOWNLOAD, "Install through Steam") => {
                    actions.push(Action::SteamInstall);
                }
                Step::Zombies if main(ui, icons::OPEN, "Open its properties") => {
                    actions.push(Action::OpenUrl(format!("steam://gameproperties/{APP_BO3}")));
                }
                Step::GameComes if meanwhile && main(ui, icons::DOWNLOAD, "Get the server files too") => {
                    actions.push(Action::SteamInstall);
                }
                Step::Setup if main(ui, icons::SETUP, "Run setup") => actions.push(Action::Setup),
                Step::Steamcmd => self.steamcmd_row(ui, actions),
                _ => {}
            }
            if step.is_waiting() && button(ui, icons::DOWNLOAD, "Steam's downloads").clicked() {
                actions.push(Action::OpenUrl("steam://open/downloads".into()));
            }
            if matches!(step, Step::Steam | Step::Game) {
                let hint = "For a copy of the game that Steam does not know of on this PC.";
                let choose = button_if(ui, idle, icons::FOLDER, "Choose the game's folder");
                if choose.on_hover_text(hint).clicked() {
                    actions.push(Action::PickGameDir);
                }
            }
        });
    }

    fn steamcmd_row(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let login = egui::TextEdit::singleline(&mut self.settings.steam_user)
            .desired_width(220.0)
            .hint_text(example("Steam login name"));
        named(ui.add(login), "Steam login name");
        if button_if(ui, self.busy.is_none(), icons::CONSOLE, "Download with steamcmd").clicked() {
            actions.push(Action::Steamcmd);
        }
    }

    /// What was changed in the settings, to set one of it back.
    fn changes_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, CHANGES_HINT);
        let title = |name: &str| match self.discovery.mods.iter().find(|m| m.id == name) {
            Some(found) => found.title.clone(),
            None => self.discovery.map_title(name),
        };
        let shown = if self.all_changes { self.changes.len() } else { FEW_CHANGES };
        for change in self.changes.iter().take(shown) {
            let lines = change.lines(&title);
            let undone = change.is_undone(&self.settings);
            inset(ui, |ui| {
                ui.horizontal(|ui| {
                    let width = ui.available_width() - 230.0;
                    ui.vertical(|ui| {
                        ui.set_width(width);
                        let (first, rest) = lines.split_at(lines.len().min(FEW_LINES));
                        for line in first {
                            ui.add(egui::Label::new(line).truncate());
                        }
                        if !rest.is_empty() {
                            let more =
                                ui.label(RichText::new(format!("and {} more", rest.len())).color(MUTED));
                            more.on_hover_text(rest.join("\n"));
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if undone { "As before" } else { "Undo" };
                        let undo = button_if(ui, !undone && self.busy.is_none(), icons::UNDO, label);
                        if named(undo, &format!("{label}: {}", lines.join(", "))).clicked() {
                            actions.push(Action::Undo(change.clone()));
                        }
                        muted(ui, &saves::age_text(change.when));
                    });
                });
            });
        }
        if self.changes.len() > FEW_CHANGES {
            let label = if self.all_changes { "Show less" } else { "Show all" };
            if ui.small_button(label).clicked() {
                self.all_changes = !self.all_changes;
            }
        }
    }

    fn backup_card(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, BACKUP_HINT);
        if !self.servers.is_empty() {
            muted(ui, if servers::current().is_none() { ALL_IN_IT } else { THIS_IN_IT });
        }
        ui.horizontal(|ui| {
            let idle = self.busy.is_none();
            if button_if(ui, idle, icons::SAVE, "Save a backup").clicked() {
                actions.push(Action::SaveBackup);
            }
            let restore = button_if(ui, idle && !self.running(), icons::HISTORY, "Restore a backup");
            let why_not = "Stop the server first: it writes into the files that are replaced.";
            if restore.on_disabled_hover_text(why_not).clicked() {
                actions.push(Action::RestoreBackup);
            }
        });
    }

    fn servers_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, SERVERS_HINT);
        let this = servers::current();
        for server in &self.servers {
            let name = server_name(server);
            let here = server.name == this;
            egui::Frame::none()
                .fill(WELL)
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        state_dot(ui, server.state);
                        ui.label(RichText::new(name).strong());
                        muted(ui, &format!("{}, port {}", server.state.word(), server.port));
                        if server.title != name {
                            muted(ui, &server.title);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if let Some(gone) = server.name.as_ref().filter(|_| !here) {
                                let idle = self.busy.is_none() && server.state == State::Stopped;
                                let delete = icon_button(ui, idle, icons::DELETE, "Remove this server");
                                if named(delete, &format!("Remove the server {name}")).clicked() {
                                    actions.push(Action::RemoveServer(gone.clone()));
                                }
                            }
                            let label = if here { "This one" } else { "Open" };
                            let open = button_if(ui, !here, icons::OPEN, label);
                            if named(open, &format!("{label}: the server {name}")).clicked() {
                                actions.push(Action::OpenServer(server.name.clone()));
                            }
                        });
                    });
                });
        }
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut self.new_server)
                .desired_width(260.0)
                .char_limit(24)
                .hint_text(example("Name for another server"));
            let field = named(ui.add(field), "Name for another server");
            let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let hint = "It begins with the settings of this one, and its window opens.";
            let add = button_if(ui, self.busy.is_none(), icons::ADD, "Add server").on_hover_text(hint);
            if add.clicked() || enter {
                actions.push(Action::AddServer);
            }
        });
    }

    fn update_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if let Some(version) = &self.update {
            let how = if self.installed { update::WHAT_HAPPENS } else { update::HOW };
            muted_beside(ui, &format!("Version {version} is out. {how}"));
        }
        let hint = "Asks GitHub for the newest version number. GitHub sees this PC's internet address, as \
                    every website does, and the name of this app. Nothing is installed.";
        switch_row(ui, &mut self.settings.look_for_updates, "Look once a day", hint);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let free = self.busy.is_none();
            let get = if self.installed { "Install it" } else { "Get it" };
            if self.update.is_some() && button_if(ui, free, icons::DOWNLOAD, get).clicked() {
                actions.push(Action::GetUpdate);
            }
            if self.update.is_some() && self.installed && button(ui, icons::OPEN, "What is new").clicked() {
                actions.push(Action::OpenUrl(update::page()));
            }
            if button_if(ui, free, icons::SEARCH, "Look now").clicked() {
                actions.push(Action::LookForUpdate);
            }
        });
    }

    fn checklist_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        if !self.discovered {
            muted(ui, "Checking this PC...");
        }
        egui::Grid::new("checks").num_columns(3).spacing([14.0, 8.0]).show(ui, |ui| {
            for check in &self.discovery.checks {
                checklist_row(ui, check);
            }
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            // On a new PC it is the last step, with its own button above.
            let setup = match self.discovery.next {
                None => big_button(ui, icons::SETUP, "Run setup", ACCENT_BUTTON, idle),
                Some(_) => button_if(ui, idle, icons::SETUP, "Run setup"),
            };
            if setup.clicked() {
                actions.push(Action::Setup);
            }
            let again = button_if(ui, idle, icons::REFRESH, "Check again");
            if again.on_hover_text("Also with F5, on every page").clicked() {
                actions.push(Action::Refresh);
            }
            let repair = button_if(ui, idle && !self.running(), icons::REPAIR, "Repair files");
            if repair.on_hover_text(REPAIR_HINT).clicked() {
                actions.push(Action::Repair);
            }
            if self.settings.guide_done && button(ui, icons::STAR, "First steps").clicked() {
                self.settings.guide_done = false;
                actions.push(Action::GoTo(crate::Tab::Host));
            }
        });
        if self.running() {
            ui.horizontal(|ui| {
                if button_if(ui, idle, icons::SEARCH, "Test the running server").clicked() {
                    actions.push(Action::TestServer);
                }
                muted_beside(ui, TEST_HINT);
            });
        }
    }

    fn server_files_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        let installing = self.discovery.steam.tool == Install::Installing;
        muted(ui, SERVER_TOOL);
        ui.horizontal(|ui| {
            if button_if(ui, idle, icons::DOWNLOAD, "Install through Steam").clicked() {
                actions.push(Action::SteamInstall);
            }
            muted_beside(ui, if installing { INSTALLING } else { EASIEST });
        });

        ui.separator();
        muted(ui, STEAMCMD_HINT);
        ui.horizontal(|ui| self.steamcmd_row(ui, actions));
    }

    fn folders_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        let server_dir = &self.discovery.server_dir;
        let mut row = |ui: &mut egui::Ui, name: &str, dir: Option<&std::path::PathBuf>, change: Action| {
            ui.label(name);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let open = button_if(ui, dir.is_some_and(|d| d.is_dir()), icons::OPEN, "Open");
                if named(open, &format!("Open the folder: {name}")).clicked() {
                    actions.push(Action::Open(dir.cloned().unwrap_or_default()));
                }
                let choose = button_if(ui, idle, icons::FOLDER, "Change");
                if named(choose, &format!("Change the folder: {name}")).clicked() {
                    actions.push(change);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    path_label(ui, dir.map_or("not found".into(), |d| d.display().to_string()));
                });
            });
            ui.end_row();
        };
        egui::Grid::new("folders").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            row(ui, "Server", Some(server_dir), Action::PickServerDir);
            row(ui, "Black Ops III", self.discovery.game_dir.as_ref(), Action::PickGameDir);
        });

        ui.add_space(6.0);
        switch_row(ui, &mut self.settings.share_files, "Share the game's files", SHARE_HINT);
        if self.discovery.room_to_free > 0 && self.settings.share_files {
            let room = size_text(self.discovery.room_to_free);
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let free = button_if(ui, idle && !self.running(), icons::REPAIR, &format!("Free {room}"));
                if free.on_disabled_hover_text("Stop the server first.").clicked() {
                    actions.push(Action::Repair);
                }
                muted(ui, "The server still has copies of the game's files. This compares and shares them.");
            });
        }
        let chosen_by_hand = self.settings.server_dir.is_some() || self.settings.game_dir.is_some();
        if chosen_by_hand && button_if(ui, idle, icons::REFRESH, "Automatic folders").clicked() {
            actions.push(Action::AutoDirs);
        }
    }
}

fn checklist_row(ui: &mut egui::Ui, check: &Check) {
    let (icon, color, label) = check_badge(check.state);
    icon_label(ui, icon, label, 13.5, color);
    ui.label(RichText::new(check.name).strong());
    ui.add(egui::Label::new(RichText::new(&check.detail).color(MUTED).size(13.5)).wrap());
    ui.end_row();
}

//! Host tab: first steps, players, map, server details, rotation, saved
//! games and presets.

use super::{server_name, Picker};
use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App, Tab};
use bsm_core::content::{self, Kind};
use bsm_core::presets;
use bsm_core::saves::{self, Save};
use eframe::egui::{self, Color32, RichText, Rounding};

const PRESETS_HINT: &str =
    "A preset remembers the map, the rotation, the mods, the game rules and the cheats. For \
    another server, another PC or a friend, copy it as a code and paste that here.";

const COPY_PRESET_HINT: &str =
    "Copy as a code: one line of text for another server, another PC or a friend. Your \
    server's name, password and players are not in it.";

const ROTATION_HINT: &str = "Several maps one after another: when a game ends, the server loads the next \
    map, and starts again at the top after the last.";

const SEVERAL_WORKSHOP_MAPS: &str = "Several Workshop maps: joining players are only offered the download \
    of the map being played. They need the others already.";

const TOOL_ROTATES_HINT: &str = "This rotation has a Workshop map, so this program changes the map: when \
    a game ends it restarts the server on the next one. Players are dropped at the \
    change and rejoin with the same invite.";

const SAVES_HINT: &str = "Save from the mod menu in the game (Save / Load, slots 1-3), or let it save at \
    the start of every round. A save keeps the round, the power, and each player's points, weapons with \
    ammo, and perks. Doors, buildables and easter-egg progress are not saved.";

const AUTOSAVE_HINT: &str = "After a crash or a restart of the PC, the players go on from their last round. \
    The last autosaves of the three games before are kept too, if they got beyond round 4.";

const START_HINT: &str =
    "After you sign in, the server is started again in the background, public if it was \
    public. An icon near the clock shows that it runs; this window opens only if something is wrong.";

const MORE_PLAYERS_HINT: &str = "More than 4: a script on the server makes room, and players need no mod. \
    Players 5 to 8 look like one of the four characters, and see their points in a line of their own.";

const PICTURE_WIDTH: f32 = 304.0;

/// How a row of the rotation list should move.
enum RotationEdit {
    Up(usize),
    Down(usize),
    Remove(usize),
}

impl App {
    pub(crate) fn host_page(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if !self.settings.guide_done {
            self.guide_card(ui, actions);
        }
        if self.running() || !self.banned.is_empty() {
            card(ui, icons::FRIENDS, "Players", |ui| self.players_card(ui, actions));
        }
        card(ui, icons::MAP, "Map", |ui| self.map_card(ui, ctx, actions));
        card(ui, icons::HOST, "Server", |ui| self.server_card(ui, actions));
        self.rotation_card(ui, ctx);
        card(ui, icons::SAVE, "Saved games", |ui| self.saves_card(ui, actions));
        card(ui, icons::PRESET, "Presets", |ui| self.presets_card(ui, actions));
    }

    /// The way from a new PC to a game with friends, and how far it is done.
    fn guide_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if !self.discovered {
            return;
        }
        let ready = self.discovery.ready;
        let map_there = self.discovery.maps.iter().any(|m| m.name == self.settings.map);
        let map = self.discovery.map_title(&self.settings.map);
        let running = self.running();
        let joined = !self.players.is_empty();
        let files = self.discovery.next.map_or("The game's and the server's.", |step| step.title());
        let steps = [
            (ready, "Get the files", files.to_string()),
            (map_there, "Pick a map", if map_there { map } else { "Choose what you want to play.".into() }),
            (running, "Start the server", "Start server for your home, Go public for the internet.".into()),
            (joined, "Invite your friends", "They paste one command into the game.".into()),
        ];
        let Some(current) = steps.iter().position(|(done, ..)| !done) else {
            // Nobody needs a list of things that are done.
            self.settings.guide_done = true;
            return;
        };
        let mut hide = false;
        card_with(
            ui,
            icons::STAR,
            "First steps",
            |ui| hide = button(ui, icons::CLOSE, "Hide").clicked(),
            |ui| {
                for (index, (done, title, hint)) in steps.iter().enumerate() {
                    let now = current == index;
                    ui.horizontal(|ui| {
                        ui.set_height(34.0);
                        let (icon, color, words) = match (done, now) {
                            (true, _) => (icons::DONE, GOOD, "Done"),
                            (_, true) => (icons::CONTINUE, ACCENT, "Next"),
                            _ => (icons::TODO, MUTED, "Later"),
                        };
                        named(icon_label(ui, icon, "", 17.0, color), words);
                        let title = RichText::new(*title).size(15.0);
                        ui.label(if now { title.strong().color(Color32::WHITE) } else { title });
                        muted(ui, hint);
                        if !now {
                            return;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match index {
                            0 if button(ui, icons::SETUP, "Open Setup").clicked() => {
                                actions.push(Action::GoTo(Tab::Setup));
                            }
                            1 if button(ui, icons::MAP, "Choose").clicked() => {
                                self.picker = Some(Picker::Map);
                            }
                            3 if button(ui, icons::COPY, "Copy invite").clicked() => {
                                actions.push(Action::CopyInvite);
                            }
                            _ => {}
                        });
                    });
                }
            },
        );
        if hide {
            self.settings.guide_done = true;
        }
    }

    fn map_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let current = self.discovery.maps.iter().find(|m| m.name == self.settings.map).cloned();
        let rotating = !self.settings.rotation.is_empty();
        ui.horizontal_top(|ui| {
            let map = self.settings.map.clone();
            let width = (ui.available_width() * 0.4).min(PICTURE_WIDTH);
            self.map_picture(ui, ctx, &map, egui::vec2(width, width * 9.0 / 16.0));
            ui.add_space(6.0);
            ui.vertical(|ui| {
                let title = self.discovery.map_title(&map);
                ui.add(
                    egui::Label::new(RichText::new(title).size(22.0).strong().color(Color32::WHITE))
                        .truncate(),
                );
                ui.horizontal(|ui| match &current {
                    Some(item) if item.kind == Kind::WorkshopMap => {
                        chip(ui, icons::MOD, "Workshop map", MUTED);
                        let hint =
                            "Friends need this map too. BOIII offers them the download when they join.";
                        if icon_button(ui, true, icons::OPEN, hint).clicked() {
                            actions.push(Action::OpenWorkshop(item.id.clone()));
                        }
                    }
                    Some(_) => match content::add_on(&map) {
                        Some(add_on) => {
                            chip(ui, icons::GAME, &format!("DLC: {add_on}"), MUTED)
                                .on_hover_text("An add-on of the game. Every player needs it from Steam.");
                        }
                        None => {
                            chip(ui, icons::GAME, "Official map", MUTED);
                        }
                    },
                    None if self.discovered => {
                        chip(ui, icons::WARNING, "Not on this PC", WARN);
                    }
                    None => {}
                });
                ui.add_space(4.0);
                if rotating {
                    muted(ui, "A rotation is set below. The server starts on its first map.");
                } else if button(ui, icons::SWAP, "Choose another map").clicked() {
                    self.picker = Some(Picker::Map);
                }
                if self.discovery.maps.is_empty() && self.discovered {
                    let text = "No Zombies maps found. Is Black Ops III with Zombies installed?";
                    ui.label(RichText::new(text).color(WARN));
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    let shown = self.workshop_mod_title().map(|title| short(&title));
                    if button(ui, icons::MOD, &shown.unwrap_or_else(|| "No Workshop mod".into())).clicked() {
                        actions.push(Action::GoTo(Tab::Mods));
                    }
                    let scripts = self.settings.script_mods.len();
                    if scripts > 0 {
                        chip(ui, icons::DONE, &count(scripts, "script mod"), GOOD);
                    }
                });
            });
        });
    }

    fn server_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        egui::Grid::new("server").num_columns(2).spacing([14.0, 10.0]).show(ui, |ui| {
            ui.label("Name");
            let name = egui::TextEdit::singleline(&mut self.settings.server_name).desired_width(360.0);
            named(ui.add(name), "Name of the server");
            ui.end_row();

            ui.label("Password");
            ui.horizontal(|ui| {
                let password = egui::TextEdit::singleline(&mut self.settings.password)
                    .desired_width(220.0)
                    .hint_text(example("none: anyone can join"));
                named(ui.add(password), "Password");
                if icon_button(ui, true, icons::KEY, "Think of a password that is easy to type").clicked() {
                    actions.push(Action::NewPassword);
                }
            });
            ui.end_row();

            ui.label("Room for");
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for players in 1..=8u8 {
                    let selected = self.settings.max_players == players;
                    let color = if selected { Color32::WHITE } else { INK };
                    let number = RichText::new(players.to_string()).color(color);
                    let fill = if selected { ACCENT_BUTTON } else { FIELD };
                    let tile = egui::Button::new(number).fill(fill).min_size(egui::vec2(34.0, 30.0));
                    let tile = ui.add(tile);
                    let words = format!("Room for {}", count(players.into(), "player"));
                    tile.widget_info(|| {
                        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, true, selected, &words)
                    });
                    if tile.clicked() {
                        self.settings.max_players = players;
                    }
                }
                ui.add_space(4.0);
                muted(ui, "players");
            });
            ui.end_row();

            ui.label("UDP port");
            ui.horizontal(|ui| {
                let port = egui::DragValue::new(&mut self.settings.port).range(1024..=65535).speed(1);
                named(ui.add(port), "UDP port");
                let this = bsm_core::servers::current();
                let port = self.settings.port;
                let others = || self.servers.iter().filter(|server| server.name != this);
                if let Some(other) = others().find(|other| other.port == port) {
                    let free = (port..=u16::MAX).find(|port| others().all(|other| other.port != *port));
                    let text = format!("\"{}\" has this port, too.", server_name(other));
                    ui.label(RichText::new(text).color(WARN));
                    if let Some(free) =
                        free.filter(|free| button(ui, icons::SWAP, &format!("Use {free}")).clicked())
                    {
                        self.settings.port = free;
                    }
                } else {
                    muted_beside(ui, "If another program has it, the server takes the next free one.");
                }
            });
            ui.end_row();
        });
        if self.settings.max_players > 4 {
            ui.add_space(2.0);
            muted(ui, MORE_PLAYERS_HINT);
        }
        ui.add_space(6.0);
        let mut on = self.starts_with_windows;
        switch_row(ui, &mut on, "Start with Windows", START_HINT);
        if on != self.starts_with_windows {
            actions.push(Action::StartWithWindows(on));
        }
    }

    fn rotation_card(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let (mut add, mut clear) = (false, false);
        let set = !self.settings.rotation.is_empty();
        card_with(
            ui,
            icons::ROTATION,
            "Map rotation",
            |ui| {
                add = button(ui, icons::ADD, "Add maps").clicked();
                clear = set && button(ui, icons::CLOSE, "Clear").clicked();
            },
            |ui| {
                muted(ui, ROTATION_HINT);
                self.rotation_list(ui, ctx);
            },
        );
        if add {
            self.picker = Some(Picker::Rotation);
        }
        if clear {
            let before = self.settings.clone();
            self.settings.rotation.clear();
            self.toast_with_undo("The rotation was cleared", &before);
        }
    }

    fn rotation_list(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        let mut edit = None;
        let maps = self.settings.rotation.clone();
        for (i, name) in maps.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.set_height(40.0);
                ui.label(RichText::new(format!("{}.", i + 1)).color(MUTED));
                self.map_picture(ui, ctx, name, egui::vec2(64.0, 36.0));
                let there = self.discovery.maps.iter().any(|m| m.name == *name);
                ui.label(self.discovery.map_title(name));
                if !there && self.discovered {
                    chip(ui, icons::WARNING, "Not on this PC", WARN);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    let title = self.discovery.map_title(name);
                    let mut press = |enabled: bool, icon: char, what: &str| {
                        named(icon_button(ui, enabled, icon, what), &format!("{what}: {title}")).clicked()
                    };
                    if press(true, icons::CLOSE, "Take it out") {
                        edit = Some(RotationEdit::Remove(i));
                    }
                    if press(i + 1 < maps.len(), icons::DOWN, "Later") {
                        edit = Some(RotationEdit::Down(i));
                    }
                    if press(i > 0, icons::UP, "Earlier") {
                        edit = Some(RotationEdit::Up(i));
                    }
                });
            });
        }
        let rotation = &mut self.settings.rotation;
        match edit {
            Some(RotationEdit::Up(i)) => rotation.swap(i, i - 1),
            Some(RotationEdit::Down(i)) => rotation.swap(i, i + 1),
            Some(RotationEdit::Remove(i)) => {
                rotation.remove(i);
            }
            None => {}
        }
        // The server always starts on the first map of the rotation.
        if let Some(first) = self.settings.rotation.first() {
            self.settings.map = first.clone();
        }

        let is_workshop = |name: &&String| {
            self.discovery.maps.iter().any(|m| m.name == **name && m.kind == Kind::WorkshopMap)
        };
        let workshop_maps = self.settings.rotation.iter().filter(is_workshop).count();
        if workshop_maps > 1 {
            icon_label(ui, icons::WARNING, SEVERAL_WORKSHOP_MAPS, 13.5, WARN);
        }
        if self.settings.rotation.len() > 1 && workshop_maps > 0 {
            muted(ui, TOOL_ROTATES_HINT);
        }
    }

    fn saves_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, SAVES_HINT);
        switch_row(ui, &mut self.settings.autosave, "Autosave every round", AUTOSAVE_HINT);
        if !self.settings.continue_save.is_empty() {
            ui.horizontal(|ui| {
                let slot = &self.settings.continue_save;
                let round = self.saves.iter().find(|save| save.slot == *slot).map(|save| save.round);
                let round = round.map(|round| format!(", round {round}")).unwrap_or_default();
                let text = format!("The next start continues from: {}{round}.", saves::slot_name(slot));
                icon_label(ui, icons::CONTINUE, &text, 15.0, GOOD);
                if ui.small_button("New game instead").clicked() {
                    self.settings.continue_save.clear();
                }
            });
        }
        if self.saves.is_empty() {
            muted(ui, "No saved games yet.");
        }
        for save in self.saves.clone() {
            self.save_row(ui, &save, actions);
            ui.add_space(2.0);
        }
    }

    fn save_row(&self, ui: &mut egui::Ui, save: &Save, actions: &mut Vec<Action>) {
        inset(ui, |ui| {
            ui.horizontal(|ui| {
                let slot = saves::slot_name(&save.slot);
                ui.label(RichText::new(&slot).strong().color(ACCENT));
                ui.label(RichText::new(format!("Round {}", save.round)).size(17.0).strong());
                ui.label(self.discovery.map_title(&save.map));
                if save.power {
                    muted(ui, "power on");
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let delete = icon_button(ui, true, icons::DELETE, "Delete this saved game");
                    if named(delete, &format!("Delete the saved game: {slot}, round {}", save.round))
                        .clicked()
                    {
                        actions.push(Action::DeleteSave(save.slot.clone()));
                    }
                    let chosen = self.settings.continue_save == save.slot;
                    let label = if chosen { "Chosen" } else { "Continue" };
                    let take = button_if(ui, !chosen, icons::CONTINUE, label);
                    if named(take, &format!("{label}: {slot}, round {}", save.round)).clicked() {
                        actions.push(Action::ContinueSave(save.slot.clone()));
                    }
                    muted(ui, &saves::age_text(save.when));
                });
            });
            for p in &save.players {
                let (weapons, perks) = (count(p.weapons.len(), "weapon"), count(p.perks, "perk"));
                muted(ui, &format!("{}   {} points   {weapons}   {perks}", p.name, p.points));
            }
        });
    }

    fn presets_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, PRESETS_HINT);
        ui.horizontal(|ui| {
            let name = egui::TextEdit::singleline(&mut self.preset_name)
                .desired_width(320.0)
                .hint_text(example("Name for the current choices, or a code"));
            let name = named(ui.add(name), "Name for the new preset, or a code of one");
            let enter = name.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let (icon, label) = match presets::is_in(&self.preset_name) {
                true => (icons::ADD, "Add this preset"),
                false => (icons::SAVE, "Save as preset"),
            };
            if button(ui, icon, label).clicked() || enter {
                actions.push(Action::SavePreset);
            }
        });
        let current = self.settings.to_preset();
        for (name, preset) in &self.settings.presets {
            egui::Frame::none()
                .fill(WELL)
                .rounding(Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(14.0, 6.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).strong());
                        muted(ui, &self.discovery.map_title(&preset.map));
                        if !preset.script_mods.is_empty() {
                            muted(ui, &count(preset.script_mods.len(), "script mod"));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let delete = icon_button(ui, true, icons::DELETE, "Delete this preset");
                            if named(delete, &format!("Delete the preset {name}")).clicked() {
                                actions.push(Action::DeletePreset(name.clone()));
                            }
                            let copy = icon_button(ui, true, icons::COPY, COPY_PRESET_HINT);
                            if named(copy, &format!("Copy the preset {name} as a code")).clicked() {
                                actions.push(Action::CopyPreset(name.clone()));
                            }
                            let used = *preset == current;
                            let label = if used { "In use" } else { "Use" };
                            let take = button_if(ui, !used, icons::DONE, label);
                            if named(take, &format!("{label}: the preset {name}")).clicked() {
                                actions.push(Action::LoadPreset(name.clone()));
                            }
                        });
                    });
                });
        }
    }
}

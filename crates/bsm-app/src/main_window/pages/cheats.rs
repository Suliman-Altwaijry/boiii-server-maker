//! Mod menu tab: the menu in the game and switches that apply to every player.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::net;
use eframe::egui::{self, RichText};

const MENU_PLAYERS_HINT: &str = "Player names separated by commas. Leave it empty and every player on the \
    server can open the menu. In the game you can let single players in under Players.";

/// Button, what it does in the menu, and the other way to press it.
const CONTROLS: [(&str, &str, &str); 5] = [
    ("AIM + MELEE", "open and close", ""),
    ("FIRE", "down", "D-pad down, key 2"),
    ("AIM", "up", "D-pad up, key 1"),
    ("USE", "select", "D-pad right, key 4"),
    ("MELEE", "back", "D-pad left, key 3"),
];

const ARROW_KEYS_HINT: &str = "To use the arrow keys: paste it once into the game console (~). Each player \
    does this once.";

const FEATURES: [(char, &str, &str); 8] = [
    (icons::PERSON, "Player", "god mode, ammo, revive, invisible, speed, fly, third person"),
    (icons::KILLS, "Weapons", "every weapon by kind, weapon sets, Pack-a-Punch, camos"),
    (icons::STAR, "Extras", "perks, GobbleGums, power-ups, points"),
    (icons::STOP, "Zombies", "kill all, freeze, speed, insta-kill, headshots only"),
    (icons::CONTINUE, "Round", "any round with a number picker"),
    (icons::MAP, "Map", "power, doors, mystery box, game speed, places to go to"),
    (icons::FRIENDS, "Others", "everything for all players, or for one of them"),
    (icons::SAVE, "Save / Load", "round, points, weapons and perks in three slots"),
];

/// Quick picks next to the starting points field.
const START_POINT_PRESETS: [(&str, u32); 4] =
    [("Normal", 0), ("5,000", 5_000), ("30,000", 30_000), ("100,000", 100_000)];

impl App {
    pub(crate) fn cheats_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        card(ui, icons::CHEATS, "Mod menu in the game", |ui| self.mod_menu_card(ui, actions));
        card(ui, icons::KILLS, "For every player, from the start", |ui| self.everyone_card(ui));
    }

    fn mod_menu_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let settings = &mut self.settings;
        switch_row(ui, &mut settings.menu, "Mod menu", "Open it in the game: hold AIM and press MELEE.");
        if !settings.menu {
            return;
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label("Only for");
            let players = egui::TextEdit::singleline(&mut settings.menu_players)
                .desired_width(300.0)
                .hint_text(example("everyone"));
            named(ui.add(players), "Players who may open the mod menu");
        });
        muted(ui, MENU_PLAYERS_HINT);
        ui.add_space(4.0);

        inset(ui, |ui| {
            egui::Grid::new("controls").num_columns(3).min_row_height(20.0).spacing([26.0, 4.0]).show(
                ui,
                |ui| {
                    for (key, what, other) in CONTROLS {
                        ui.label(RichText::new(key).monospace().color(ACCENT));
                        ui.label(what);
                        muted(ui, other);
                        ui.end_row();
                    }
                },
            );
            ui.horizontal(|ui| {
                if button(ui, icons::COPY, "Copy arrow-key command").clicked() {
                    actions.push(Action::Copy(net::ARROW_KEYS_COMMAND.to_string(), "Arrow-key command"));
                }
                muted_beside(ui, ARROW_KEYS_HINT);
            });
        });
        ui.add_space(4.0);
        egui::Grid::new("features").num_columns(2).min_row_height(20.0).spacing([16.0, 5.0]).show(ui, |ui| {
            for (icon, name, what) in FEATURES {
                icon_label(ui, icon, name, 14.0, INK);
                muted(ui, what);
                ui.end_row();
            }
        });
    }

    fn everyone_card(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings;
        muted(ui, "These work without the menu.");
        ui.add_space(2.0);
        ui.columns(2, |columns| {
            let [left, right] = columns else { return };
            switch_row(left, &mut s.god_all, "God mode", "Nobody takes damage.");
            switch_row(left, &mut s.ammo_all, "Infinite ammo", "Weapons and grenades never run out.");
            switch_row(left, &mut s.start_perks, "All perks", "Everyone starts with every perk of the map.");
            switch_row(right, &mut s.instakill_all, "Insta-kill", "Zombies die in one hit, all game.");
            switch_row(right, &mut s.double_points, "Double points", "All game.");
            switch_row(right, &mut s.keep_perks, "Keep perks", "Perks stay when a player goes down.");
        });

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("Starting points");
            let points = egui::DragValue::new(&mut s.start_points).range(0..=10_000_000).speed(500);
            named(ui.add(points), "Starting points");
            for (label, value) in START_POINT_PRESETS {
                if ui.selectable_label(s.start_points == value, label).clicked() {
                    s.start_points = value;
                }
            }
        });
    }
}

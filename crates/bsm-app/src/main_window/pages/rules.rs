//! Game rules tab: weapon sets, the mystery box and comforts for the players.

use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::rules::{Choice, BOX_CONTENTS, WEAPON_SETS, WELCOME_LENGTH};
use eframe::egui::{self, RichText};

const PAGE_HINT: &str = "All of this runs on the server. Players need no mod and no download. The weapons \
    come from the map you play; new weapon models need a Workshop mod (see Mods).";

const CHAT_HINT: &str = "Players type !help, !round, !stats, !players, !give NAME POINTS or !stuck.";
const VOTE_HINT: &str = "They type !map for the list and !map 3 to vote. When more than half agree, the game ends and \
    that map comes next. The list has the maps of your rotation; without a rotation, every map of the game on this PC.";

const KICK_HINT: &str = "They type !kick NAME, also while you are away. From three players on, more than half of the \
    others have to agree. Who is voted out stays out for half an hour. It does not work against people whom you \
    let into the mod menu by their ID.";

/// Quick picks next to the start round.
const START_ROUNDS: [u8; 6] = [1, 5, 10, 15, 20, 30];

/// Tiles for choices of which one is active; sets `value` to its id.
fn choices(ui: &mut egui::Ui, list: &[Choice], value: &mut String, blocked: impl Fn(&str) -> bool) {
    let (columns, width) = columns_of(ui, 196.0);
    for row in list.chunks(columns) {
        let heights = row.iter().map(|(_, title, hint)| choice_height(ui, title, hint, width));
        let height = heights.fold(50.0, f32::max);
        ui.horizontal(|ui| {
            for (id, title, hint) in row {
                ui.add_enabled_ui(!blocked(id), |ui| {
                    if choice(ui, value == id, title, hint, egui::vec2(width, height)) {
                        *value = id.to_string();
                    }
                });
            }
        });
    }
}

impl App {
    pub(crate) fn rules_page(&mut self, ui: &mut egui::Ui) {
        let rules = &mut self.settings.rules;
        icon_label(ui, icons::INFO, PAGE_HINT, 13.5, MUTED);
        ui.add_space(8.0);
        card(ui, icons::KILLS, "Weapon set", |ui| {
            choices(ui, &WEAPON_SETS, &mut rules.weapon_set, |_| false);
            ui.add_space(4.0);
            ui.add_enabled_ui(!rules.weapon_set.is_empty(), |ui| {
                let hint = "The weapons of the set are upgraded from the start.";
                switch_row(ui, &mut rules.set_upgraded, "Pack-a-Punched", hint);
            });
        });

        let no_set = rules.weapon_set.is_empty();
        if no_set && rules.box_contents == "set" {
            rules.box_contents.clear();
        }
        card(ui, icons::STAR, "Mystery box", |ui| {
            choices(ui, &BOX_CONTENTS, &mut rules.box_contents, |id| id == "set" && no_set);
            ui.add_space(4.0);
            ui.columns(3, |columns| {
                let [left, middle, right] = columns else { return };
                switch_row(left, &mut rules.box_cheap, "Costs 10", "Instead of 950 points.");
                switch_row(middle, &mut rules.box_stays, "Stays in place", "It never moves away.");
                switch_row(right, &mut rules.box_upgraded, "Pack-a-Punched", "Upgraded weapons.");
            });
        });

        card(ui, icons::TUNE, "Game", |ui| {
            ui.horizontal(|ui| {
                ui.label("Start in round");
                let mut round = rules.start_round.max(1);
                let input = ui.add(egui::DragValue::new(&mut round).range(1..=100).speed(0.2));
                named(input, "Start in round");
                for quick in START_ROUNDS {
                    if ui.selectable_label(round == quick, quick.to_string()).clicked() {
                        round = quick;
                    }
                }
                rules.start_round = if round > 1 { round } else { 0 };
            });
            ui.add_space(4.0);
            ui.columns(2, |columns| {
                let [left, right] = columns else { return };
                switch_row(left, &mut rules.counter, "Zombie counter", "How many are left in the round.");
                switch_row(left, &mut rules.no_perk_limit, "No perk limit", "Every perk instead of four.");
                let hint = "Late players do not wait for the next round.";
                switch_row(right, &mut rules.join_at_once, "Join at once", hint);
                let hint = "Points for the rounds they missed.";
                switch_row(right, &mut rules.catch_up, "Help late players", hint);
                let hint = "Who drops out and joins again has their points, weapons and perks.";
                switch_row(right, &mut rules.give_back, "Give back what they had", hint);
            });
        });

        card(ui, icons::CHAT, "Players", |ui| {
            field_label(ui, "Welcome text");
            let welcome = egui::TextEdit::singleline(&mut rules.welcome)
                .desired_width(560.0)
                .char_limit(WELCOME_LENGTH)
                .hint_text(example("Shown to everybody who joins"));
            named(ui.add(welcome), "Welcome text");
            ui.add_space(4.0);
            switch_row(ui, &mut rules.chat_commands, "Chat commands", CHAT_HINT);
            switch_row(ui, &mut rules.map_vote, "Players vote for the next map", VOTE_HINT);
            switch_row(ui, &mut rules.kick_vote, "Players can vote somebody out", KICK_HINT);
            let hint = "Starts over in round 1, so nobody joins a half-finished game.";
            switch_row(ui, &mut rules.fresh_game, "New game when everybody has left", hint);
            ui.horizontal(|ui| {
                let mut on = rules.afk_minutes > 0;
                if switch(ui, &mut on, "Remove players who do nothing").changed() {
                    rules.afk_minutes = if on { 10 } else { 0 };
                }
                ui.label("Remove players who do nothing for");
                let mut minutes = if on { rules.afk_minutes.max(2) } else { 10 };
                number(ui, on, &mut minutes, 2..=240, "Minutes without doing anything");
                if on {
                    rules.afk_minutes = minutes;
                }
                ui.label("minutes");
            });
        });
        if rules.any() {
            let text = format!("On: {}", rules.summary().join(", "));
            ui.label(RichText::new(text).color(MUTED).size(13.5));
            if button(ui, icons::RESTART, "Back to the normal game").clicked() {
                let before = self.settings.clone();
                self.settings.rules = Default::default();
                self.toast_with_undo("All game rules were set back", &before);
            }
        }
    }
}

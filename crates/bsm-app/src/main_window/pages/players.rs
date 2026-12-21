//! The Players card on the Host tab: who is in the game, removing somebody,
//! and a message to everybody.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::{example, field_label, muted};
use crate::App;
use bsm_core::rcon::{self, Player};
use eframe::egui::{self, RichText};

const BAN_HINT: &str = "Removes this player now and each time they come back, while this window is open. \
    Someone determined can return as a new player; a password keeps strangers out for good.";

const NOBODY: &str = "Nobody is in the game yet. \"Copy invite\" gives you the command to send.";

fn shown_name(name: &str) -> &str {
    if name.is_empty() {
        "(no name)"
    } else {
        name
    }
}

fn connection(player: &Player) -> String {
    match player.ping {
        _ if player.is_bot() => "bot".into(),
        Some(ping) => format!("{ping} ms"),
        None => "connecting".into(),
    }
}

impl App {
    pub(crate) fn players_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        if let Some(why) = &self.players_error {
            ui.label(RichText::new(why).color(WARN));
        } else if self.players.is_empty() {
            muted(ui, NOBODY);
        }
        if !self.players.is_empty() {
            egui::Grid::new("players").num_columns(3).spacing([24.0, 8.0]).show(ui, |ui| {
                for player in &self.players {
                    ui.label(RichText::new(shown_name(&player.name)).size(15.0));
                    muted(ui, &connection(player));
                    ui.horizontal(|ui| {
                        let kick = ui.add_enabled(idle, egui::Button::new("Kick").small());
                        if kick.on_hover_text("Removes this player. They can join again.").clicked() {
                            actions.push(Action::Kick(player.clone()));
                        }
                        let ban = ui.add_enabled(idle && !player.is_bot(), egui::Button::new("Ban").small());
                        if ban.on_hover_text(BAN_HINT).clicked() {
                            actions.push(Action::Ban(player.clone()));
                        }
                    });
                    ui.end_row();
                }
            });
            ui.add_space(4.0);
            self.message_row(ui, idle, actions);
        }
        self.banned_list(ui, actions);
    }

    fn message_row(&mut self, ui: &mut egui::Ui, idle: bool, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let input = egui::TextEdit::singleline(&mut self.message)
                .desired_width(420.0)
                .char_limit(rcon::MAX_MESSAGE)
                .hint_text(example("Message to everybody in the game"));
            let input = ui.add(input);
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = idle && !rcon::clean_message(&self.message).is_empty();
            let send = ui.add_enabled(ready, egui::Button::new("Send")).clicked();
            if ready && (send || enter) {
                actions.push(Action::Say(std::mem::take(&mut self.message)));
            }
        });
    }

    fn banned_list(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.banned.is_empty() {
            return;
        }
        ui.add_space(6.0);
        field_label(ui, "Banned");
        for banned in &self.banned {
            ui.horizontal(|ui| {
                if ui.small_button("Allow again").clicked() {
                    actions.push(Action::Unban(banned.id.clone()));
                }
                ui.label(shown_name(&banned.name));
            });
        }
    }
}

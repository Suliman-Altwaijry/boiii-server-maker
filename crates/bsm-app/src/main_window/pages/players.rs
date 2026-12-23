//! The Players card on the Host tab: who is in the game, removing somebody,
//! and a message to everybody.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::caretaker::count_players;
use bsm_core::rcon::{self, Player};
use bsm_core::trusted::{self, Trusted};
use bsm_core::visits::Visit;
use bsm_core::{autopilot, departures, reached, visits};
use eframe::egui::{self, RichText};
use std::time::{SystemTime, UNIX_EPOCH};

const BAN_HINT: &str = "Removes this player now and each time they come back. \
    Someone determined can return as a new player; a password keeps strangers out for good.";

const BAN_GUEST_HINT: &str = "Removes this player each time they come back.";

const NOBODY: &str = "Nobody is in the game right now. \"Copy invite\" gives you the command to send.";
const NOBODY_AT_HOME: &str =
    "Nobody is in the game right now. \"Copy invite\" gives you the command for players at \
    home. For friends on the internet, press \"Go public\" first.";

const GIVE_BACK_HINT: &str = "Who drops out and joins the same game again has their points, weapons \
    and perks. Also on the Game rules page.";

const LAG_HINT: &str =
    "Looks at the server, this PC, your line and each player. When it lags, also by itself.";

/// Somebody who left longer ago, in seconds, is not shown any more.
const LATELY: u64 = 3600;

/// Quick messages for the box below the players.
const MESSAGES: [&str; 3] =
    ["Server restarts in 5 minutes", "Last round, then we change the map", "Good game!"];

fn shown_name(name: &str) -> &str {
    if name.is_empty() {
        "(no name)"
    } else {
        name
    }
}

/// How good the connection is, in words and as a colour.
fn connection(player: &Player) -> (String, egui::Color32) {
    match player.ping {
        _ if player.is_bot() => ("bot".into(), MUTED),
        Some(ping) => (
            format!("{ping} ms"),
            if ping < 80 {
                GOOD
            } else if ping < 180 {
                WARN
            } else {
                BAD
            },
        ),
        None => ("connecting".into(), MUTED),
    }
}

fn ban_guest(ui: &mut egui::Ui, id: &str, name: &str, actions: &mut Vec<Action>) {
    let ban = icon_button_in(ui, true, icons::BAN, BAN_GUEST_HINT, MUTED);
    if named(ban, &format!("Ban {name}. {BAN_GUEST_HINT}")).clicked() {
        actions.push(Action::BanGuest(id.into(), name.into()));
    }
}

impl App {
    pub(crate) fn players_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        if let Some(why) = &self.players_error {
            icon_label(ui, icons::WARNING, why, 14.0, WARN);
        } else if self.players.is_empty() {
            // The number is known before the names are.
            let here = self.status.as_ref().map_or(0, count_players);
            let nobody = if self.limit_of_invite().is_some() { NOBODY_AT_HOME } else { NOBODY };
            muted(ui, if here > 0 { "Asking the server who is playing ..." } else { nobody });
            if let Some(last) = visits::last_one(&self.visits).filter(|_| here == 0) {
                muted(ui, &last);
            }
            let open = self.open_to_internet().filter(|open| open.is_direct() && here == 0);
            if open.is_some() && self.reached.is_none() {
                muted(ui, reached::NOT_YET);
            }
        }
        if !self.players.is_empty() {
            let mut key_of = None;
            egui::Grid::new("players").num_columns(3).spacing([24.0, 8.0]).show(ui, |ui| {
                for player in &self.players {
                    icon_label(ui, icons::PERSON, shown_name(&player.name), 15.0, INK);
                    let (text, color) = connection(player);
                    chip(ui, icons::NETWORK, &text, color);
                    ui.horizontal(|ui| {
                        let name = shown_name(&player.name);
                        if self.settings.menu && !player.is_bot() {
                            let has_it = self.settings.is_trusted(&player.id);
                            let hint = self.key_hint(name, has_it);
                            let color = if has_it { GOOD } else { MUTED };
                            if icon_button_in(ui, true, icons::KEY, &hint, color).clicked() {
                                key_of = Some(player.clone());
                            }
                        }
                        let kick = icon_button(ui, idle, icons::KICK, "Remove. They can join again.");
                        if named(kick, &format!("Remove {name}. They can join again.")).clicked() {
                            actions.push(Action::Kick(player.clone()));
                        }
                        let ban = icon_button(ui, idle && !player.is_bot(), icons::BAN, BAN_HINT);
                        if named(ban, &format!("Ban {name}. {BAN_HINT}")).clicked() {
                            actions.push(Action::Ban(player.clone()));
                        }
                    });
                    ui.end_row();
                }
            });
            if let Some(player) = key_of {
                self.turn_key(&player);
            }
            ui.add_space(4.0);
            self.message_row(ui, idle, actions);
        }
        if self.too_often {
            icon_label(ui, icons::WARNING, departures::TOO_OFTEN, 14.0, WARN);
        }
        self.who_left(ui, actions);
        if self.running() {
            self.lag_row(ui, actions);
        }
        self.banned_list(ui, actions);
    }

    fn key_hint(&self, name: &str, has_it: bool) -> String {
        if has_it {
            format!("{name} can open the mod menu. Click to take that back.")
        } else if self.settings.menu_is_for_everybody() {
            format!("Everybody can open the mod menu. Click to let only {name}, and whom you add.")
        } else {
            format!("Let {name} open the mod menu.")
        }
    }

    /// Lets this player open the mod menu, or not any more.
    fn turn_key(&mut self, player: &Player) {
        let before = self.settings.clone();
        if self.settings.is_trusted(&player.id) {
            self.settings.distrust(&player.id);
        } else if let Some(one) = Trusted::new(&player.id, &player.name) {
            self.settings.trust(one);
        }
        let who = trusted::who(&self.settings);
        self.toast_with_undo(format!("Who can open the mod menu now: {who}."), &before);
    }

    /// The last ones, so that nobody has to guess where a player went.
    fn who_left(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) - LATELY;
        let lately = self.departures.iter().rev().filter(|gone| gone.when > since);
        let mut dropped_out = false;
        for gone in lately.take(3) {
            dropped_out |= gone.why.is_some();
            let (icon, color) =
                if gone.why.is_some() { (icons::WARNING, WARN) } else { (icons::INFO, MUTED) };
            ui.horizontal(|ui| {
                named(icon_label(ui, icon, "", 14.0, color), "Left");
                if !gone.id.is_empty() && !self.is_known(&gone.id) {
                    ban_guest(ui, &gone.id, &gone.name, actions);
                }
                let when = autopilot::moment(gone.when);
                muted_beside(ui, &format!("{} ({})", gone.explain(), when.trim_start_matches("at ")));
            });
        }
        // Then it is a pity about their points.
        if dropped_out && !self.settings.rules.give_back {
            let offer = "Next time, give back what they had";
            if ui.small_button(offer).on_hover_text(GIVE_BACK_HINT).clicked() {
                let before = self.settings.clone();
                self.settings.rules.give_back = true;
                self.toast_with_undo("From the next start, who drops out gets back what they had.", &before);
            }
        }
    }

    /// They are in the game now, or banned already.
    fn is_known(&self, id: &str) -> bool {
        self.players.iter().any(|p| trusted::is_same(&p.id, id)) || self.is_banned(id)
    }

    fn is_banned(&self, id: &str) -> bool {
        self.banned.iter().any(|b| trusted::is_same(&b.id, id))
    }

    /// Next to somebody who was here: ban them, or allow them again.
    pub(crate) fn ban_or_allow(&self, ui: &mut egui::Ui, guest: &Visit, actions: &mut Vec<Action>) {
        if self.is_banned(&guest.id) {
            let allow = ui.small_button("Allow again").on_hover_text("They are banned.");
            if named(allow, &format!("Allow {} again", guest.name)).clicked() {
                actions.push(Action::Unban(guest.id.clone()));
            }
        } else {
            ban_guest(ui, &guest.id, &guest.name, actions);
        }
    }

    fn lag_row(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            if button_if(ui, self.busy.is_none(), icons::SPEED, "Why does it lag?").clicked() {
                actions.push(Action::LagCheck);
            }
            if self.lag_check_running {
                ui.add(egui::Spinner::new());
                muted(ui, "Looking for five seconds ...");
            } else {
                muted_beside(ui, LAG_HINT);
            }
        });
        if let Some((when, findings)) = &self.lag_findings {
            muted(ui, &format!("Looked {}", autopilot::moment(*when)));
            findings_list(ui, findings);
        }
    }

    fn message_row(&mut self, ui: &mut egui::Ui, idle: bool, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            let input = egui::TextEdit::singleline(&mut self.message)
                .desired_width(420.0)
                .char_limit(rcon::MAX_MESSAGE)
                .hint_text(example("Message to everybody in the game"));
            let input = named(ui.add(input), "Message to everybody in the game");
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = idle && !rcon::clean_message(&self.message).is_empty();
            let send = button_if(ui, ready, icons::SEND, "Send").clicked();
            if ready && (send || enter) {
                actions.push(Action::Say(std::mem::take(&mut self.message)));
            }
        });
        ui.horizontal(|ui| {
            for message in MESSAGES {
                let quick = egui::Button::new(RichText::new(message).size(13.0).color(MUTED)).small();
                if add_button(ui, idle, quick).clicked() {
                    self.message = message.into();
                }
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

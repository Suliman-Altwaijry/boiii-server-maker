//! Automation tab: what the server does by itself.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::discord;
use eframe::egui;

const PAGE_HINT: &str = "This works while this window is open (it can be minimized), or while bsm watch \
    runs. Nothing here needs a restart of the server.";

const RESTART_HINT: &str = "Keeps a server that runs for weeks fresh. It waits until nobody is playing.";
const EMPTY_HINT: &str = "Also closes the port on your router if the server was public.";
const MESSAGES_HINT: &str = "One message per line. They take turns while somebody is playing.";

const DISCORD_HINT: &str = "Shows in a channel whether the server is online, the map and who is playing. \
    It is one message that is kept up to date, so nobody gets pinged. In Discord: Edit Channel, \
    Integrations, Webhooks, New Webhook, Copy Webhook URL.";

const INVITE_HINT: &str = "Everybody in that channel then sees your address and the server password.";

impl App {
    pub(crate) fn automation_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        icon_label(ui, icons::INFO, PAGE_HINT, 13.5, MUTED);
        ui.add_space(8.0);
        card(ui, icons::CLOCK, "Schedule", |ui| self.schedule_card(ui));
        card(ui, icons::ANNOUNCE, "Messages in the game", |ui| self.messages_card(ui));
        card(ui, icons::CHAT, "Discord", |ui| self.discord_card(ui, actions));
    }

    fn schedule_card(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings;
        ui.horizontal(|ui| {
            switch(ui, &mut s.daily_restart);
            ui.label("Restart every day at");
            ui.add_enabled_ui(s.daily_restart, |ui| {
                egui::ComboBox::from_id_salt("restart_hour")
                    .width(90.0)
                    .selected_text(format!("{:02}:00", s.restart_hour))
                    .show_ui(ui, |ui| {
                        for hour in 0..24u8 {
                            ui.selectable_value(&mut s.restart_hour, hour, format!("{hour:02}:00"));
                        }
                    });
            });
        });
        muted(ui, RESTART_HINT);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut on = s.stop_when_empty > 0;
            if switch(ui, &mut on).changed() {
                s.stop_when_empty = if on { 60 } else { 0 };
            }
            ui.label("Stop the server after");
            ui.add_enabled_ui(on, |ui| {
                let mut minutes = if on { s.stop_when_empty.max(5) } else { 60 };
                ui.add(egui::DragValue::new(&mut minutes).range(5..=1440).speed(1));
                if on {
                    s.stop_when_empty = minutes;
                }
            });
            ui.label("minutes without players");
        });
        muted(ui, EMPTY_HINT);
    }

    fn messages_card(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings;
        ui.horizontal(|ui| {
            let mut on = s.announce_minutes > 0;
            if switch(ui, &mut on).changed() {
                s.announce_minutes = if on { 15 } else { 0 };
            }
            ui.label("Show a message every");
            ui.add_enabled_ui(on, |ui| {
                let mut minutes = if on { s.announce_minutes.max(1) } else { 15 };
                ui.add(egui::DragValue::new(&mut minutes).range(1..=240).speed(0.2));
                if on {
                    s.announce_minutes = minutes;
                }
            });
            ui.label("minutes");
        });
        if s.announce_minutes > 0 {
            let messages = egui::TextEdit::multiline(&mut s.announcements)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text(example("Type !help to see the chat commands\nWe play every Friday at 8"));
            ui.add(messages);
        }
        muted(ui, MESSAGES_HINT);
    }

    fn discord_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, DISCORD_HINT);
        let idle = self.busy.is_none();
        let typed = !self.settings.discord_webhook.trim().is_empty();
        let valid = discord::normalize(&self.settings.discord_webhook).is_some();
        ui.horizontal(|ui| {
            // Whoever knows the address can write into the channel.
            let webhook = egui::TextEdit::singleline(&mut self.settings.discord_webhook)
                .password(true)
                .desired_width(380.0)
                .hint_text(example("https://discord.com/api/webhooks/..."));
            ui.add(webhook);
            if button_if(ui, idle && valid, icons::SEND, "Check it").clicked() {
                actions.push(Action::CheckDiscord);
            }
            if typed && icon_button(ui, true, icons::CLOSE, "Forget the webhook").clicked() {
                self.settings.discord_webhook.clear();
            }
        });
        if typed && !valid {
            let text = "This is not the address of a Discord webhook, so nothing is sent.";
            icon_label(ui, icons::WARNING, text, 14.0, WARN);
        }
        ui.add_space(4.0);
        ui.add_enabled_ui(valid, |ui| {
            switch_row(ui, &mut self.settings.discord_invite, "Also show how to join", INVITE_HINT);
        });
    }
}

//! Automation tab: what the server does by itself.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::discord;
use eframe::egui;

const PAGE_HINT: &str = "This works while this window is open, and in the background when you close it and \
    keep the server running. Nothing here needs a restart of the server.";

const RESTART_HINT: &str = "Keeps a server that runs for weeks fresh. It waits until nobody is playing.";
const EMPTY_HINT: &str = "Also closes the port on your router if the server was public.";
const JOINS_HINT: &str =
    "While this window is closed, minimized or behind others: a notification from the icon \
    near the clock.";
const NOTIFICATIONS_OFF: &str =
    "Notifications are switched off in Windows, so none will come. Only this window's button \
    in the taskbar flashes. You find them in Windows' Settings > System > Notifications.";
const MESSAGES_HINT: &str = "One message per line. They take turns while somebody is playing.";

const DISCORD_HINT: &str = "Shows in a channel whether the server is online, the map and who is playing. \
    It is one message that is kept up to date, so nobody gets pinged. In Discord: Edit Channel, \
    Integrations, Webhooks, New Webhook, Copy Webhook URL.";

const CALL_HINT: &str = "A short message of its own when the server was empty, such as \"Nova is playing \
    Shadows of Evil. There is room for 3 more.\" At most once an hour; the one before is deleted.";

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
            switch(ui, &mut s.daily_restart, "Restart every day");
            ui.label("Restart every day at");
            let time = format!("{:02}:00", s.restart_hour);
            if !s.daily_restart {
                add_button(ui, false, egui::Button::new(time));
                return;
            }
            let hour = egui::ComboBox::from_id_salt("restart_hour").width(90.0).selected_text(&time).show_ui(
                ui,
                |ui| {
                    for hour in 0..24u8 {
                        ui.selectable_value(&mut s.restart_hour, hour, format!("{hour:02}:00"));
                    }
                },
            );
            named(hour.response, &format!("Restart every day at {time}"));
        });
        muted(ui, RESTART_HINT);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let mut on = s.stop_when_empty > 0;
            if switch(ui, &mut on, "Stop the server when nobody plays").changed() {
                s.stop_when_empty = if on { 60 } else { 0 };
            }
            ui.label("Stop the server after");
            let mut minutes = if on { s.stop_when_empty.max(5) } else { 60 };
            number(ui, on, &mut minutes, 5..=1440, "Minutes without players");
            if on {
                s.stop_when_empty = minutes;
            }
            ui.label("minutes without players");
        });
        muted(ui, EMPTY_HINT);
        ui.add_space(6.0);
        let joins = &mut self.settings.tell_joins;
        switch_row(ui, joins, "Tell me when somebody joins", JOINS_HINT);
        if self.settings.tell_joins && self.notifications_off {
            icon_label(ui, icons::WARNING, NOTIFICATIONS_OFF, 14.0, WARN);
        }
    }

    fn messages_card(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings;
        ui.horizontal(|ui| {
            let mut on = s.announce_minutes > 0;
            if switch(ui, &mut on, "Show messages in the game").changed() {
                s.announce_minutes = if on { 15 } else { 0 };
            }
            ui.label("Show a message every");
            let mut minutes = if on { s.announce_minutes.max(1) } else { 15 };
            number(ui, on, &mut minutes, 1..=240, "Minutes between two messages");
            if on {
                s.announce_minutes = minutes;
            }
            ui.label("minutes");
        });
        if s.announce_minutes > 0 {
            let messages = egui::TextEdit::multiline(&mut s.announcements)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .hint_text(example("Type !help to see the chat commands\nWe play every Friday at 8"));
            named(ui.add(messages), "Messages, one in each line");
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
            named(ui.add(webhook), "Address of the Discord webhook");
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
            let call = &mut self.settings.discord_call;
            switch_row(ui, call, "Call the others when somebody starts playing", CALL_HINT);
        });
    }
}

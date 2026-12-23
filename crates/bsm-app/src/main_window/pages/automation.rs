//! Automation tab: what the server does by itself.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::hours::{self, Clock};
use bsm_core::phone::Reach;
use bsm_core::{discord, event, server::State, week};
use eframe::egui::{self, RichText};

const PAGE_HINT: &str = "This works while this window is open, and in the background when you close it and \
    keep the server running. Nothing here needs a restart of the server.";

const HOURS_HINT: &str = "It starts by itself, public if it was public the last time. At closing time a game can \
    be finished: the server stops once nobody is playing. If you start or stop it yourself, that counts until \
    the next opening or closing time.";
const WAITS_HINT: &str = "You can close this window: an icon near the clock waits for the opening.";
const WAKE_HINT: &str = "From sleep, not when it is switched off. Windows may not allow it on battery.";
const SIGN_IN_HINT: &str =
    "After a restart of Windows nobody opens the server, because \"Start with Windows\" is off.";

const EVENT_HINT: &str =
    "The running server begins and ends it by itself, and nobody is dropped. Players are \
    told in the game, also those who join later, and your Discord channel shows when the next one is.";

const RESTART_HINT: &str = "Keeps a server that runs for weeks fresh. It waits until nobody is playing.";
const WEEK_HINT: &str =
    "Map, mods, rules and cheats change at the daily restart, which waits until nobody is \
    playing, and when the server opens by itself. What you change in between counts until then.";
const NO_PRESETS_HINT: &str =
    "Another game each day, by itself: a hard map on Friday, an easy one on Sunday. Set up \
    a game and save it under \"Presets\" on the Host page. Then choose it here.";
const EMPTY_HINT: &str = "Also closes the port on your router if the server was public.";
const JOINS_HINT: &str =
    "While this window is closed, minimized or behind others: a notification from the icon \
    near the clock.";
const NOTIFICATIONS_OFF: &str =
    "Notifications are switched off in Windows, so none will come. Only this window's button \
    in the taskbar flashes. You find them in Windows' Settings > System > Notifications.";
const PHONE_HINT: &str =
    "Who is playing, a message to them, removing somebody, another map, restart and stop, \
    while the PC shows the game. In your home network only. Windows asks once about its firewall.";
const PHONE_CODE: &str = "Point your phone's camera at the code. The phone has to be in your home Wi-Fi.\n\n\
    Whoever has this link and is in your home network can do the same. A bookmark on the phone keeps it.";
const NEW_LINK_HINT: &str = "The old link stops working, on every phone that has it.";
const CODE_SIZE: f32 = 230.0;

const MESSAGES_HINT: &str = "One message per line. They take turns while somebody is playing.";

const DISCORD_HINT: &str = "Shows in a channel whether the server is online, the map and who is playing. \
    It is one message that is kept up to date, so nobody gets pinged. In Discord: Edit Channel, \
    Integrations, Webhooks, New Webhook, Copy Webhook URL.";

const CALL_HINT: &str = "A short message of its own when the server was empty, such as \"Nova is playing \
    Shadows of Evil. There is room for 3 more.\" At most once an hour; the one before is deleted.";

const INVITE_HINT: &str = "Everybody in that channel then sees your address and the server password.";

const FIRST_HINT: &str = "When the game you play here, or another program, keeps this PC busy, the server \
    still gets its turn at once, so your friends do not lag. It takes effect right away.";

/// Every half hour, and the time that was set some other way.
fn time_of_day(ui: &mut egui::Ui, enabled: bool, minutes: &mut u16, name: &str) {
    let text = hours::time_text(*minutes);
    if !enabled {
        add_button(ui, false, egui::Button::new(text));
        return;
    }
    let choice = egui::ComboBox::from_id_salt(name).width(90.0).selected_text(&text).show_ui(ui, |ui| {
        for time in (0..hours::MINUTES_OF_A_DAY).step_by(30) {
            ui.selectable_value(minutes, time, hours::time_text(time));
        }
    });
    named(choice.response, &format!("{name} {text}"));
}

fn days_of_the_week(ui: &mut egui::Ui, days: &mut u8) {
    ui.horizontal_wrapped(|ui| {
        for (number, day) in hours::DAYS.iter().enumerate() {
            let on = *days >> number & 1 == 1;
            if named(ui.selectable_label(on, &day[..3]), day).clicked() {
                *days ^= 1 << number;
            }
        }
    });
}

/// Dark on white with a white border: that is what cameras look for.
fn draw_code(ui: &mut egui::Ui, code: &[Vec<bool>]) -> egui::Response {
    const BORDER: usize = 4;
    let squares = (code.len() + 2 * BORDER) as f32;
    // Whole pixels, so that no lines show between the squares.
    let pixels = ui.ctx().pixels_per_point();
    let square = (CODE_SIZE * pixels / squares).floor().max(1.0) / pixels;
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(square * squares), egui::Sense::hover());
    let start = egui::pos2((rect.min.x * pixels).round() / pixels, (rect.min.y * pixels).round() / pixels);
    ui.painter().rect_filled(rect, 0.0, egui::Color32::WHITE);
    for (y, row) in code.iter().enumerate() {
        for (x, _) in row.iter().enumerate().filter(|(_, dark)| **dark) {
            let corner = start + egui::vec2((x + BORDER) as f32, (y + BORDER) as f32) * square;
            let place = egui::Rect::from_min_size(corner, egui::Vec2::splat(square));
            ui.painter().rect_filled(place, 0.0, egui::Color32::BLACK);
        }
    }
    response
}

impl App {
    pub(crate) fn automation_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        icon_label(ui, icons::INFO, PAGE_HINT, 13.5, MUTED);
        ui.add_space(8.0);
        card(ui, icons::CLOCK, "Opening hours", |ui| self.hours_card(ui, actions));
        card(ui, icons::ROTATION, "Schedule", |ui| self.schedule_card(ui));
        card(ui, icons::PRESET, "A preset for each day", |ui| self.week_card(ui));
        card(ui, icons::STAR, "Event hours", |ui| self.event_card(ui));
        card(ui, icons::ANNOUNCE, "Messages in the game", |ui| self.messages_card(ui));
        card(ui, icons::PHONE, "Your phone", |ui| self.phone_card(ui, actions));
        card(ui, icons::CHAT, "Discord", |ui| self.discord_card(ui, actions));
    }

    /// The page for the phone, and the code that leads there.
    fn phone_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        let mut on = self.settings.phone;
        ui.add_enabled_ui(idle, |ui| switch_row(ui, &mut on, "A page for your phone", PHONE_HINT));
        if on && !self.settings.phone {
            actions.push(Action::OpenPhonePage);
        } else if !on {
            self.settings.phone = false;
            self.phone_code = None;
            return;
        }
        if !self.settings.phone {
            return;
        }
        if let Reach::Closed(why) = &self.phone_page {
            icon_label(ui, icons::WARNING, why, 14.0, WARN);
        }
        ui.horizontal(|ui| {
            if self.phone_code.is_none() {
                if button(ui, icons::CODE, "Show the code").clicked() {
                    actions.push(Action::ShowPhoneCode);
                }
            } else if button(ui, icons::CLOSE, "Hide the code").clicked() {
                self.phone_code = None;
            }
            if button_if(ui, idle, icons::KEY, "New link").on_hover_text(NEW_LINK_HINT).clicked() {
                actions.push(Action::NewPhoneLink);
            }
        });
        if let Some((code, link)) = &self.phone_code {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let drawn = draw_code(ui, code);
                if std::mem::take(&mut self.find_phone_code) {
                    drawn.scroll_to_me(Some(egui::Align::Center));
                }
                named(drawn, "The code for your phone's camera. The link next to it does the same.");
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(PHONE_CODE);
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(link).monospace().size(13.0)).wrap());
                    if button(ui, icons::COPY, "Copy the link").clicked() {
                        actions.push(Action::Copy(link.clone(), "Link"));
                    }
                });
            });
        }
    }

    fn hours_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let runs = self.status.as_ref().is_some_and(|status| status.state != State::Stopped);
        let s = &mut self.settings;
        ui.horizontal(|ui| {
            switch(ui, &mut s.opening_hours, "Open and close the server by itself");
            ui.label("Open the server from");
            time_of_day(ui, s.opening_hours, &mut s.opens_at, "Opens at");
            ui.label("to");
            time_of_day(ui, s.opening_hours, &mut s.closes_at, "Closes at");
        });
        if s.opening_hours {
            days_of_the_week(ui, &mut s.open_days);
            match hours::outlook(s, runs, Clock::now()) {
                Some(outlook) => icon_label(ui, icons::CLOCK, &outlook, 14.0, ACCENT),
                None => icon_label(ui, icons::WARNING, "Choose at least one day.", 14.0, WARN),
            };
        }
        muted(ui, HOURS_HINT);
        if !s.opening_hours {
            return;
        }
        muted(ui, WAITS_HINT);
        ui.add_space(6.0);
        switch_row(ui, &mut s.wake_pc, "Wake this PC for it", WAKE_HINT);
        if !self.starts_with_windows {
            ui.add_space(4.0);
            icon_label(ui, icons::WARNING, SIGN_IN_HINT, 14.0, WARN);
            if button(ui, icons::DONE, "Switch on \"Start with Windows\"").clicked() {
                actions.push(Action::StartWithWindows(true));
            }
        }
    }

    fn week_card(&mut self, ui: &mut egui::Ui) {
        const AS_IT_IS: &str = "No change";
        let s = &mut self.settings;
        if s.presets.is_empty() {
            muted(ui, NO_PRESETS_HINT);
            return;
        }
        egui::Grid::new("week").num_columns(2).spacing([24.0, 6.0]).show(ui, |ui| {
            for (day, chosen) in hours::DAYS.iter().zip(&mut s.week) {
                ui.label(*day);
                let text = if chosen.is_empty() { AS_IT_IS } else { chosen.as_str() };
                let name = format!("{day}: {text}");
                let list = egui::ComboBox::from_id_salt(day).width(260.0).truncate().selected_text(text);
                ui.scope(|ui| {
                    // A long name is cut off, instead of a wider list.
                    ui.set_max_width(260.0);
                    let choice = list.show_ui(ui, |ui| {
                        ui.selectable_value(chosen, String::new(), AS_IT_IS);
                        for preset in s.presets.keys() {
                            ui.selectable_value(chosen, preset.clone(), preset);
                        }
                    });
                    named(choice.response, &name);
                });
                ui.end_row();
            }
        });
        ui.add_space(4.0);
        if let Some(next) = week::outlook(s, Clock::now()) {
            icon_label(ui, icons::CLOCK, &format!("Next: {next}."), 14.0, ACCENT);
        }
        if let Some(why) = week::without_effect(s, Clock::now()) {
            icon_label(ui, icons::WARNING, &why, 14.0, WARN);
        }
        muted(ui, WEEK_HINT);
    }

    fn event_card(&mut self, ui: &mut egui::Ui) {
        let s = &mut self.settings;
        ui.horizontal(|ui| {
            switch(ui, &mut s.event, "Event hours");
            ui.label("Everybody gets something extra from");
            time_of_day(ui, s.event, &mut s.event_from, "Event begins at");
            ui.label("to");
            time_of_day(ui, s.event, &mut s.event_until, "Event ends at");
        });
        if s.event {
            days_of_the_week(ui, &mut s.event_days);
            ui.add_space(4.0);
            switch_row(ui, &mut s.event_points, "Double points", "");
            switch_row(ui, &mut s.event_box, "Mystery box for 10 points", "");
            switch_row(ui, &mut s.event_perks, "No perk limit", "");
            ui.add_space(4.0);
            match event::outlook(s, Clock::now()) {
                Some(outlook) => icon_label(ui, icons::CLOCK, &outlook, 14.0, ACCENT),
                None => {
                    let what = if s.event_days == 0 { "day" } else { "extra" };
                    icon_label(ui, icons::WARNING, &format!("Choose at least one {what}."), 14.0, WARN)
                }
            };
        }
        muted(ui, EVENT_HINT);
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
        switch_row(ui, &mut self.settings.server_first, "The server goes first", FIRST_HINT);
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

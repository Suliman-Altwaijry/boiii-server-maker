//! The parts of the window that are always visible (sidebar and status
//! header), plus one module per tab.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App, Tab, ICON_PNG};
use bsm_core::left_out::{self, Cause, LeftOut, Part};
use bsm_core::public;
use bsm_core::server::live::in_words;
use bsm_core::server::{Culprit, How, State};
use bsm_core::servers::{self, Known};
use bsm_core::{hours, tray, update, VERSION};
use eframe::egui::{self, Color32, RichText, Rounding, Stroke};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

mod automation;
mod cheats;
mod friends;
mod host;
mod log;
mod maps;
mod mods;
mod players;
mod rules;
mod scores;
mod setup;

pub(crate) use scores::Scores;

pub use maps::Picker;

const USE_NOW_HINT: &str =
    "Nobody is dropped. Starting points and perks are for who comes in from now on, and the \
    first round is for the next game.";
const GO_PUBLIC_HINT: &str =
    "Starts the server and opens it to the internet, so people outside your home can \
    join. Asks before it changes anything.";

/// The pages in the order of the sidebar. The gap keeps the ones about the
/// game apart from the ones about the server.
const TABS: [(Tab, char, &str, &str); 9] = [
    (Tab::Host, icons::HOST, "Host", "Map, players, server name, rotation, saved games"),
    (Tab::Rules, icons::TUNE, "Game rules", "Weapon sets, mystery box, comforts for the players"),
    (Tab::Mods, icons::MOD, "Mods", "Script mods for everybody, and one Workshop mod"),
    (Tab::Cheats, icons::CHEATS, "Mod menu", "The menu in the game, and cheats for every player"),
    (Tab::Friends, icons::FRIENDS, "Friends", "Invite people, and check whether they can get in"),
    (Tab::Automation, icons::AUTOMATION, "Automation", "Restarts, messages, Discord"),
    (Tab::Scores, icons::SCORES, "Scores", "Best games and best players"),
    (Tab::Setup, icons::SETUP, "Setup", "Files, folders, repair"),
    (Tab::Log, icons::LOG, "Log", "What happened, and the server console"),
];
const GAP_BEFORE: [Tab; 2] = [Tab::Friends, Tab::Setup];

const HEADER_HEIGHT: f32 = 142.0;

/// What the header says about the server: one word, its colour and icon.
struct StatusLine {
    color: Color32,
    icon: char,
    headline: &'static str,
}

const FIRST_SERVER: &str = "First server";

fn server_name(server: &Known) -> &str {
    server.name.as_deref().unwrap_or(FIRST_SERVER)
}

fn state_dot(ui: &mut egui::Ui, state: State) {
    let color = match state {
        State::Running => GOOD,
        State::Starting => WARN,
        State::Stopped => MUTED,
    };
    let (rect, _) = ui.allocate_exact_size(egui::vec2(10.0, 18.0), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.5, color);
}

/// `2 h 5 min`, for how long the server has been running.
fn duration_text(seconds: u64) -> String {
    let minutes = seconds / 60;
    match (minutes / (24 * 60), minutes / 60 % 24, minutes % 60) {
        (0, 0, m) => format!("{m} min"),
        (0, h, m) => format!("{h} h {m} min"),
        (d, h, _) => format!("{d} d {h} h"),
    }
}

fn memory_text(bytes: u64) -> String {
    match bytes / (1024 * 1024) {
        mb @ ..=999 => format!("{mb} MB"),
        mb => format!("{:.1} GB", mb as f64 / 1024.0),
    }
}

impl App {
    pub(crate) fn sidebar(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let frame = egui::Frame::none().fill(SIDE).inner_margin(egui::Margin::same(14.0));
        egui::SidePanel::left("nav").exact_width(200.0).resizable(false).frame(frame).show(ctx, |ui| {
            if self.dialog.is_some() || self.picker.is_some() {
                ui.disable();
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let icon = egui::Image::from_bytes("bytes://window-icon.png", ICON_PNG);
                ui.add(icon.fit_to_exact_size(egui::vec2(48.0, 48.0)));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(3.0);
                    ui.label(RichText::new("Boiii").size(21.0).strong().color(Color32::WHITE));
                    ui.label(RichText::new("Server Maker").size(14.0).color(MUTED));
                });
            });
            ui.add_space(14.0);
            self.server_choice(ui, actions);

            ui.spacing_mut().item_spacing.y = 3.0;
            for (number, (tab, icon, label, hint)) in TABS.into_iter().enumerate() {
                if GAP_BEFORE.contains(&tab) {
                    ui.add_space(12.0);
                }
                let hint = format!("{hint} (Ctrl+{})", number + 1);
                if self.nav_entry(ui, tab, icon, label).on_hover_text(hint).clicked() {
                    self.go_to(ctx, tab);
                }
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                ui.label(RichText::new(format!("Version {VERSION}")).color(MUTED).size(12.5));
                if let Some(version) = &self.update {
                    let out =
                        button_if(ui, self.busy.is_none(), icons::DOWNLOAD, &format!("{version} is out"));
                    let hint = match self.installed {
                        true => format!("Installs it. {}", update::WHAT_HAPPENS),
                        false => format!("Opens its page. {}", update::HOW),
                    };
                    if out.on_hover_text(hint).clicked() {
                        actions.push(Action::GetUpdate);
                    }
                }
            });
        });
    }

    /// Which server this window is for, while there are several on this PC.
    fn server_choice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let this = servers::current();
        if self.servers.is_empty() {
            return;
        }
        let shown = this.as_deref().unwrap_or(FIRST_SERVER);
        let width = ui.available_width();
        let choice =
            egui::ComboBox::from_id_salt("server").width(width).selected_text(shown).show_ui(ui, |ui| {
                for server in &self.servers {
                    ui.horizontal(|ui| {
                        state_dot(ui, server.state);
                        let entry = ui.selectable_label(server.name == this, server_name(server));
                        let hint = format!("{}, port {}", server.state.word(), server.port);
                        if entry.on_hover_text(hint).clicked() && server.name != this {
                            actions.push(Action::OpenServer(server.name.clone()));
                        }
                    });
                }
            });
        let hint = "This window is for this server. Another one opens in a window of its own.";
        named(choice.response, &format!("Server: {shown}")).on_hover_text(hint);
        ui.add_space(8.0);
    }

    fn nav_entry(&self, ui: &mut egui::Ui, tab: Tab, icon: char, label: &str) -> egui::Response {
        let selected = self.tab == tab;
        let size = egui::vec2(ui.available_width(), 36.0);
        let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, ui.is_enabled(), selected, label)
        });
        let fill = match (selected, response.hovered() || response.has_focus()) {
            (true, _) => HIGHLIGHT,
            (_, true) => CARD,
            _ => Color32::TRANSPARENT,
        };
        let painter = ui.painter();
        painter.rect_filled(rect, Rounding::same(8.0), fill);
        if response.has_focus() {
            painter.rect_stroke(rect, Rounding::same(8.0), Stroke::new(1.0_f32, INK));
        }
        let middle = rect.center().y;
        if selected {
            let bar =
                egui::Rect::from_center_size(egui::pos2(rect.left() + 2.0, middle), egui::vec2(3.0, 18.0));
            painter.rect_filled(bar, Rounding::same(2.0), ACCENT);
        }
        let color = if selected { Color32::WHITE } else { INK };
        paint_icon(
            ui,
            egui::pos2(rect.left() + 22.0, middle),
            icon,
            20.0,
            if selected { ACCENT } else { MUTED },
        );
        let at = egui::pos2(rect.left() + 42.0, middle);
        painter.text(at, egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(15.5), color);

        // A mark on the pages where something waits.
        let mark = match tab {
            Tab::Setup if self.discovered && !self.discovery.ready => {
                Some((String::new(), WARN, "not ready yet".to_string()))
            }
            Tab::Mods if !self.script_errors.is_empty() => {
                Some((String::new(), BAD, "a script has a mistake".to_string()))
            }
            Tab::Host if !self.players.is_empty() => {
                let playing = self.players.len();
                Some((playing.to_string(), GOOD, count(playing, "player")))
            }
            _ => None,
        };
        if let Some((text, color, words)) = mark {
            response = named(response, &format!("{label}, {words}"));
            let at = rect.right_center() - egui::vec2(16.0, 0.0);
            if text.is_empty() {
                painter.circle_filled(at, 4.5, color);
            } else {
                painter.circle_filled(at, 9.5, color.gamma_multiply(0.25));
                painter.text(at, egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(12.5), color);
            }
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    pub(crate) fn go_to(&mut self, ctx: &egui::Context, tab: Tab) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        match tab {
            Tab::Host => self.look_at_startup(),
            Tab::Setup => self.refresh(ctx),
            Tab::Friends => self.look_at_firewall(ctx),
            Tab::Automation => self.notifications_off = tray::notifications_are_off(),
            _ => {}
        }
    }

    /// Ctrl+1 to Ctrl+9 for the pages, F5 to look at the PC again.
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key::*;
        if self.dialog.is_some() || self.picker.is_some() {
            return;
        }
        let keys = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9];
        for (key, (tab, ..)) in keys.into_iter().zip(TABS) {
            if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, key)) {
                self.go_to(ctx, tab);
            }
        }
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, F5)) {
            self.refresh(ctx);
        }
    }

    fn status_line(&self) -> StatusLine {
        let line = |color, icon, headline| StatusLine { color, icon, headline };
        if let Some(culprit) = self.culprit() {
            return line(BAD, icons::ERROR, if culprit.how == How::Crash { "Crashed" } else { "No map" });
        }
        match self.status.as_ref().map(|s| s.state) {
            None => line(MUTED, icons::CLOCK, "Checking"),
            Some(State::Running) if self.tunnel.as_ref().is_some_and(|found| !found.works()) => {
                line(WARN, icons::PUBLIC_OFF, "Tunnel is down")
            }
            Some(State::Running) if self.open_to_internet().is_some() => line(GOOD, icons::PUBLIC, "Public"),
            Some(State::Running) => line(GOOD, icons::DONE, "Running"),
            Some(State::Starting) => line(WARN, icons::CLOCK, "Starting"),
            Some(State::Stopped) => line(MUTED, icons::STOP, "Stopped"),
        }
    }

    /// The card at the top: the map's picture, the server's name and state,
    /// and the main buttons.
    pub(crate) fn header(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let status = self.status_line();
        let playing = self.status.as_ref().filter(|_| self.running()).and_then(|s| s.info.get("mapname"));
        let map = playing.cloned().unwrap_or_else(|| self.settings.map.clone());

        let size = egui::vec2(ui.available_width(), HEADER_HEIGHT);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let rounding = Rounding::same(12.0);
        ui.painter().rect_filled(rect, rounding, CARD);
        // The picture lies at the right end and fades into the card.
        let mut place = rect;
        place.min.x = rect.max.x - (rect.width() * 0.55).min(430.0);
        let corners = Rounding { nw: 0.0, sw: 0.0, ..rounding };
        if self.paint_map(ui, ctx, place, &map, corners) {
            fade(ui, place);
        }
        ui.painter().rect_stroke(rect, rounding, Stroke::new(1.0_f32, LINE.gamma_multiply(0.45)));

        let inner = rect.shrink2(egui::vec2(18.0, 13.0));
        // Not `allocate`: the card has its place already.
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        let ui = &mut ui;
        ui.spacing_mut().item_spacing.y = 8.0;
        // The server's name, as players see it in the server list.
        let name = self.settings.server_name.trim();
        let name = if name.is_empty() { "Unnamed server" } else { name };
        ui.add(egui::Label::new(RichText::new(name).size(24.0).strong().color(Color32::WHITE)).truncate());
        ui.horizontal(|ui| {
            ui.set_height(26.0);
            ui.spacing_mut().item_spacing.x = 7.0;
            let state = chip_with_text(ui, status.icon, status.headline, status.color).inner;
            announced(state, &format!("Server: {}", status.headline));
            self.header_facts(ui, &map);
        });
        ui.horizontal(|ui| self.header_buttons(ui, actions));
    }

    /// What is going on, or the most important numbers.
    fn header_facts(&self, ui: &mut egui::Ui, map: &str) {
        if let Some(job) = &self.busy {
            // The newest line of the log says how far it is.
            let text = match self.log.last().map(|l| l.trim().trim_start_matches("... ")) {
                Some(line) if !line.is_empty() && !line.starts_with("---") => format!("{job}: {line}"),
                _ => format!("{job}..."),
            };
            ui.add(egui::Spinner::new().size(18.0));
            ui.add(egui::Label::new(RichText::new(text).color(INK).size(14.0)).truncate());
            return;
        }
        let Some(status) = &self.status else { return };
        if let Some(culprit) = &status.stopped_by {
            let text = match culprit.how {
                How::Crash => "The server crashed. Nobody can join.",
                How::Mistake => "A mistake in a script ended the map. Nobody can join.",
                How::GameError { .. } => "The game ended the map. Nobody can join.",
            };
            ui.add(egui::Label::new(RichText::new(text).color(INK).size(14.0)).truncate());
            return;
        }
        match status.state {
            State::Running => {
                let info = |key: &str| status.info.get(key).cloned().unwrap_or_else(|| "?".into());
                chip(ui, icons::MAP, &short(&self.discovery.map_title(map)), INK);
                let players = format!("{} of {}", info("clients"), info("sv_maxclients"));
                chip(ui, icons::PERSON, &players, INK).on_hover_text("Players in the game");
                if let Some(vitals) = &self.vitals {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                    let up = duration_text(now.saturating_sub(vitals.started));
                    chip(ui, icons::CLOCK, &up, INK).on_hover_text("Running since the last start");
                    let memory = memory_text(vitals.memory);
                    chip(ui, icons::MEMORY, &memory, INK).on_hover_text("Memory the server uses");
                }
            }
            State::Starting => {
                let text = match self.loading_for().as_secs() / 60 {
                    0 => "Loading the map. This takes up to a minute.".to_string(),
                    1 => "Loading the map, for a minute now.".into(),
                    n => format!("Loading the map, for {n} minutes now."),
                };
                ui.add(egui::Label::new(RichText::new(text).color(INK).size(14.0)).truncate());
            }
            State::Stopped => {
                chip(ui, icons::MAP, &short(&self.discovery.map_title(map)), INK);
                if self.settings.rotation.len() > 1 {
                    let text = format!("{} maps", self.settings.rotation.len());
                    chip(ui, icons::ROTATION, &text, INK).on_hover_text("Map rotation");
                }
                let room = format!("up to {}", self.settings.max_players);
                chip(ui, icons::PERSON, &room, INK).on_hover_text("Room for players");
                if !self.settings.password.is_empty() {
                    chip(ui, icons::KEY, "password", INK).on_hover_text("Players need the password");
                }
                if let Some(when) = hours::opens(&self.settings, hours::Clock::now()) {
                    let text = format!("opens {when}");
                    chip(ui, icons::CLOCK, &text, INK).on_hover_text("Opening hours: see Automation");
                }
            }
        }
    }

    fn header_buttons(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        ui.spacing_mut().item_spacing.x = 8.0;
        let mut push = |clicked: bool, action: Action| {
            if clicked {
                actions.push(action);
            }
        };
        if self.running() {
            push(big_button(ui, icons::STOP, "Stop server", BAD_BUTTON, idle).clicked(), Action::Stop);
        } else {
            push(big_button(ui, icons::PLAY, "Start server", GOOD_BUTTON, idle).clicked(), Action::Start);
        }
        if self.open_to_internet().is_none() {
            let go = big_button(ui, icons::PUBLIC, "Go public", ACCENT_BUTTON, idle);
            push(go.on_hover_text(GO_PUBLIC_HINT).clicked(), Action::GoPublic);
        }
        let play = big_button(ui, icons::GAME, "Play", FIELD, idle);
        push(
            play.on_hover_text("Starts the game on this PC, ready to join your server").clicked(),
            Action::Play,
        );
        let copy = big_button(ui, icons::COPY, "Copy invite", FIELD, true);
        push(copy.on_hover_text("The command friends paste into the game").clicked(), Action::CopyInvite);
        let star = egui::Button::new(with_icon(icons::STAR, "", 15.5, GOLD)).fill(FIELD);
        let star = ui.add(star.min_size(egui::vec2(38.0, 38.0)));
        let hint = "Add this server to the Favorites list in the game on this PC";
        push(named(star, hint).on_hover_text(hint).clicked(), Action::Favorite);
    }

    /// What ended the map, if that is why there is none.
    fn culprit(&self) -> Option<&Culprit> {
        self.status.as_ref()?.stopped_by.as_ref()
    }

    /// Says what ended the map, with the way out of it.
    fn culprit_notice(&self, ui: &mut egui::Ui, culprit: &Culprit, actions: &mut Vec<Action>) {
        // Without what was switched off by hand meanwhile.
        let parts = culprit.way_out(&self.left_out, &self.settings);
        let label = match (&culprit.part, culprit.how) {
            (Some(Part::ScriptMod(_)), How::Mistake) => "Switch it off and restart",
            (Some(_), _) => "Leave it out and restart",
            (None, _) => "Restart without extras",
        };
        let hint = format!(
            "Without {}. Your settings stay as they are, and \"Use it again\" brings it back.",
            left_out::names(&parts)
        );
        let text = match (culprit.how, culprit.error.file.is_empty()) {
            (How::Mistake | How::GameError { .. }, _) => culprit.explain(),
            (How::Crash, true) => {
                "The server crashed, and BOIII does not say in which script. The Log page has the \
                             details."
                    .into()
            }
            (How::Crash, false) => format!(
                "The server crashed while {} was running. The Log page has the details.",
                culprit.whose()
            ),
        };
        notice(ui, icons::ERROR, &text, BAD, |ui| {
            let idle = self.busy.is_none();
            if !parts.is_empty() {
                let without = button_if(ui, idle, icons::RESTART, label);
                let mistake = culprit.how == How::Mistake;
                let without = if mistake { without } else { without.on_hover_text(hint) };
                if without.clicked() {
                    let why = culprit.error.describe();
                    actions.push(Action::RestartWithout(parts, why, culprit.cause()));
                }
            }
            if culprit.how == (How::GameError { files: true })
                && button_if(ui, idle, icons::REPAIR, "Repair files").clicked()
            {
                actions.push(Action::Repair);
            }
            // A crash may have been the only one.
            let again = culprit.how == How::Crash || culprit.part.is_none();
            if again && button_if(ui, idle, icons::RESTART, "Restart").clicked() {
                actions.push(Action::Restart);
            }
        });
    }

    /// How long the server has been without a map, as far as this window saw it.
    fn loading_for(&self) -> Duration {
        self.seen.map(|seen| seen.silent.elapsed()).unwrap_or_default()
    }

    /// Says why the map may never come up, or that the server is gone, although
    /// no error says so.
    fn trouble_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // Not for a server that this window never saw: the PC may have been
        // switched off with it.
        let (Some(status), Some(seen)) = (&self.status, self.seen) else { return };
        let Some(text) = seen.trouble(status, Instant::now()) else { return };
        let (icon, color, again) = match status.state {
            State::Stopped => (icons::ERROR, BAD, "Start again"),
            _ => (icons::WARNING, WARN, "Restart"),
        };
        notice(ui, icon, &text, color, |ui| {
            let idle = self.busy.is_none();
            let hint = "Stops the server and looks for damaged and missing files.";
            if button_if(ui, idle, icons::REPAIR, "Repair files").on_hover_text(hint).clicked() {
                actions.push(Action::Repair);
            }
            if button_if(ui, idle, icons::RESTART, again).clicked() {
                actions.push(Action::Restart);
            }
        });
    }

    /// Names what the server goes without, because it ended the map before.
    fn left_out_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let names = self.left_out.iter().map(LeftOut::what).collect::<Vec<_>>().join(", ");
        let has = |cause: Cause| self.left_out.iter().any(|out| out.cause == cause);
        let why = match () {
            _ if has(Cause::Suspicion) => "the server did not stay up",
            _ if has(Cause::Crash) => "the server crashed",
            _ => "a mistake ended the map",
        };
        let text = format!("Left out, because {why}: {names}. Everything else runs.");
        let label = if self.running() { "Use it again and restart" } else { "Use it again" };
        let mistakes = self.left_out.iter().map(|out| out.why.as_str()).collect::<Vec<_>>().join("\n");
        let hint = format!(
            "{mistakes}\n\nFor when it was mended, or for another map. If it ends the map again, this \
             window says so."
        );
        notice(ui, icons::WARNING, &text, WARN, |ui| {
            if button_if(ui, self.busy.is_none(), icons::RESTART, label).on_hover_text(hint).clicked() {
                actions.push(Action::UseAgain);
            }
        });
    }

    /// Friends would only see "No response", and nothing here would say why.
    fn strangers_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        notice(ui, icons::WARNING, public::STRANGERS_CAN_CHEAT, WARN, |ui| {
            let free = self.busy.is_none();
            if button_if(ui, free, icons::CLOSE, "Leave it so").clicked() {
                actions.push(Action::LetStrangersCheat);
            }
            let hint = "Sets a password that is easy to type, in the running game, too. Nobody is dropped; \
                        your friends need the new invite.";
            if button_if(ui, free, icons::KEY, "Set a password").on_hover_text(hint).clicked() {
                actions.push(Action::LockStrangersOut);
            }
        });
    }

    /// The program of the tunnel is somebody else's, and can be closed.
    fn tunnel_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(found) = self.tunnel.as_ref().filter(|found| !found.works()) else { return };
        notice(ui, icons::TUNNEL, &found.describe(self.server_port()), WARN, |ui| {
            if button_if(ui, self.busy.is_none(), icons::SEARCH, "Try again").clicked() {
                actions.push(Action::NetCheck);
            }
        });
    }

    fn kept_out_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let text = "The Windows Firewall keeps everybody else out of this server, also friends in your home.";
        notice(ui, icons::SHIELD, text, WARN, |ui| {
            self.let_friends_in_button(ui, actions);
            if button(ui, icons::CLOSE, "Not now").clicked() {
                actions.push(Action::LeaveFirewall);
            }
        });
    }

    pub(crate) fn let_friends_in_button(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let hint = "Adds a rule to the Windows Firewall that lets players reach the server program \
                    (boiii.exe), and nothing else. Windows asks for your permission first.";
        if button_if(ui, self.busy.is_none(), icons::PERSON, "Let friends in").on_hover_text(hint).clicked() {
            actions.push(Action::LetFriendsIn);
        }
    }

    /// The provider has given out another address, or the router at home.
    fn old_invite_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(old) = &self.old_invite else {
            if self.old_password {
                let text =
                    "The server has another password now, and the invite you sent lets nobody in. Send \
                    the new one to those who may join.";
                notice(ui, icons::MAIL, text, WARN, |ui| {
                    if button(ui, icons::COPY, "Copy new invite").clicked() {
                        actions.push(Action::CopyInvite);
                    }
                });
            }
            return;
        };
        let (text, now) = match (self.open_to_internet(), bsm_core::net::preferred(&self.addresses)) {
            (Some(open), _) => (
                "Your internet address has changed, and the invite you sent leads nowhere now. Send your \
                 friends the new one.",
                open.address.clone(),
            ),
            (None, Some(here)) => (
                "The server is at another address in your home now, and the invite you sent leads nowhere. Send \
                 your friends the new one.",
                format!("{}:{}", here.ip, self.server_port()),
            ),
            _ => return,
        };
        notice(ui, icons::MAIL, text, WARN, |ui| {
            let hint = format!("Before: {old}. Now: {now}.");
            if button(ui, icons::COPY, "Copy new invite").on_hover_text(hint).clicked() {
                actions.push(Action::CopyInvite);
            }
        });
    }

    fn updated_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(before) = &self.updated_from else { return };
        let mut text = format!("This is version {} now, before it was {before}.", bsm_core::VERSION);
        // The files of the game mode are written when it starts.
        if self.running() {
            text.push_str(" The server that is running gets the news with its next restart.");
        }
        notice(ui, icons::DONE, &text, GOOD, |ui| {
            if button(ui, icons::OPEN, "What is new").clicked() {
                actions.push(Action::UpdateRead(true));
            }
            if button(ui, icons::DONE, "OK").clicked() {
                actions.push(Action::UpdateRead(false));
            }
        });
    }

    /// Friends do not know why they were dropped, and wait for a word.
    fn mended_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(mended) = &self.mended else { return };
        notice(ui, icons::RESTART, &mended.explain(), WARN, |ui| {
            if button(ui, icons::DONE, "OK").clicked() {
                actions.push(Action::MendedRead);
            }
            if mended.round.is_none() && !self.settings.autosave {
                let hint = "If it happens again, the players go on from their last round.";
                if button(ui, icons::SAVE, "Save every round").on_hover_text(hint).clicked() {
                    actions.push(Action::Autosave);
                }
            }
        });
    }

    /// Names the Workshop map or mod that is out of date.
    fn newer_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        // One is enough at a time; those that only need a restart come first.
        let here = self.newer.iter().find(|newer| newer.here);
        let Some(newer) = here.or(self.newer.first()) else { return };
        let mut text = newer.explain();
        if newer.here {
            text.push_str(" The restart comes by itself when nobody is playing.");
        }
        notice(ui, icons::DOWNLOAD, &text, WARN, |ui| {
            if newer.here {
                if button_if(ui, self.busy.is_none(), icons::RESTART, "Restart now").clicked() {
                    actions.push(Action::Restart);
                }
                return;
            }
            let hint = "Steam updates it while it runs. If nothing is listed there, open the map's page \
                        in the Workshop, unsubscribe and subscribe again.";
            if button(ui, icons::DOWNLOAD, "Steam's downloads").on_hover_text(hint).clicked() {
                actions.push(Action::OpenUrl("steam://open/downloads".into()));
            }
        });
    }

    /// Says what a restart of the server would mend: a map that ended, parts
    /// that are left out, or settings that it does not follow yet.
    pub(crate) fn restart_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if let Some(damage) = &self.damage {
            notice(ui, icons::WARNING, damage, WARN, |ui| {
                let hint = "Writes the settings that this window shows into the file.";
                if button(ui, icons::SAVE, "Write it now").on_hover_text(hint).clicked() {
                    actions.push(Action::MendSettings);
                }
            });
        }
        if let Some(little) = &self.little_room {
            notice(ui, icons::WARNING, little, WARN, |ui| {
                let hint = "Opens Windows' Settings > System > Storage.";
                if button(ui, icons::OPEN, "See what is big").on_hover_text(hint).clicked() {
                    actions.push(Action::OpenUrl("ms-settings:storagesense".into()));
                }
            });
        }
        if let Some(culprit) = self.culprit() {
            return self.culprit_notice(ui, culprit, actions);
        }
        self.trouble_notice(ui, actions);
        self.updated_notice(ui, actions);
        if !self.left_out.is_empty() {
            self.left_out_notice(ui, actions);
        }
        if self.running() {
            self.mended_notice(ui, actions);
            if self.kept_out {
                self.kept_out_notice(ui, actions);
            }
            self.tunnel_notice(ui, actions);
            if self.strangers {
                self.strangers_notice(ui, actions);
            }
            self.old_invite_notice(ui, actions);
            self.newer_notice(ui, actions);
        }
        self.changes_notice(ui, actions);
    }

    /// The server still plays with what was set when it was started.
    fn changes_notice(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let Some(runs) = self.runs.as_ref().filter(|_| self.running()) else { return };
        if runs.settings == self.settings.at_start() {
            return;
        }
        let (usable, waiting) = (runs.can_use(&self.settings), runs.waiting(&self.settings));
        let mut text = String::new();
        if !usable.is_empty() {
            text = format!("Not in the running game yet: {}.", in_words(&usable));
        }
        if !waiting.is_empty() {
            let and = if usable.is_empty() { "Your changes wait" } else { " Other changes wait" };
            text += &format!("{and} for a restart: {}.", in_words(&waiting));
            text += &match self.players.len() {
                0 => String::new(),
                1 => " It drops the player who is in the game.".into(),
                n => format!(" It drops the {n} players who are in the game."),
            };
        }
        let up = self.status.as_ref().is_some_and(|s| s.state == State::Running);
        notice(ui, icons::RESTART, &text, WARN, |ui| {
            let free = self.busy.is_none();
            if !waiting.is_empty() && button_if(ui, free, icons::RESTART, "Restart now").clicked() {
                actions.push(Action::Restart);
            }
            let use_now = |ui: &mut egui::Ui| button_if(ui, free && up, icons::DONE, "Use now");
            if !usable.is_empty() && use_now(ui).on_hover_text(USE_NOW_HINT).clicked() {
                actions.push(Action::UseNow);
            }
        });
    }
}

/// Covers a picture with the card's colour, thinner from left to right.
fn fade(ui: &egui::Ui, rect: egui::Rect) {
    let mut mesh = egui::Mesh::default();
    // Three stops: hidden, half, and a veil that keeps chips readable.
    for (x, alpha) in [(0.0, 1.0), (0.55, 0.62), (1.0, 0.28)] {
        let x = rect.left() + rect.width() * x;
        let color = CARD.gamma_multiply(alpha);
        mesh.colored_vertex(egui::pos2(x, rect.top()), color);
        mesh.colored_vertex(egui::pos2(x, rect.bottom()), color);
    }
    for i in [0, 2] {
        mesh.add_triangle(i, i + 1, i + 2);
        mesh.add_triangle(i + 1, i + 2, i + 3);
    }
    ui.painter().add(mesh);
}

//! Friends tab: invite commands, tunnel address and the network check.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::joining;
use bsm_core::net::{self, Addr, AddrKind};
use bsm_core::netcheck::{self, Level};
use bsm_core::reached;
use eframe::egui::{self, RichText};

const PUBLIC_HINT: &str =
    "Starts the server, lets players through the Windows Firewall and asks your router to \
    open the port. You are asked before anything changes, and Stop server closes the port again.";

const LOOKED_AFTER_HINT: &str = "This program keeps the PC awake and the port open, and starts the server \
    again after a crash. You can close the window: it asks, and goes on in the background.";

const TUNNEL_HINT: &str = "For friends over the internet when your provider shares one public address \
    (4G/5G) and you do not use a VPN: a free UDP tunnel such as playit.gg, pointing to 127.0.0.1 and \
    your server port.";

const NET_CHECK_HINT: &str =
    "Looks at the firewall, your public address and the BOIII server list. Changes nothing.";

const LIST_HINT: &str = "While the server is public, everybody can find it in the game. Off: only people \
    with your invite.";
const FORWARDED_HINT: &str = "For a router without UPnP or NAT-PMP, after you have forwarded the server's \
    UDP port to this PC there. Go public then asks the router nothing.";
const LIST_TUNNEL_HINT: &str = "Not with a tunnel: the list can only show the address of this PC.";

const CANNOT_JOIN_HINT: &str = "What does BOIII say to them, at the top of the screen or in the console?";

const MESSAGE_HINT: &str = "For somebody who has never joined: what they need, where to get the map and \
    the mod, and the command.";

/// Who can use a connect command for this kind of address.
fn address_note(kind: AddrKind) -> String {
    match kind {
        AddrKind::Lan => "same home network".into(),
        AddrKind::Together(vpn) => format!("friends in your {} network", vpn.name()),
        AddrKind::Vpn => "address in a VPN, or shared by your provider".into(),
        AddrKind::Public => "public address of this PC".into(),
    }
}

fn level_badge(level: Level) -> (char, egui::Color32, &'static str) {
    match level {
        Level::Good => (icons::DONE, GOOD, "Good"),
        Level::Warn => (icons::WARNING, WARN, "Warning"),
        Level::Info => (icons::INFO, MUTED, "Info"),
    }
}

impl App {
    pub(crate) fn friends_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        card(ui, icons::MAIL, "Invite", |ui| self.invite_card(ui, actions));
        card(ui, icons::PUBLIC, "Play over the internet", |ui| self.public_card(ui, actions));
        card(ui, icons::NETWORK, "Can friends reach me?", |ui| self.net_check_card(ui, actions));
        card(ui, icons::PERSON, "A friend cannot get in?", |ui| self.cannot_join_card(ui));
        card(ui, icons::TUNNEL, "Tunnel address (Playit)", |ui| self.tunnel_card(ui, actions));
    }

    fn public_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        self.public_state(ui, actions);
        ui.add_space(8.0);
        // The list would show this PC's address, and the tunnel is not there.
        let tunnel = self.settings.tunnel_address().is_some();
        let mut listed = self.settings.listed && !tunnel;
        let hint = if tunnel { LIST_TUNNEL_HINT } else { LIST_HINT };
        ui.add_enabled_ui(!tunnel, |ui| {
            switch_row(ui, &mut listed, "Show in BOIII's server list", hint);
        });
        if tunnel {
            return;
        }
        self.settings.listed = listed;
        switch_row(ui, &mut self.settings.port_forwarded, "I opened the port myself", FORWARDED_HINT);
    }

    fn public_state(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let idle = self.busy.is_none();
        let Some(open) = self.open_to_internet() else {
            muted(ui, PUBLIC_HINT);
            ui.add_space(4.0);
            if big_button(ui, icons::PUBLIC, "Go public", ACCENT_BUTTON, idle).clicked() {
                actions.push(Action::GoPublic);
            }
            return;
        };
        if self.tunnel.as_ref().is_some_and(|found| !found.works()) {
            let text = format!("Your tunnel {} does not lead to the server", open.address);
            icon_label(ui, icons::WARNING, &text, 15.0, WARN);
        } else {
            icon_label(ui, icons::DONE, &format!("Open to the internet at {}", open.address), 15.0, GOOD);
        }
        match self.reached {
            Some(when) => {
                icon_label(ui, icons::DONE, &reached::proof(when), 15.0, GOOD);
            }
            None if open.is_direct() => muted(ui, reached::NOT_YET),
            None => {}
        }
        muted(ui, LOOKED_AFTER_HINT);
        ui.add_space(4.0);
        if button_if(ui, idle, icons::PUBLIC_OFF, "Close to the internet").clicked() {
            actions.push(Action::GoPrivate);
        }
    }

    fn invite_card(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let how = format!("In the game's main menu, friends press {} and paste this:", net::CONSOLE_KEY);
        muted(ui, &how);
        inset(ui, |ui| {
            let copy = |ui: &mut egui::Ui| {
                if button(ui, icons::COPY, "Copy").clicked() {
                    actions.push(Action::CopyInvite);
                }
            };
            split(ui, copy, |ui| {
                let command = RichText::new(self.invite()).monospace().size(15.0);
                ui.add(egui::Label::new(command).truncate());
            });
        });
        if let Some(limit) = self.limit_of_invite() {
            let go = |ui: &mut egui::Ui| {
                if button_if(ui, self.busy.is_none(), icons::PUBLIC, "Go public").clicked() {
                    actions.push(Action::GoPublic);
                }
            };
            split(ui, go, |ui| {
                named(icon_label(ui, icons::WARNING, "", 15.0, WARN), "Warning");
                ui.add(egui::Label::new(RichText::new(limit).color(WARN).size(14.0)).wrap());
            });
        }
        ui.horizontal(|ui| {
            if button(ui, icons::CHAT, "Copy a message for friends").clicked() {
                actions.push(Action::CopyMessage);
            }
            muted_beside(ui, MESSAGE_HINT);
        });
        let add_ons = self.needed_by_players().add_ons;
        if !add_ons.is_empty() {
            let names: Vec<String> = add_ons.iter().map(|add_on| add_on.words()).collect();
            ui.horizontal_top(|ui| {
                named(icon_label(ui, icons::INFO, "", 15.0, MUTED), "Info");
                muted_beside(ui, &format!("Every player needs {} from Steam.", names.join(" and ")));
            });
        }

        ui.add_space(6.0);
        let port = self.server_port();
        let invite = self.invite();
        let password = self.met().password;
        let command_for = |a: &Addr| net::connect_command(&a.ip.to_string(), port, &password);
        let others: Vec<_> = self.addresses.iter().map(|a| (a, command_for(a))).collect();
        let others: Vec<_> = others.into_iter().filter(|(_, command)| *command != invite).collect();
        if !others.is_empty() {
            field_label(ui, "Other addresses of this PC");
        }
        for (address, command) in others {
            ui.horizontal(|ui| {
                if named(icon_button(ui, true, icons::COPY, "Copy this command"), &format!("Copy {command}"))
                    .clicked()
                {
                    actions.push(Action::Copy(command.clone(), "Command"));
                }
                ui.label(RichText::new(command).monospace());
                muted(ui, &address_note(address.kind));
            });
        }
    }

    fn cannot_join_card(&self, ui: &mut egui::Ui) {
        muted(ui, CANNOT_JOIN_HINT);
        ui.add_space(4.0);
        let needed = self.needed_by_players();
        let (proof, port) = (self.proof(), self.server_port());
        for obstacle in joining::obstacles(&self.met(), port, self.reach(), proof.as_deref(), &needed) {
            let seen = RichText::new(obstacle.seen).size(14.5).color(INK);
            egui::CollapsingHeader::new(seen)
                .id_salt(obstacle.seen)
                .show(ui, |ui| ui.add(egui::Label::new(RichText::new(&obstacle.help).size(14.5)).wrap()));
        }
    }

    fn tunnel_card(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        muted(ui, TUNNEL_HINT);
        ui.horizontal(|ui| {
            let address = egui::TextEdit::singleline(&mut self.settings.playit_address)
                .desired_width(300.0)
                .hint_text(example("name.joinmc.link:12345"));
            named(ui.add(address), "Address of the playit.gg tunnel");
            let valid = netcheck::normalize_tunnel(&self.settings.playit_address).is_some();
            if !self.settings.playit_address.trim().is_empty() && !valid {
                ui.label(RichText::new("Needs the form host:port").color(WARN));
            }
            if button(ui, icons::OPEN, "Open playit.gg").clicked() {
                actions.push(Action::OpenUrl("https://playit.gg".into()));
            }
        });

        let mut use_tunnel = self.settings.use_playit;
        switch_row(
            ui,
            &mut use_tunnel,
            "Use the tunnel address in invites",
            "Keep the tunnel program running while you host.",
        );
        if let Some(found) = &self.tunnel {
            let (icon, color) = if found.works() { (icons::DONE, GOOD) } else { (icons::WARNING, WARN) };
            ui.horizontal_top(|ui| {
                icon_label(ui, icon, "", 15.0, color);
                let text = RichText::new(found.describe(self.server_port())).color(color).size(14.5);
                ui.add(egui::Label::new(text).wrap());
            });
        }
        // A half-typed address is never used in invites.
        let valid = netcheck::normalize_tunnel(&self.settings.playit_address).is_some();
        self.settings.use_playit = use_tunnel && valid;
    }

    fn net_check_card(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        ui.horizontal(|ui| {
            if button_if(ui, self.busy.is_none(), icons::SEARCH, "Check network").clicked() {
                actions.push(Action::NetCheck);
            }
            if self.net_check_running {
                ui.add(egui::Spinner::new());
                muted(ui, "This takes a few seconds.");
            } else {
                muted_beside(ui, NET_CHECK_HINT);
            }
        });

        let Some(findings) = &self.net_findings else { return };
        ui.add_space(4.0);
        for (level, text) in findings {
            ui.horizontal_top(|ui| {
                let (icon, color, words) = level_badge(*level);
                named(icon_label(ui, icon, "", 15.0, color), words);
                ui.add(egui::Label::new(RichText::new(text).size(14.5)).wrap());
            });
        }
        // While the server runs, a notice at the top has the button.
        if self.kept_out && !self.running() {
            self.let_friends_in_button(ui, actions);
        }
    }
}

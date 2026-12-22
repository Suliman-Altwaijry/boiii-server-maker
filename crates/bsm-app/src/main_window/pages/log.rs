//! Log tab: everything the jobs wrote, what the server writes, and its console.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::paths;
use bsm_core::server::State;
use bsm_core::server_log::Tone;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, FontId};

const REPORT_HINT: &str = "What somebody who helps needs to know, without passwords and addresses, \
    ready to paste into a bug report.";

const CONSOLE_HINT: &str = "Command for the server, for example: status";

fn line_color(line: &str) -> egui::Color32 {
    let line = line.trim_start();
    if line.starts_with("ERROR") {
        BAD
    } else if line.starts_with("--- ") && line.trim_end().ends_with(" ---") {
        ACCENT
    } else if line.starts_with("> ") {
        GOOD
    } else {
        INK
    }
}

fn tone_color(tone: Tone) -> egui::Color32 {
    match tone {
        Tone::Plain => INK,
        Tone::Good => GOOD,
        Tone::Warn => WARN,
        Tone::Bad => BAD,
        Tone::Start => ACCENT,
    }
}

type ShownLine<'a> = (&'a str, egui::Color32);

fn joined(lines: &[ShownLine]) -> String {
    lines.iter().map(|(text, _)| *text).collect::<Vec<_>>().join("\n")
}

/// The same text as [`joined`], in its colours.
fn coloured(lines: &[ShownLine], width: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = width;
    for (n, (text, color)) in lines.iter().enumerate() {
        let format = TextFormat::simple(FontId::monospace(13.5), *color);
        if n > 0 {
            job.append("\n", 0.0, format.clone());
        }
        job.append(text, 0.0, format);
    }
    job
}

impl App {
    pub(crate) fn log_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let mut view = self.log_view;
        let choose =
            |ui: &mut egui::Ui| views(ui, &mut view, &["This program", "Server"], "what the log shows");
        card_with(ui, icons::LOG, "Log", choose, |ui| {
            let lines: Vec<ShownLine> = match self.log_view {
                0 => self.log.iter().map(|line| (line.as_str(), line_color(line))).collect(),
                _ => self.server_log.iter().map(|l| (l.text.as_str(), tone_color(l.tone))).collect(),
            };
            ui.horizontal(|ui| {
                if button(ui, icons::COPY, "Copy all").clicked() {
                    actions.push(Action::Copy(joined(&lines).replace('\n', "\r\n"), "Log"));
                }
                let report = button_if(ui, self.busy.is_none(), icons::REPORT, "Copy problem report");
                if report.on_hover_text(REPORT_HINT).clicked() {
                    actions.push(Action::Report);
                }
                if button(ui, icons::FOLDER, "Data folder").clicked() {
                    actions.push(Action::Open(paths::data_dir()));
                }
                let search = egui::TextEdit::singleline(&mut self.log_search).hint_text(example("Search"));
                let search = ui.add(search.desired_width(ui.available_width().min(220.0)));
                named(search, "Search the log");
            });

            let words = self.log_search.trim().to_lowercase();
            let mut shown = lines;
            shown.retain(|(line, _)| words.is_empty() || line.to_lowercase().contains(&words));
            if self.log_view == 1 && self.server_log.is_empty() {
                shown.push(("Nothing yet. What the server writes appears here once it was started.", MUTED));
            }
            let text = joined(&shown);
            let console = 46.0;
            egui::ScrollArea::vertical()
                .stick_to_bottom(true)
                .max_height((ui.available_height() - console - 24.0).max(120.0))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut layouter = |ui: &egui::Ui, _: &str, width: f32| {
                        ui.fonts(|fonts| fonts.layout_job(coloured(&shown, width)))
                    };
                    let mut text = text.as_str();
                    let log = egui::TextEdit::multiline(&mut text)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY)
                        .layouter(&mut layouter)
                        .frame(false);
                    named(ui.add(log), "Log");
                    keyboard(ui);
                });
            ui.add_space(2.0);
            self.console_line(ui, actions);
        });
        self.log_view = view;
    }

    fn console_line(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let running = self.status.as_ref().is_some_and(|s| s.state == State::Running);
        ui.horizontal(|ui| {
            icon_label(ui, icons::CONSOLE, "", 16.0, if running { ACCENT } else { MUTED });
            let hint = if running { CONSOLE_HINT } else { "The console works while the server runs" };
            let input = egui::TextEdit::singleline(&mut self.console_line)
                .font(egui::TextStyle::Monospace)
                .desired_width(ui.available_width() - 100.0)
                .interactive(running)
                .hint_text(example(hint));
            let input = named(ui.add_enabled(running, input), "Command for the server's console");
            if input.has_focus() {
                // The commands from before, as in every console.
                let (up, down) =
                    ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
                let last = self.console_history.len();
                let at = self.console_at.min(last);
                if up && at > 0 {
                    self.console_at = at - 1;
                    self.console_line = self.console_history[at - 1].clone();
                } else if down && at < last {
                    self.console_at = at + 1;
                    self.console_line = self.console_history.get(at + 1).cloned().unwrap_or_default();
                }
            }
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let ready = running && !self.console_line.trim().is_empty();
            let send = button_if(ui, ready, icons::SEND, "Send").clicked();
            if ready && (send || enter) {
                let line = std::mem::take(&mut self.console_line).trim().to_string();
                self.console_history.retain(|old| *old != line);
                self.console_history.push(line.clone());
                self.console_at = self.console_history.len();
                actions.push(Action::Console(line));
                input.request_focus();
            }
        });
    }
}

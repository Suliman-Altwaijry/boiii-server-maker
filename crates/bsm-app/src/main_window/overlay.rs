//! Things drawn on top of the page: the question/notice dialog, the toast,
//! and the hint while files are dragged over the window.

use crate::actions::Action;
use crate::theme::{ACCENT_BUTTON, FIELD, GOOD, HIGHLIGHT, INK};
use crate::widgets::{announced, big_button, button, named, with_icon, MOUSE};
use crate::{icons, App, Toast};
use eframe::egui::{self, Color32, RichText, Rounding};
use std::time::Duration;

impl App {
    pub(crate) fn draw_overlays(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let mut close = None;
        if let Some(d) = &self.dialog {
            // Enter and Esc work too, but Enter never says yes to a question.
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                close = Some((!d.cancel).then_some(false));
            } else if d.no.is_none() && ctx.input(|i| i.key_pressed(egui::Key::Enter)) {
                close = Some(Some(true));
            }
            // Dim the window behind the question.
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("dim")).order(egui::Order::Middle).fixed_pos(screen.min).show(
                ctx,
                |ui| {
                    ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(150));
                    ui.allocate_rect(screen, MOUSE);
                },
            );
            egui::Window::new("dialog")
                .title_bar(false) // The Tab key would stop there.
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .frame(egui::Frame::window(&ctx.style()).inner_margin(egui::Margin::same(20.0)))
                .show(ctx, |ui| {
                    ui.set_max_width(520.0);
                    ui.label(RichText::new(&d.title).size(18.0).strong().color(Color32::WHITE));
                    ui.add_space(4.0);
                    let text = egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(&d.text).size(14.5)).wrap());
                    });
                    // The focus begins on the text: a screen reader reads it, and no
                    // key says yes by accident. Tab goes on to the buttons.
                    let readable = egui::Sense { click: false, drag: false, focusable: true };
                    let text = ui.interact(text.inner_rect, egui::Id::new("dialog-text"), readable);
                    let words = format!("{}\n{}", d.title, d.text);
                    text.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &words));
                    if ctx.memory(|m| m.focused().is_none()) {
                        text.request_focus();
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if big_button(ui, icons::DONE, d.yes, ACCENT_BUTTON, true).clicked() {
                            close = Some(Some(true));
                        }
                        if let Some(no) = d.no {
                            let icon = if d.cancel { icons::STOP } else { icons::CLOSE };
                            if big_button(ui, icon, no, FIELD, true).clicked() {
                                close = Some(Some(false));
                            }
                        }
                        if d.cancel && big_button(ui, icons::CLOSE, "Cancel", FIELD, true).clicked() {
                            close = Some(None);
                        }
                    });
                });
        }
        if let Some(answer) = close {
            if let Some(d) = self.dialog.take() {
                // Without an answer, whoever asked sees that the question is gone.
                if let (Some(reply), Some(answer)) = (d.reply, answer) {
                    let _ = reply.send(answer);
                }
                self.focus_again(ctx);
            }
        }

        if let Some(Toast { text, since, undo }) = &self.toast {
            // There must be time to read it and to reach the button.
            if since.elapsed() > Duration::from_secs(if undo.is_some() { 10 } else { 4 }) {
                self.toast = None;
            } else {
                egui::Area::new(egui::Id::new("toast"))
                    .order(egui::Order::Tooltip)
                    .anchor(egui::Align2::CENTER_BOTTOM, [95.0, -22.0])
                    .show(ctx, |ui| {
                        egui::Frame::none()
                            .fill(HIGHLIGHT)
                            .rounding(Rounding::same(10.0))
                            .inner_margin(egui::Margin::symmetric(16.0, 10.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let label = with_icon(icons::INFO, text, 14.5, Color32::WHITE);
                                    announced(ui.label(label), text);
                                    if let Some(change) = undo {
                                        ui.add_space(6.0);
                                        let button = button(ui, icons::UNDO, "Undo");
                                        if named(button, &format!("Undo: {text}")).clicked() {
                                            actions.push(Action::Undo(change.clone()));
                                        }
                                    }
                                });
                            });
                    });
                ctx.request_repaint_after(Duration::from_millis(300));
            }
        }

        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            let screen = ctx.screen_rect();
            let painter =
                ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::new("drop-hint")));
            painter.rect_filled(screen, 0.0, Color32::from_black_alpha(170));
            let frame = screen.shrink(26.0);
            painter.rect_stroke(frame, Rounding::same(16.0), egui::Stroke::new(3.0_f32, GOOD));
            let text = with_icon(icons::DOWNLOAD, "Drop script mods here (.gsc, folders or .zip)", 22.0, INK);
            let text = painter.layout_job(text);
            painter.galley(screen.center() - text.rect.size() / 2.0, text, INK);
        }
    }
}

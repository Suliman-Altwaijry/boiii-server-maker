//! Small building blocks shared by the pages: cards, buttons with icons,
//! switches, chips.

use crate::theme::*;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Color32, FontId, Response, RichText, Rounding, Stroke};

/// A rounded panel with an icon and a title; every page is a column of these.
pub fn card(ui: &mut egui::Ui, icon: char, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    card_with(ui, icon, title, |_| {}, add);
}

/// The same with something at the right end of the title, such as a button.
pub fn card_with(
    ui: &mut egui::Ui,
    icon: char,
    title: &str,
    right: impl FnOnce(&mut egui::Ui),
    add: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(12.0))
        .stroke(Stroke::new(1.0_f32, LINE.gamma_multiply(0.45)))
        .inner_margin(egui::Margin::same(18.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon_tile(ui, icon, ACCENT);
                ui.label(RichText::new(title).size(17.0).strong().color(Color32::WHITE));
                ui.with_layout(egui::Layout::right_to_left(Align::Center), right);
            });
            ui.add_space(4.0);
            add(ui);
        });
    ui.add_space(12.0);
}

/// An icon on a small tinted square.
fn icon_tile(ui: &mut egui::Ui, icon: char, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(30.0, 30.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, Rounding::same(8.0), color.gamma_multiply(0.16));
    paint_icon(ui, rect.center(), icon, 18.0, color);
}

/// An icon in the middle of a place that is painted by hand.
pub fn paint_icon(ui: &egui::Ui, center: egui::Pos2, icon: char, size: f32, color: Color32) {
    let font = FontId::new(size, icon_family());
    ui.painter().text(center, egui::Align2::CENTER_CENTER, icon, font, color);
}

/// Text with an icon in front of it, for labels and buttons.
pub fn with_icon(icon: char, text: &str, size: f32, color: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let format = |font: FontId, color| TextFormat {
        font_id: font,
        color,
        valign: Align::Center,
        ..Default::default()
    };
    job.append(&icon.to_string(), 0.0, format(FontId::new(size * 1.22, icon_family()), color));
    if !text.is_empty() {
        job.append(text, size * 0.45, format(FontId::proportional(size), color));
    }
    job
}

/// A line of text with an icon in front of it.
pub fn icon_label(ui: &mut egui::Ui, icon: char, text: &str, size: f32, color: Color32) -> Response {
    ui.label(with_icon(icon, text, size, color))
}

/// An ordinary button.
pub fn button(ui: &mut egui::Ui, icon: char, text: &str) -> Response {
    button_if(ui, true, icon, text)
}

pub fn button_if(ui: &mut egui::Ui, enabled: bool, icon: char, text: &str) -> Response {
    ui.add_enabled(enabled, egui::Button::new(with_icon(icon, text, 14.5, INK)))
}

/// A small square button that is only an icon. `hint` says what it does.
pub fn icon_button(ui: &mut egui::Ui, enabled: bool, icon: char, hint: &str) -> Response {
    let button = egui::Button::new(with_icon(icon, "", 14.5, INK)).min_size(egui::vec2(30.0, 28.0));
    let before = ui.spacing().button_padding;
    ui.spacing_mut().button_padding = egui::vec2(5.0, 3.0);
    let response = ui.add_enabled(enabled, button).on_hover_text(hint);
    ui.spacing_mut().button_padding = before;
    response
}

/// A filled call-to-action button.
pub fn big_button(ui: &mut egui::Ui, icon: char, text: &str, fill: Color32, enabled: bool) -> Response {
    let button = egui::Button::new(with_icon(icon, text, 15.5, Color32::WHITE))
        .fill(fill)
        .min_size(egui::vec2(38.0, 38.0));
    ui.add_enabled(enabled, button)
}

/// A small rounded label: one fact with its icon.
pub fn chip(ui: &mut egui::Ui, icon: char, text: &str, color: Color32) -> Response {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.15))
        .rounding(Rounding::same(11.0))
        .inner_margin(egui::Margin::symmetric(9.0, 3.0))
        .show(ui, |ui| ui.add(egui::Label::new(with_icon(icon, text, 13.0, color)).extend()))
        .response
}

/// A coloured strip that says something important, with room for a button.
pub fn notice(ui: &mut egui::Ui, icon: char, text: &str, color: Color32, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.12))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(14.0, 9.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            split(ui, add, |ui| {
                ui.add(egui::Label::new(with_icon(icon, text, 14.5, color)).wrap());
            });
        });
    ui.add_space(12.0);
}

/// One row: `right` at the right end, and `left` gets what that leaves.
pub fn split(ui: &mut egui::Ui, right: impl FnOnce(&mut egui::Ui), left: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            right(ui);
            ui.with_layout(egui::Layout::left_to_right(Align::Center), left);
        });
    });
}

/// A box inside a card, a little darker than it.
pub fn inset(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::none()
        .fill(WELL)
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui);
        });
}

/// The example in an empty input. Dimmer than typed text, so it is not
/// mistaken for a value that is already there.
pub fn example(text: &str) -> RichText {
    RichText::new(text).color(MUTED.gamma_multiply(0.7))
}

/// Secondary text: hints and explanations.
pub fn muted(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED).size(13.5));
}

/// The same at the end of a row, where text does not wrap by itself.
pub fn muted_beside(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(MUTED).size(13.5)).wrap());
}

/// Workshop items can have very long titles.
pub fn short(title: &str) -> String {
    if title.chars().count() <= 32 {
        return title.to_string();
    }
    title.chars().take(30).collect::<String>().trim_end().to_string() + "..."
}

/// `1 map`, `2 maps`
pub fn count(number: usize, what: &str) -> String {
    format!("{number} {what}{}", if number == 1 { "" } else { "s" })
}

/// An on/off switch.
pub fn switch(ui: &mut egui::Ui, on: &mut bool) -> Response {
    let size = egui::vec2(42.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(size, egui::Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, ""));
    if ui.is_rect_visible(rect) {
        let t = ui.ctx().animate_bool(response.id, *on);
        let radius = rect.height() / 2.0;
        let fill = Color32::from_rgb(
            egui::lerp(LINE.r() as f32..=ACCENT.r() as f32, t) as u8,
            egui::lerp(LINE.g() as f32..=ACCENT.g() as f32, t) as u8,
            egui::lerp(LINE.b() as f32..=ACCENT.b() as f32, t) as u8,
        );
        let ring = if response.has_focus() { Stroke::new(1.5_f32, INK) } else { Stroke::NONE };
        ui.painter().rect(rect, Rounding::same(radius), fill, ring);
        let x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), t);
        ui.painter().circle(egui::pos2(x, rect.center().y), radius - 3.0, Color32::WHITE, Stroke::NONE);
    }
    response
}

/// A switch with a title and a line of explanation. A click on the title
/// works too.
pub fn switch_row(ui: &mut egui::Ui, on: &mut bool, title: &str, hint: &str) {
    ui.horizontal_top(|ui| {
        switch(ui, on);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let title = egui::Label::new(RichText::new(title).size(15.0)).selectable(false);
            if ui.add(title.sense(egui::Sense::click())).clicked() {
                *on = !*on;
            }
            if !hint.is_empty() {
                ui.label(RichText::new(hint).color(MUTED).size(13.0));
            }
        });
    });
}

/// The small caption above an input.
pub fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(MUTED).size(13.0));
}

const CHOICE_MARGIN: egui::Vec2 = egui::vec2(11.0, 8.0);

fn choice_text(ui: &egui::Ui, title: &str, hint: &str, width: f32) -> [std::sync::Arc<egui::Galley>; 2] {
    let layout = |text: &str, size: f32, color: Color32| {
        ui.painter().layout(text.into(), FontId::proportional(size), color, width - 2.0 * CHOICE_MARGIN.x)
    };
    [layout(title, 14.5, INK), layout(hint, 12.0, MUTED)]
}

/// How high a [`choice`] of this width has to be for its text.
pub fn choice_height(ui: &egui::Ui, title: &str, hint: &str, width: f32) -> f32 {
    let [title, hint] = choice_text(ui, title, hint, width);
    title.rect.height() + 2.0 + hint.rect.height() + 2.0 * CHOICE_MARGIN.y
}

/// One of several choices, as a tile with a title and an explanation.
/// Returns true when it was clicked.
pub fn choice(ui: &mut egui::Ui, selected: bool, title: &str, hint: &str, size: egui::Vec2) -> bool {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if ui.is_rect_visible(rect) {
        let fill = match (selected, response.hovered()) {
            (true, _) => HIGHLIGHT,
            (_, true) => HOVER,
            _ => FIELD,
        };
        let stroke = if selected { Stroke::new(1.5_f32, ACCENT) } else { Stroke::NONE };
        ui.painter().rect(rect, Rounding::same(9.0), fill, stroke);
        let [title, hint] = choice_text(ui, title, hint, rect.width());
        let at = rect.min + CHOICE_MARGIN;
        let below = egui::vec2(0.0, title.rect.height() + 2.0);
        ui.painter().galley(at, title, INK);
        ui.painter().galley(at + below, hint, MUTED);
    }
    response.clicked()
}

/// How many tiles of at least `least` fit next to each other, and how wide
/// they are then.
pub fn columns_of(ui: &egui::Ui, least: f32) -> (usize, f32) {
    let gap = ui.spacing().item_spacing.x;
    let width = ui.available_width();
    let count = (((width + gap) / (least + gap)).floor() as usize).max(1);
    (count, ((width - gap * (count as f32 - 1.0)) / count as f32).floor())
}

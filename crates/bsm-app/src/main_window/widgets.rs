//! Small building blocks shared by the pages: cards, buttons with icons,
//! switches, chips.

use crate::icons;
use crate::theme::*;
use bsm_core::netcheck::Level;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Align, Color32, FontId, Response, RichText, Rounding, Stroke};
use std::ops::RangeInclusive;

/// For what only the mouse uses, so that the Tab key does not stop there.
pub const MOUSE: egui::Sense = egui::Sense { click: true, drag: false, focusable: false };

/// Gives a widget the words that a screen reader says for it. Icons have
/// none, and an input does not know the text next to it.
pub fn named(widget: Response, words: &str) -> Response {
    widget.ctx.accesskit_node_builder(widget.id, |node| node.set_name(words));
    widget
}

/// The same for a text that a screen reader says by itself when it changes.
pub fn announced(widget: Response, words: &str) -> Response {
    let polite = egui::accesskit::Live::Polite;
    widget.ctx.accesskit_node_builder(widget.id, |node| node.set_live(polite));
    named(widget, words)
}

/// What a button reacts to. A disabled one may not ask for the keyboard's
/// focus: egui takes it away again, and the Tab key would start over.
fn press(enabled: bool) -> egui::Sense {
    match enabled {
        true => egui::Sense::click(),
        false => egui::Sense::hover(),
    }
}

/// Adds a button that is greyed out unless `enabled`.
pub fn add_button(ui: &mut egui::Ui, enabled: bool, button: egui::Button) -> Response {
    if enabled && ui.is_enabled() {
        return ui.add(button);
    }
    // It looks like a button although it does not react.
    let usual = ui.visuals().widgets.noninteractive;
    ui.visuals_mut().widgets.noninteractive = ui.visuals().widgets.inactive;
    let response = ui.add_enabled(false, button.sense(press(false)));
    ui.visuals_mut().widgets.noninteractive = usual;
    response
}

/// A number to type or drag, greyed out unless `enabled`.
pub fn number(ui: &mut egui::Ui, enabled: bool, value: &mut u16, range: RangeInclusive<u16>, name: &str) {
    let shown = if enabled && ui.is_enabled() {
        ui.add(egui::DragValue::new(value).range(range).speed(0.2))
    } else {
        add_button(ui, false, egui::Button::new(value.to_string()))
    };
    named(shown, name);
}

/// What the keyboard does in a scroll area: PageUp and PageDown scroll it,
/// and what the Tab key reaches comes into view. Belongs at the end of the
/// content.
pub fn keyboard(ui: &mut egui::Ui) {
    if !ui.is_enabled() {
        return; // Something lies on top of it.
    }
    let pressed = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
    let pages = f32::from(pressed(egui::Key::PageUp)) - f32::from(pressed(egui::Key::PageDown));
    if pages != 0.0 {
        ui.scroll_with_delta(egui::vec2(0.0, pages * ui.clip_rect().height() * 0.85));
    }
    let now = ui.memory(|m| m.focused());
    let before = ui.data_mut(|d| {
        std::mem::replace(d.get_temp_mut_or_default::<Option<egui::Id>>(ui.id().with("focus")), now)
    });
    if now == before || ui.input(|i| i.pointer.any_click()) {
        return;
    }
    let Some(widget) = now.and_then(|id| ui.ctx().read_response(id)) else { return };
    // Anything outside of the scroll area is visible as a whole.
    if widget.interact_rect != widget.rect {
        ui.scroll_to_rect(widget.rect.expand(12.0), None);
    }
}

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
    named(ui.label(with_icon(icon, text, size, color)), text)
}

/// An ordinary button.
pub fn button(ui: &mut egui::Ui, icon: char, text: &str) -> Response {
    button_if(ui, true, icon, text)
}

pub fn button_if(ui: &mut egui::Ui, enabled: bool, icon: char, text: &str) -> Response {
    named(add_button(ui, enabled, egui::Button::new(with_icon(icon, text, 14.5, INK))), text)
}

/// A small square button that is only an icon. `hint` says what it does.
pub fn icon_button(ui: &mut egui::Ui, enabled: bool, icon: char, hint: &str) -> Response {
    icon_button_in(ui, enabled, icon, hint, INK)
}

/// The same in a colour that says something, too.
pub fn icon_button_in(ui: &mut egui::Ui, enabled: bool, icon: char, hint: &str, color: Color32) -> Response {
    let button = egui::Button::new(with_icon(icon, "", 14.5, color)).min_size(egui::vec2(30.0, 28.0));
    let before = ui.spacing().button_padding;
    ui.spacing_mut().button_padding = egui::vec2(5.0, 3.0);
    let response = add_button(ui, enabled, button).on_hover_text(hint);
    ui.spacing_mut().button_padding = before;
    named(response, hint)
}

/// A filled call-to-action button.
pub fn big_button(ui: &mut egui::Ui, icon: char, text: &str, fill: Color32, enabled: bool) -> Response {
    let button = egui::Button::new(with_icon(icon, text, 15.5, Color32::WHITE))
        .fill(fill)
        .min_size(egui::vec2(38.0, 38.0));
    named(add_button(ui, enabled, button), text)
}

/// A small rounded label: one fact with its icon.
pub fn chip(ui: &mut egui::Ui, icon: char, text: &str, color: Color32) -> Response {
    chip_with_text(ui, icon, text, color).response
}

/// The same; the inner response is that of its text.
pub fn chip_with_text(
    ui: &mut egui::Ui,
    icon: char,
    text: &str,
    color: Color32,
) -> egui::InnerResponse<Response> {
    egui::Frame::none()
        .fill(color.gamma_multiply(0.15))
        .rounding(Rounding::same(11.0))
        .inner_margin(egui::Margin::symmetric(9.0, 3.0))
        .show(ui, |ui| named(ui.add(egui::Label::new(with_icon(icon, text, 13.0, color)).extend()), text))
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
                named(ui.add(egui::Label::new(with_icon(icon, text, 14.5, color)).wrap()), text);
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

/// What a check has found, one below the other.
pub fn findings_list(ui: &mut egui::Ui, findings: &[(Level, String)]) {
    for (level, text) in findings {
        let (icon, color, words) = match level {
            Level::Good => (icons::DONE, GOOD, "Good"),
            Level::Warn => (icons::WARNING, WARN, "Warning"),
            Level::Info => (icons::INFO, MUTED, "Info"),
        };
        ui.horizontal_top(|ui| {
            named(icon_label(ui, icon, "", 15.0, color), words);
            ui.add(egui::Label::new(RichText::new(text).size(14.5)).wrap());
        });
    }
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

/// An on/off switch. `name` says what it switches.
pub fn switch(ui: &mut egui::Ui, on: &mut bool, name: &str) -> Response {
    let size = egui::vec2(42.0, 22.0);
    let (rect, mut response) = ui.allocate_exact_size(size, press(ui.is_enabled()));
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    response
        .widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, ui.is_enabled(), *on, name));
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
        named(switch(ui, on, title), &format!("{title}. {hint}"));
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let title = egui::Label::new(RichText::new(title).size(15.0)).selectable(false);
            if ui.add(title.sense(MOUSE)).clicked() {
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
    let (rect, response) = ui.allocate_exact_size(size, press(ui.is_enabled()));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let words = format!("{title}. {hint}");
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::RadioButton, ui.is_enabled(), selected, &words)
    });
    if ui.is_rect_visible(rect) {
        let fill = match (selected, response.hovered()) {
            (true, _) => HIGHLIGHT,
            (_, true) => HOVER,
            _ => FIELD,
        };
        let stroke = match (response.has_focus(), selected) {
            (true, _) => Stroke::new(1.5_f32, INK),
            (_, true) => Stroke::new(1.5_f32, ACCENT),
            _ => Stroke::NONE,
        };
        ui.painter().rect(rect, Rounding::same(9.0), fill, stroke);
        let [title, hint] = choice_text(ui, title, hint, rect.width());
        let at = rect.min + CHOICE_MARGIN;
        let below = egui::vec2(0.0, title.rect.height() + 2.0);
        ui.painter().galley(at, title, INK);
        ui.painter().galley(at + below, hint, MUTED);
    }
    response.clicked()
}

/// The views of a card, next to each other; one of them is open. `about` says
/// what they are views of.
pub fn views(ui: &mut egui::Ui, open: &mut usize, titles: &[&str], about: &str) {
    const SIDES: f32 = 13.0;
    let texts: Vec<_> = titles
        .iter()
        .map(|title| ui.painter().layout_no_wrap(title.to_string(), FontId::proportional(14.0), INK))
        .collect();
    let width: f32 = texts.iter().map(|text| text.size().x + 2.0 * SIDES).sum();
    let (whole, _) = ui.allocate_exact_size(egui::vec2(width, 30.0), egui::Sense::hover());
    ui.painter().rect_filled(whole, Rounding::same(8.0), FIELD);
    let mut left = whole.left();
    for (n, text) in texts.into_iter().enumerate() {
        let size = egui::vec2(text.size().x + 2.0 * SIDES, whole.height());
        let rect = egui::Rect::from_min_size(egui::pos2(left, whole.top()), size);
        left = rect.right();
        let response = ui.interact(rect, ui.id().with((about, n)), press(ui.is_enabled()));
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let words = format!("{}, {about}", titles[n]);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::RadioButton, ui.is_enabled(), *open == n, &words)
        });
        if response.clicked() {
            *open = n;
        }
        let fill = match (*open == n, response.hovered()) {
            (true, _) => ACCENT_BUTTON,
            (_, true) => HOVER,
            _ => Color32::TRANSPARENT,
        };
        let ring = if response.has_focus() { Stroke::new(1.5_f32, INK) } else { Stroke::NONE };
        ui.painter().rect(rect, Rounding::same(8.0), fill, ring);
        ui.painter().galley(rect.center() - text.size() / 2.0, text, INK);
    }
}

/// How many tiles of at least `least` fit next to each other, and how wide
/// they are then.
pub fn columns_of(ui: &egui::Ui, least: f32) -> (usize, f32) {
    let gap = ui.spacing().item_spacing.x;
    let width = ui.available_width();
    let count = (((width + gap) / (least + gap)).floor() as usize).max(1);
    (count, ((width - gap * (count as f32 - 1.0)) / count as f32).floor())
}

/// The keyboard cannot be at something that is not drawn: to a screen reader the
/// window would name what does not exist, and that ends the program. At the end of
/// each frame.
pub fn focus_what_is_there(ctx: &egui::Context) {
    let Some(id) = ctx.memory(|m| m.focused()) else { return };
    let there = ctx.viewport(|v| match &v.this_pass.accesskit_state {
        Some(state) => state.node_builders.contains_key(&id),
        None => v.this_pass.widgets.contains(id),
    });
    if !there {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::icons;
    use eframe::egui::{accesskit::Role, Context, Event, Id, Key, Modifiers, RawInput};

    fn press_of(key: Key) -> RawInput {
        let modifiers = Modifiers::NONE;
        let event = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        RawInput { events: vec![event], ..RawInput::default() }
    }

    fn context() -> Context {
        let ctx = Context::default();
        crate::theme::apply_style(&ctx);
        ctx.enable_accesskit();
        ctx
    }

    #[test]
    fn a_screen_reader_has_words_for_everything() {
        let ctx = context();
        let draw = |ctx: &Context| {
            egui::CentralPanel::default().show(ctx, |ui| {
                button(ui, icons::COPY, "Copy");
                button_if(ui, false, icons::SEND, "Send");
                big_button(ui, icons::PLAY, "Start server", ACCENT, true);
                icon_button(ui, true, icons::DELETE, "Delete it");
                switch(ui, &mut true, "Autosave");
                switch_row(ui, &mut false, "God mode", "Nobody takes damage.");
                choice(ui, true, "Shotguns", "Two for everybody.", egui::vec2(200.0, 60.0));
                number(ui, true, &mut 5, 1..=9, "Minutes");
                number(ui, false, &mut 5, 1..=9, "Rounds");
                chip(ui, icons::MAP, "Moon", INK);
                notice(ui, icons::WARNING, "No map", WARN, |_| {});
            });
        };
        let output = ctx.run(RawInput::default(), draw);
        let nodes = output.platform_output.accesskit_update.expect("a tree").nodes;
        let mut names = Vec::new();
        for (_, node) in &nodes {
            let name = node.name().unwrap_or_default().to_string();
            let is_icon = |c: char| ('\u{e000}'..='\u{f8ff}').contains(&c);
            assert!(!name.contains(is_icon), "an icon is no word: {name:?}");
            if matches!(node.role(), Role::Button | Role::CheckBox | Role::RadioButton | Role::SpinButton) {
                names.push(name);
            }
        }
        names.sort();
        let expected = [
            "Autosave",
            "Copy",
            "Delete it",
            "God mode. Nobody takes damage.",
            "Minutes",
            "Rounds",
            "Send",
            "Shotguns. Two for everybody.",
            "Start server",
        ];
        assert_eq!(names, expected);
    }

    /// egui gives the focus to a disabled widget and takes it away again. The
    /// next Tab then began at the top, so nobody came past it.
    #[test]
    fn the_tab_key_comes_past_what_is_greyed_out() {
        let ctx = context();
        let mut seen: Vec<Option<&str>> = Vec::new();
        for _ in 0..4 {
            let mut ids: Vec<(Id, &str)> = Vec::new();
            let _ = ctx.run(press_of(Key::Tab), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    ids.push((button(ui, icons::UP, "first").id, "first"));
                    button_if(ui, false, icons::DOWN, "off");
                    icon_button(ui, false, icons::CLOSE, "off");
                    number(ui, false, &mut 5, 1..=9, "off");
                    ui.add_enabled_ui(false, |ui| {
                        switch(ui, &mut true, "off");
                        choice(ui, true, "off", "", egui::vec2(200.0, 60.0));
                    });
                    let mut on = true;
                    ids.push((switch(ui, &mut on, "second").id, "second"));
                    ids.push((button(ui, icons::DONE, "third").id, "third"));
                });
            });
            let focused = ctx.memory(|m| m.focused());
            seen.push(ids.iter().find(|(id, _)| Some(*id) == focused).map(|(_, name)| *name));
        }
        assert_eq!(seen[..3], [Some("first"), Some("second"), Some("third")]);
    }

    #[test]
    fn a_field_keeps_the_keyboard_for_as_long_as_it_is_there() {
        for with_screen_reader in [true, false] {
            let ctx = Context::default();
            if with_screen_reader {
                ctx.enable_accesskit();
            }
            let mut text = String::new();
            let mut frame = |events: Vec<Event>, focus: bool| {
                let _ = ctx.run(RawInput { events, ..RawInput::default() }, |ctx| {
                    let field = |ui: &mut egui::Ui| ui.text_edit_singleline(&mut text);
                    let field = egui::CentralPanel::default().show(ctx, field).inner;
                    if focus {
                        field.request_focus();
                    }
                    focus_what_is_there(ctx);
                });
            };
            frame(Vec::new(), true);
            (0..5).for_each(|_| frame(Vec::new(), false));
            for letter in ["a", "b", "c"] {
                frame(vec![Event::Text(letter.into())], false);
                frame(Vec::new(), false);
            }
            assert_eq!(text, "abc");
        }
    }

    #[test]
    fn a_screen_reader_is_never_sent_to_what_is_gone() {
        let ctx = context();
        for gone in [false, true, false] {
            let mut id = Id::NULL;
            let output = ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| id = button(ui, icons::DONE, "here").id);
                let wanted = if gone { Id::new("closed long ago") } else { id };
                ctx.memory_mut(|m| m.request_focus(wanted));
                focus_what_is_there(ctx);
            });
            let update = output.platform_output.accesskit_update.unwrap();
            let at = update.nodes.iter().find(|(node, _)| *node == update.focus);
            let role = at.map(|(_, node)| node.role()).expect("something that exists");
            assert_eq!(role, if gone { Role::Window } else { Role::Button });
        }
    }
}

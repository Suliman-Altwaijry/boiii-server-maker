//! Pictures of maps, and the gallery to choose one from.

use crate::background::Message;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, thumbs, App};
use bsm_core::content::{Item, Kind};
use bsm_core::paths;
use bsm_core::settings::MAX_ROTATION;
use eframe::egui::{self, Color32, FontId, RichText, Rounding, Stroke};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What the gallery is open for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Picker {
    /// The map to host.
    Map,
    /// Maps to add to the rotation; it stays open for more.
    Rotation,
}

const TILE: egui::Vec2 = egui::vec2(208.0, 117.0);

/// Draws a picture so that it fills `rect`, cutting off what sticks out.
/// False while it is still being read, or when it cannot be.
fn paint_cover(ui: &egui::Ui, file: &Path, rect: egui::Rect, rounding: Rounding) -> bool {
    let uri = format!("file://{}", file.display().to_string().replace('\\', "/"));
    let image = egui::Image::new(uri);
    let Ok(egui::load::TexturePoll::Ready { texture }) = image.load_for_size(ui.ctx(), rect.size()) else {
        return false;
    };
    let shape = texture.size.x / texture.size.y / rect.aspect_ratio();
    // The part of the picture that is seen, from 0 to 1 each way.
    let (width, height) = if shape > 1.0 { (1.0 / shape, 1.0) } else { (1.0, shape) };
    let part = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(width, height));
    image.uv(part).rounding(rounding).paint_at(ui, rect);
    true
}

impl App {
    /// Draws the picture of a map. False if there is none (yet).
    pub(super) fn paint_map(
        &mut self,
        ui: &egui::Ui,
        ctx: &egui::Context,
        rect: egui::Rect,
        map: &str,
        rounding: Rounding,
    ) -> bool {
        let picture = match self.pictures.get(map) {
            Some(known) => known.clone(),
            None => {
                let item = self.discovery.maps.iter().find(|m| m.name == map).cloned();
                item.and_then(|item| self.picture(&item, ctx))
            }
        };
        picture.is_some_and(|file| paint_cover(ui, &file, rect, rounding))
    }

    /// The same, with a plain tile in place of a missing picture.
    pub(super) fn map_picture(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        map: &str,
        size: egui::Vec2,
    ) {
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let rounding = Rounding::same((size.y / 14.0).clamp(5.0, 10.0));
        if !self.paint_map(ui, ctx, rect, map, rounding) {
            ui.painter().rect_filled(rect, rounding, FIELD);
            paint_icon(ui, rect.center(), icons::MAP, size.y * 0.35, LINE);
        }
    }

    /// Picture for a map; starts making one for an official map the first time.
    fn picture(&mut self, item: &Item, ctx: &egui::Context) -> Option<PathBuf> {
        let data = paths::data_dir();
        let existing = thumbs::existing(item, &data);
        if existing.is_none() && item.kind == Kind::OfficialMap {
            if let Some(game) = self.discovery.game_dir.clone() {
                let (tx, name, ctx) = (self.tx.clone(), item.name.clone(), ctx.clone());
                std::thread::spawn(move || {
                    // The gallery asks for all of them at once.
                    static ONE_BY_ONE: Mutex<()> = Mutex::new(());
                    let _turn = ONE_BY_ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                    let made = thumbs::make_official(&name, &game, &data);
                    let _ = tx.send(Message::Picture(name, made));
                    ctx.request_repaint();
                });
            }
        }
        self.pictures.insert(item.name.clone(), existing.clone());
        existing
    }

    /// The gallery over the page: all maps with pictures, and a search field.
    pub(crate) fn map_gallery(&mut self, ctx: &egui::Context) {
        let Some(picker) = self.picker else { return };
        let screen = ctx.screen_rect();
        let size = egui::vec2((screen.width() - 90.0).min(960.0), (screen.height() - 70.0).min(700.0));
        let mut close = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        let mut enter = false;

        let dim = egui::Area::new(egui::Id::new("gallery-dim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                ui.painter().rect_filled(screen, 0.0, Color32::from_black_alpha(160));
                ui.allocate_rect(screen, MOUSE)
            });
        close |= dim.inner.clicked();

        egui::Window::new("maps")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .fixed_size(size)
            .frame(egui::Frame::window(&ctx.style()).inner_margin(egui::Margin::same(18.0)))
            .show(ctx, |ui| {
                ui.set_width(size.x);
                ui.horizontal(|ui| {
                    let title = match picker {
                        Picker::Map => "Choose a map",
                        Picker::Rotation => "Add maps to the rotation",
                    };
                    ui.label(RichText::new(title).size(20.0).strong().color(Color32::WHITE));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if picker == Picker::Rotation {
                            close |= big_button(ui, icons::DONE, "Done", ACCENT_BUTTON, true).clicked();
                        } else {
                            close |= icon_button(ui, true, icons::CLOSE, "Close (Esc)").clicked();
                        }
                        let search = egui::TextEdit::singleline(&mut self.map_search)
                            .desired_width(240.0)
                            .hint_text(example("Search"));
                        let search = named(ui.add(search), "Search the maps");
                        enter = search.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if ctx.memory(|m| m.focused().is_none()) {
                            search.request_focus();
                        }
                    });
                });
                ui.add_space(6.0);
                egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(size.y - 100.0).show(
                    ui,
                    |ui| {
                        close |= self.gallery_tiles(ui, ctx, picker, enter);
                        keyboard(ui);
                    },
                );
                ui.add_space(4.0);
                muted(ui, "More maps: subscribe in the Steam Workshop, let Steam finish, then press F5.");
            });
        if close {
            self.picker = None;
            self.map_search.clear();
            self.focus_again(ctx);
        }
    }

    /// Returns true when the gallery is done. `enter`: pressed in the search
    /// field, it takes the first map that was found.
    fn gallery_tiles(&mut self, ui: &mut egui::Ui, ctx: &egui::Context, picker: Picker, enter: bool) -> bool {
        let words = self.map_search.trim().to_lowercase();
        let fits = |m: &&Item| m.title.to_lowercase().contains(&words) || m.name.contains(&words);
        let maps: Vec<Item> = self.discovery.maps.iter().filter(fits).cloned().collect();
        if maps.is_empty() {
            muted(
                ui,
                if words.is_empty() { "No maps were found on this PC." } else { "No map has that name." },
            );
            return false;
        }
        if enter && !words.is_empty() {
            self.map_search.clear();
            return self.pick(picker, &maps[0].name);
        }
        let (columns, width) = columns_of(ui, TILE.x);
        let size = egui::vec2(width, width * TILE.y / TILE.x);
        let mut done = false;
        for row in maps.chunks(columns) {
            ui.horizontal(|ui| {
                for map in row {
                    let times = self.settings.rotation.iter().filter(|m| **m == map.name).count();
                    let chosen = match picker {
                        Picker::Map => self.settings.map == map.name,
                        Picker::Rotation => times > 0,
                    };
                    if self.map_tile(ui, ctx, map, size, chosen, times).clicked() {
                        done = self.pick(picker, &map.name);
                    }
                }
            });
        }
        done
    }

    /// Returns true when nothing more is to be picked.
    fn pick(&mut self, picker: Picker, map: &str) -> bool {
        match picker {
            Picker::Map => self.choose_map(map),
            Picker::Rotation => self.add_to_rotation(map),
        }
        picker == Picker::Map
    }

    fn map_tile(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        map: &Item,
        size: egui::Vec2,
        chosen: bool,
        times: usize,
    ) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let kind = if map.kind == Kind::WorkshopMap { ", Workshop map" } else { "" };
        let words = format!("{}{kind}", map.title);
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, chosen, &words)
        });
        if !ui.is_rect_visible(rect) {
            return response;
        }
        let rounding = Rounding::same(9.0);
        if !self.paint_map(ui, ctx, rect, &map.name, rounding) {
            ui.painter().rect_filled(rect, rounding, FIELD);
            paint_icon(ui, rect.center() - egui::vec2(0.0, 12.0), icons::MAP, 34.0, LINE);
        }
        // The title on a dark strip, so that it can be read on any picture.
        let mut strip = rect;
        strip.min.y = rect.max.y - 32.0;
        let painter = ui.painter();
        let corners = Rounding { nw: 0.0, ne: 0.0, ..rounding };
        painter.rect_filled(strip, corners, Color32::from_black_alpha(175));
        let mut title =
            egui::text::LayoutJob::simple_singleline(map.title.clone(), FontId::proportional(14.0), INK);
        title.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 20.0);
        let title = painter.layout_job(title);
        painter.galley(strip.left_center() + egui::vec2(10.0, -title.rect.height() / 2.0), title, INK);
        let ring = match (chosen && !response.has_focus(), response.hovered() || response.has_focus()) {
            (true, _) => Stroke::new(2.0_f32, ACCENT),
            (_, true) => Stroke::new(1.5_f32, INK),
            _ => Stroke::NONE,
        };
        painter.rect_stroke(rect, rounding, ring);
        if chosen {
            let at = rect.right_top() + egui::vec2(-16.0, 16.0);
            painter.circle_filled(at, 11.0, ACCENT);
            if times > 1 {
                let font = FontId::proportional(13.0);
                painter.text(at, egui::Align2::CENTER_CENTER, times, font, Color32::WHITE);
            } else {
                paint_icon(ui, at, icons::DONE, 22.0, Color32::WHITE);
            }
        }
        if map.kind == Kind::WorkshopMap {
            let place = egui::Rect::from_min_size(rect.min + egui::vec2(7.0, 7.0), egui::vec2(110.0, 24.0));
            ui.painter().rect_filled(place.with_max_x(place.min.x + 90.0), Rounding::same(11.0), CARD);
            let mut corner = ui.new_child(egui::UiBuilder::new().max_rect(place));
            chip(&mut corner, icons::MOD, "Workshop", INK);
        }
        response.on_hover_text(&map.title).on_hover_cursor(egui::CursorIcon::PointingHand)
    }

    /// Hosts this map from now on.
    pub(crate) fn choose_map(&mut self, map: &str) {
        let before = self.settings.clone();
        if self.settings.choose_map(map) {
            self.toast_with_undo("The rotation was cleared: it started on another map", &before);
        }
    }

    fn add_to_rotation(&mut self, map: &str) {
        if self.settings.rotation.len() >= MAX_ROTATION {
            self.toast(format!("A rotation holds up to {MAX_ROTATION} maps"));
            return;
        }
        let rotation = &mut self.settings.rotation;
        // The first map added joins the map already chosen.
        if rotation.is_empty() && map != self.settings.map {
            rotation.push(self.settings.map.clone());
        }
        rotation.push(map.to_string());
    }
}

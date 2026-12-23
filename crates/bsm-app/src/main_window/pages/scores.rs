//! Scores tab: the best finished games, and the players in all of them.

use crate::actions::Action;
use crate::theme::*;
use crate::widgets::*;
use crate::{icons, App};
use bsm_core::autopilot;
use bsm_core::scores::{self, Game};
use eframe::egui::{self, Color32, RichText};

/// What the page shows.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Scores {
    #[default]
    Games,
    Players,
    Visits,
}

/// The scoreboard shows at most this many games.
const SHOWN_GAMES: usize = 50;

const RECORD_HINT: &str =
    "When a game ends, the round reached and each player's kills and points are saved. \
     Who gets further on a map than anybody before is told so in the game.";

const NO_GAMES_YET: &str = "No finished games yet. A game is recorded when it ends (everyone is down), \
    while this program or the server keeps running.";

const SHOWN_VISITS: usize = 30;
const NO_VISITS_YET: &str =
    "Nobody yet. Whoever plays on your server is listed here, also while this window is closed.";
const VISITS_HINT: &str = "The last 30 days. Only this PC keeps the list. Somebody can be banned here \
    after they have left, too.";

fn medal(rank: usize) -> Color32 {
    match rank {
        1 => GOLD,
        2 => SILVER,
        3 => BRONZE,
        _ => MUTED,
    }
}

fn rank_label(ui: &mut egui::Ui, rank: usize) {
    if rank <= 3 {
        let place = format!("Place {rank}");
        named(icon_label(ui, icons::SCORES, "", 17.0, medal(rank)), &place).on_hover_text(place);
    } else {
        ui.label(RichText::new(format!("{rank}.")).size(15.0).color(MUTED));
    }
}

/// `12,345`
fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

impl App {
    pub(crate) fn scores_page(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let shown = self.scores_shown;
        let mut picked = shown;
        let title = match shown {
            Scores::Games => "Best games",
            Scores::Players => "Best players",
            Scores::Visits => "Who was here",
        };
        card_with(
            ui,
            icons::SCORES,
            title,
            |ui| {
                ui.selectable_value(&mut picked, Scores::Visits, "Who was here");
                ui.selectable_value(&mut picked, Scores::Players, "Players");
                ui.selectable_value(&mut picked, Scores::Games, "Games");
            },
            |ui| {
                if shown == Scores::Visits {
                    self.visits_table(ui, actions);
                    return;
                }
                switch_row(ui, &mut self.settings.scoreboard, "Record finished games", RECORD_HINT);
                ui.add_space(4.0);
                if self.scores.is_empty() {
                    muted(ui, NO_GAMES_YET);
                } else if shown == Scores::Players {
                    self.player_table(ui);
                } else {
                    for (index, game) in self.scores.iter().take(SHOWN_GAMES).enumerate() {
                        self.game_row(ui, index + 1, game);
                        ui.add_space(2.0);
                    }
                }
            },
        );
        self.scores_shown = picked;
    }

    fn visits_table(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        if self.visits.is_empty() {
            muted(ui, NO_VISITS_YET);
            return;
        }
        muted(ui, VISITS_HINT);
        inset(ui, |ui| {
            egui::Grid::new("visits").num_columns(3).spacing([24.0, 9.0]).show(ui, |ui| {
                for visit in self.visits.iter().rev().take(SHOWN_VISITS) {
                    ui.label(RichText::new(&visit.name).strong());
                    muted(ui, &visit.when());
                    self.ban_or_allow(ui, visit, actions);
                    ui.end_row();
                }
            });
        });
    }

    fn player_table(&self, ui: &mut egui::Ui) {
        inset(ui, |ui| {
            egui::Grid::new("totals").num_columns(7).spacing([24.0, 9.0]).show(ui, |ui| {
                for title in ["", "Player", "Kills", "Headshots", "Best round", "Games", "Downs per game"] {
                    muted(ui, title);
                }
                ui.end_row();
                for (index, total) in scores::totals(&self.scores).iter().take(SHOWN_GAMES).enumerate() {
                    rank_label(ui, index + 1);
                    ui.label(RichText::new(&total.name).strong());
                    ui.label(grouped(total.kills));
                    let share = (total.headshots * 100).checked_div(total.kills).unwrap_or(0);
                    ui.label(format!("{} ({share}%)", grouped(total.headshots)));
                    ui.label(total.best_round.to_string());
                    ui.label(total.games.to_string());
                    ui.label(format!("{:.1}", total.downs as f64 / f64::from(total.games.max(1))));
                    ui.end_row();
                }
            });
        });
    }

    fn game_row(&self, ui: &mut egui::Ui, rank: usize, game: &Game) {
        inset(ui, |ui| {
            ui.horizontal(|ui| {
                rank_label(ui, rank);
                ui.label(RichText::new(format!("Round {}", game.round)).size(18.0).strong());
                ui.label(RichText::new(self.discovery.map_title(&game.map)).size(15.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    muted(ui, &autopilot::day(game.when));
                });
            });
            let grid = egui::Grid::new(("game", rank)).num_columns(5).spacing([22.0, 3.0]);
            grid.min_col_width(70.0).show(ui, |ui| {
                let counted = |number: u32, what: &str| match number {
                    1 => scores::counted(1, what),
                    more => format!("{} {what}s", grouped(more.into())),
                };
                for p in game.ranked() {
                    ui.label(RichText::new(&p.name).strong());
                    muted(ui, &counted(p.kills, "kill"));
                    muted(ui, &counted(p.headshots, "headshot"));
                    muted(ui, &counted(p.points, "point"));
                    muted(ui, &counted(p.downs, "down"));
                    ui.end_row();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn numbers_are_easy_to_read() {
        for (number, text) in [(0, "0"), (999, "999"), (1000, "1,000"), (1234567, "1,234,567")] {
            assert_eq!(super::grouped(number), text);
        }
    }
}

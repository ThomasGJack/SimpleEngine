//! « Ce que le moteur dessine » : ouverture, légende posée sur la vue 3D et outil `culling_show`.

use client::sort_view::{self, Left, SortView, Watched};
use egui::{Color32, Rect, RichText, Ui, pos2, vec2};
use se_render::SortReport;
use serde_json::{Map, Value, json};

use super::Viewer;
use crate::fx;
use crate::icons::Icon;
use crate::orbit::Orbit;
use crate::state::EditorState;
use crate::theme::{self, color};

const WIDTH: f32 = 236.0;

/// Objets d'une couleur : couleur, nombre, nom.
type Row = ([f32; 3], u32, &'static str);

fn rows(report: &SortReport) -> [Row; 3] {
    [
        (sort_view::OUTSIDE, report.outside, "hors du champ"),
        (sort_view::HIDDEN, report.hidden, "cachés derrière"),
        (sort_view::SMALL, report.small, "trop petits"),
    ]
}

/// Couleur de la légende pour une couleur de la scène.
fn ink([r, g, b]: [f32; 3]) -> Color32 {
    egui::Rgba::from_rgb(r, g, b).into()
}

impl EditorState {
    /// Ouvre ou ferme « Ce que le moteur dessine », depuis la caméra affichée.
    pub fn toggle_sort_view(&mut self) {
        self.sort_view = match self.sort_view {
            Some(_) => None,
            None => Some(SortView::new(Watched::Here)),
        };
    }

    /// Outil `culling_show`.
    pub(crate) fn culling_show(&mut self, args: &Map<String, Value>) -> Result<String, String> {
        let word = |key: &str, known: [&str; 2]| match args.get(key) {
            None | Some(Value::Null) => Ok(None),
            Some(value) => known
                .iter()
                .position(|k| value.as_str() == Some(k))
                .map(Some)
                .ok_or_else(|| {
                    let known = known.join(", ");
                    format!("« {key} » : {value} inconnu, valeurs possibles : {known}")
                }),
        };
        let camera = word("camera", ["view", "game"])?;
        let look = word("look", ["colors", "removed"])?;
        if args.get("on").and_then(Value::as_bool) == Some(false) {
            self.sort_view = None;
            return Ok(json!({ "on": false }).to_string());
        }
        let watched = camera.map(|c| [Watched::Here, Watched::Game][c]);
        let view = match (&mut self.sort_view, watched) {
            (Some(view), None) => view,
            (Some(view), Some(watched)) => {
                let left = view.left;
                *view = SortView::new(watched);
                view.left = left;
                view
            }
            (slot, watched) => slot.insert(SortView::new(watched.unwrap_or(Watched::Here))),
        };
        if let Some(look) = look {
            view.left = [Left::Colored, Left::Removed][look];
        }
        let report = view.report.as_ref().map(|r| {
            json!({
                "drawn": r.drawn,
                "outside": r.outside,
                "hidden": r.hidden,
                "small": r.small,
                "triangles": r.triangles,
                "triangles_drawn": r.triangles_drawn,
                "spared_percent": (SortView::spared(r) * 1000.0).round() / 10.0,
                "occlusion": r.occlusion,
            })
        });
        let (game, removed) = (view.watched == Watched::Game, view.left == Left::Removed);
        Ok(json!({
            "on": true,
            "camera": if game { "game" } else { "view" },
            "look": if removed { "removed" } else { "colors" },
            "report": report,
        })
        .to_string())
    }
}

impl Viewer<'_> {
    pub(super) fn sort_button(&mut self, ui: &mut Ui) {
        if !self.viewport.is_3d {
            return;
        }
        let on = self.state.sort_view.is_some();
        let button = fx::icon_toggle(ui, Icon::Eye, "Montrer ce que le moteur dessine", on);
        if button.clicked() {
            self.state.toggle_sort_view();
        }
    }

    /// Une caméra vient d'être choisie : la vue recule au-dessus d'elle pour montrer son champ.
    pub(super) fn step_back(&mut self, ui: &Ui) {
        let Some(view) = &mut self.state.sort_view else {
            return;
        };
        let (Some((origin, camera, _)), Some(report)) = (view.seen, &view.report) else {
            return;
        };
        if !std::mem::take(&mut view.fresh) {
            return;
        }
        let reach = report.reach.clamp(6.0, 120.0);
        self.glide(ui, |v| {
            let mut orbit = Orbit::from_camera(&camera, origin);
            let eye = orbit.eye();
            let [_, _, forward] = orbit.axes();
            orbit.target = eye + (forward * reach * 0.3).as_dvec3();
            orbit.distance = reach * 0.8;
            orbit.yaw += 0.5;
            orbit.pitch = 0.6;
            v.viewport.orbit = Some(orbit);
        });
    }

    /// Légende et réglages, en haut à gauche de la vue.
    pub(super) fn sort_legend(&mut self, ui: &mut Ui, rect: Rect) {
        let Some(view) = &mut self.state.sort_view else {
            return;
        };
        if rect.width() < WIDTH + 90.0 || rect.height() < 300.0 {
            return;
        }
        let mut open = true;
        let corner = pos2(rect.left() + 12.0, rect.top() + 44.0);
        let area = Rect::from_min_size(corner, vec2(WIDTH, rect.height() - 56.0));
        let builder = egui::UiBuilder::new().max_rect(area);
        ui.scope_builder(builder, |ui| {
            let frame = egui::Frame::new()
                .fill(color::panel().gamma_multiply(0.92))
                .corner_radius(theme::CONTROL_RADIUS)
                .inner_margin(12);
            let shown = frame.show(ui, |ui| {
                ui.set_width(WIDTH - 24.0);
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                ui.label(RichText::new("Ce que le moteur dessine").font(theme::bold(14.0)));
                if let Some(report) = &view.report {
                    numbers(ui, report, view.left);
                } else {
                    ui.label("Calcul en cours…");
                }
                let looks = [
                    (
                        Left::Colored,
                        None,
                        "En couleurs",
                        "Peindre ce qui n'est pas dessiné",
                    ),
                    (
                        Left::Removed,
                        None,
                        "Retirés",
                        "Ne garder que ce qui est dessiné",
                    ),
                ];
                if let Some(left) = fx::segments(ui, "tri : objets", view.left, &looks) {
                    view.left = left;
                }
                if view.watched == Watched::Game {
                    if ui.button("Figer la caméra du jeu").clicked() {
                        view.hold();
                    }
                } else if ui.button("Suivre la caméra du jeu").clicked() {
                    view.watched = Watched::Game;
                    view.fresh = true;
                }
                if ui.button("Figer la vue d'ici").clicked() {
                    view.watched = Watched::Here;
                }
            });
            // Un clic sur la légende ne va pas à la scène.
            let panel = shown.response.rect;
            let side = ui.spacing().interact_size.y + 6.0;
            let corner = pos2(panel.right() - side - 4.0, panel.top() + 4.0);
            let close = Rect::from_min_size(corner, vec2(side, side));
            ui.scope_builder(egui::UiBuilder::new().max_rect(close), |ui| {
                open = !fx::icon_button(ui, Icon::Close, "Fermer la légende du tri").clicked();
            });
        });
        if !open {
            self.state.sort_view = None;
        }
    }
}

fn numbers(ui: &mut Ui, report: &SortReport, left: Left) {
    let spared = (SortView::spared(report) * 100.0).round();
    ui.label(
        RichText::new(format!("{spared} % évités"))
            .font(theme::bold(22.0))
            .color(color::ok()),
    );
    let muted = |text: String| RichText::new(text).small().color(color::muted());
    ui.label(muted(format!(
        "{} triangles dessinés sur {}",
        grouped(report.triangles_drawn),
        grouped(report.triangles)
    )));
    ui.label(format!("{} objets dessinés", grouped(report.drawn.into())));
    for (tint, count, name) in rows(report) {
        ui.horizontal(|ui| {
            let (dot, _) = ui.allocate_exact_size(vec2(12.0, 12.0), egui::Sense::hover());
            if left == Left::Colored {
                ui.painter().circle_filled(dot.center(), 5.0, ink(tint));
            } else {
                let line = egui::Stroke::new(1.5, ink(tint));
                ui.painter().circle_stroke(dot.center(), 4.5, line);
            }
            ui.label(format!("{} {name}", grouped(count.into())));
        });
    }
    if !report.occlusion {
        ui.label(muted("Objets cachés : non cherchés ici".to_owned()));
    }
}

/// 1234567 : « 1 234 567 », avec des espaces insécables.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push('\u{a0}');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn numbers_are_grouped_by_three() {
        assert_eq!(grouped(7), "7");
        assert_eq!(grouped(1_234_567), "1\u{a0}234\u{a0}567");
    }
}

//! Panneau Assets : bibliothèque intégrée, fichiers du projet, recherche, et dépôt d'un asset
//! dans le viewport (phase 145).

use std::time::{Duration, Instant};

use egui::{Rect, RichText, Sense, Ui};
use glam::Vec3;
use se_ecs::Transform3d;

use super::{DiscardAction, Viewer, list_files};
use crate::orbit::on_plane;
use crate::placing::{
    Around, AssetKind, Placing, Shape, Surface, asset_label, corners, library, matches,
};
use crate::state::Severity;
use crate::theme::color;

/// Asset glissé depuis le panneau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetDrag(pub String);

impl Viewer<'_> {
    pub(super) fn assets_ui(&mut self, ui: &mut Ui) {
        let stale = self
            .ui_state
            .assets_refreshed
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2));
        if stale {
            self.ui_state.assets_cache = list_files(&self.state.assets_root);
            self.ui_state.assets_refreshed = Some(Instant::now());
        }
        ui.add(
            egui::TextEdit::singleline(&mut self.ui_state.assets_filter)
                .hint_text("Chercher un asset : chaise, .png, mur…")
                .desired_width(f32::INFINITY),
        );
        let filter = self.ui_state.assets_filter.clone();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                // Dans un jeu en 2D, les images du projet d'abord.
                if self.viewport.is_3d || self.viewport.last_sprites.is_empty() {
                    self.library_ui(ui, &filter);
                    self.files_ui(ui, &filter);
                } else {
                    self.files_ui(ui, &filter);
                    self.library_ui(ui, &filter);
                }
            });
    }

    /// Modèles intégrés, rangés par genre.
    fn library_ui(&mut self, ui: &mut Ui, filter: &str) {
        let mut found = library();
        found.retain(|(id, label, group)| matches(&format!("{label} {group} {id}"), filter));
        if found.is_empty() {
            return;
        }
        let mut group = "";
        ui.horizontal_wrapped(|ui| {
            for (id, label, of) in found {
                if of != group {
                    if !group.is_empty() {
                        ui.end_row();
                    }
                    group = of;
                    ui.label(RichText::new(of).color(color::MUTED).small());
                }
                let r = ui.add(egui::Button::new(label.as_str()).sense(Sense::click_and_drag()));
                r.dnd_set_drag_payload(AssetDrag(id.to_owned()));
                if r.double_clicked() {
                    self.place_in_view(id);
                }
                r.on_hover_text("Glisser dans la scène, ou double-clic : au centre de la vue");
            }
        });
        ui.add_space(4.0);
    }

    fn files_ui(&mut self, ui: &mut Ui, filter: &str) {
        for path in self.ui_state.assets_cache.clone() {
            let rel = path
                .strip_prefix(&self.state.assets_root)
                .map(|p| p.display().to_string().replace('\\', "/"))
                .unwrap_or_default();
            if !matches(&rel, filter) {
                continue;
            }
            let icon = match path.extension().and_then(|e| e.to_str()) {
                Some("sescene") => "scène ",
                Some("luau") => "script",
                Some("png") => "image ",
                Some("sesprite") => "pixel ",
                Some("glb") => "modèle",
                Some("seprefab") => "prefab",
                Some("ogg") => "son   ",
                _ => "      ",
            };
            let kind = AssetKind::of(&rel);
            let r = ui
                .horizontal(|ui| {
                    ui.label(RichText::new(icon).monospace().color(color::MUTED).small());
                    ui.add(
                        egui::Label::new(RichText::new(&rel).monospace())
                            .selectable(false)
                            .sense(Sense::click_and_drag()),
                    )
                })
                .inner;
            if kind.is_some() {
                r.dnd_set_drag_payload(AssetDrag(rel.clone()));
            }
            let r = r.on_hover_text(if rel.ends_with(".sescene") {
                "Double-clic : ouvrir la scène"
            } else if rel.ends_with(".sesprite") {
                "Double-clic : ouvrir dans le panneau Pixel art"
            } else if rel.ends_with(".luau") {
                "Double-clic : ouvrir dans l'onglet Code · glisser sur un objet : l'y attacher"
            } else if kind.is_some() {
                "Glisser dans la scène, ou double-clic : au centre de la vue"
            } else {
                "Chemin à utiliser dans les composants"
            });
            if r.double_clicked() {
                if rel.ends_with(".sesprite") {
                    self.pixel_open(&rel);
                    self.ui_state.pixel.focus_tab = true;
                } else if rel.ends_with(".luau") {
                    let script = rel
                        .strip_prefix("scripts/")
                        .map_or_else(|| format!("../{rel}"), str::to_owned);
                    self.code_show(&script);
                } else if rel.ends_with(".sescene") {
                    self.ui_state
                        .request_discard(DiscardAction::Open(path.clone()), self.state);
                } else if kind.is_some() {
                    self.place_in_view(&rel);
                }
            }
            if r.clicked() {
                ui.ctx().copy_text(rel);
            }
        }
    }

    /// Pose `asset` au milieu de ce que montre le viewport.
    fn place_in_view(&mut self, asset: &str) {
        let rect = self.ui_state.viewport_rect;
        let turn = self.ui_state.place_turn;
        let (place, _) = self.spot(asset, rect, rect.center(), turn);
        self.put_asset(asset, place);
    }

    fn put_asset(&mut self, asset: &str, place: Transform3d) {
        let three = self.places_in_3d(asset);
        let item = Placing {
            asset: asset.to_owned(),
            place,
            name: None,
            tint: None,
            parent: None,
        };
        if let Err(e) = self.state.place(&[item], three) {
            self.state.say(Severity::Error, e);
        }
    }

    /// L'objet créé est en 3D : la vue l'est, ou un modèle arrive dans une scène encore vide.
    fn places_in_3d(&self, asset: &str) -> bool {
        self.viewport.is_3d
            || (AssetKind::of(asset) == Some(AssetKind::Model)
                && self.viewport.last_sprites.is_empty())
    }

    /// Place d'un asset lâché en `pos`, et son encombrement.
    fn spot(
        &mut self,
        asset: &str,
        rect: Rect,
        pos: egui::Pos2,
        turn: f32,
    ) -> (Transform3d, std::sync::Arc<Shape>) {
        let shape = self.state.asset_shape(asset);
        let snap = self.state.snap;
        let mut keep = Transform3d::IDENTITY;
        if self.viewport.is_3d {
            keep.rotation.y = turn;
            let ray = self.viewport.ray(rect, pos);
            let around = Around {
                origin: self.viewport.origin,
                boxes: &self.viewport.last_models,
                ..Around::default()
            };
            let surface = self.state.cast(around, ray).unwrap_or_else(|| {
                // Rien sous la souris : le sol, ou ce que la caméra regarde.
                let ground = on_plane(ray, Vec3::ZERO, Vec3::Y);
                let target = self.viewport.orbit.unwrap_or_default().target;
                let target = (target - self.viewport.origin).as_vec3();
                Surface {
                    id: None,
                    point: ground.unwrap_or(target.with_y(0.0)),
                    normal: Vec3::Y,
                }
            });
            keep = self.state.set_down(around, &shape, surface, &keep, snap);
        } else if self.places_in_3d(asset) {
            keep.translation.y = -shape.min.y;
        } else {
            let world = self.viewport.screen_to_world(rect, pos);
            keep.translation = Vec3::new(snap.length(world.x), snap.length(world.y), 0.0);
        }
        (keep, shape)
    }

    /// Asset tenu au-dessus du viewport : aperçu de sa place, puis création au relâchement.
    pub(super) fn drop_asset_ui(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let Some(asset) = response.dnd_hover_payload::<AssetDrag>() else {
            return;
        };
        let Some(pos) = ui.input(|i| i.pointer.latest_pos()) else {
            return;
        };
        let released = response.dnd_release_payload::<AssetDrag>().is_some();
        let asset = asset.0.as_str();
        let painter = ui.painter_at(rect);
        if AssetKind::of(asset) == Some(AssetKind::Script) {
            let target = if self.viewport.is_3d {
                let ray = self.viewport.ray(rect, pos);
                let found = self.state.pick_solid(&self.viewport.last_models, ray);
                found.map(|(id, _)| id)
            } else {
                self.viewport.pick(self.viewport.screen_to_world(rect, pos))
            };
            let name = target.and_then(|id| self.state.name_of(id));
            let text = match (&target, name) {
                (Some(id), name) => {
                    format!(
                        "attacher à « {} »",
                        name.unwrap_or_else(|| format!("#{id}"))
                    )
                }
                (None, _) => "lâcher sur un objet".to_owned(),
            };
            hint(&painter, pos, &text);
            if released {
                match target {
                    Some(id) => {
                        if self.state.put_script(id, asset) {
                            self.state.selected = Some(id);
                        }
                    }
                    None => self.state.say(
                        Severity::Warn,
                        "un script s'attache à un objet : lâchez-le dessus",
                    ),
                }
            }
            return;
        }
        if ui.input(|i| i.key_pressed(egui::Key::R)) {
            self.ui_state.place_turn = (self.ui_state.place_turn + 90.0).rem_euclid(360.0);
        }
        let turn = self.ui_state.place_turn;
        let (place, shape) = self.spot(asset, rect, pos, turn);
        if self.viewport.is_3d {
            let local = place.seen_from(self.viewport.origin);
            let matrix = local.matrix();
            let corners = corners(shape.min, shape.max).map(|c| matrix.transform_point3(c));
            self.draw_floor_grid(&painter, rect, local.translation);
            self.draw_box(&painter, rect, corners);
            hint(
                &painter,
                pos,
                &format!("{} · R : tourner", asset_label(asset)),
            );
        } else {
            let at = self
                .viewport
                .world_to_screen(rect, place.translation.truncate());
            painter.circle_stroke(at, 8.0, egui::Stroke::new(2.0, color::ACCENT));
            hint(&painter, pos, &asset_label(asset));
        }
        if released {
            self.put_asset(asset, place);
        }
    }
}

fn hint(painter: &egui::Painter, pos: egui::Pos2, text: &str) {
    painter.text(
        pos + egui::vec2(16.0, 16.0),
        egui::Align2::LEFT_TOP,
        text,
        egui::FontId::proportional(13.0),
        color::TEXT,
    );
}

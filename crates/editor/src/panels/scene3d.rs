//! Vue 3D du viewport (phase 108) : tourner autour de la scène, sélectionner, déplacer,
//! tourner et redimensionner à la souris, seul ou à plusieurs (phase 145).

use egui::{PointerButton, Rect, Stroke, Ui};
use glam::{DVec3, Vec2, Vec3};

use super::Viewer;
use super::scene2d::{Hand, draw_grid, snapped_scale};
use crate::moving::{Change, Place};
use crate::orbit::on_plane;
use crate::palette::GizmoTool;
use crate::placing::Around;
use crate::theme::color;

/// Boîtes dessinées autour d'une grande sélection.
const DRAWN_BOXES: usize = 300;

impl Viewer<'_> {
    /// Caméra, sélection et outils de la vue 3D.
    pub(super) fn viewport_3d_ui(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let playing = self.state.mode() == crate::state::PlayMode::Playing;
        if !playing {
            self.edit_3d(ui, response, rect);
        }
        // Après les outils : un objet saisi à cette image ne fait pas tourner la vue.
        self.camera_3d(ui, response, rect);
        if playing {
            return;
        }
        let painter = ui.painter_at(rect);
        self.draw_selection_3d(&painter, rect);
        painter.text(
            rect.right_bottom() + egui::vec2(-10.0, -8.0),
            egui::Align2::RIGHT_BOTTOM,
            "clic droit : tourner · clic milieu ou Maj + clic droit : déplacer · molette : zoom · \
             Maj + glisser : cadre de sélection",
            egui::FontId::proportional(11.0),
            color::MUTED,
        );
    }

    fn camera_3d(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        if let Some(target) = self.state.focus_request.take() {
            self.viewport.frame_3d(|id| target.is_none_or(|t| t == id));
        }
        if std::mem::take(&mut self.ui_state.want_frame_selection) {
            let state = &*self.state;
            let all = state.selected.is_none();
            self.viewport.frame_3d(|id| all || state.is_selected(id));
        }
        // À l'ouverture d'une scène, la vue reprend sa caméra ; F cadre toute la scène.
        if std::mem::take(&mut self.ui_state.want_scene_view) {
            self.viewport.orbit = None;
            self.ui_state.want_frame_all = false;
        } else if self.ui_state.want_frame_all && !self.viewport.last_models.is_empty() {
            self.viewport.frame_3d(|_| true);
            self.ui_state.want_frame_all = false;
        }
        let hovered = response.hovered();
        let (scroll, delta, shift, secondary, middle) = ui.input(|i| {
            (
                i.smooth_scroll_delta.y,
                i.pointer.delta(),
                i.modifiers.shift,
                i.pointer.button_down(PointerButton::Secondary),
                i.pointer.button_down(PointerButton::Middle),
            )
        });
        let Some(orbit) = &mut self.viewport.orbit else {
            return;
        };
        if hovered && scroll != 0.0 {
            orbit.zoom((-scroll * 0.002).exp());
        }
        // Glisser à côté de la sélection tourne aussi la vue : rien ne bouge par erreur.
        let empty_drag = self.ui_state.drag.is_none()
            && self.ui_state.band.is_none()
            && response.dragged_by(PointerButton::Primary)
            && self.state.mode() != crate::state::PlayMode::Playing;
        let moving = secondary || middle || empty_drag;
        if moving && (hovered || self.ui_state.panning) {
            self.ui_state.panning = true;
            let delta = Vec2::new(delta.x, delta.y);
            if middle || (secondary && shift) {
                orbit.pan(delta, rect.height());
            } else {
                orbit.rotate(delta);
            }
        } else {
            self.ui_state.panning = false;
        }
    }

    fn edit_3d(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let hand = Hand::read(ui);
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.viewport.ray(rect, pos);
            let found = self.state.pick_solid(&self.viewport.last_models, ray);
            self.click_select(found.map(|(id, _)| id), hand);
        }
        if response.drag_started_by(PointerButton::Primary)
            && let Some(pointer) = hand.origin
        {
            let ray = self.viewport.ray(rect, pointer);
            let found = self.state.pick_solid(&self.viewport.last_models, ray);
            match found {
                Some((id, grab)) if self.state.is_selected(id) => {
                    let grab = self.viewport.origin + grab.as_dvec3();
                    self.take_selection(Some(id), grab, pointer, hand);
                }
                _ if hand.shift => self.start_band(pointer, hand),
                _ => {}
            }
        }
        if response.dragged_by(PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.move_3d(rect, pos, hand);
        }
        self.end_drag(response, hand);
        self.band_ui(ui, response, rect, hand);
    }

    fn move_3d(&mut self, rect: Rect, pos: egui::Pos2, hand: Hand) {
        let snap = self.state.snap.held(hand.ctrl);
        let Some(drag) = &self.ui_state.drag else {
            return;
        };
        let Some((id, start)) = drag.grip.first() else {
            return;
        };
        let ray = self.viewport.ray(rect, pos);
        let from = start.position();
        // La vue se mesure depuis un point proche d'elle : tout y reste précis loin du centre.
        let origin = self.viewport.origin;
        let grab = (drag.grab - origin).as_vec3();
        let mut change = Change::default();
        match self.ui_state.tool {
            GizmoTool::Select | GizmoTool::Move => {
                if hand.shift {
                    // Maj : monter ou descendre, dans le plan vertical face à la caméra.
                    let camera = &self.viewport.camera3d;
                    let normal = (camera.position - camera.target).with_y(0.0);
                    if let Some(p) = on_plane(ray, grab, normal.normalize_or(Vec3::Z)) {
                        let up = f64::from(p.y - grab.y);
                        change.by.y = snap.coordinate(from.y + up) - from.y;
                    }
                } else if snap.surfaces
                    && drag.grip.len() == 1
                    && let Place::Solid(keep) = start
                {
                    let boxes = &self.viewport.last_models;
                    let mut skip = vec![id];
                    let world = &self.state.engine.world;
                    if let Some((_, b)) = boxes.iter().find(|(i, _)| *i == id) {
                        for child in se_ecs::descendants_of(world, b.entity) {
                            skip.extend(world.get::<se_command::EntityId>(child));
                        }
                    }
                    let around = Around {
                        origin,
                        boxes,
                        skip: &skip,
                        new: &[],
                    };
                    if let Some(surface) = self.state.cast(around, ray) {
                        let shape = self.state.shape_of(id);
                        let place = self.state.set_down(around, &shape, surface, &keep, snap);
                        if let Some(drag) = &mut self.ui_state.drag {
                            drag.change.by = place.position() - from;
                        }
                        self.state.put(id, Place::Solid(place));
                    }
                    return;
                } else if let Some(p) = on_plane(ray, grab, Vec3::Y) {
                    let moved = from + (p - grab).as_dvec3();
                    change.by.x = snap.coordinate(moved.x) - from.x;
                    change.by.z = snap.coordinate(moved.z) - from.z;
                }
            }
            GizmoTool::Rotate => {
                change.turn = snap.degrees((pos.x - drag.pointer.x) * 0.5);
            }
            GizmoTool::Scale => {
                let factor = ((pos.x - drag.pointer.x) * 0.01).clamp(-4.0, 4.0).exp();
                change.scale = Vec3::splat(snapped_scale(snap, factor));
            }
        }
        self.drag_to(change);
    }

    /// Boîtes de la sélection ; axes X (rouge), Y (vert), Z (bleu) de l'objet principal ;
    /// grille sous l'objet déplacé.
    fn draw_selection_3d(&self, painter: &egui::Painter, rect: Rect) {
        let models = self.viewport.last_models.iter();
        let selected = models.filter(|(id, _)| self.state.is_selected(*id));
        for (id, model) in selected.take(DRAWN_BOXES) {
            self.draw_box(painter, rect, model.corners());
            if self.state.selected != Some(*id) {
                continue;
            }
            let center = model.transform.w_axis.truncate();
            if self.ui_state.drag.is_some() {
                self.draw_floor_grid(painter, rect, center);
            }
            if self.ui_state.tool != GizmoTool::Select {
                self.draw_axes(painter, rect, center);
            }
        }
    }

    /// Arêtes d'une boîte donnée par ses huit coins.
    pub(super) fn draw_box(&self, painter: &egui::Painter, rect: Rect, corners: [Vec3; 8]) {
        for a in 0..8_usize {
            for bit in [1, 2, 4] {
                let b = a | bit;
                if a != b
                    && let (Some(p), Some(q)) = (
                        self.viewport.project(rect, corners[a]),
                        self.viewport.project(rect, corners[b]),
                    )
                {
                    painter.line_segment([p, q], Stroke::new(1.5, color::ACCENT));
                }
            }
        }
    }

    /// Grille horizontale autour de `center`, mesuré comme la vue ; ses lignes sont celles du
    /// monde, où l'aimant s'accroche.
    pub(super) fn draw_floor_grid(&self, painter: &egui::Painter, rect: Rect, center: Vec3) {
        let reach = self.state.snap.grid * 12.0;
        // Un repère calé sur la grille du monde, au voisinage de la vue.
        let step = self.state.snap.exact_grid() * 20.0;
        let origin = self.viewport.origin;
        let base = if origin == DVec3::ZERO {
            Vec3::ZERO
        } else {
            ((origin / step).round() * step - origin).as_vec3()
        };
        let middle = Vec2::new(center.x - base.x, center.z - base.z);
        let area = (middle - reach, middle + reach);
        draw_grid(painter, self.state.snap, area, |p| {
            self.viewport
                .project(rect, Vec3::new(base.x + p.x, center.y, base.z + p.y))
        });
    }

    fn draw_axes(&self, painter: &egui::Painter, rect: Rect, center: Vec3) {
        let length = (self.viewport.camera3d.position - center).length() * 0.12;
        let axes = [
            (Vec3::X, egui::Color32::from_rgb(0xff, 0x7b, 0x72)),
            (Vec3::Y, egui::Color32::from_rgb(0x7b, 0xd8, 0x8f)),
            (Vec3::Z, egui::Color32::from_rgb(0x6c, 0xa8, 0xff)),
        ];
        for (axis, c) in axes {
            if let (Some(p), Some(q)) = (
                self.viewport.project(rect, center),
                self.viewport.project(rect, center + axis * length),
            ) {
                painter.line_segment([p, q], Stroke::new(2.5, c));
                painter.circle_filled(q, 4.0, c);
            }
        }
    }
}

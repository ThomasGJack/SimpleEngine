//! Vue 3D du viewport (phase 108) : tourner autour de la scène, sélectionner, déplacer,
//! tourner et redimensionner à la souris.

use egui::{PointerButton, Pos2, Rect, Stroke, Ui};
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::Transform3d;
use serde_json::Value;

use super::{Viewer, commit_component};
use crate::orbit::on_plane;
use crate::palette::GizmoTool;
use crate::state::EditorState;
use crate::theme::color;

/// Modification à la souris en cours.
pub(super) struct Drag3d {
    id: EntityId,
    original: Value,
    start: Transform3d,
    /// Point du modèle saisi par la souris.
    grab: Vec3,
    pointer: Pos2,
}

impl Viewer<'_> {
    /// Caméra, sélection et outils de la vue 3D.
    pub(super) fn viewport_3d_ui(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let playing = self.state.mode() == crate::state::PlayMode::Playing;
        if !playing {
            self.edit_3d(ui, response, rect);
        }
        // Après les outils : un objet saisi à cette image ne fait pas tourner la vue.
        self.camera_3d(ui, response, rect);
        let painter = ui.painter_at(rect);
        if let Some(id) = self.state.selected
            && !playing
        {
            self.draw_selection_3d(&painter, rect, id);
        }
        if playing {
            return;
        }
        painter.text(
            rect.right_bottom() + egui::vec2(-10.0, -8.0),
            egui::Align2::RIGHT_BOTTOM,
            "clic droit : tourner · clic milieu ou Maj + clic droit : déplacer · molette : zoom",
            egui::FontId::proportional(11.0),
            color::MUTED,
        );
    }

    fn camera_3d(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        if let Some(target) = self.state.focus_request.take() {
            self.viewport.frame_3d(target);
        }
        if std::mem::take(&mut self.ui_state.want_frame_selection) {
            self.viewport.frame_3d(self.state.selected);
        }
        // À l'ouverture d'une scène, la vue reprend sa caméra ; F cadre toute la scène.
        if std::mem::take(&mut self.ui_state.want_scene_view) {
            self.viewport.orbit = None;
            self.ui_state.want_frame_all = false;
        } else if self.ui_state.want_frame_all && !self.viewport.last_models.is_empty() {
            self.viewport.frame_3d(None);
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
        let empty_drag = self.ui_state.drag_3d.is_none()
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
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            self.state.selected = self.viewport.pick_3d(rect, pos).map(|(id, _)| id);
        }
        // Le glissement part du point d'appui, pas de la position atteinte au seuil.
        let origin = ui.input(|i| i.pointer.press_origin());
        if response.drag_started_by(PointerButton::Primary)
            && let Some(pointer) = origin
            && let Some((id, grab)) = self.viewport.pick_3d(rect, pointer)
            && self.state.selected == Some(id)
            && let Some((start, original)) = read_transform(self.state, id)
        {
            self.ui_state.drag_3d = Some(Drag3d {
                id,
                original,
                start,
                grab,
                pointer,
            });
        }
        if let Some(drag) = &self.ui_state.drag_3d
            && response.dragged_by(PointerButton::Primary)
            && let Some(pos) = response.interact_pointer_pos()
        {
            let ray = self.viewport.ray(rect, pos);
            let mut t = drag.start;
            match self.ui_state.tool {
                GizmoTool::Select | GizmoTool::Move => {
                    if ui.input(|i| i.modifiers.shift) {
                        // Maj : monter ou descendre, dans le plan vertical face à la caméra.
                        let camera = &self.viewport.camera3d;
                        let mut normal = camera.position - camera.target;
                        normal.y = 0.0;
                        if let Some(p) = on_plane(ray, drag.grab, normal.normalize_or(Vec3::Z)) {
                            t.translation.y += p.y - drag.grab.y;
                        }
                    } else if let Some(p) = on_plane(ray, drag.grab, Vec3::Y) {
                        t.translation.x += p.x - drag.grab.x;
                        t.translation.z += p.z - drag.grab.z;
                    }
                }
                GizmoTool::Rotate => {
                    t.rotation.y =
                        (t.rotation.y + (pos.x - drag.pointer.x) * 0.5).rem_euclid(360.0);
                }
                GizmoTool::Scale => {
                    t.scale *= ((pos.x - drag.pointer.x) * 0.01).clamp(-4.0, 4.0).exp();
                }
            }
            let id = drag.id;
            if let Some(e) = self.state.entity(id)
                && let Some(mut live) = self.state.engine.world.get_mut::<Transform3d>(e)
            {
                *live = t;
                se_ecs::refresh_children(&mut self.state.engine.world, e);
            }
        }
        if (response.drag_stopped() || !response.dragged())
            && let Some(drag) = self.ui_state.drag_3d.take()
        {
            commit_component(self.state, drag.id, "Transform3d", drag.original);
        }
    }

    /// Boîte de la sélection et axes X (rouge), Y (vert), Z (bleu).
    fn draw_selection_3d(&self, painter: &egui::Painter, rect: Rect, id: EntityId) {
        let Some((_, model)) = self.viewport.last_models.iter().find(|(i, _)| *i == id) else {
            return;
        };
        let corners = model.corners();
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
        if self.ui_state.tool == GizmoTool::Select {
            return;
        }
        let center = model.transform.w_axis.truncate();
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

/// `Transform3d` de `id` et sa forme JSON (pour annuler).
pub(super) fn read_transform(
    state: &mut EditorState,
    id: EntityId,
) -> Option<(Transform3d, Value)> {
    let e = state.entity(id)?;
    let t = *state.engine.world.get::<Transform3d>(e)?;
    let original = state
        .engine
        .registry
        .get(&state.engine.world, e, "Transform3d")
        .ok()??;
    Some((t, original))
}

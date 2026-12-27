//! Sélection et outils de la souris dans le viewport : un ou plusieurs objets saisis, cadre de
//! sélection, aimantation. Ce fichier porte le cas 2D et ce que la vue 3D partage
//! (`scene3d.rs`).

use egui::{PointerButton, Pos2, Rect, Stroke, Ui};
use glam::{DVec3, Vec2, Vec3};
use se_command::EntityId;

use super::Viewer;
use crate::moving::{Change, Grip};
use crate::palette::GizmoTool;
use crate::placing::Snap;
use crate::state::EditorState;
use crate::theme::color;

/// Objets saisis à la souris.
pub(super) struct SelectionDrag {
    pub grip: Grip,
    /// Point du monde saisi.
    pub grab: DVec3,
    pub pointer: Pos2,
    /// Alt : dépose une copie au lieu de déplacer.
    pub copy: bool,
    pub change: Change,
}

/// Cadre de sélection en cours.
pub(super) struct Band {
    pub from: Pos2,
    /// Sélection gardée (Maj ou Ctrl).
    pub keep: Vec<EntityId>,
}

/// Touches et souris utiles aux outils.
#[derive(Clone, Copy)]
pub(super) struct Hand {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub escape: bool,
    /// Point d'appui : la souris a déjà bougé quand egui annonce le glissement.
    pub origin: Option<Pos2>,
}

impl Hand {
    pub fn read(ui: &Ui) -> Self {
        ui.input(|i| Self {
            ctrl: i.modifiers.command,
            shift: i.modifiers.shift,
            alt: i.modifiers.alt,
            escape: i.key_pressed(egui::Key::Escape),
            origin: i.pointer.press_origin(),
        })
    }
}

/// Facteur d'échelle ramené au dixième quand l'aimant est actif.
pub(super) fn snapped_scale(snap: Snap, factor: f32) -> f32 {
    if snap.on {
        ((factor * 10.0).round() / 10.0).max(0.1)
    } else {
        factor
    }
}

impl Viewer<'_> {
    pub(super) fn edit_2d(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let hand = Hand::read(ui);
        if response.drag_started_by(PointerButton::Primary)
            && let Some(pointer) = hand.origin
        {
            self.start_drag_2d(rect, pointer, hand);
        }
        let snap = self.state.snap.held(hand.ctrl);
        if let Some(pos) = response.interact_pointer_pos()
            && let Some(drag) = &self.ui_state.drag
            && let Some((_, start)) = drag.grip.first()
        {
            let world = self.viewport.screen_to_world(rect, pos);
            let world = world.extend(0.0).as_dvec3();
            let mut change = Change::default();
            match self.ui_state.tool {
                GizmoTool::Select | GizmoTool::Move => {
                    let start = start.position();
                    let target = start + world - drag.grab;
                    change.by.x = snap.coordinate(target.x) - start.x;
                    change.by.y = snap.coordinate(target.y) - start.y;
                }
                GizmoTool::Rotate => {
                    let angle = |p: DVec3| {
                        let d = p - drag.grip.pivot();
                        d.y.atan2(d.x).to_degrees() as f32
                    };
                    change.turn = snap.degrees(angle(world) - angle(drag.grab));
                }
                GizmoTool::Scale => {
                    let far = |p: DVec3| (p - drag.grip.pivot()).length().max(1e-3) as f32;
                    let factor = snapped_scale(snap, far(world) / far(drag.grab));
                    change.scale = Vec3::splat(factor);
                }
            }
            self.drag_to(change);
        }
        self.end_drag(response, hand);
        self.band_ui(ui, response, rect, hand);
        if response.clicked()
            && let Some(pos) = response.interact_pointer_pos()
        {
            let found = self.viewport.pick(self.viewport.screen_to_world(rect, pos));
            self.click_select(found, hand);
            // Deux clics sur un objet : la vue y va.
            if response.double_clicked() && found.is_some() {
                self.ui_state.want_frame_selection = true;
            }
        }
    }

    fn start_drag_2d(&mut self, rect: Rect, pointer: Pos2, hand: Hand) {
        let world = self.viewport.screen_to_world(rect, pointer);
        let grab = world.extend(0.0).as_dvec3();
        let gizmo = matches!(self.ui_state.tool, GizmoTool::Rotate | GizmoTool::Scale);
        if gizmo && self.state.selected.is_some() {
            // Tourner et redimensionner : le geste part de n'importe où dans la vue.
            let first = self.state.selected;
            self.take_selection(first, grab, pointer, hand);
            return;
        }
        let state = &*self.state;
        match self.viewport.pick_drag(world, |id| state.is_selected(id)) {
            Some(id) => {
                if !self.state.is_selected(id) {
                    self.state.select([id]);
                }
                self.take_selection(Some(id), grab, pointer, hand);
            }
            None => self.start_band(pointer, hand),
        }
    }

    /// Saisit la sélection par `first`, l'objet qui s'aligne sur la grille.
    pub(super) fn take_selection(
        &mut self,
        first: Option<EntityId>,
        grab: DVec3,
        pointer: Pos2,
        hand: Hand,
    ) {
        let rest = self.state.selection();
        let ids: Vec<EntityId> = first
            .into_iter()
            .chain(rest.into_iter().filter(|id| Some(*id) != first))
            .collect();
        self.ui_state.drag = self.state.grip(&ids).map(|grip| SelectionDrag {
            grip,
            grab,
            pointer,
            copy: hand.alt,
            change: Change::default(),
        });
    }

    pub(super) fn drag_to(&mut self, change: Change) {
        if let Some(drag) = &mut self.ui_state.drag {
            drag.change = change;
            self.state.preview(&drag.grip, &change);
        }
    }

    /// Fin du geste : une commande, une copie (Alt), ou rien (Échap).
    pub(super) fn end_drag(&mut self, response: &egui::Response, hand: Hand) {
        let stopped = response.drag_stopped() || !response.dragged();
        if !(stopped || hand.escape) {
            return;
        }
        let Some(drag) = self.ui_state.drag.take() else {
            return;
        };
        let moved = drag.change.by != DVec3::ZERO;
        if hand.escape || (drag.copy && moved) {
            self.state.preview(&drag.grip, &Change::default());
            if !hand.escape {
                let ids = drag.grip.ids();
                self.state.duplicate(&ids, 1, drag.change.by);
            }
            return;
        }
        let label = match self.ui_state.tool {
            GizmoTool::Select | GizmoTool::Move => "déplacer",
            GizmoTool::Rotate => "tourner",
            GizmoTool::Scale => "redimensionner",
        };
        let ids = drag.grip.ids();
        self.state.release(drag.grip, label);
        if let ([id], true) = (&ids[..], moved) {
            self.state.snap_machine(*id);
        }
    }

    pub(super) fn start_band(&mut self, from: Pos2, hand: Hand) {
        let keep = if hand.shift || hand.ctrl {
            self.state.selection()
        } else {
            Vec::new()
        };
        self.ui_state.band = Some(Band { from, keep });
    }

    /// Cadre tracé dans le vide : sélectionne les objets dont le centre est dedans.
    pub(super) fn band_ui(&mut self, ui: &Ui, response: &egui::Response, rect: Rect, hand: Hand) {
        let Some(band) = &self.ui_state.band else {
            return;
        };
        let Some(to) = response.interact_pointer_pos().filter(|_| !hand.escape) else {
            self.ui_state.band = None;
            return;
        };
        let area = Rect::from_two_pos(band.from, to);
        let painter = ui.painter_at(rect);
        painter.rect(
            area,
            2.0,
            color::accent().gamma_multiply(0.12),
            Stroke::new(1.0, color::accent()),
            egui::StrokeKind::Inside,
        );
        if !response.drag_stopped() {
            return;
        }
        let mut ids = band.keep.clone();
        self.ui_state.band = None;
        if self.viewport.is_3d {
            ids.extend(
                self.viewport
                    .last_models
                    .iter()
                    .filter(|(_, model)| {
                        let corners = model.corners();
                        let center = (corners[0] + corners[7]) * 0.5;
                        let at = self.viewport.project(rect, center);
                        at.is_some_and(|p| area.contains(p))
                    })
                    .map(|(id, _)| *id),
            );
        } else {
            ids.extend(
                self.viewport
                    .last_sprites
                    .iter()
                    .filter(|(_, s)| area.contains(self.viewport.world_to_screen(rect, s.position)))
                    .map(|(id, _)| *id),
            );
        }
        self.state.select(ids);
    }

    /// Clic sur `found` : le choisit, ou l'ajoute / le retire (Maj, Ctrl).
    pub(super) fn click_select(&mut self, found: Option<EntityId>, hand: Hand) {
        match found {
            Some(id) if hand.ctrl || hand.shift => self.state.toggle_selected(id),
            None if hand.ctrl || hand.shift => {}
            _ => self.state.select(found),
        }
    }

    /// Contours des objets sélectionnés, grille pendant un déplacement.
    pub(super) fn draw_selection_2d(&self, painter: &egui::Painter, rect: Rect) {
        let view = &*self.viewport;
        if self.ui_state.drag.is_some() || egui::DragAndDrop::has_any_payload(painter.ctx()) {
            let min = view.screen_to_world(rect, rect.left_bottom());
            let max = view.screen_to_world(rect, rect.right_top());
            let project = |p: Vec2| Some(view.world_to_screen(rect, p));
            draw_grid(painter, self.state.snap, (min, max), project);
        }
        for (id, s) in &view.last_sprites {
            if !self.state.is_selected(*id) {
                continue;
            }
            let half = s.size.abs() * 0.5;
            let corners: Vec<Pos2> = [
                (-1.0, -1.0),
                (1.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (-1.0, -1.0),
            ]
            .iter()
            .map(|(x, y)| {
                let local = Vec2::new(x * half.x, y * half.y);
                let world = s.position + Vec2::from_angle(s.rotation).rotate(local);
                view.world_to_screen(rect, world)
            })
            .collect();
            painter.add(egui::Shape::line(
                corners,
                Stroke::new(1.5, color::accent()),
            ));
            if self.state.selected == Some(*id) {
                let center = view.world_to_screen(rect, s.position);
                super::draw_gizmo(painter, self.ui_state.tool, center, s.rotation);
            }
        }
    }
}

/// Lignes de la grille entre `min` et `max`, un mètre sur l'autre plus marqué. Rien si l'aimant
/// est coupé ou si les lignes se touchent.
pub(super) fn draw_grid(
    painter: &egui::Painter,
    snap: Snap,
    (min, max): (Vec2, Vec2),
    project: impl Fn(Vec2) -> Option<Pos2>,
) {
    let count = ((max - min) / snap.grid).max_element();
    if !snap.on || !count.is_finite() || count > 200.0 {
        return;
    }
    let line = |a: Vec2, b: Vec2, at: f32| {
        if let (Some(p), Some(q)) = (project(a), project(b)) {
            let strong = (at - at.round()).abs() < 1e-3;
            let alpha = if strong { 0.35 } else { 0.14 };
            let stroke = Stroke::new(1.0, color::muted().gamma_multiply(alpha));
            painter.line_segment([p, q], stroke);
        }
    };
    let steps = |from: f32, to: f32| {
        let first = (from / snap.grid).ceil() as i32;
        let last = (to / snap.grid).floor() as i32;
        (first..=last).map(move |i| i as f32 * snap.grid)
    };
    for x in steps(min.x, max.x) {
        line(Vec2::new(x, min.y), Vec2::new(x, max.y), x);
    }
    for y in steps(min.y, max.y) {
        line(Vec2::new(min.x, y), Vec2::new(max.x, y), y);
    }
}

/// Réglages de l'aimant, dans la barre d'outils.
pub(super) fn snap_menu(ui: &mut Ui, state: &mut EditorState) {
    let snap = &mut state.snap;
    let label = if snap.on {
        format!("Aimant : {} m", decimal(snap.grid))
    } else {
        "Aimant : non".to_owned()
    };
    ui.menu_button(label, |ui| {
        ui.checkbox(&mut snap.on, "Aligner sur la grille");
        ui.checkbox(&mut snap.surfaces, "Poser sur les surfaces en déplaçant");
        ui.separator();
        ui.label("Grille");
        ui.horizontal(|ui| {
            for grid in Snap::GRIDS {
                ui.selectable_value(&mut snap.grid, grid, format!("{} m", decimal(grid)));
            }
        });
        ui.label("Rotation");
        ui.horizontal(|ui| {
            for angle in Snap::ANGLES {
                ui.selectable_value(&mut snap.angle, angle, format!("{angle}°"));
            }
        });
        ui.separator();
        ui.label("Ctrl pendant un déplacement : l'inverse · Alt : pose une copie");
    })
    .response
    .on_hover_text("Grille et pas de rotation des déplacements à la souris");
}

fn decimal(v: f32) -> String {
    v.to_string().replace('.', ",")
}

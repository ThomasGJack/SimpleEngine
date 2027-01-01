//! Se déplacer dans la vue de la scène, en 2D et en 3D : souris, clavier, pavé tactile, et les
//! boutons posés sur la vue.
//!
//! En 3D, le clic droit tourne la tête et les touches ZQSD avancent, comme dans un jeu ; glisser
//! dans le vide tourne autour de ce que la souris montre. La molette va vers la souris.

use std::collections::HashSet;

use egui::{Align2, CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Stroke, Ui, pos2, vec2};
use glam::{DVec3, Vec2, Vec3};
use se_render::Camera2d;

use super::Viewer;
use crate::fx;
use crate::icons::Icon;
use crate::orbit::{Orbit, Side, on_plane};
use crate::state::PlayMode;
use crate::theme::{self, color};

/// Durée d'un cadrage, en secondes.
const GLIDE: f32 = 0.28;

/// Zoom d'un clic sur + ou −.
const STEP: f32 = 0.7;

/// Bornes du réglage de vitesse (molette, clic droit maintenu).
const SPEED: std::ops::RangeInclusive<f32> = 0.1..=20.0;

/// Côté de la zone des axes, en points.
const BALL: f32 = 74.0;

/// Ce que fait la souris.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Gesture {
    /// Tourner la tête ; les touches font avancer.
    Look,
    /// Faire glisser la vue ; `depth` : distance du point saisi (3D).
    Pan { depth: f32 },
    /// Tourner autour d'un point.
    Turn { pivot: DVec3 },
}

/// Une vue, pour glisser de l'une à l'autre.
#[derive(Debug, Clone, Copy)]
enum View {
    Flat(Camera2d),
    Solid(Orbit),
}

struct Glide {
    from: View,
    to: View,
    age: f32,
}

/// Déplacement de la vue en cours.
pub(super) struct Travel {
    gesture: Option<(PointerButton, Gesture)>,
    /// Touches enfoncées, à leur place sur le clavier : ZQSD et WASD sont les mêmes.
    held: HashSet<Key>,
    /// Vitesse à laquelle la vue avance, dans son repère (droite, haut, avant).
    velocity: Vec3,
    /// Durée du trajet en cours, en secondes : la vue accélère.
    moving: f32,
    /// Réglage de vitesse de la personne.
    speed: f32,
    /// Temps restant d'affichage de la vitesse.
    speed_shown: f32,
    /// Point visé par la molette, tant que la souris ne bouge pas.
    anchor: Option<(Pos2, DVec3)>,
    glide: Option<Glide>,
}

impl Default for Travel {
    fn default() -> Self {
        Self {
            gesture: None,
            held: HashSet::new(),
            velocity: Vec3::ZERO,
            moving: 0.0,
            speed: 1.0,
            speed_shown: 0.0,
            anchor: None,
            glide: None,
        }
    }
}

impl Travel {
    /// La souris est prise par la vue : les lettres font avancer, elles ne changent pas d'outil.
    pub fn busy(&self) -> bool {
        self.gesture.is_some()
    }

    /// La vue bouge encore toute seule.
    pub fn gliding(&self) -> bool {
        self.glide.is_some()
    }

    /// Suit les touches enfoncées, même celles pressées avant le geste.
    fn read_keys(&mut self, ui: &Ui) {
        ui.input(|i| {
            if !i.focused {
                self.held.clear();
            }
            for event in &i.events {
                if let egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    ..
                } = event
                {
                    let key = physical_key.unwrap_or(*key);
                    if *pressed {
                        self.held.insert(key);
                    } else {
                        self.held.remove(&key);
                    }
                }
            }
        });
    }

    /// Direction demandée au clavier (droite, haut, avant).
    fn wanted(&self, letters: bool, arrows: bool) -> Vec3 {
        let axis = |plus: (Key, Key), minus: (Key, Key)| {
            let on = |(letter, arrow): (Key, Key)| {
                (letters && self.held.contains(&letter)) || (arrows && self.held.contains(&arrow))
            };
            f32::from(u8::from(on(plus))) - f32::from(u8::from(on(minus)))
        };
        let up = |key| letters && self.held.contains(&key);
        Vec3::new(
            axis((Key::D, Key::ArrowRight), (Key::A, Key::ArrowLeft)),
            f32::from(u8::from(up(Key::E))) - f32::from(u8::from(up(Key::Q))),
            axis((Key::W, Key::ArrowUp), (Key::S, Key::ArrowDown)),
        )
        .normalize_or_zero()
    }
}

/// Molette, pavé tactile et pincement de cette image.
struct Wheel {
    /// Facteur de distance (< 1 : se rapprocher).
    zoom: f32,
    /// Deux doigts vers le côté, en points.
    slide: f32,
}

impl Wheel {
    fn read(ui: &Ui) -> Self {
        ui.input(|i| {
            let scroll = i.smooth_scroll_delta();
            // Un défilement vertical penche toujours un peu : seul le plus grand axe compte.
            let sideways = scroll.x.abs() > scroll.y.abs();
            Self {
                zoom: if sideways {
                    1.0
                } else {
                    (-scroll.y * 0.004).exp()
                } / i.zoom_delta().clamp(0.1, 10.0),
                slide: if sideways { scroll.x } else { 0.0 },
            }
        })
    }

    fn still(&self) -> bool {
        (self.zoom - 1.0).abs() < 1e-6 && self.slide == 0.0
    }
}

impl Viewer<'_> {
    /// Début et fin des gestes de la souris, avant les outils : une vue qui glisse ne déplace pas
    /// d'objet. Rend vrai si la souris est à la vue.
    pub(super) fn begin_travel(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) -> bool {
        let solid = self.viewport.is_3d;
        let playing = self.state.mode() == PlayMode::Playing;
        self.ui_state.travel.read_keys(ui);
        let watching = self.state.sort_view.is_some() && !self.ui_state.game_mouse.captured();
        if solid && playing && !watching {
            self.ui_state.travel.gesture = None;
            return false;
        }
        let space = !ui.ctx().egui_wants_keyboard_input()
            && self.ui_state.travel.held.contains(&Key::Space);
        let (pressed, shift, pointer) = ui.input(|i| {
            let buttons = [
                PointerButton::Primary,
                PointerButton::Secondary,
                PointerButton::Middle,
            ];
            if let Some((button, _)) = self.ui_state.travel.gesture
                && !(i.pointer.button_down(button) && i.focused)
            {
                self.ui_state.travel.gesture = None;
                if button == PointerButton::Secondary {
                    // La suite (tourner, zoomer, poser un objet) part de ce qu'on regarde.
                    self.ui_state.travel.anchor = None;
                }
            }
            (
                buttons.into_iter().find(|b| i.pointer.button_pressed(*b)),
                i.modifiers.shift,
                i.pointer.interact_pos(),
            )
        });
        if let (Some(button), Some(pointer)) = (pressed, pointer)
            && response.hovered()
            && self.ui_state.travel.gesture.is_none()
        {
            let pan = match button {
                PointerButton::Secondary => !solid || shift,
                PointerButton::Middle => true,
                _ => space && !playing,
            };
            let gesture = if pan {
                let depth = if solid {
                    self.depth_at(rect, pointer)
                } else {
                    0.0
                };
                Some(Gesture::Pan { depth })
            } else {
                (button == PointerButton::Secondary).then_some(Gesture::Look)
            };
            if let Some(gesture) = gesture {
                // Une lettre tapée pendant le geste n'écrit pas dans un champ resté actif.
                ui.ctx().memory_mut(egui::Memory::stop_text_input);
                self.ui_state.travel.glide = None;
                self.ui_state.travel.gesture = Some((button, gesture));
            }
        }
        if space && response.hovered() && !playing {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        }
        self.ui_state.travel.busy()
    }

    /// Point de la scène sous `pos` : un objet, le sol, sinon à la distance regardée.
    fn point_under(&mut self, rect: Rect, pos: Pos2) -> DVec3 {
        let origin = self.viewport.origin;
        let ray = self.viewport.ray(rect, pos);
        let distance = self.viewport.orbit.unwrap_or_default().distance;
        let found = self.state.pick_solid(&self.viewport.last_models, ray);
        let near = |p: &Vec3| (*p - ray.0).length() > 0.05;
        let point = found.map(|(_, p)| p).filter(near).or_else(|| {
            let floor = Vec3::new(0.0, -origin.y as f32, 0.0);
            on_plane(ray, floor, Vec3::Y).filter(|p| (*p - ray.0).length() < distance * 4.0)
        });
        origin + point.unwrap_or(ray.0 + ray.1 * distance).as_dvec3()
    }

    /// Distance de ce qui est sous `pos`, le long du regard.
    fn depth_at(&mut self, rect: Rect, pos: Pos2) -> f32 {
        let point = self.point_under(rect, pos);
        let orbit = self.viewport.orbit.unwrap_or_default();
        (point - orbit.eye())
            .as_vec3()
            .dot(orbit.axes()[2])
            .max(0.2)
    }

    /// Applique les gestes, la molette et le clavier à la vue 3D.
    pub(super) fn travel_3d(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        let free = self.ui_state.drag.is_none() && self.ui_state.band.is_none();
        // Glisser à côté de la sélection tourne la vue : rien ne bouge par erreur.
        if self.ui_state.travel.gesture.is_none()
            && free
            && response.dragged_by(PointerButton::Primary)
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
        {
            let pivot = self.point_under(rect, from);
            self.ui_state.travel.glide = None;
            self.ui_state.travel.gesture = Some((PointerButton::Primary, Gesture::Turn { pivot }));
        }
        let gesture = self.ui_state.travel.gesture.map(|(_, g)| g);
        let looking = gesture == Some(Gesture::Look);
        let wheel = Wheel::read(ui);
        let delta = ui.input(|i| i.pointer.delta());
        let delta = Vec2::new(delta.x, delta.y);
        if response.hovered() && !wheel.still() {
            self.ui_state.travel.glide = None;
            if looking {
                let travel = &mut self.ui_state.travel;
                travel.speed = (travel.speed / wheel.zoom).clamp(*SPEED.start(), *SPEED.end());
                travel.speed_shown = 1.2;
            } else if let Some(pos) = response.hover_pos() {
                let anchor = match self.ui_state.travel.anchor {
                    Some((at, point)) if at == pos => point,
                    _ => self.point_under(rect, pos),
                };
                self.ui_state.travel.anchor = Some((pos, anchor));
                if let Some(orbit) = &mut self.viewport.orbit {
                    let before = (anchor - orbit.eye()).as_vec3().dot(orbit.axes()[2]);
                    orbit.zoom(wheel.zoom, anchor);
                    let after = (anchor - orbit.eye()).as_vec3().dot(orbit.axes()[2]);
                    if before > 0.0 && after <= 0.05 {
                        // Traversé : le prochain cran vise ce qui est derrière.
                        self.ui_state.travel.anchor = None;
                    }
                    let depth = orbit.distance;
                    orbit.pan(Vec2::new(wheel.slide, 0.0), rect.height(), depth);
                }
            }
        }
        if let Some(orbit) = &mut self.viewport.orbit {
            match gesture {
                Some(Gesture::Look) => orbit.look(delta),
                Some(Gesture::Pan { depth }) => orbit.pan(delta, rect.height(), depth),
                Some(Gesture::Turn { pivot }) => orbit.turn_around(pivot, delta),
                None => {}
            }
        }
        if gesture.is_some() && delta != Vec2::ZERO {
            self.ui_state.travel.anchor = None;
        }
        let by = self.keyboard_step(ui, response, looking);
        if by != Vec3::ZERO
            && let Some(orbit) = &mut self.viewport.orbit
        {
            let pace = (orbit.distance * 0.35).clamp(3.0, 40.0);
            let [right, up, forward] = orbit.axes();
            // Aux flèches seules, on marche à plat : la vue ne s'enfonce pas dans le sol.
            let (up, forward) = if looking {
                (up, forward)
            } else {
                let flat = right.cross(Vec3::NEG_Y);
                (Vec3::Y, flat)
            };
            orbit.walk((right * by.x + up * by.y + forward * by.z) * pace);
            self.ui_state.travel.anchor = None;
        }
        self.travel_cursor(ui, response);
    }

    /// Applique les gestes, la molette et le clavier à la vue 2D.
    pub(super) fn travel_2d(&mut self, ui: &Ui, response: &egui::Response, rect: Rect) {
        // La molette va au jeu en lecture, s'il s'en sert (phase 131).
        let playing = self.state.mode() == PlayMode::Playing;
        let wheel_to_game = playing && self.state.game_io.uses_wheel();
        let wheel = Wheel::read(ui);
        if response.hovered()
            && !wheel_to_game
            && !wheel.still()
            && let Some(pos) = response.hover_pos()
        {
            self.ui_state.travel.glide = None;
            let before = self.viewport.screen_to_world(rect, pos);
            let camera = &mut self.viewport.camera;
            camera.view_height = (camera.view_height * wheel.zoom).clamp(0.5, 2000.0);
            let after = self.viewport.screen_to_world(rect, pos);
            let scale = self.viewport.camera.view_height / rect.height().max(1.0);
            self.viewport.camera.position += before - after - Vec2::new(wheel.slide * scale, 0.0);
        }
        let panning = self.ui_state.travel.busy();
        if panning {
            let delta = ui.input(|i| i.pointer.delta());
            let scale = self.viewport.camera.view_height / rect.height().max(1.0);
            self.viewport.camera.position += Vec2::new(-delta.x * scale, delta.y * scale);
        }
        if !playing {
            let by = self.keyboard_step(ui, response, panning);
            let pace = self.viewport.camera.view_height * 0.6;
            self.viewport.camera.position += Vec2::new(by.x, by.z) * pace;
        }
        self.travel_cursor(ui, response);
    }

    /// Chemin fait au clavier pendant cette image, pour une allure d'un mètre par seconde :
    /// `letters` avec ZQSD, et avec les flèches quand aucun objet n'est choisi.
    fn keyboard_step(&mut self, ui: &Ui, response: &egui::Response, letters: bool) -> Vec3 {
        let typing = ui.ctx().egui_wants_keyboard_input();
        // Avec un objet choisi, les flèches le déplacent.
        let playing = self.state.mode() == PlayMode::Playing;
        let free = response.contains_pointer() && self.state.selected.is_none() && !typing;
        // Pendant une partie, elles vont au jeu.
        let arrows = letters || (free && !playing);
        let (dt, shift, ctrl) =
            ui.input(|i| (i.stable_dt.min(0.1), i.modifiers.shift, i.modifiers.command));
        let travel = &mut self.ui_state.travel;
        travel.speed_shown = (travel.speed_shown - dt).max(0.0);
        let wanted = if ctrl {
            Vec3::ZERO
        } else {
            travel.wanted(letters, arrows)
        };
        if wanted == Vec3::ZERO {
            travel.moving = 0.0;
        } else {
            travel.glide = None;
            travel.moving += dt;
        }
        // Part doucement, puis accélère pendant trois secondes : précis de près, rapide au loin.
        let rush = 1.0 + (travel.moving - 0.6).clamp(0.0, 3.0);
        let boost = if shift { 4.0 } else { 1.0 };
        let target = wanted * travel.speed * rush * boost;
        travel.velocity = travel.velocity.lerp(target, 1.0 - (-dt * 14.0).exp());
        if wanted == Vec3::ZERO && travel.velocity.length() < 0.02 {
            travel.velocity = Vec3::ZERO;
        }
        if travel.velocity != Vec3::ZERO || travel.speed_shown > 0.0 {
            ui.ctx().request_repaint();
        }
        travel.velocity * dt
    }

    fn travel_cursor(&self, ui: &Ui, response: &egui::Response) {
        let icon = match self.ui_state.travel.gesture {
            Some((_, Gesture::Pan { .. })) => CursorIcon::Grabbing,
            Some((_, Gesture::Look | Gesture::Turn { .. })) => CursorIcon::Move,
            None => return,
        };
        if response.contains_pointer() {
            ui.ctx().set_cursor_icon(icon);
        }
    }

    fn view(&self) -> Option<View> {
        if self.viewport.is_3d {
            self.viewport.orbit.map(View::Solid)
        } else {
            Some(View::Flat(self.viewport.camera))
        }
    }

    fn set_view(&mut self, view: View) {
        match view {
            View::Flat(camera) => self.viewport.camera = camera,
            View::Solid(orbit) => self.viewport.orbit = Some(orbit),
        }
    }

    /// Change la vue par `change`, en y glissant si les animations sont actives.
    pub(super) fn glide(&mut self, ui: &Ui, change: impl FnOnce(&mut Self)) {
        let Some(from) = self.view() else { return };
        // Deux clics rapides sur « + » comptent pour deux.
        if let Some(running) = self.ui_state.travel.glide.take() {
            self.set_view(running.to);
        }
        change(self);
        self.ui_state.travel.anchor = None;
        if fx::motion(ui.ctx())
            && let Some(to) = self.view()
        {
            self.set_view(from);
            self.ui_state.travel.glide = Some(Glide { from, to, age: 0.0 });
        }
    }

    /// Fait avancer le glissement en cours.
    pub(super) fn follow_glide(&mut self, ui: &Ui) {
        let dt = ui.input(|i| i.stable_dt.min(0.1));
        let Some(glide) = &mut self.ui_state.travel.glide else {
            return;
        };
        glide.age += dt;
        let t = glide.age / GLIDE;
        let k = fx::ease(t);
        let view = match (glide.from, glide.to) {
            (View::Solid(a), View::Solid(b)) if t < 1.0 => View::Solid(Orbit::between(&a, &b, k)),
            (View::Flat(a), View::Flat(b)) if t < 1.0 => View::Flat(Camera2d {
                position: a.position.lerp(b.position, k),
                view_height: a.view_height * (b.view_height / a.view_height).powf(k),
            }),
            (_, to) => to,
        };
        if t >= 1.0 {
            self.ui_state.travel.glide = None;
        }
        // La scène a pu passer de la 2D à la 3D pendant le mouvement.
        if matches!(view, View::Solid(_)) == self.viewport.is_3d {
            self.set_view(view);
        } else {
            self.ui_state.travel.glide = None;
        }
        ui.ctx().request_repaint();
    }

    /// Boutons de la vue, en haut à droite : axes (3D), main, + et −, tout voir, capture d'écran.
    /// Pendant la partie, il ne reste que la capture et le tri du moteur.
    pub(super) fn view_controls(&mut self, ui: &mut Ui, rect: Rect) {
        let solid = self.viewport.is_3d;
        let needed = if solid { 365.0 } else { 250.0 };
        let side = ui.spacing().interact_size.y + 6.0;
        if self.state.mode() == PlayMode::Playing {
            // La souris est au jeu, ou la vue trop petite : reste le raccourci.
            let small = rect.width() < 260.0 || rect.height() < 160.0;
            if !small && !self.ui_state.game_mouse.captured() {
                let corner = pos2(rect.right() - 12.0 - side, rect.top() + 44.0);
                let rows = if solid { 2.0 } else { 1.0 };
                self.view_buttons(
                    ui,
                    Rect::from_min_size(corner, vec2(side, rows * side)),
                    |v, ui| {
                        v.sort_button(ui);
                        v.shot_button(ui);
                    },
                );
            }
            return;
        }
        if rect.width() < 360.0
            || rect.height() < needed
            || (solid && self.viewport.orbit.is_none())
        {
            return;
        }
        let mut top = rect.top() + 44.0;
        if solid {
            let ball = Rect::from_min_size(pos2(rect.right() - 12.0 - BALL, top), vec2(BALL, BALL));
            self.axes_ball(ui, ball);
            top += BALL + 8.0;
        }
        let rows = if solid { 6.0 } else { 5.0 };
        let area = Rect::from_min_size(
            pos2(rect.right() - 12.0 - side, top),
            vec2(side, rows * side),
        );
        self.view_buttons(ui, area, |this, ui| {
            let hand = fx::icon_grip(ui, Icon::Hand, "Glisser la vue");
            if hand.dragged() {
                this.ui_state.travel.glide = None;
                let delta = Vec2::new(hand.drag_delta().x, hand.drag_delta().y);
                if let Some(orbit) = this.viewport.orbit.as_mut().filter(|_| solid) {
                    let depth = orbit.distance;
                    orbit.pan(delta, rect.height(), depth);
                } else if !solid {
                    let camera = &mut this.viewport.camera;
                    let scale = camera.view_height / rect.height().max(1.0);
                    camera.position += Vec2::new(-delta.x, delta.y) * scale;
                }
                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            }
            if fx::icon_button(ui, Icon::Plus, "Rapprocher la vue").clicked() {
                this.glide(ui, |v| v.zoom_middle(rect, STEP));
            }
            if fx::icon_button(ui, Icon::Minus, "Éloigner la vue").clicked() {
                this.glide(ui, |v| v.zoom_middle(rect, 1.0 / STEP));
            }
            if fx::icon_button(ui, Icon::Frame, "Tout voir").clicked() {
                this.ui_state.want_frame_all = true;
            }
            this.sort_button(ui);
            this.shot_button(ui);
        });
    }

    /// Colonne de boutons posée sur la vue.
    fn view_buttons(&mut self, ui: &mut Ui, area: Rect, add: impl FnOnce(&mut Self, &mut Ui)) {
        ui.painter().rect_filled(
            area,
            theme::CONTROL_RADIUS,
            color::panel().gamma_multiply(0.82),
        );
        let builder = egui::UiBuilder::new()
            .max_rect(area)
            .layout(egui::Layout::top_down(egui::Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
            add(self, ui);
        });
    }

    fn shot_button(&mut self, ui: &mut Ui) {
        let hint = format!("Capture d'écran ({})", self.ui_state.prefs.shot.shortcut);
        let button = fx::icon_button(ui, Icon::Photo, "Capture d'écran").on_hover_text(hint);
        if button.clicked() {
            self.ui_state.take_shot(self.state);
        }
    }

    /// Zoom vers le milieu de la vue.
    fn zoom_middle(&mut self, rect: Rect, factor: f32) {
        if self.viewport.is_3d {
            let anchor = self.point_under(rect, rect.center());
            if let Some(orbit) = &mut self.viewport.orbit {
                orbit.zoom(factor, anchor);
            }
        } else {
            let camera = &mut self.viewport.camera;
            camera.view_height = (camera.view_height * factor).clamp(0.5, 2000.0);
        }
    }

    /// Axes de la scène vus d'ici : glisser tourne la vue, un clic la met de face.
    fn axes_ball(&mut self, ui: &mut Ui, area: Rect) {
        let id = ui.scope_id().with("axes de la vue");
        let ball = ui.interact(area, id, Sense::drag());
        fx::name(ui, &ball, "Tourner autour de la scène", None);
        let Some(orbit) = self.viewport.orbit else {
            return;
        };
        let lit = ui
            .ctx()
            .animate_bool_responsive(id.with("survol"), ui.rect_contains_pointer(area));
        let painter = ui.painter().clone();
        let center = area.center();
        painter.circle_filled(
            center,
            BALL / 2.0,
            color::panel().gamma_multiply(0.45 + 0.4 * lit),
        );
        let [right, up, forward] = orbit.axes();
        let mut ends = Side::ALL.map(|(side, _, label, toward)| {
            let at = vec2(toward.dot(right), -toward.dot(up)) * (BALL / 2.0 - 12.0);
            (toward.dot(forward), side, label, toward, center + at)
        });
        // Les plus loin d'abord : le bout le plus proche se dessine et se clique par-dessus.
        ends.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut chosen = None;
        for (_, side, label, toward, at) in ends {
            let (letter, ink) = match side {
                Side::Right | Side::Left => ("X", color::axis_x()),
                Side::Top | Side::Bottom => ("Y", color::axis_y()),
                Side::Front | Side::Back => ("Z", color::axis_z()),
            };
            let plus = toward.max_element() > 0.5;
            let r = if plus { 8.5 } else { 5.5 };
            let end = ui.interact(
                Rect::from_center_size(at, egui::Vec2::splat(2.0 * r)),
                id.with(label),
                Sense::click(),
            );
            fx::name(ui, &end, label, None);
            if plus {
                painter.line_segment([center, at], Stroke::new(2.0, ink));
                painter.circle_filled(at, r, ink);
                painter.text(
                    at,
                    Align2::CENTER_CENTER,
                    letter,
                    egui::FontId::proportional(11.0),
                    color::on_accent(),
                );
            } else {
                painter.circle_filled(at, r, ink.gamma_multiply(0.35));
            }
            if end.hovered() || end.has_focus() {
                painter.circle_stroke(at, r + 1.5, Stroke::new(1.5, color::text()));
            }
            if end.clicked() {
                chosen = Some(side);
            }
            end.on_hover_text(label);
        }
        if let Some(side) = chosen {
            self.glide(ui, |v| {
                if let Some(orbit) = &mut v.viewport.orbit {
                    orbit.face(side);
                }
            });
        } else if ball.dragged()
            && let Some(orbit) = &mut self.viewport.orbit
        {
            self.ui_state.travel.glide = None;
            let delta = Vec2::new(ball.drag_delta().x, ball.drag_delta().y);
            let pivot = orbit.target;
            orbit.turn_around(pivot, delta);
            ui.ctx().set_cursor_icon(CursorIcon::Move);
        }
    }

    /// Ce que la souris et le clavier font ici, en une ligne.
    pub(super) fn travel_hint(&self) -> String {
        let travel = &self.ui_state.travel;
        let solid = self.viewport.is_3d;
        if travel.speed_shown > 0.0 {
            let speed = format!("{:.1}", travel.speed).replace('.', ",");
            return format!("Vitesse de déplacement : × {speed}");
        }
        match travel.gesture {
            Some((_, Gesture::Look)) => {
                "ZQSD : avancer · E / A : monter, descendre · Maj : plus vite · Molette : vitesse"
            }
            _ if solid => {
                "Clic droit + ZQSD : se promener · Glisser dans le vide : tourner · Molette : zoomer · F : voir l'objet"
            }
            _ => {
                "Clic droit, ou Espace + glisser : déplacer la vue · Molette : zoomer · F : voir l'objet"
            }
        }
        .to_owned()
    }

    /// Fin d'un regard au clic droit : la distance regardée devient celle de ce qu'on voit.
    pub(super) fn settle_look(&mut self, rect: Rect, was_looking: bool) {
        let looking = self.ui_state.travel.looking();
        if was_looking && !looking && self.viewport.orbit.is_some() {
            let depth = self.depth_at(rect, rect.center());
            if let Some(orbit) = &mut self.viewport.orbit {
                orbit.look_at_depth(depth);
            }
        }
    }
}

impl Travel {
    /// Clic droit maintenu en 3D.
    pub fn looking(&self) -> bool {
        matches!(self.gesture, Some((_, Gesture::Look)))
    }
}

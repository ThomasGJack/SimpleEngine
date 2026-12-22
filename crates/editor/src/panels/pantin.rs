//! Panneau « Pantin » (phase 80) : animer un personnage dans l'éditeur.
//!
//! Timeline du clip `.seclip` (une ligne par os animé, un losange par clé, tête de lecture
//! cliquable), aperçu fil de fer de face et de profil à l'instant choisi, réglage de l'os
//! sélectionné (rotation, translation, courbe) et de l'IK (cible, poids FK → IK), couches,
//! miroir, poses, retarget en un clic, création depuis un texte, import d'un clip glTF,
//! lecture sur l'entité sélectionnée, placement dans une cinématique et export `.glb`.
//!
//! Chaque action appelle l'outil MCP `pantin_*` correspondant via `EditorState::run_tool` :
//! même logique que l'IA, journal IA et undo. Le fichier est relu quand il change (l'IA
//! peut modifier le clip pendant qu'il est ouvert).

use std::time::{Instant, SystemTime};

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_anim::pantin::AuthoredClip;
use se_anim::{Skeleton, load_skeleton_glb};
use serde_json::{Value, json};

use super::Viewer;
use crate::theme::{self, color};

const CURVES: [&str; 5] = ["linear", "smooth", "ease_in", "ease_out", "step"];

/// Lignes de la timeline qui ne sont pas des os.
const EVENT_ROW: &str = "Événements";
const ROOT_ROW: &str = "Déplacement";

/// État du panneau.
pub struct PantinPanel {
    path: String,
    model: String,
    duration: f32,
    clip: Option<AuthoredClip>,
    skeleton: Option<(String, Skeleton)>,
    mtime: Option<SystemTime>,
    time: f32,
    playing: bool,
    last_frame: Option<Instant>,
    bone: String,
    rotation: [f32; 3],
    translation: [f32; 3],
    with_translation: bool,
    model_space: bool,
    curve: usize,
    layer: String,
    layer_additive: bool,
    layer_weight: f32,
    layer_mask: String,
    layer_muted: bool,
    ik_target: [f32; 3],
    ik_weight: f32,
    pose_name: String,
    retarget_model: String,
    text: String,
    import_clip: String,
    cine_path: String,
    cine_target: String,
    cine_start: f32,
    export_path: String,
    event_name: String,
    forward: f32,
    message: String,
}

impl Default for PantinPanel {
    fn default() -> Self {
        Self {
            path: "anim/nouveau.seclip".to_owned(),
            model: "models/personnage.glb".to_owned(),
            duration: 10.0,
            clip: None,
            skeleton: None,
            mtime: None,
            time: 0.0,
            playing: false,
            last_frame: None,
            bone: "tete".to_owned(),
            rotation: [0.0; 3],
            translation: [0.0; 3],
            with_translation: false,
            model_space: true,
            curve: 1,
            layer: "base".to_owned(),
            layer_additive: false,
            layer_weight: 1.0,
            layer_mask: String::new(),
            layer_muted: false,
            ik_target: [0.3, 1.8, -0.1],
            ik_weight: 1.0,
            pose_name: "pose".to_owned(),
            retarget_model: "models/mixamo_demo.glb".to_owned(),
            text: "salue de la main, fait une révérence puis applaudit".to_owned(),
            import_clip: "salut".to_owned(),
            cine_path: "cine/nouvelle.secine".to_owned(),
            cine_target: String::new(),
            cine_start: 0.0,
            export_path: "models/personnage_anim.glb".to_owned(),
            event_name: "hit".to_owned(),
            forward: 1.0,
            message: String::new(),
        }
    }
}

fn stem(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

impl Viewer<'_> {
    /// Appelle un outil Pantin ; le résumé (ou l'erreur) s'affiche sous le panneau.
    fn pantin_tool(&mut self, tool: &str, args: Value) {
        let result = self.state.run_tool(tool, args);
        let p = &mut self.ui_state.pantin;
        p.message = match result {
            Ok(content) => content
                .iter()
                .find_map(|c| match c {
                    se_mcp::ToolContent::Text(t) => Some(t.clone()),
                    _ => None,
                })
                .unwrap_or_else(|| format!("{tool} : fait")),
            Err(e) => e,
        };
        p.mtime = None;
    }

    fn pantin_reload(&mut self) {
        let root = self.state.assets_root.clone();
        let p = &mut self.ui_state.pantin;
        let full = root.join(&p.path);
        let stamp = std::fs::metadata(&full).and_then(|m| m.modified()).ok();
        if stamp.is_some() && stamp == p.mtime {
            return;
        }
        p.mtime = stamp;
        p.clip = std::fs::read_to_string(&full)
            .ok()
            .and_then(|text| AuthoredClip::from_json(&text, &p.path).ok());
        if let Some(clip) = &p.clip {
            p.model.clone_from(&clip.model);
            if p.skeleton.as_ref().is_none_or(|(m, _)| *m != clip.model) {
                p.skeleton = load_skeleton_glb(&root.join(&clip.model))
                    .ok()
                    .map(|s| (clip.model.clone(), s));
            }
            p.time = p.time.min(clip.duration);
        }
    }

    pub(super) fn pantin_ui(&mut self, ui: &mut Ui) {
        self.pantin_reload();
        let dt = self
            .ui_state
            .pantin
            .last_frame
            .replace(Instant::now())
            .map_or(0.0, |t| t.elapsed().as_secs_f32());
        {
            let p = &mut self.ui_state.pantin;
            if p.playing
                && let Some(clip) = &p.clip
            {
                p.time += dt;
                if p.time >= clip.duration {
                    p.time = if clip.looping { 0.0 } else { clip.duration };
                    p.playing = clip.looping;
                }
                ui.ctx().request_repaint();
            }
        }
        self.pantin_file_bar(ui);
        ui.separator();
        if self.ui_state.pantin.clip.is_none() {
            ui.add_space(16.0);
            ui.label(
                RichText::new(
                    "Aucun clip ouvert : créez-en un (modèle riggé + durée), partez d'un texte ou importez un clip du .glb.\nL'IA fait la même chose par MCP : pantin_create, pantin_set_key, pantin_set_ik, pantin_from_text…",
                )
                .color(color::muted()),
            );
            self.pantin_message(ui);
            return;
        }
        self.pantin_timeline(ui);
        ui.horizontal_top(|ui| {
            self.pantin_preview(ui);
            ui.vertical(|ui| {
                self.pantin_key_editor(ui);
                ui.separator();
                self.pantin_ik_editor(ui);
            });
        });
        ui.separator();
        egui::CollapsingHeader::new("Couches")
            .default_open(true)
            .show(ui, |ui| self.pantin_layers(ui));
        egui::CollapsingHeader::new("Outils : miroir, poses, retarget, cinématique, export")
            .default_open(true)
            .show(ui, |ui| self.pantin_tools(ui));
        self.pantin_message(ui);
    }

    fn pantin_message(&self, ui: &mut Ui) {
        let p = &self.ui_state.pantin;
        if !p.message.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new(&p.message).color(color::muted()));
        }
    }

    fn pantin_file_bar(&mut self, ui: &mut Ui) {
        let mut action: Option<(&str, Value)> = None;
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.pantin;
            ui.label("Clip");
            ui.add(egui::TextEdit::singleline(&mut p.path).desired_width(200.0));
            ui.label("Modèle");
            ui.add(egui::TextEdit::singleline(&mut p.model).desired_width(170.0));
            ui.add(
                egui::DragValue::new(&mut p.duration)
                    .range(0.5..=600.0)
                    .suffix(" s"),
            );
            if ui.button("Nouveau clip").clicked() {
                action = Some((
                    "pantin_create",
                    json!({"path": p.path, "model": p.model, "duration": p.duration}),
                ));
            }
        });
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.pantin;
            ui.add(egui::TextEdit::singleline(&mut p.text).desired_width(330.0));
            if ui.button("Depuis un texte").clicked() {
                action = Some((
                    "pantin_from_text",
                    json!({"path": p.path, "model": p.model, "text": p.text,
                           "duration": p.duration, "confirm": true}),
                ));
            }
            ui.add(egui::TextEdit::singleline(&mut p.import_clip).desired_width(90.0));
            if ui.button("Importer un clip").clicked() {
                action = Some((
                    "pantin_import",
                    json!({"model": p.model, "clip": p.import_clip, "out": p.path, "confirm": true}),
                ));
            }
        });
        if let Some((tool, args)) = action {
            self.pantin_tool(tool, args);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn pantin_timeline(&mut self, ui: &mut Ui) {
        let p = &mut self.ui_state.pantin;
        let Some(clip) = p.clip.clone() else {
            return;
        };
        let mut preview = false;
        ui.horizontal(|ui| {
            let label = if p.playing { "Pause" } else { "Lire" };
            if theme::accent_button(ui, label).clicked() {
                p.playing = !p.playing;
                preview = true;
            }
            if ui.button("Revenir au début").clicked() {
                p.time = 0.0;
                p.playing = false;
                preview = true;
            }
            ui.add(
                egui::Slider::new(&mut p.time, 0.0..=clip.duration)
                    .suffix(" s")
                    .fixed_decimals(2),
            );
            ui.label(
                RichText::new(format!(
                    "{} clés, {} couche(s)",
                    clip.key_count(),
                    clip.layers.len()
                ))
                .color(color::muted()),
            );
        });
        self.pantin_actions_row(ui, &clip);
        let p = &mut self.ui_state.pantin;
        let rows: Vec<(String, Vec<f32>, bool)> = {
            let mut rows: Vec<(String, Vec<f32>, bool)> = Vec::new();
            for layer in &clip.layers {
                for track in &layer.tracks {
                    let times = track.keys.iter().map(|k| k.t);
                    if let Some(row) = rows.iter_mut().find(|r| r.0 == track.bone && !r.2) {
                        row.1.extend(times);
                    } else {
                        rows.push((track.bone.clone(), times.collect(), false));
                    }
                }
                for track in &layer.ik {
                    rows.push((
                        format!("IK {}", track.end),
                        track.keys.iter().map(|k| k.t).collect(),
                        true,
                    ));
                }
            }
            // Ce que le clip fait en jeu (phase 125) : une ligne chacun, en haut.
            if !clip.root.keys.is_empty() {
                let times = clip.root.keys.iter().map(|k| k.t).collect();
                rows.insert(0, (ROOT_ROW.to_owned(), times, true));
            }
            if !clip.events.is_empty() {
                let times = clip.events.iter().map(|e| e.t).collect();
                rows.insert(0, (EVENT_ROW.to_owned(), times, false));
            }
            rows
        };
        let row_h = 16.0;
        let label_w = 110.0;
        let height = (rows.len().max(1) as f32) * row_h + 18.0;
        let (rect, response) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), height),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, color::panel());
        let track_rect = Rect::from_min_max(
            Pos2::new(rect.left() + label_w, rect.top() + 14.0),
            rect.right_bottom(),
        );
        let x_of = |t: f32| track_rect.left() + track_rect.width() * (t / clip.duration);
        for s in 0..=(clip.duration.ceil() as u32) {
            let x = x_of(s as f32);
            painter.line_segment(
                [Pos2::new(x, rect.top() + 12.0), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0, Color32::from_white_alpha(14)),
            );
            painter.text(
                Pos2::new(x, rect.top() + 1.0),
                Align2::CENTER_TOP,
                format!("{s}"),
                FontId::monospace(9.0),
                color::muted(),
            );
        }
        let mut clicked_key: Option<(String, f32)> = None;
        let pointer = response.interact_pointer_pos();
        for (i, (name, times, ik)) in rows.iter().enumerate() {
            let y = track_rect.top() + row_h * (i as f32 + 0.5);
            let selected = *name == p.bone || name.strip_prefix("IK ") == Some(p.bone.as_str());
            painter.text(
                Pos2::new(rect.left() + 6.0, y),
                Align2::LEFT_CENTER,
                name,
                FontId::proportional(11.0),
                if selected {
                    color::accent()
                } else {
                    color::text()
                },
            );
            for &t in times {
                let c = Pos2::new(x_of(t), y);
                let r = 4.5;
                let diamond = vec![
                    c + Vec2::new(0.0, -r),
                    c + Vec2::new(r, 0.0),
                    c + Vec2::new(0.0, r),
                    c + Vec2::new(-r, 0.0),
                ];
                let fill = if *ik {
                    Color32::from_rgb(110, 170, 230)
                } else {
                    color::accent()
                };
                painter.add(egui::Shape::convex_polygon(diamond, fill, Stroke::NONE));
                if response.clicked() && pointer.is_some_and(|pos| pos.distance(c) < 7.0) {
                    clicked_key = Some((name.trim_start_matches("IK ").to_owned(), t));
                }
            }
        }
        for event in &clip.events {
            // Trait sur toute la hauteur : on voit quelle pose tombe sur l'événement.
            let x = x_of(event.t);
            painter.line_segment(
                [Pos2::new(x, track_rect.top()), Pos2::new(x, rect.bottom())],
                Stroke::new(1.0, Color32::from_rgb(230, 120, 90)),
            );
            painter.text(
                Pos2::new(x + 7.0, track_rect.top() + row_h * 0.5),
                Align2::LEFT_CENTER,
                &event.name,
                FontId::proportional(10.0),
                color::text(),
            );
        }
        let head = x_of(p.time);
        painter.line_segment(
            [Pos2::new(head, rect.top()), Pos2::new(head, rect.bottom())],
            Stroke::new(2.0, color::accent()),
        );
        if let Some((bone, t)) = clicked_key {
            if bone == EVENT_ROW {
                if let Some(e) = clip.events.iter().find(|e| (e.t - t).abs() < 1e-4) {
                    p.event_name.clone_from(&e.name);
                }
            } else if bone != ROOT_ROW {
                p.bone = bone;
            }
            p.time = t;
            p.load_key_values();
        } else if let Some(pos) = pointer
            && (response.dragged() || response.clicked())
            && pos.x >= track_rect.left()
        {
            p.time = ((pos.x - track_rect.left()) / track_rect.width() * clip.duration)
                .clamp(0.0, clip.duration);
            p.playing = false;
        }
        if preview {
            let args = json!({"path": p.path, "t": p.time});
            let _ = self.state.run_tool_quiet("pantin_inspect", args);
        }
    }

    /// Événement et déplacement du clip : ce qu'il fait en jeu (phase 125).
    fn pantin_actions_row(&mut self, ui: &mut Ui, clip: &AuthoredClip) {
        let p = &mut self.ui_state.pantin;
        let mut action: Option<(&str, Value)> = None;
        ui.horizontal(|ui| {
            ui.label("Événement");
            ui.add(egui::TextEdit::singleline(&mut p.event_name).desired_width(80.0))
                .on_hover_text(
                    "« hit » blesse les personnages devant ; tout autre nom arrive aux scripts",
                );
            let here = clip
                .events
                .iter()
                .find(|e| e.name == p.event_name && (e.t - p.time).abs() < 0.02);
            if let Some(e) = here {
                if ui.button("Retirer").clicked() {
                    action = Some((
                        "pantin_event",
                        json!({"path": p.path, "action": "remove", "name": e.name, "t": e.t}),
                    ));
                }
            } else if ui
                .add_enabled(
                    !p.event_name.trim().is_empty(),
                    egui::Button::new("Poser ici"),
                )
                .clicked()
            {
                action = Some((
                    "pantin_event",
                    json!({"path": p.path, "action": "add", "name": p.event_name.trim(), "t": p.time}),
                ));
            }
            ui.separator();
            ui.label("Avancer de");
            ui.add(egui::DragValue::new(&mut p.forward).speed(0.05).suffix(" m"));
            if ui.button("Appliquer").clicked() {
                action = Some((
                    "pantin_root_motion",
                    json!({"path": p.path, "forward": p.forward}),
                ));
            }
            if !clip.root.is_empty() && ui.button("Sans déplacement").clicked() {
                action = Some(("pantin_root_motion", json!({"path": p.path, "clear": true})));
            }
        });
        if let Some((tool, args)) = action {
            self.pantin_tool(tool, args);
        }
    }

    fn pantin_preview(&mut self, ui: &mut Ui) {
        let p = &self.ui_state.pantin;
        let (rect, _) = ui.allocate_exact_size(Vec2::new(300.0, 220.0), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 4.0, Color32::from_rgb(28, 28, 32));
        let (Some(clip), Some((_, skel))) = (&p.clip, &p.skeleton) else {
            return;
        };
        let Ok(joints) = clip.joint_positions(skel, p.time) else {
            return;
        };
        let height = joints
            .iter()
            .map(|(_, v)| v.y)
            .fold(0.5_f32, f32::max)
            .max(1.0);
        let scale = (rect.height() - 30.0) / (height * 1.25);
        let halves = [
            (rect.left() + rect.width() * 0.25, "face", 0usize),
            (rect.left() + rect.width() * 0.75, "profil", 2usize),
        ];
        for (cx, label, axis) in halves {
            let to = |v: glam::Vec3| {
                let h = if axis == 0 { v.x } else { -v.z };
                Pos2::new(cx + h * scale, rect.bottom() - 14.0 - v.y * scale)
            };
            painter.text(
                Pos2::new(cx, rect.top() + 4.0),
                Align2::CENTER_TOP,
                label,
                FontId::proportional(10.0),
                color::muted(),
            );
            for (i, node) in skel.nodes.iter().enumerate() {
                let (Some(parent), Some((name, pos))) = (node.parent, joints.get(i)) else {
                    continue;
                };
                let Some((_, ppos)) = joints.get(parent) else {
                    continue;
                };
                if skel.nodes.get(parent).is_some_and(|n| n.parent.is_none()) {
                    continue;
                }
                let selected = *name == p.bone;
                painter.line_segment(
                    [to(*ppos), to(*pos)],
                    Stroke::new(
                        if selected { 3.0 } else { 2.0 },
                        if selected {
                            color::accent()
                        } else {
                            color::text()
                        },
                    ),
                );
                painter.circle_filled(to(*pos), 2.5, color::accent());
            }
        }
    }

    fn pantin_key_editor(&mut self, ui: &mut Ui) {
        let mut action: Option<(&str, Value)> = None;
        let p = &mut self.ui_state.pantin;
        let bones: Vec<String> = p
            .skeleton
            .as_ref()
            .map(|(_, s)| s.nodes.iter().map(|n| n.name.clone()).collect())
            .unwrap_or_default();
        ui.horizontal(|ui| {
            ui.label("Os");
            let before = p.bone.clone();
            egui::ComboBox::from_id_salt("pantin-bone")
                .selected_text(&p.bone)
                .show_ui(ui, |ui| {
                    for b in &bones {
                        ui.selectable_value(&mut p.bone, b.clone(), b);
                    }
                });
            if before != p.bone {
                p.load_key_values();
            }
            ui.label("Couche");
            ui.add(egui::TextEdit::singleline(&mut p.layer).desired_width(80.0));
        });
        ui.horizontal(|ui| {
            ui.label("Rotation °");
            for v in &mut p.rotation {
                ui.add(egui::DragValue::new(v).speed(0.5).range(-360.0..=360.0));
            }
            ui.checkbox(&mut p.model_space, "axes du modèle");
        });
        ui.horizontal(|ui| {
            ui.checkbox(&mut p.with_translation, "Translation m");
            for v in &mut p.translation {
                ui.add(egui::DragValue::new(v).speed(0.01));
            }
        });
        ui.horizontal(|ui| {
            ui.label("Courbe");
            egui::ComboBox::from_id_salt("pantin-curve")
                .selected_text(CURVES[p.curve])
                .show_ui(ui, |ui| {
                    for (i, c) in CURVES.iter().enumerate() {
                        ui.selectable_value(&mut p.curve, i, *c);
                    }
                });
            if theme::accent_button(ui, "Poser la clé").clicked() {
                let mut args = json!({"path": p.path, "bone": p.bone, "t": p.time,
                    "rotation": p.rotation, "model_space": p.model_space,
                    "curve": CURVES[p.curve], "layer": p.layer});
                if p.with_translation {
                    args["translation"] = json!(p.translation);
                }
                action = Some(("pantin_set_key", args));
            }
            if ui.button("Supprimer la clé").clicked() {
                action = Some((
                    "pantin_remove_key",
                    json!({"path": p.path, "bone": p.bone, "t": p.time, "layer": p.layer}),
                ));
            }
        });
        if let Some((tool, args)) = action {
            self.pantin_tool(tool, args);
        }
    }

    fn pantin_ik_editor(&mut self, ui: &mut Ui) {
        let mut action: Option<(&str, Value)> = None;
        let p = &mut self.ui_state.pantin;
        ui.label(RichText::new("IK / FK (extrémité = os choisi, ex. main.D)").strong());
        ui.horizontal(|ui| {
            ui.label("Cible");
            for v in &mut p.ik_target {
                ui.add(egui::DragValue::new(v).speed(0.01));
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::Slider::new(&mut p.ik_weight, 0.0..=1.0).text("FK → IK"));
            if ui.button("Cible = position actuelle").clicked() {
                if let (Some(clip), Some((_, skel))) = (&p.clip, &p.skeleton)
                    && let Ok(joints) = clip.joint_positions(skel, p.time)
                    && let Some((_, pos)) = joints.iter().find(|(n, _)| *n == p.bone)
                {
                    p.ik_target = pos.to_array().map(|v| (v * 1000.0).round() / 1000.0);
                }
                action = Some(("pantin_inspect", json!({"path": p.path, "t": p.time})));
            }
            if ui.button("Clé IK").clicked() {
                action = Some((
                    "pantin_set_ik",
                    json!({"path": p.path, "end": p.bone, "t": p.time, "target": p.ik_target,
                           "weight": p.ik_weight, "curve": CURVES[p.curve], "layer": p.layer}),
                ));
            }
        });
        if let Some((tool, args)) = action {
            self.pantin_tool(tool, args);
        }
    }

    fn pantin_layers(&mut self, ui: &mut Ui) {
        let mut action: Option<(&str, Value)> = None;
        let p = &mut self.ui_state.pantin;
        if let Some(clip) = &p.clip {
            ui.horizontal_wrapped(|ui| {
                for layer in &clip.layers {
                    let text = format!(
                        "{} ({}, {:.0} %{})",
                        layer.name,
                        if layer.mode == se_anim::LayerMode::Additive {
                            "additive"
                        } else {
                            "override"
                        },
                        layer.weight * 100.0,
                        if layer.muted { ", coupée" } else { "" }
                    );
                    if ui.selectable_label(p.layer == layer.name, text).clicked() {
                        p.layer.clone_from(&layer.name);
                        p.layer_additive = layer.mode == se_anim::LayerMode::Additive;
                        p.layer_weight = layer.weight;
                        p.layer_mask = layer.mask.join(", ");
                        p.layer_muted = layer.muted;
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            ui.checkbox(&mut p.layer_additive, "additive");
            ui.add(egui::Slider::new(&mut p.layer_weight, 0.0..=1.0).text("poids"));
            ui.label("Masque");
            ui.add(egui::TextEdit::singleline(&mut p.layer_mask).desired_width(120.0));
            ui.checkbox(&mut p.layer_muted, "coupée");
            if ui.button("Appliquer à la couche").clicked() {
                let mask: Vec<&str> = p
                    .layer_mask
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect();
                action = Some((
                    "pantin_layer",
                    json!({"path": p.path, "name": p.layer,
                           "mode": if p.layer_additive { "additive" } else { "override" },
                           "weight": p.layer_weight, "mask": mask, "muted": p.layer_muted}),
                ));
            }
            if ui.button("Supprimer la couche").clicked() {
                action = Some((
                    "pantin_layer",
                    json!({"path": p.path, "name": p.layer, "remove": true}),
                ));
            }
        });
        if let Some((tool, args)) = action {
            self.pantin_tool(tool, args);
        }
    }

    fn pantin_tools(&mut self, ui: &mut Ui) {
        let mut action: Option<(&str, Value)> = None;
        let selected = self.state.selected.map(|id| id.0);
        let p = &mut self.ui_state.pantin;
        ui.horizontal(|ui| {
            if ui.button("Miroir").clicked() {
                action = Some(("pantin_mirror", json!({"path": p.path})));
            }
            ui.separator();
            ui.add(egui::TextEdit::singleline(&mut p.pose_name).desired_width(90.0));
            if ui.button("Enregistrer la pose").clicked() {
                action = Some((
                    "pantin_pose",
                    json!({"path": p.path, "action": "save", "name": p.pose_name, "t": p.time}),
                ));
            }
            if ui.button("Appliquer la pose").clicked() {
                action = Some((
                    "pantin_pose",
                    json!({"path": p.path, "action": "apply", "name": p.pose_name,
                           "t": p.time, "layer": p.layer}),
                ));
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut p.retarget_model).desired_width(170.0));
            if ui.button("Retarget en un clic").clicked() {
                let out = format!("anim/{}_{}.seclip", stem(&p.path), stem(&p.retarget_model));
                action = Some((
                    "pantin_retarget",
                    json!({"path": p.path, "model": p.retarget_model, "out": out, "confirm": true}),
                ));
            }
            ui.separator();
            let label = match selected {
                Some(id) => format!("entité {id}"),
                None => "aucune entité sélectionnée".to_owned(),
            };
            ui.label(RichText::new(label).color(color::muted()));
            if ui.button("Jouer en jeu").clicked() {
                match selected {
                    Some(id) => action = Some(("pantin_play", json!({"id": id, "path": p.path}))),
                    None => p.message = "sélectionnez d'abord une entité riggée".to_owned(),
                }
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut p.cine_path).desired_width(150.0));
            ui.label("sur");
            ui.add(
                egui::TextEdit::singleline(&mut p.cine_target)
                    .hint_text("nom ou ID")
                    .desired_width(80.0),
            );
            ui.add(
                egui::DragValue::new(&mut p.cine_start)
                    .range(0.0..=3600.0)
                    .suffix(" s"),
            );
            if ui.button("Placer dans la cinématique").clicked() {
                let target = p
                    .cine_target
                    .parse::<u64>()
                    .map_or_else(|_| json!(p.cine_target), |id| json!(id));
                action = Some((
                    "pantin_to_cine",
                    json!({"cine": p.cine_path, "path": p.path, "target": target, "start": p.cine_start}),
                ));
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut p.export_path).desired_width(200.0));
            if ui.button("Exporter en .glb").clicked() {
                action = Some((
                    "pantin_export",
                    json!({"path": p.path, "out": p.export_path, "clip_name": stem(&p.path), "confirm": true}),
                ));
            }
        });
        if let Some((tool, args)) = action {
            self.pantin_tool(tool, args);
        }
    }
}

impl PantinPanel {
    /// Reprend les valeurs de la clé de l'os choisi à l'instant courant (pour la modifier).
    fn load_key_values(&mut self) {
        let Some(clip) = &self.clip else {
            return;
        };
        for layer in &clip.layers {
            if let Some(key) = layer
                .tracks
                .iter()
                .filter(|t| t.bone == self.bone)
                .flat_map(|t| &t.keys)
                .find(|k| (k.t - self.time).abs() < 1e-3)
            {
                self.layer.clone_from(&layer.name);
                self.rotation = key.rotation;
                self.model_space = false;
                if let Some(t) = key.translation {
                    self.translation = t;
                    self.with_translation = true;
                }
                return;
            }
            if let Some(key) = layer
                .ik
                .iter()
                .filter(|t| t.end == self.bone)
                .flat_map(|t| &t.keys)
                .find(|k| (k.t - self.time).abs() < 1e-3)
            {
                self.layer.clone_from(&layer.name);
                self.ik_target = key.target;
                self.ik_weight = key.weight;
                return;
            }
        }
    }
}

//! Phase 44 : panneau « Réflexion IA » — le déroulé d'un script dessiné en schéma, avec
//! l'explication en français de chaque étape, le lien vers le journal IA, et l'étape en
//! cours allumée pendant le jeu.

use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use egui::{Align2, Color32, CornerRadius, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_script::{ScriptFlow, ScriptHost, StepKind, auto_flow, flow_path_for};

use super::Viewer;
use crate::theme::{self, color};

/// État du panneau.
#[derive(Default)]
pub struct ReflectionPanel {
    /// Script affiché (relatif au dossier des scripts).
    pub script: Option<String>,
    scripts: Vec<String>,
    listed: Option<Instant>,
    cached: Option<Cached>,
    /// Allumer l'étape en cours pendant le jeu.
    pub follow: bool,
}

/// Nombre de ticks pendant lesquels une étape exécutée reste allumée en s'estompant
/// (1,5 s à 20 Hz : un tick seul dure 50 ms, trop court pour être vu à l'œil).
const GLOW_TICKS: u64 = 30;

struct Cached {
    script: String,
    stamps: (Option<SystemTime>, Option<SystemTime>),
    flow: Result<ScriptFlow, String>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn list_scripts(root: &Path) -> Vec<String> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else if path.extension().is_some_and(|e| e == "luau")
                && let Ok(rel) = path.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out);
    out.sort();
    out
}

/// Déroulé de `script` : son `.seflow`, ou deviné depuis le code.
pub fn load_flow(root: &Path, script: &str) -> Result<ScriptFlow, String> {
    let source = std::fs::read_to_string(root.join(script))
        .map_err(|e| format!("script « {script} » illisible : {e}"))?;
    let flow_file = flow_path_for(script);
    match std::fs::read_to_string(root.join(&flow_file)) {
        Ok(text) => ScriptFlow::from_json(&text, &flow_file),
        Err(_) => Ok(auto_flow(script, &source)),
    }
}

const BOX_WIDTH: f32 = 380.0;
const GAP: f32 = 34.0;

impl Viewer<'_> {
    fn scripts_root(&self) -> PathBuf {
        self.state.assets_root.join("scripts")
    }

    pub(super) fn reflection_ui(&mut self, ui: &mut Ui) {
        let root = self.scripts_root();
        let panel = &mut self.ui_state.reflection;
        if panel.listed.is_none_or(|t| t.elapsed().as_secs_f32() > 1.0) {
            panel.scripts = list_scripts(&root);
            panel.listed = Some(Instant::now());
        }
        if panel.script.is_none() {
            panel.script = panel.scripts.first().cloned();
        }
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("reflection-script")
                .selected_text(
                    panel
                        .script
                        .clone()
                        .unwrap_or_else(|| "aucun script".into()),
                )
                .width(220.0)
                .show_ui(ui, |ui| {
                    for s in &panel.scripts {
                        ui.selectable_value(&mut panel.script, Some(s.clone()), s);
                    }
                });
            ui.toggle_value(&mut panel.follow, "Suivre l'exécution");
        });
        let Some(script) = panel.script.clone() else {
            ui.label(RichText::new("Aucun script dans le projet.").color(color::MUTED));
            return;
        };
        // Relecture quand le script ou son explication changent.
        let stamps = (
            modified(&root.join(&script)),
            modified(&root.join(flow_path_for(&script))),
        );
        let stale = panel
            .cached
            .as_ref()
            .is_none_or(|c| c.script != script || c.stamps != stamps);
        if stale {
            panel.cached = Some(Cached {
                script: script.clone(),
                stamps,
                flow: load_flow(&root, &script),
            });
        }
        let follow = panel.follow;
        let lines: Vec<(u32, u64)> = match self.state.engine.world.get_non_send_mut::<ScriptHost>()
        {
            Some(mut host) => {
                if host.tracing() != follow {
                    host.set_tracing(follow);
                }
                host.recent_lines(&script, GLOW_TICKS)
            }
            None => Vec::new(),
        };
        let Some(cached) = self.ui_state.reflection.cached.as_ref() else {
            return;
        };
        let flow = match &cached.flow {
            Ok(f) => f.clone(),
            Err(e) => {
                ui.label(RichText::new(e).color(color::ERROR));
                return;
            }
        };
        // Intensité de 1 (exécutée au dernier tick) à 0 (plus vue depuis GLOW_TICKS).
        let mut active: Vec<(String, f32)> = Vec::new();
        for (line, age) in &lines {
            let glow = 1.0 - *age as f32 / GLOW_TICKS as f32;
            for id in flow.active_steps(&[*line]) {
                match active.iter_mut().find(|(a, _)| a == id) {
                    Some((_, g)) => *g = g.max(glow),
                    None => active.push((id.to_owned(), glow)),
                }
            }
        }
        if !active.is_empty() {
            ui.ctx().request_repaint();
        }
        self.flow_header(ui, &flow);
        ui.add_space(8.0);
        egui::ScrollArea::both()
            .auto_shrink(false)
            .show(ui, |ui| draw_flow(ui, &flow, &active));
    }

    fn flow_header(&self, ui: &mut Ui, flow: &ScriptFlow) {
        ui.label(
            RichText::new(if flow.summary.is_empty() {
                "(pas de résumé)"
            } else {
                &flow.summary
            })
            .size(16.0)
            .color(color::TEXT),
        );
        let author = if flow.auto {
            "Déroulé deviné depuis le code : l'IA n'a pas encore expliqué ce script (outil explain_script).".to_owned()
        } else {
            let mut t = format!("Expliqué par l'IA « {} »", flow.author.client);
            if let Some(seq) = flow.author.script_entry {
                t.push_str(&format!(" · script écrit à l'appel n° {seq} du journal IA"));
            }
            if let Some(seq) = flow.author.flow_entry {
                t.push_str(&format!(" · explication : appel n° {seq}"));
            }
            t
        };
        ui.label(RichText::new(author).small().color(color::MUTED));
    }
}

/// Dessine le schéma : une boîte par étape, de haut en bas, flèches vers les suivantes.
fn draw_flow(ui: &mut Ui, flow: &ScriptFlow, active: &[(String, f32)]) {
    let font_title = FontId::proportional(15.0);
    let font_detail = FontId::proportional(13.0);
    let painter_width = BOX_WIDTH - 24.0;
    // Le titre laisse la place au numéro de lignes en haut à droite.
    let title_width = painter_width - 64.0;
    // Mise en page : hauteur de chaque boîte selon son texte.
    let galleys: Vec<_> = flow
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            // Pas de symboles Unicode : la police de l'éditeur ne les a pas.
            let prefix = match s.kind {
                StepKind::Decision => "Choix : ",
                StepKind::Start => "Début : ",
                StepKind::End => "Fin : ",
                StepKind::Action => "",
            };
            let title = ui.painter().layout(
                format!("{}. {prefix}{}", i + 1, s.title),
                font_title.clone(),
                color::TEXT,
                title_width,
            );
            let detail = ui.painter().layout(
                s.detail.clone(),
                font_detail.clone(),
                color::MUTED,
                painter_width,
            );
            (title, detail)
        })
        .collect();
    let heights: Vec<f32> = galleys
        .iter()
        .map(|(t, d)| 20.0 + t.size().y + 6.0 + d.size().y)
        .collect();
    let total = heights.iter().sum::<f32>() + GAP * heights.len() as f32 + 20.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(BOX_WIDTH + 260.0, total), Sense::hover());
    let painter = ui.painter_at(rect);
    let left = rect.left() + 20.0;
    let mut boxes: Vec<Rect> = Vec::new();
    let mut y = rect.top() + 10.0;
    for h in &heights {
        boxes.push(Rect::from_min_size(
            Pos2::new(left, y),
            Vec2::new(BOX_WIDTH, *h),
        ));
        y += h + GAP;
    }
    // Flèches d'abord (sous les boîtes).
    let mut side = 0.0;
    for i in 0..flow.steps.len() {
        if flow.auto {
            break;
        }
        let succ = flow.successors(i);
        for (k, j) in succ.iter().enumerate() {
            let label = flow.steps[i].labels.get(k).cloned().unwrap_or_default();
            let (from, to) = (boxes[i], boxes[*j]);
            let stroke = Stroke::new(1.6, color::BORDER.gamma_multiply(1.6));
            if *j == i + 1 {
                let a = Pos2::new(from.center().x, from.bottom());
                let b = Pos2::new(to.center().x, to.top());
                painter.line_segment([a, b], stroke);
                arrow_head(&painter, b, Vec2::new(0.0, 1.0), stroke.color);
                if !label.is_empty() {
                    painter.text(
                        Pos2::new(a.x + 8.0, (a.y + b.y) * 0.5),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(12.0),
                        color::ACCENT,
                    );
                }
            } else {
                // Détour par la droite (retour en arrière ou saut).
                side += 18.0;
                let x = from.right() + 70.0 + side;
                // Chaque branche part d'une hauteur différente pour ne pas se superposer.
                let share = (k + 1) as f32 / (succ.len() + 1) as f32;
                let a = Pos2::new(from.right(), from.top() + from.height() * share);
                let b = Pos2::new(to.right(), to.center().y);
                painter.line_segment([a, Pos2::new(x, a.y)], stroke);
                painter.line_segment([Pos2::new(x, a.y), Pos2::new(x, b.y)], stroke);
                painter.line_segment([Pos2::new(x, b.y), b], stroke);
                arrow_head(&painter, b, Vec2::new(-1.0, 0.0), stroke.color);
                if !label.is_empty() {
                    painter.text(
                        // Étiquette à l'arrivée : chaque branche a sa propre ligne.
                        Pos2::new(to.right() + 6.0, b.y - 3.0),
                        Align2::LEFT_BOTTOM,
                        label,
                        FontId::proportional(12.0),
                        color::ACCENT,
                    );
                }
            }
        }
    }
    for (i, step) in flow.steps.iter().enumerate() {
        let b = boxes[i];
        let glow = active
            .iter()
            .find(|(id, _)| *id == step.id)
            .map_or(0.0, |(_, g)| *g);
        let is_active = glow > 0.0;
        let (fill, border) = match (is_active, step.kind) {
            (true, _) => (
                color::ACCENT.gamma_multiply(0.08 + 0.25 * glow),
                color::ACCENT.gamma_multiply(0.4 + 0.6 * glow),
            ),
            (false, StepKind::Decision) => (color::PANEL_HEADER, color::WARN.gamma_multiply(0.8)),
            (false, StepKind::Start | StepKind::End) => {
                (color::PANEL_HEADER, color::ACCENT.gamma_multiply(0.6))
            }
            (false, StepKind::Action) => (color::PANEL_HEADER, color::BORDER),
        };
        let radius = if matches!(step.kind, StepKind::Start | StepKind::End) {
            CornerRadius::same(18)
        } else {
            CornerRadius::same(theme::CONTROL_RADIUS)
        };
        painter.rect(
            b,
            radius,
            fill,
            Stroke::new(if is_active { 2.5 } else { 1.2 }, border),
            egui::StrokeKind::Inside,
        );
        let (title, detail) = &galleys[i];
        let tpos = Pos2::new(b.left() + 12.0, b.top() + 10.0);
        painter.galley(tpos, title.clone(), color::TEXT);
        painter.galley(
            Pos2::new(tpos.x, tpos.y + title.size().y + 6.0),
            detail.clone(),
            color::MUTED,
        );
        if let Some([a, z]) = step.lines {
            painter.text(
                Pos2::new(b.right() - 8.0, b.top() + 8.0),
                Align2::RIGHT_TOP,
                if a == z {
                    format!("l. {a}")
                } else {
                    format!("l. {a}–{z}")
                },
                FontId::monospace(10.0),
                color::MUTED,
            );
        }
        if is_active {
            // Flèche « en cours d'exécution » dessinée (pas de glyphe ▶ dans la police).
            arrow_head(
                &painter,
                Pos2::new(b.left() - 4.0, b.center().y),
                Vec2::new(1.0, 0.0),
                color::ACCENT,
            );
        }
    }
}

fn arrow_head(painter: &egui::Painter, tip: Pos2, dir: Vec2, color: Color32) {
    let back = tip - dir * 8.0;
    let n = Vec2::new(-dir.y, dir.x) * 5.0;
    painter.add(egui::Shape::convex_polygon(
        vec![tip, back + n, back - n],
        color,
        Stroke::NONE,
    ));
}

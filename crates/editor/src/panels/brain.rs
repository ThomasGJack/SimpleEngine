//! Panneau « Instinct » (mini IA) (phase 67) : cerveaux du projet, sens et actions, entraînement en
//! arrière-plan (Entraîner / Arrêter / Geler), courbe d'apprentissage, comparaison
//! avant / après et vue fantôme d'un essai sur une carte jamais vue.
//!
//! Chaque bouton appelle l'outil MCP correspondant (`brain_train`, `brain_stop`,
//! `brain_freeze`, `brain_compare`, `brain_eval`) : l'IA et l'éditeur font la même chose.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Color32, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_brain::{Arena, BrainSpec, BrainTrainer, EVAL_SEED_OFFSET, WalkMap, load_brain};
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

/// Essai rejoué dans la vue fantôme.
struct Ghost {
    map: WalkMap,
    goals: Vec<[f32; 2]>,
    players: Vec<[f32; 2]>,
    path: Vec<[f32; 2]>,
    success: bool,
    trained: bool,
}

/// État du panneau.
#[derive(Default)]
pub struct BrainPanel {
    brains: Vec<String>,
    refreshed: Option<Instant>,
    selected: Option<String>,
    spec: Option<BrainSpec>,
    message: String,
    status: Value,
    compare: Option<Value>,
    ghost: Option<Ghost>,
    ghost_map: u64,
    /// Phase 69 : dernier banc d'essai ou retour au cerveau gelé.
    live: Option<Value>,
}

fn list_brains(root: &Path) -> Vec<String> {
    fn walk(dir: &Path, root: &Path, out: &mut Vec<String>, depth: u32) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() && depth < 6 {
                walk(&p, root, out, depth + 1);
            } else if p.extension().is_some_and(|x| x == "sebrain")
                && let Ok(rel) = p.strip_prefix(root)
            {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    let mut out = Vec::new();
    walk(root, root, &mut out, 0);
    out.sort();
    out
}

pub(super) fn json_of(content: &[se_mcp::ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            se_mcp::ToolContent::Text(t) => serde_json::from_str(t).ok(),
            se_mcp::ToolContent::Json(v) => Some(v.clone()),
            se_mcp::ToolContent::Png(_) => None,
        })
        .unwrap_or(Value::Null)
}

/// Courbe : taux de réussite (accent) et récompense normalisée (gris).
fn curve(ui: &mut Ui, points: &[Value]) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 120.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 6.0, color::app_bg());
    if points.len() < 2 {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "la courbe apparaît pendant l'entraînement",
            egui::FontId::proportional(12.0),
            color::muted(),
        );
        return;
    }
    let get = |p: &Value, k: &str| p[k].as_f64().unwrap_or(0.0) as f32;
    let last_gen = get(&points[points.len() - 1], "generation").max(1.0);
    let (lo, hi) = points.iter().fold((f32::MAX, f32::MIN), |(lo, hi), p| {
        let r = get(p, "eval_reward");
        (lo.min(r), hi.max(r))
    });
    let span = (hi - lo).max(1e-3);
    let to_screen = |g: f32, v: f32| {
        Pos2::new(
            rect.left() + 6.0 + (rect.width() - 12.0) * g / last_gen,
            rect.bottom() - 6.0 - (rect.height() - 12.0) * v,
        )
    };
    let reward: Vec<Pos2> = points
        .iter()
        .map(|p| to_screen(get(p, "generation"), (get(p, "eval_reward") - lo) / span))
        .collect();
    let success: Vec<Pos2> = points
        .iter()
        .map(|p| to_screen(get(p, "generation"), get(p, "success_rate")))
        .collect();
    painter.add(egui::Shape::line(reward, Stroke::new(1.5, color::muted())));
    painter.add(egui::Shape::line(
        success,
        Stroke::new(2.0, color::accent()),
    ));
}

fn ghost_view(ui: &mut Ui, g: &Ghost) {
    let side = ui.available_width().min(320.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    let painter = ui.painter_at(rect);
    let m = &g.map;
    let world = Vec2::new(m.width as f32 * m.cell, m.depth as f32 * m.cell);
    let scale = side / world.x.max(world.y).max(1e-3);
    let to_screen = |p: [f32; 2]| {
        Pos2::new(
            rect.left() + (p[0] - m.origin[0]) * scale,
            rect.top() + (p[1] - m.origin[1]) * scale,
        )
    };
    painter.rect_filled(rect, 4.0, Color32::from_rgb(52, 56, 50));
    let cs = m.cell * scale;
    for z in 0..m.depth {
        for x in 0..m.width {
            if !m.walkable[z * m.width + x] {
                let p = to_screen([
                    m.origin[0] + x as f32 * m.cell,
                    m.origin[1] + z as f32 * m.cell,
                ]);
                painter.rect_filled(
                    Rect::from_min_size(p, Vec2::splat(cs.max(1.0))),
                    0.0,
                    Color32::from_rgb(28, 30, 33),
                );
            }
        }
    }
    let line: Vec<Pos2> = g.path.iter().map(|p| to_screen(*p)).collect();
    let tint = if g.trained {
        color::accent()
    } else {
        color::muted()
    };
    painter.add(egui::Shape::line(line, Stroke::new(2.0, tint)));
    for (i, goal) in g.goals.iter().enumerate() {
        painter.circle_filled(to_screen(*goal), 6.0, color::ok());
        painter.text(
            to_screen(*goal) + Vec2::new(8.0, -8.0),
            egui::Align2::LEFT_BOTTOM,
            format!("but {}", i + 1),
            egui::FontId::proportional(11.0),
            color::ok(),
        );
    }
    for p in &g.players {
        painter.circle_stroke(to_screen(*p), 4.0, Stroke::new(1.5, color::warn()));
    }
    if let Some(start) = g.path.first() {
        painter.circle_filled(to_screen(*start), 4.0, tint);
    }
    ui.label(
        RichText::new(if g.success {
            "essai réussi"
        } else {
            "essai raté"
        })
        .color(if g.success {
            color::ok()
        } else {
            color::error()
        }),
    );
}

impl Viewer<'_> {
    fn brain_tool(&mut self, tool: &str, args: Value, quiet: bool) -> Option<Value> {
        let r = if quiet {
            self.state.run_tool_quiet(tool, args)
        } else {
            self.state.run_tool(tool, args)
        };
        match r {
            Ok(c) => Some(json_of(&c)),
            Err(e) => {
                self.ui_state.brain.message = e;
                None
            }
        }
    }

    fn brain_ghost(&mut self, rel: &str, map: u64) {
        let root = self.state.assets_root.clone();
        let loaded = match load_brain(&root, rel) {
            Ok(l) => l,
            Err(e) => {
                self.ui_state.brain.message = e.to_string();
                return;
            }
        };
        // Le résultat de l'entraînement s'il est fini, sinon le cerveau du fichier.
        let trained = self
            .state
            .engine
            .world
            .get_resource_mut::<BrainTrainer>()
            .and_then(|mut t| {
                let job = t.jobs.get_mut(rel)?;
                if job.is_finished() {
                    job.result().ok()
                } else {
                    None
                }
            });
        let is_trained = trained.is_some();
        let net = trained.unwrap_or(loaded.net);
        let seed = EVAL_SEED_OFFSET + map;
        let result = Arena::new(&loaded.spec, &root, seed).and_then(|mut arena| {
            let ep = arena.run_episode(&net, seed, true, None)?;
            let map = arena.walk_map().ok_or("terrain sans navmesh")?;
            Ok(Ghost {
                map,
                goals: arena.goals().iter().map(|g| [g.x, g.z]).collect(),
                players: arena.players_start(),
                path: ep.path,
                success: ep.success,
                trained: is_trained,
            })
        });
        match result {
            Ok(g) => self.ui_state.brain.ghost = Some(g),
            Err(e) => self.ui_state.brain.message = e,
        }
    }

    pub(super) fn brain_ui(&mut self, ui: &mut Ui) {
        let root = self.state.assets_root.clone();
        if self
            .ui_state
            .brain
            .refreshed
            .is_none_or(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.ui_state.brain.brains = list_brains(&root);
            self.ui_state.brain.refreshed = Some(Instant::now());
            if let Some(rel) = self.ui_state.brain.selected.clone() {
                self.ui_state.brain.status = self
                    .brain_tool("brain_train_status", json!({}), true)
                    .unwrap_or(Value::Null);
                self.ui_state.brain.message.clear();
                self.ui_state.brain.spec = load_brain(&root, &rel).ok().map(|l| l.spec);
            }
        }
        if self.ui_state.brain.brains.is_empty() {
            ui.label(
                RichText::new("Aucun cerveau (.sebrain) dans le projet : demandez-en un à l'IA (brain_create).")
                    .color(color::muted()),
            );
            return;
        }
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            for b in &self.ui_state.brain.brains {
                let on = self.ui_state.brain.selected.as_deref() == Some(b.as_str());
                if ui.selectable_label(on, b).clicked() {
                    pick = Some(b.clone());
                }
            }
        });
        if let Some(b) = pick {
            self.ui_state.brain.spec = load_brain(&root, &b).ok().map(|l| l.spec);
            self.ui_state.brain.selected = Some(b);
            self.ui_state.brain.compare = None;
            self.ui_state.brain.ghost = None;
            self.ui_state.brain.refreshed = None;
        }
        let Some(rel) = self.ui_state.brain.selected.clone() else {
            return;
        };
        ui.separator();
        if let Some(spec) = &self.ui_state.brain.spec {
            ui.label(RichText::new(format!(
                "{} : {} entrées, {} sorties, couches {:?}, {:?}",
                spec.name,
                spec.inputs(),
                spec.outputs(),
                spec.hidden,
                spec.precision
            )));
            let senses: Vec<&str> = spec.senses.iter().map(se_brain::Sense::kind).collect();
            let actions: Vec<&str> = spec
                .actions
                .iter()
                .map(se_brain::Action::output_name)
                .collect();
            ui.label(RichText::new(format!("Sens : {}", senses.join(", "))).color(color::muted()));
            ui.label(
                RichText::new(format!("Actions : {}", actions.join(", "))).color(color::muted()),
            );
            if spec.training.is_none() {
                ui.label(
                    RichText::new("Pas encore de terrain d'entraînement : demandez à l'IA de le régler (brain_set_reward).")
                        .color(color::warn()),
                );
            }
        }
        let job = self.ui_state.brain.status["jobs"]
            .as_array()
            .and_then(|j| j.iter().find(|x| x["path"] == rel.as_str()))
            .cloned();
        let running = job
            .as_ref()
            .is_some_and(|j| j["progress"]["state"] == "running");
        ui.horizontal(|ui| {
            if ui.button("Entraîner").clicked() {
                self.brain_tool("brain_train", json!({ "path": rel }), false);
                self.ui_state.brain.refreshed = None;
            }
            if ui.button("Arrêter l'entraînement").clicked() {
                self.brain_tool("brain_stop", json!({ "path": rel }), false);
            }
            if ui.button("Geler").clicked() {
                self.brain_tool(
                    "brain_freeze",
                    json!({ "path": rel, "confirm": true }),
                    false,
                );
                self.ui_state.brain.refreshed = None;
            }
            if ui.button("Comparer avant / après").clicked() {
                self.ui_state.brain.compare =
                    self.brain_tool("brain_compare", json!({ "a": rel, "maps": 50 }), false);
            }
            if ui.button("Voir un essai").clicked() {
                self.ui_state.brain.ghost_map += 1;
                let map = self.ui_state.brain.ghost_map;
                self.brain_ghost(&rel, map);
            }
        });
        // Phase 69 : banc d'essai de la machine et retour au cerveau gelé.
        ui.horizontal(|ui| {
            if ui.button("Banc d'essai").clicked() {
                self.ui_state.brain.live =
                    self.brain_tool("brain_bench", json!({ "brain": rel }), false);
            }
            if ui.button("Revenir au cerveau gelé").clicked() {
                self.ui_state.brain.live =
                    self.brain_tool("brain_learning_reset", json!({}), false);
            }
        });
        if let Some(j) = &job {
            let p = &j["progress"];
            ui.label(format!(
                "{} — génération {} / {}, meilleure réussite {:.0} %, ×{:.0} plus vite que le jeu",
                p["state"].as_str().unwrap_or("?"),
                p["generation"],
                p["generations"],
                p["best_success"].as_f64().unwrap_or(0.0) * 100.0,
                p["speedup"].as_f64().unwrap_or(0.0)
            ));
            if let Some(m) = p["message"].as_str().filter(|m| !m.is_empty()) {
                ui.label(RichText::new(m).color(color::error()));
            }
            curve(ui, p["curve"].as_array().map_or(&[], Vec::as_slice));
        }
        if running {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        }
        if let Some(l) = &self.ui_state.brain.live {
            if let Some(advice) = l["advice"].as_array() {
                for a in advice.iter().filter_map(Value::as_str) {
                    ui.label(a);
                }
            } else if let Some(n) = l["npcs_reset"].as_u64() {
                ui.label(format!("{n} PNJ revenus au cerveau gelé"));
            }
        }
        if let Some(c) = &self.ui_state.brain.compare {
            ui.label(format!(
                "Avant {:.0} % — après {:.0} % sur {} cartes jamais vues (gagnant : {})",
                c["a"]["report"]["success_rate"].as_f64().unwrap_or(0.0) * 100.0,
                c["b"]["report"]["success_rate"].as_f64().unwrap_or(0.0) * 100.0,
                c["maps"],
                c["winner"].as_str().unwrap_or("?")
            ));
        }
        if let Some(g) = &self.ui_state.brain.ghost {
            ghost_view(ui, g);
        }
        if !self.ui_state.brain.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.brain.message).color(color::warn()));
        }
    }
}

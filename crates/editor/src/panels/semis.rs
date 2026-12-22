//! Panneau « Semis » (phase 82) : éditeur visuel des graphes de génération procédurale.
//!
//! Le graphe de la zone (`semis/<zone>.seproc`) s'affiche en nœuds reliés dans l'ordre
//! d'exécution ; on déplace les nœuds à la souris, on choisit l'opération, on modifie les
//! réglages (JSON, les mêmes que les outils MCP `proc_*`), on ajoute ou supprime des nœuds,
//! ou on part d'une phrase. « Exécuter » passe par l'outil MCP `proc_graph_run` : même
//! logique, même journal IA, un seul undo. L'aperçu de dessus renvoyé par l'outil s'affiche
//! sous le graphe.

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_mcp::ToolContent;
use se_proc::{GRAPH_EXTENSION, GRAPH_VERSION, ProcGraph, ProcNode, ProcOp};
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

const OPS: [ProcOp; 8] = [
    ProcOp::Terrain,
    ProcOp::Forest,
    ProcOp::Maze,
    ProcOp::Dungeon,
    ProcOp::Caves,
    ProcOp::RiversRoads,
    ProcOp::Village,
    ProcOp::Level2d,
];

fn op_label(op: ProcOp) -> &'static str {
    match op {
        ProcOp::Terrain => "Terrain",
        ProcOp::Forest => "Forêt",
        ProcOp::Maze => "Labyrinthe",
        ProcOp::Dungeon => "Donjon",
        ProcOp::Caves => "Grottes",
        ProcOp::RiversRoads => "Rivières et routes",
        ProcOp::Village => "Village",
        ProcOp::Level2d => "Niveau 2D",
    }
}

fn op_color(op: ProcOp) -> Color32 {
    match op {
        ProcOp::Terrain => Color32::from_rgb(120, 150, 90),
        ProcOp::Forest => Color32::from_rgb(60, 120, 60),
        ProcOp::Maze => Color32::from_rgb(90, 140, 70),
        ProcOp::Dungeon => Color32::from_rgb(120, 80, 150),
        ProcOp::Caves => Color32::from_rgb(130, 95, 60),
        ProcOp::RiversRoads => Color32::from_rgb(70, 120, 170),
        ProcOp::Village => Color32::from_rgb(170, 100, 70),
        ProcOp::Level2d => Color32::from_rgb(150, 140, 60),
    }
}

/// État du panneau.
pub struct SemisPanel {
    zone: String,
    text: String,
    seed: u64,
    graph: Option<ProcGraph>,
    selected: Option<usize>,
    params: String,
    message: String,
    preview: Option<egui::TextureHandle>,
    new_op: ProcOp,
}

impl Default for SemisPanel {
    fn default() -> Self {
        Self {
            zone: "semis".to_owned(),
            text: "Île avec forêt, un labyrinthe et un donjon sous la montagne".to_owned(),
            seed: 1,
            graph: None,
            selected: None,
            params: String::new(),
            message: String::new(),
            preview: None,
            new_op: ProcOp::Maze,
        }
    }
}

fn png_texture(ctx: &egui::Context, png: &[u8]) -> Option<egui::TextureHandle> {
    let img = se_render::ImageData::from_png_bytes(png, "aperçu Semis").ok()?;
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [img.width() as usize, img.height() as usize],
        img.rgba(),
    );
    Some(ctx.load_texture("semis-preview", image, egui::TextureOptions::LINEAR))
}

impl SemisPanel {
    fn select(&mut self, i: Option<usize>) {
        self.selected = i;
        self.params = i
            .and_then(|i| self.graph.as_ref()?.nodes.get(i))
            .map(|n| serde_json::to_string_pretty(&n.params).unwrap_or_default())
            .unwrap_or_default();
    }

    /// Recopie les réglages en cours d'édition dans le nœud sélectionné.
    fn commit_params(&mut self) -> Result<(), String> {
        let (Some(i), Some(g)) = (self.selected, self.graph.as_mut()) else {
            return Ok(());
        };
        let v: Value = if self.params.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&self.params)
                .map_err(|e| format!("réglages JSON invalides : {e}"))?
        };
        if let Some(n) = g.nodes.get_mut(i) {
            n.params = v;
        }
        Ok(())
    }
}

impl Viewer<'_> {
    fn semis_load(&mut self) {
        let p = &mut self.ui_state.semis;
        let rel = format!("semis/{}.{GRAPH_EXTENSION}", p.zone);
        let path = self.state.assets_root.join(&rel);
        match std::fs::read_to_string(&path) {
            Ok(text) => match ProcGraph::from_json(&text) {
                Ok(g) => {
                    p.seed = g.seed;
                    p.graph = Some(g);
                    p.select(None);
                    p.message = format!("« {rel} » chargé");
                }
                Err(e) => p.message = e.to_string(),
            },
            Err(_) => {
                p.message = format!(
                    "« {rel} » n'existe pas encore : partez d'une phrase ou ajoutez des nœuds"
                );
            }
        }
    }

    fn semis_run(&mut self, ctx: &egui::Context, args: Value) {
        match self.state.run_tool("proc_graph_run", args) {
            Ok(content) => {
                let p = &mut self.ui_state.semis;
                for c in content {
                    match c {
                        ToolContent::Png(png) => {
                            p.preview = png_texture(ctx, &png);
                        }
                        ToolContent::Text(t) => {
                            if let Ok(v) = serde_json::from_str::<Value>(&t) {
                                if let Ok(g) =
                                    serde_json::from_value::<ProcGraph>(v["graph"].clone())
                                {
                                    p.graph = Some(g);
                                }
                            } else {
                                p.message = t;
                            }
                        }
                        _ => {}
                    }
                }
                let keep = p.selected;
                p.select(keep);
            }
            Err(e) => self.ui_state.semis.message = e,
        }
    }

    pub(super) fn semis_ui(&mut self, ui: &mut Ui) {
        egui::ScrollArea::vertical()
            .id_salt("semis-scroll")
            .show(ui, |ui| self.semis_body(ui));
    }

    #[allow(clippy::too_many_lines)]
    fn semis_body(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("Semis : génération procédurale par graphes (terrain, forêt, labyrinthe, donjon, grottes, rivières, village, niveaux 2D).")
                .color(color::muted()),
        );
        let mut load = false;
        let mut from_text = false;
        let mut run = false;
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.semis;
            ui.label("Zone");
            ui.add(egui::TextEdit::singleline(&mut p.zone).desired_width(110.0));
            ui.label("Graine");
            ui.add(egui::DragValue::new(&mut p.seed));
            load = ui.button("Charger").clicked();
        });
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.semis;
            ui.add(
                egui::TextEdit::singleline(&mut p.text).desired_width(ui.available_width() - 150.0),
            );
            from_text = ui.button("Depuis le texte").clicked();
        });
        if load {
            self.semis_load();
        }
        if from_text {
            let p = &self.ui_state.semis;
            let args = json!({ "zone": p.zone, "text": p.text, "seed": p.seed, "confirm": true });
            self.semis_run(&ui.ctx().clone(), args);
        }

        // Graphe : nœuds déplaçables, reliés dans l'ordre d'exécution.
        let height = 190.0;
        let (rect, _) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, color::app_bg());
        let p = &mut self.ui_state.semis;
        let mut clicked = None;
        if let Some(g) = p.graph.as_mut() {
            let order = g.order().unwrap_or_default();
            let node_size = Vec2::new(150.0, 46.0);
            // Les positions enregistrées sont ramenées à la largeur du panneau.
            let max_x = g
                .nodes
                .iter()
                .enumerate()
                .map(|(k, n)| n.editor_pos.map_or(k as f32 * 190.0, |e| e[0]))
                .fold(0.0, f32::max);
            let fit = ((rect.width() - node_size.x - 24.0) / max_x.max(1.0)).min(1.0);
            let pos_of = |n: &ProcNode, k: usize| -> Pos2 {
                let e = n.editor_pos.unwrap_or([k as f32 * 190.0, 70.0]);
                rect.min + Vec2::new(12.0 + e[0] * fit, e[1].clamp(0.0, height - node_size.y))
            };
            for w in order.windows(2) {
                let (a, b) = (&g.nodes[w[0]], &g.nodes[w[1]]);
                let pa = pos_of(a, w[0]) + Vec2::new(node_size.x, node_size.y * 0.5);
                let pb = pos_of(b, w[1]) + Vec2::new(0.0, node_size.y * 0.5);
                painter.line_segment(
                    [pa, pb],
                    Stroke::new(2.0, color::accent().gamma_multiply(0.7)),
                );
                painter.circle_filled(pb, 4.0, color::accent());
            }
            for i in 0..g.nodes.len() {
                let at = pos_of(&g.nodes[i], i);
                let r = Rect::from_min_size(at, node_size);
                let resp = ui.interact(
                    r,
                    ui.scope_id().with(("semis-node", i)),
                    Sense::click_and_drag(),
                );
                if resp.dragged() {
                    let d = resp.drag_delta() / Vec2::new(fit.max(0.1), 1.0);
                    let e = g.nodes[i].editor_pos.unwrap_or([i as f32 * 190.0, 70.0]);
                    g.nodes[i].editor_pos =
                        Some([e[0] + d.x, (e[1] + d.y).clamp(0.0, height - node_size.y)]);
                }
                if resp.clicked() {
                    clicked = Some(i);
                }
                let n = &g.nodes[i];
                let selected = p.selected == Some(i);
                painter.rect_filled(r, 6.0, op_color(n.op).gamma_multiply(0.85));
                painter.rect_stroke(
                    r,
                    6.0,
                    Stroke::new(
                        if selected { 2.5 } else { 1.0 },
                        if selected {
                            color::accent()
                        } else {
                            color::border()
                        },
                    ),
                    egui::StrokeKind::Inside,
                );
                painter.text(
                    r.min + Vec2::new(8.0, 6.0),
                    Align2::LEFT_TOP,
                    op_label(n.op),
                    FontId::proportional(13.0),
                    Color32::WHITE,
                );
                painter.text(
                    r.min + Vec2::new(8.0, 25.0),
                    Align2::LEFT_TOP,
                    &n.id,
                    FontId::monospace(11.0),
                    Color32::from_gray(225),
                );
            }
        } else {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Aucun graphe : « Charger » ou « Depuis le texte »",
                FontId::proportional(13.0),
                color::muted(),
            );
        }
        if clicked.is_some() {
            if let Err(e) = p.commit_params() {
                p.message = e;
            }
            p.select(clicked);
        }

        // Nœud sélectionné et actions.
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("semis-new-op")
                .selected_text(op_label(p.new_op))
                .show_ui(ui, |ui| {
                    for op in OPS {
                        ui.selectable_value(&mut p.new_op, op, op_label(op));
                    }
                });
            if ui.button("Ajouter un nœud").clicked() {
                let g = p.graph.get_or_insert_with(|| ProcGraph {
                    version: GRAPH_VERSION,
                    name: p.zone.clone(),
                    seed: p.seed,
                    base_terrain: None,
                    nodes: Vec::new(),
                });
                let base = op_label(p.new_op).to_lowercase().replace(' ', "_");
                let mut id = base.clone();
                let mut k = 2;
                while g.nodes.iter().any(|n| n.id == id) {
                    id = format!("{base}{k}");
                    k += 1;
                }
                let x = g.nodes.len() as f32 * 190.0;
                g.nodes.push(ProcNode {
                    id,
                    op: p.new_op,
                    inputs: Vec::new(),
                    params: json!({}),
                    seed: None,
                    editor_pos: Some([x, 70.0]),
                });
                let last = g.nodes.len() - 1;
                p.select(Some(last));
            }
            if let Some(i) = p.selected
                && ui.button("Supprimer le nœud").clicked()
                && let Some(g) = p.graph.as_mut()
            {
                g.nodes.remove(i);
                p.select(None);
            }
            run = ui
                .add_enabled(
                    p.graph.is_some(),
                    egui::Button::new(RichText::new("Exécuter").color(color::accent())),
                )
                .clicked();
        });
        if let (Some(i), Some(g)) = (p.selected, p.graph.as_mut())
            && let Some(n) = g.nodes.get_mut(i)
        {
            ui.horizontal(|ui| {
                ui.label("Nœud");
                ui.add(egui::TextEdit::singleline(&mut n.id).desired_width(120.0));
                egui::ComboBox::from_id_salt("semis-op")
                    .selected_text(op_label(n.op))
                    .show_ui(ui, |ui| {
                        for op in OPS {
                            ui.selectable_value(&mut n.op, op, op_label(op));
                        }
                    });
                ui.label(RichText::new(format!("outil {}", n.op.tool())).color(color::muted()));
            });
            ui.label(
                RichText::new("Réglages (JSON, mêmes champs que l'outil MCP) :")
                    .color(color::muted()),
            );
            ui.add(
                egui::TextEdit::multiline(&mut p.params)
                    .code_editor()
                    .desired_rows(4)
                    .desired_width(f32::INFINITY),
            );
        }
        if run {
            match p.commit_params() {
                Ok(()) => {
                    if let Some(mut g) = p.graph.clone() {
                        g.seed = p.seed;
                        let args = json!({ "zone": p.zone, "graph": g, "confirm": true });
                        self.semis_run(&ui.ctx().clone(), args);
                    }
                }
                Err(e) => p.message = e,
            }
        }
        let p = &self.ui_state.semis;
        if !p.message.is_empty() {
            ui.label(RichText::new(&p.message).color(color::muted()));
        }
        if let Some(tex) = &p.preview {
            let side = ui.available_width().min(420.0);
            ui.image((tex.id(), Vec2::splat(side)));
        }
    }
}

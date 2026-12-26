//! Panneau « Patine » (phase 172) : créer une matière d'une phrase, la régler avec des curseurs,
//! puis, pour qui veut aller plus loin, modifier son graphe de nœuds.
//!
//! Chaque changement passe par un outil MCP `patine_*` : même logique, même journal, un seul
//! undo. Pendant qu'un curseur bouge, l'aperçu est calculé en petit, sans rien écrire.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use egui::{Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use se_mcp::ToolContent;
use se_patine::document::{Document, find};
use se_patine::graph::{Graph, Kind, Port};
use se_patine::library::library;
use se_patine::model::Param;
use se_patine::values::{Gradient, color as read_color};
use se_patine::{files, preview};
use serde_json::{Value, json};

use crate::theme::color;

use super::Viewer;

/// Taille d'un nœud dessiné.
const NODE_WIDTH: f32 = 170.0;
const HEADER: f32 = 24.0;
const ROW: f32 = 18.0;
/// Côté des images de l'aperçu calculé pendant qu'un curseur bouge.
const DRAFT: u32 = 256;
/// Au-delà, l'aperçu attend que le curseur soit relâché.
const DRAFT_BUDGET: Duration = Duration::from_millis(120);

/// Un nœud prêt à dessiner.
struct Card {
    path: String,
    title: String,
    at: Vec2,
    inputs: Vec<Port>,
    outputs: Vec<Port>,
    params: Vec<(Param, Value)>,
    graph: bool,
    note: bool,
    known: bool,
}

impl Card {
    fn size(&self) -> Vec2 {
        let rows = self.inputs.len().max(self.outputs.len()).max(1);
        Vec2::new(NODE_WIDTH, HEADER + 8.0 + ROW * rows as f32)
    }

    fn port(&self, index: usize, output: bool) -> Vec2 {
        let x = if output { NODE_WIDTH } else { 0.0 };
        self.at + Vec2::new(x, HEADER + 4.0 + ROW * (index as f32 + 0.5))
    }
}

/// Matière ouverte.
struct Open {
    file: String,
    modified: Option<SystemTime>,
    document: Document,
    /// Sous-graphe affiché (`""` : la racine).
    inside: String,
    cards: Vec<Card>,
    wires: Vec<((usize, usize), (usize, usize))>,
}

/// État du panneau.
pub struct PatinePanel {
    text: String,
    message: String,
    open: Option<Open>,
    files: Vec<String>,
    looked: Option<Instant>,
    picture: Option<egui::TextureHandle>,
    node_picture: Option<(String, egui::TextureHandle)>,
    draft_time: Duration,
    selected: Option<String>,
    pan: Vec2,
    zoom: f32,
    centered: bool,
    wire: Option<(String, usize)>,
    search: String,
    import: String,
}

impl Default for PatinePanel {
    fn default() -> Self {
        Self {
            text: "un mur de briques mouillé".to_owned(),
            message: String::new(),
            open: None,
            files: Vec::new(),
            looked: None,
            picture: None,
            node_picture: None,
            draft_time: Duration::ZERO,
            selected: None,
            pan: Vec2::ZERO,
            zoom: 0.7,
            centered: false,
            wire: None,
            search: String::new(),
            import: String::new(),
        }
    }
}

fn texture(ctx: &egui::Context, name: &str, size: [u32; 2], rgba: &[u8]) -> egui::TextureHandle {
    let image =
        egui::ColorImage::from_rgba_unmultiplied([size[0] as usize, size[1] as usize], rgba);
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Couleur d'un lien, d'après ce qu'il transporte.
fn wire_color(kind: &str) -> Color32 {
    match kind {
        "f" => Color32::from_gray(190),
        "rgb" => Color32::from_rgb(110, 160, 235),
        "rgba" => Color32::from_rgb(90, 200, 150),
        _ => Color32::from_rgb(200, 130, 220),
    }
}

fn node_path(inside: &str, name: &str) -> String {
    if inside.is_empty() {
        name.to_owned()
    } else {
        format!("{inside}/{name}")
    }
}

impl Open {
    fn read(assets: &Path, file: &str, inside: &str) -> Result<Self, String> {
        let path = assets.join(file);
        let document = files::read(&path).map_err(|e| e.to_string())?;
        let mut out = Self {
            file: file.to_owned(),
            modified: modified(&path),
            document,
            inside: String::new(),
            cards: Vec::new(),
            wires: Vec::new(),
        };
        // Le sous-graphe a pu disparaître : revenir à la racine.
        if out.enter(inside).is_err() {
            out.enter("")?;
        }
        Ok(out)
    }

    /// Prépare le dessin du niveau `inside`.
    #[allow(clippy::cast_possible_truncation)]
    fn enter(&mut self, inside: &str) -> Result<(), String> {
        let graph = Graph::load(&self.document.graph).map_err(|e| e.to_string())?;
        let at = if inside.is_empty() {
            0
        } else {
            find(&graph, inside).map_err(|e| e.to_string())?
        };
        let links = graph
            .links(at)
            .ok_or_else(|| format!("« {inside} » n'est pas un sous-graphe"))?;
        let places = self.document.positions(inside);
        let mut index = BTreeMap::new();
        let mut cards = Vec::new();
        for id in &links.order {
            let node = &graph.nodes[*id];
            index.insert(node.name.clone(), cards.len());
            let place = places.get(&node.name).copied().unwrap_or_default();
            let params = (graph.params(*id).into_iter())
                .map(|p| {
                    let value = graph.value(*id, &p.name);
                    (p, value)
                })
                .collect();
            cards.push(Card {
                path: node_path(inside, &node.name),
                title: if node.label.is_empty() {
                    node.name.clone()
                } else {
                    node.label.clone()
                },
                at: Vec2::new(place[0] as f32, place[1] as f32),
                inputs: graph.inputs(*id),
                outputs: graph.outputs(*id),
                params,
                graph: matches!(node.kind, Kind::Graph(_)),
                note: matches!(node.kind, Kind::Comment),
                known: !matches!(node.kind, Kind::Unsupported(_)),
            });
        }
        self.wires = (links.sources.iter())
            .filter_map(|((to, b), (from, a))| {
                Some(((*index.get(from)?, *a), (*index.get(to)?, *b)))
            })
            .collect();
        self.cards = cards;
        inside.clone_into(&mut self.inside);
        Ok(())
    }

    fn card(&self, path: &str) -> Option<&Card> {
        self.cards.iter().find(|c| c.path == path)
    }
}

/// Ce que le dessin du graphe demande.
enum Ask {
    Edit(Value),
    Select(Option<String>),
    Enter(String),
}

/// Réglage d'un nœud ; `Some` quand sa valeur est choisie.
fn param_ui(ui: &mut Ui, param: &Param, value: &Value) -> Option<Value> {
    let label = if param.label.is_empty() {
        &param.name
    } else {
        &param.label
    };
    let id = ui.scope_id().with(("patine-param", &param.name));
    ui.horizontal(|ui| {
        ui.label(label).on_hover_text(&param.shortdesc);
        match param.kind.as_str() {
            "float" => {
                // Une expression GLSL reste un texte.
                let Some(start) = value.as_f64() else {
                    return text_param(ui, id, value);
                };
                let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(start);
                let slider = match (param.min, param.max) {
                    (Some(min), Some(max)) if max > min => ui.add(
                        egui::Slider::new(&mut v, min..=max)
                            .step_by(param.step.unwrap_or(0.0))
                            .clamping(egui::SliderClamping::Never),
                    ),
                    _ => ui.add(egui::DragValue::new(&mut v).speed(0.01)),
                };
                finished(ui, id, &slider, v).map(|v| json!(v))
            }
            "size" => {
                let now = value.as_f64().unwrap_or(9.0) as i32;
                let (first, last) = (param.first.unwrap_or(4.0), param.last.unwrap_or(12.0));
                let mut chosen = now;
                egui::ComboBox::from_id_salt(id)
                    .selected_text(format!("{} px", 1_u32 << now.clamp(0, 16)))
                    .show_ui(ui, |ui| {
                        for v in first as i32..=last as i32 {
                            let text = format!("{} px", 1_u32 << v.clamp(0, 16));
                            ui.selectable_value(&mut chosen, v, text);
                        }
                    });
                (chosen != now).then(|| json!(chosen))
            }
            "enum" => {
                let now = value.as_f64().unwrap_or(0.0).max(0.0) as usize;
                let mut chosen = now;
                egui::ComboBox::from_id_salt(id)
                    .selected_text(param.values.get(now).map_or("?", |c| c.name.as_str()))
                    .show_ui(ui, |ui| {
                        for (i, choice) in param.values.iter().enumerate() {
                            ui.selectable_value(&mut chosen, i, &choice.name);
                        }
                    });
                (chosen != now).then(|| json!(chosen))
            }
            "boolean" => {
                let mut on = value.as_bool().unwrap_or(false);
                ui.checkbox(&mut on, "").changed().then(|| json!(on))
            }
            "color" => {
                let start = read_color(value).unwrap_or([1.0; 4]);
                let mut c = ui.data(|d| d.get_temp::<[f32; 4]>(id)).unwrap_or(start);
                let button = ui.color_edit_button_rgba_unmultiplied(&mut c);
                finished(ui, id, &button, c)
                    .map(|c| json!({ "r": c[0], "g": c[1], "b": c[2], "a": c[3] }))
            }
            "gradient" => gradient_ui(ui, id, value),
            _ => text_param(ui, id, value),
        }
    })
    .inner
}

/// Garde la valeur pendant le geste ; la rend quand il est fini.
fn finished<T: Copy + Send + Sync + 'static>(
    ui: &Ui,
    id: egui::Id,
    response: &egui::Response,
    value: T,
) -> Option<T> {
    if response.changed() {
        ui.data_mut(|d| d.insert_temp(id, value));
    }
    let busy = response.dragged() || response.has_focus() || egui::Popup::is_any_open(ui.ctx());
    if busy {
        return None;
    }
    let done = ui.data(|d| d.get_temp::<T>(id));
    if done.is_some() {
        ui.data_mut(|d| d.remove::<T>(id));
    }
    done
}

fn text_param(ui: &mut Ui, id: egui::Id, value: &Value) -> Option<Value> {
    let shown = value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned);
    if shown.len() > 400 {
        ui.label(RichText::new("réglable par MCP (patine_edit)").color(color::muted()));
        return None;
    }
    let mut text = (ui.data(|d| d.get_temp::<String>(id))).unwrap_or_else(|| shown.clone());
    let field = ui.add(egui::TextEdit::singleline(&mut text).desired_width(150.0));
    if field.changed() {
        ui.data_mut(|d| d.insert_temp(id, text.clone()));
    }
    if !field.lost_focus() {
        return None;
    }
    ui.data_mut(|d| d.remove::<String>(id));
    (text != shown).then(|| serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

/// Dégradé : une couleur et une position par étape.
fn gradient_ui(ui: &mut Ui, id: egui::Id, value: &Value) -> Option<Value> {
    let start = Gradient::read(value)?;
    let mut now = ui
        .data(|d| d.get_temp::<Vec<(f32, [f32; 4])>>(id))
        .unwrap_or_else(|| start.points.clone());
    let (mut changed, mut busy) = (false, false);
    ui.horizontal_wrapped(|ui| {
        for (at, c) in &mut now {
            let button = ui.color_edit_button_rgba_unmultiplied(c);
            let place = ui.add(egui::DragValue::new(at).range(0.0..=1.0).speed(0.005));
            changed |= button.changed() || place.changed();
            busy |= place.dragged() || place.has_focus();
        }
    });
    busy |= egui::Popup::is_any_open(ui.ctx());
    if changed {
        ui.data_mut(|d| d.insert_temp(id, now.clone()));
    }
    if busy {
        return None;
    }
    ui.data(|d| d.get_temp::<Vec<(f32, [f32; 4])>>(id))?;
    ui.data_mut(|d| d.remove::<Vec<(f32, [f32; 4])>>(id));
    now.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out = start;
    out.points = now;
    Some(out.write())
}

impl PatinePanel {
    /// Relit la matière si son fichier a changé (IA, undo, autre éditeur).
    fn follow(&mut self, assets: &Path) {
        if (self.looked).is_some_and(|t| t.elapsed() < Duration::from_millis(400)) {
            return;
        }
        self.looked = Some(Instant::now());
        self.files = files::list(assets);
        let Some(open) = &self.open else { return };
        let path = assets.join(&open.file);
        if !path.is_file() {
            self.open = None;
            self.picture = None;
        } else if modified(&path) != open.modified {
            let (file, inside) = (open.file.clone(), open.inside.clone());
            self.load(assets, &file, &inside);
        }
    }

    fn load(&mut self, assets: &Path, file: &str, inside: &str) {
        let new = self.open.as_ref().is_none_or(|o| o.file != file);
        match Open::read(assets, file, inside) {
            Ok(open) => {
                self.open = Some(open);
                self.picture = None;
                self.node_picture = None;
                if new {
                    self.selected = None;
                    self.centered = false;
                }
            }
            Err(e) => self.message = e,
        }
    }

    /// Aperçu éclairé en petit, avec les réglages simples `values`.
    fn draft(&mut self, ctx: &egui::Context, assets: &Path, values: &BTreeMap<String, f32>) {
        let Some(open) = &self.open else { return };
        let mut small = open.document.clone();
        small.resolution = small.resolution.min(DRAFT);
        let start = Instant::now();
        match files::bake(&small, values, assets) {
            Ok(baked) => {
                let image = preview::lit(&baked, DRAFT);
                self.picture = Some(texture(ctx, "patine-apercu", [DRAFT; 2], image.as_raw()));
                self.draft_time = start.elapsed();
            }
            Err(e) => {
                self.message = e.to_string();
                self.draft_time = Duration::MAX;
            }
        }
    }

    /// Dessine le graphe et rend ce que la souris demande.
    #[allow(clippy::too_many_lines)]
    fn graph_ui(&mut self, ui: &mut Ui, height: f32) -> Vec<Ask> {
        let mut asks = Vec::new();
        let (rect, ground) = ui.allocate_exact_size(
            Vec2::new(ui.available_width(), height),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6.0, color::app_bg());
        let Some(open) = &mut self.open else {
            return asks;
        };
        if !self.centered && !open.cards.is_empty() {
            // Tout le graphe à l'écran.
            let mut all = Rect::NOTHING;
            for card in &open.cards {
                all = all.union(Rect::from_min_size(card.at.to_pos2(), card.size()));
            }
            let fit = (rect.size() - Vec2::splat(30.0)) / all.size().max(Vec2::splat(1.0));
            self.zoom = fit.min_elem().clamp(0.15, 1.0);
            self.pan = rect.size() / 2.0 - all.center().to_vec2() * self.zoom;
            self.centered = true;
        }
        if ground.dragged() {
            self.pan += ground.drag_delta();
        }
        if ground.clicked() {
            asks.push(Ask::Select(None));
        }
        if let Some(mouse) = ui
            .input(|i| i.pointer.hover_pos())
            .filter(|p| rect.contains(*p))
        {
            let turn = ui.input(|i| i.smooth_scroll_delta.y + (i.zoom_delta() - 1.0) * 200.0);
            if ground.contains_pointer() && turn != 0.0 {
                let before = self.zoom;
                self.zoom = (self.zoom * (turn * 0.004).exp()).clamp(0.15, 2.0);
                let from = mouse - rect.min;
                self.pan = from - (from - self.pan) * (self.zoom / before);
            }
        }
        let (zoom, pan) = (self.zoom, self.pan);
        let place = |v: Vec2| -> Pos2 { rect.min + pan + v * zoom };
        let curve = |a: Pos2, b: Pos2, tint: Color32| {
            let bend = Vec2::new(((b.x - a.x).abs() * 0.5).max(20.0 * zoom), 0.0);
            painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
                [a, a + bend, b - bend, b],
                false,
                Color32::TRANSPARENT,
                Stroke::new((2.0 * zoom).max(1.0), tint),
            ));
        };
        for ((from, a), (to, b)) in &open.wires {
            let (from, to) = (&open.cards[*from], &open.cards[*to]);
            let kind = from.outputs.get(*a).map_or("", |p| p.kind.as_str());
            curve(
                place(from.port(*a, true)),
                place(to.port(*b, false)),
                wire_color(kind),
            );
        }
        let mouse = ui.input(|i| i.pointer.interact_pos());
        let released = ui.input(|i| i.pointer.any_released());
        let clip = ui.clip_rect();
        ui.set_clip_rect(rect.intersect(clip));
        for i in 0..open.cards.len() {
            let card = &open.cards[i];
            let r = Rect::from_min_size(place(card.at), card.size() * zoom);
            let id = ui.scope_id().with(("patine-node", &card.path));
            let body = ui.interact(r, id, Sense::click_and_drag());
            let selected = self.selected.as_deref() == Some(card.path.as_str());
            let fill = if card.note {
                Color32::from_rgba_unmultiplied(120, 110, 60, 60)
            } else {
                color::panel()
            };
            painter.rect_filled(r, 6.0 * zoom, fill);
            let head = Rect::from_min_size(r.min, Vec2::new(r.width(), HEADER * zoom));
            let tint = if !card.known {
                color::error().gamma_multiply(0.5)
            } else if card.graph {
                Color32::from_rgb(80, 95, 130)
            } else {
                color::border()
            };
            painter.rect_filled(head, 6.0 * zoom, tint);
            painter.rect_stroke(
                r,
                6.0 * zoom,
                if selected {
                    Stroke::new(2.0, color::accent())
                } else {
                    Stroke::new(1.0, color::border())
                },
                egui::StrokeKind::Inside,
            );
            let letters = 13.0 * zoom;
            if letters >= 5.0 {
                painter.with_clip_rect(head.intersect(rect)).text(
                    head.left_center() + Vec2::new(8.0 * zoom, 0.0),
                    Align2::LEFT_CENTER,
                    &card.title,
                    FontId::proportional(letters),
                    color::text(),
                );
            }
            for (output, list) in [(false, &card.inputs), (true, &card.outputs)] {
                for (k, port) in list.iter().enumerate() {
                    let at = place(card.port(k, output));
                    painter.circle_filled(at, (5.0 * zoom).max(2.5), wire_color(&port.kind));
                    if letters >= 7.0 && !port.shortdesc.is_empty() {
                        let (align, side) = if output {
                            (Align2::RIGHT_CENTER, -9.0)
                        } else {
                            (Align2::LEFT_CENTER, 9.0)
                        };
                        painter.with_clip_rect(r.intersect(rect)).text(
                            at + Vec2::new(side * zoom, 0.0),
                            align,
                            &port.shortdesc,
                            FontId::proportional(11.0 * zoom),
                            color::muted(),
                        );
                    }
                    let spot = Rect::from_center_size(at, Vec2::splat((16.0 * zoom).max(9.0)));
                    let grip = ui.interact(spot, id.with((output, k)), Sense::click_and_drag());
                    let grip = grip.on_hover_text(format!(
                        "{} {} ({})",
                        if output { "Sortie" } else { "Entrée" },
                        if port.name.is_empty() {
                            &port.shortdesc
                        } else {
                            &port.name
                        },
                        port.kind
                    ));
                    if output && grip.drag_started() {
                        self.wire = Some((card.path.clone(), k));
                    }
                    if !output && grip.secondary_clicked() {
                        asks.push(Ask::Edit(
                            json!({ "do": "disconnect", "node": card.path, "port": k }),
                        ));
                    }
                    if !output
                        && released
                        && mouse.is_some_and(|m| spot.expand(6.0).contains(m))
                        && let Some((from, port)) = self.wire.take()
                    {
                        asks.push(Ask::Edit(json!({ "do": "connect",
                            "from": from, "from_port": port, "to": card.path, "to_port": k })));
                    }
                }
            }
            if body.double_clicked() && card.graph {
                asks.push(Ask::Enter(card.path.clone()));
            } else if body.clicked() {
                asks.push(Ask::Select(Some(card.path.clone())));
            }
            if body.drag_stopped() {
                asks.push(Ask::Edit(json!({ "do": "move", "node": card.path,
                    "position": [card.at.x.round(), card.at.y.round()] })));
            }
            if body.dragged() {
                open.cards[i].at += body.drag_delta() / zoom;
            }
        }
        if let (Some((path, port)), Some(mouse)) = (&self.wire, mouse) {
            if let Some(card) = open.card(path) {
                curve(place(card.port(*port, true)), mouse, color::accent());
            }
            if released {
                self.wire = None;
            }
        }
        ui.set_clip_rect(clip);
        asks
    }
}

impl Viewer<'_> {
    /// Appelle un outil Patine et garde son aperçu ; `None` s'il a refusé.
    fn patine_call(&mut self, ctx: &egui::Context, tool: &str, args: Value) -> Option<Value> {
        let reply = self.state.run_tool(tool, args);
        let p = &mut self.ui_state.patine;
        p.message.clear();
        // Relire tout de suite ce que l'outil a écrit.
        p.looked = None;
        match reply {
            Ok(content) => {
                let mut out = Value::Null;
                let mut shown = None;
                for c in content {
                    match c {
                        ToolContent::Png(png) => {
                            shown =
                                se_render::ImageData::from_png_bytes(&png, "aperçu Patine").ok();
                        }
                        ToolContent::Text(t) => out = serde_json::from_str(&t).unwrap_or_default(),
                        ToolContent::Json(v) => out = v,
                    }
                }
                let assets = self.state.assets_root.clone();
                p.follow(&assets);
                if let Some(warning) = out.pointer("/warnings/0").and_then(Value::as_str) {
                    warning.clone_into(&mut p.message);
                }
                if let Some(image) = shown {
                    let size = [image.width(), image.height()];
                    p.picture = Some(texture(ctx, "patine-apercu", size, image.rgba()));
                }
                Some(out)
            }
            Err(e) => {
                p.message = e;
                // Rend au dessin la place écrite dans le fichier.
                if let Some(open) = &mut p.open {
                    open.modified = None;
                }
                None
            }
        }
    }

    fn patine_edit(&mut self, ctx: &egui::Context, action: &Value) {
        if let Some(file) = self.ui_state.patine.open.as_ref().map(|o| o.file.clone()) {
            let args = json!({ "file": file, "actions": [action] });
            self.patine_call(ctx, "patine_edit", args);
        }
    }

    pub(super) fn patine_ui(&mut self, ui: &mut Ui) {
        let assets = self.state.assets_root.clone();
        self.ui_state.patine.follow(&assets);
        egui::ScrollArea::vertical()
            .id_salt("patine-scroll")
            .show(ui, |ui| self.patine_body(ui));
    }

    #[allow(clippy::too_many_lines)]
    fn patine_body(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let selection: Vec<u64> = self.state.selection().iter().map(|id| id.0).collect();
        ui.label(
            RichText::new("Patine : décrivez une matière, posez-la sur vos objets, réglez-la.")
                .color(color::muted()),
        );
        let mut create = false;
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.patine;
            let width = (ui.available_width() - 150.0).max(80.0);
            let field = ui.add(egui::TextEdit::singleline(&mut p.text).desired_width(width));
            create = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            create |= ui
                .button("Créer la matière")
                .on_hover_text("Elle est aussi posée sur les objets 3D sélectionnés")
                .clicked();
        });
        if create {
            self.patine_create(&ctx, &selection);
        }

        // Matière ouverte et objets.
        let (mut load, mut wear, mut bare, mut export) = (None, false, false, false);
        ui.horizontal_wrapped(|ui| {
            let p = &self.ui_state.patine;
            let now = p.open.as_ref().map(|o| o.file.as_str());
            egui::ComboBox::from_id_salt("patine-file")
                .selected_text(now.unwrap_or("Ouvrir une matière du projet"))
                .width(220.0)
                .show_ui(ui, |ui| {
                    if p.files.is_empty() {
                        ui.label("aucune matière dans ce projet");
                    }
                    for file in &p.files {
                        if ui.selectable_label(now == Some(file), file).clicked() {
                            load = Some(file.clone());
                        }
                    }
                });
            let ready = p.open.is_some() && !selection.is_empty();
            wear = ui
                .add_enabled(ready, egui::Button::new("Poser sur la sélection"))
                .clicked();
            bare = ui
                .add_enabled(
                    !selection.is_empty(),
                    egui::Button::new("Retirer de la sélection"),
                )
                .clicked();
            export = ui
                .add_enabled(p.open.is_some(), egui::Button::new("Exporter en .ptex"))
                .clicked();
        });
        if let Some(file) = load {
            let assets = self.state.assets_root.clone();
            self.ui_state.patine.load(&assets, &file, "");
        }
        let file = self.ui_state.patine.open.as_ref().map(|o| o.file.clone());
        if wear && let Some(file) = &file {
            let args = json!({ "ids": selection, "file": file });
            self.patine_call(&ctx, "patine_apply", args);
        }
        if bare {
            let args = json!({ "ids": selection, "file": null });
            self.patine_call(&ctx, "patine_apply", args);
        }
        if export && let Some(file) = &file {
            let to = Path::new(file).with_extension("ptex");
            let to = to.to_string_lossy().replace('\\', "/");
            let args = json!({ "file": file, "to": to, "confirm": true });
            if self.patine_call(&ctx, "patine_export", args).is_some() {
                self.ui_state.patine.message = format!("exportée dans {to}");
            }
        }
        if !self.ui_state.patine.message.is_empty() {
            ui.label(RichText::new(&self.ui_state.patine.message).color(color::warn()));
        }
        if self.ui_state.patine.open.is_none() {
            return;
        }

        self.patine_controls(ui);
        ui.separator();
        self.patine_graph(ui);
    }

    fn patine_create(&mut self, ctx: &egui::Context, selection: &[u64]) {
        let text = self.ui_state.patine.text.clone();
        let solid: Vec<u64> = (selection.iter().copied())
            .filter(|id| {
                let found = se_command::entity_by_id(
                    &mut self.state.engine.world,
                    se_command::EntityId(*id),
                );
                found.is_ok_and(|e| self.state.engine.world.get::<se_ecs::Model3d>(e).is_some())
            })
            .collect();
        // Une matière du même nom, peut-être déjà réglée, n'est jamais remplacée.
        let known = self.ui_state.patine.files.clone();
        let mut args = json!({ "text": text, "ids": solid });
        let mut reply = self.patine_call(ctx, "patine_from_text", args.clone());
        if reply.is_none() && self.ui_state.patine.message.contains("existe déjà") {
            let free = (2..).map(|i| format!("matieres/matiere-{i}.sepatine"));
            let free = free.into_iter().find(|f| !known.contains(f));
            args["file"] = json!(free);
            reply = self.patine_call(ctx, "patine_from_text", args);
        }
        if let Some(file) = reply.as_ref().and_then(|r| r["file"].as_str()) {
            let picture = self.ui_state.patine.picture.take();
            let assets = self.state.assets_root.clone();
            self.ui_state.patine.load(&assets, file, "");
            self.ui_state.patine.picture = picture;
        }
    }

    /// Aperçu et réglages simples.
    #[allow(clippy::cast_possible_truncation)]
    fn patine_controls(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let assets = self.state.assets_root.clone();
        let p = &mut self.ui_state.patine;
        if p.picture.is_none() && p.draft_time != Duration::MAX {
            p.draft(&ctx, &assets, &BTreeMap::new());
        }
        let mut edit = None;
        let mut moving = None;
        ui.horizontal_top(|ui| {
            if let Some(picture) = &p.picture {
                let side = (ui.available_width() * 0.45).clamp(100.0, 260.0);
                ui.image((picture.id(), Vec2::splat(side)));
            }
            let Some(open) = &p.open else { return };
            ui.vertical(|ui| {
                for control in &open.document.controls {
                    let id = ui.scope_id().with(("patine-control", &control.name));
                    let mut v = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(control.value);
                    let slider = ui.add(
                        egui::Slider::new(&mut v, control.min..=control.max)
                            .text(if control.label.is_empty() {
                                &control.name
                            } else {
                                &control.label
                            })
                            .max_decimals(2),
                    );
                    if slider.changed() {
                        moving = Some((control.name.clone(), v));
                    }
                    if let Some(v) = finished(ui, id, &slider, v) {
                        edit = Some(json!({ "do": "value", "name": control.name, "value": v }));
                    }
                }
                let id = ui.scope_id().with("patine-meters");
                let start = open.document.meters;
                let mut meters = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(start);
                ui.horizontal(|ui| {
                    let field = ui.add(
                        egui::DragValue::new(&mut meters)
                            .speed(0.02)
                            .range(0.05..=100.0)
                            .suffix(" m"),
                    );
                    ui.label("taille réelle de l'image");
                    if let Some(meters) = finished(ui, id, &field, meters) {
                        edit = Some(json!({ "do": "settings", "meters": meters }));
                    }
                });
                let id = ui.scope_id().with("patine-depth");
                let start = open.document.depth * 100.0;
                let mut depth = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(start);
                let deepest = open.document.meters * se_patine::document::DEEPEST * 100.0;
                let slider = ui
                    .add(
                        egui::Slider::new(&mut depth, 0.0..=deepest)
                            .logarithmic(true)
                            .smallest_positive(0.01)
                            .suffix(" cm")
                            .max_decimals(2)
                            .text("Creux"),
                    )
                    .on_hover_text(
                        "Vrai relief entre le haut des pierres et le fond des joints, visible de près. 0 : aucun.",
                    );
                if let Some(depth) = finished(ui, id, &slider, depth) {
                    let depth = depth.min(deepest) / 100.0;
                    edit = Some(json!({ "do": "settings", "depth": depth }));
                }
                let mut size = open.document.resolution;
                egui::ComboBox::from_label("finesse")
                    .selected_text(format!("{size} px"))
                    .show_ui(ui, |ui| {
                        for s in [256, 512, 1024, 2048, 4096] {
                            ui.selectable_value(&mut size, s, format!("{s} px"));
                        }
                    });
                if size != open.document.resolution {
                    edit = Some(json!({ "do": "settings", "resolution": size }));
                }
            });
        });
        if let Some(action) = edit {
            self.patine_edit(&ctx, &action);
        } else if let Some((name, value)) = moving
            && p.draft_time < DRAFT_BUDGET
        {
            p.draft(&ctx, &assets, &BTreeMap::from([(name, value)]));
        }
    }

    /// Graphe, nœud sélectionné et ajout d'un nœud.
    #[allow(clippy::too_many_lines)]
    fn patine_graph(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let mut enter = None;
        let mut edits = Vec::new();
        ui.horizontal(|ui| {
            let Some(open) = &self.ui_state.patine.open else {
                return;
            };
            if open.inside.is_empty() {
                ui.label(RichText::new("Graphe").strong());
            } else {
                if ui.button("Remonter").clicked() {
                    enter = Some(open.inside.rsplit_once('/').map_or("", |p| p.0).to_owned());
                }
                ui.label(RichText::new(&open.inside).strong());
            }
            ui.label(
                RichText::new(
                    "glisser d'une sortie à une entrée : relier ; clic droit sur une entrée : débrancher ; molette : zoom",
                )
                .color(color::muted()),
            );
        });
        for ask in self.ui_state.patine.graph_ui(ui, 320.0) {
            let p = &mut self.ui_state.patine;
            match ask {
                Ask::Edit(action) => edits.push(action),
                Ask::Select(path) => {
                    p.selected = path;
                    p.node_picture = None;
                }
                Ask::Enter(path) => enter = Some(path),
            }
        }

        // Nœud sélectionné.
        let mut look = None;
        let p = &self.ui_state.patine;
        if let (Some(open), Some(path)) = (&p.open, &p.selected)
            && let Some(card) = open.card(path)
        {
            ui.horizontal(|ui| {
                ui.label(RichText::new(&card.title).strong());
                ui.label(RichText::new(path).color(color::muted()));
                if card.graph && ui.button("Entrer dans le sous-graphe").clicked() {
                    enter = Some(path.clone());
                }
                if !card.outputs.is_empty() && ui.button("Voir ce nœud").clicked() {
                    look = Some(path.clone());
                }
                if ui.button("Retirer ce nœud").clicked() {
                    edits.push(json!({ "do": "remove", "node": path }));
                }
            });
            ui.horizontal_top(|ui| {
                if let Some((node, picture)) = &p.node_picture
                    && node == path
                {
                    ui.image((picture.id(), Vec2::splat(140.0)));
                }
                ui.vertical(|ui| {
                    ui.push_id(path, |ui| {
                        for (param, value) in &card.params {
                            if let Some(value) = param_ui(ui, param, value) {
                                edits.push(json!({ "do": "set", "node": path,
                                    "params": { param.name.as_str(): value } }));
                            }
                        }
                    });
                });
            });
        }

        // Ajout d'un nœud.
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.patine;
            ui.label("Nouveau nœud");
            ui.add(
                egui::TextEdit::singleline(&mut p.search)
                    .hint_text("bruit, brique, mélanger…")
                    .desired_width(180.0),
            );
        });
        let p = &self.ui_state.patine;
        if !p.search.trim().is_empty() {
            for found in library().search(&p.search, 8) {
                ui.horizontal(|ui| {
                    if ui.button("Ajouter ce nœud").clicked() {
                        let middle = (Vec2::new(200.0, 150.0) - p.pan) / p.zoom;
                        let inside = p.open.as_ref().map_or("", |o| o.inside.as_str());
                        edits.push(json!({ "do": "add", "type": found.name, "inside": inside,
                            "position": [middle.x.round(), middle.y.round()] }));
                    }
                    ui.label(&found.label)
                        .on_hover_text(format!("{}\n{}", found.name, found.description));
                    ui.label(RichText::new(&found.place).color(color::muted()));
                });
            }
        }
        let mut import = false;
        ui.horizontal(|ui| {
            let p = &mut self.ui_state.patine;
            ui.add(
                egui::TextEdit::singleline(&mut p.import)
                    .hint_text("dossier/matiere.ptex (dans les assets)")
                    .desired_width(240.0),
            );
            import = ui.button("Importer un .ptex").clicked();
        });
        if import {
            let source = self.ui_state.patine.import.replace('\\', "/");
            let file = Path::new(&source).with_extension("sepatine");
            let file = file.to_string_lossy().replace('\\', "/");
            let args = json!({ "file": file, "source": source });
            if self.patine_call(&ctx, "patine_import", args).is_some() {
                let assets = self.state.assets_root.clone();
                self.ui_state.patine.load(&assets, &file, "");
            }
        }

        if let Some(inside) = enter {
            let p = &mut self.ui_state.patine;
            if let Some(open) = &mut p.open {
                match open.enter(&inside) {
                    Ok(()) => {
                        p.centered = false;
                        p.selected = None;
                    }
                    Err(e) => p.message = e,
                }
            }
        }
        if let Some(path) = look {
            let file = (self.ui_state.patine.open.as_ref()).map(|o| o.file.clone());
            let args = json!({ "file": file, "node": path, "size": 256 });
            let before = self.ui_state.patine.picture.take();
            self.patine_call(&ctx, "patine_preview", args);
            let p = &mut self.ui_state.patine;
            p.node_picture = p.picture.take().map(|picture| (path, picture));
            p.picture = before;
        }
        for action in edits {
            self.patine_edit(&ctx, &action);
        }
    }
}

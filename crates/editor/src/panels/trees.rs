//! Panneau « Arbres » (phase 178) : une phrase, quelques réglages, et l'arbre se dessine pendant
//! qu'on le règle. Poser, changer et exporter passent par `trees_grow`, `trees_change` et
//! `tree_export` : même logique et même annulation que par MCP.

use std::sync::mpsc::{Receiver, TryRecvError, channel};

use egui::{Color32, ComboBox, RichText, Slider, Ui, Vec2};
use se_command::EntityId;
use se_gameplay::GrownTree;
use se_mcp::ToolContent;
use se_tree::{Detail, Recipe, Season, Shape, TREES};
use serde_json::{Value, json};

use super::Viewer;
use crate::theme::{self, color};
use crate::thumbs;

/// Côté de l'aperçu (pixels).
const PREVIEW: usize = 384;

const SEASONS: [(Season, &str); 4] = [
    (Season::Spring, "Printemps"),
    (Season::Summer, "Été"),
    (Season::Autumn, "Automne"),
    (Season::Winter, "Hiver"),
];

const EXAMPLES: [&str; 6] = [
    "un vieux sapin enneigé",
    "un grand chêne en automne",
    "un jeune bouleau au printemps",
    "un pin penché par le vent",
    "un pommier mort",
    "un palmier",
];

/// État du panneau.
pub struct TreesPanel {
    text: String,
    recipe: Option<Recipe>,
    /// Arbre dessiné, et son image (absente si le dessin a échoué).
    drawn: Option<(Recipe, Option<egui::TextureHandle>)>,
    /// Arbre qui pousse sur un autre fil.
    growing: Option<(Recipe, Receiver<Option<egui::ColorImage>>)>,
    message: Result<String, String>,
}

impl Default for TreesPanel {
    fn default() -> Self {
        let text = EXAMPLES[0].to_owned();
        Self {
            recipe: Recipe::from_phrase(&text, None).ok(),
            text,
            drawn: None,
            growing: None,
            message: Ok(String::new()),
        }
    }
}

/// Réglages d'une recette, tels que `trees_grow` et `trees_change` les attendent.
fn arguments(recipe: &Recipe) -> Value {
    let mut args = json!({
        "phrase": recipe.species,
        "seed": recipe.seed,
        "age": recipe.age,
        "season": recipe.season,
        "health": recipe.health,
        "snow": recipe.snow,
        "wind": recipe.wind,
    });
    if let Some(height) = recipe.height {
        args["height"] = json!(height);
    }
    args
}

fn picture(recipe: Recipe) -> Option<egui::ColorImage> {
    let model = se_look::tree_model(&Shape::from(recipe), Detail::Step(1), "aperçu").ok()?;
    thumbs::draw_model(&model, PREVIEW)
}

impl TreesPanel {
    /// Lit la phrase ; les réglages reprennent ce qu'elle dit.
    fn read(&mut self) {
        match Recipe::from_phrase(&self.text, None) {
            Ok(recipe) => {
                self.recipe = Some(recipe);
                self.message = Ok(String::new());
            }
            Err(e) => self.message = Err(e.to_string()),
        }
    }

    /// Dessine l'arbre réglé sans arrêter l'éditeur : un seul pousse à la fois, le dernier réglage
    /// gagne.
    fn draw(&mut self, ctx: &egui::Context) {
        if let Some((recipe, image)) = &self.growing {
            match image.try_recv() {
                Err(TryRecvError::Empty) => return,
                done => {
                    let texture = done.ok().flatten().map(|image| {
                        ctx.load_texture("arbre-apercu", image, egui::TextureOptions::LINEAR)
                    });
                    self.drawn = Some((recipe.clone(), texture));
                    self.growing = None;
                }
            }
        }
        let Some(recipe) = &self.recipe else { return };
        if self.drawn.as_ref().is_some_and(|(r, _)| r == recipe) {
            return;
        }
        let (send, receive) = channel();
        let (wanted, ctx) = (recipe.clone(), ctx.clone());
        let thread = std::thread::Builder::new().name("arbre-apercu".to_owned());
        let started = thread.spawn(move || {
            // Le panneau a pu être fermé entre-temps.
            let _ = send.send(picture(wanted));
            ctx.request_repaint();
        });
        match started {
            Ok(_) => self.growing = Some((recipe.clone(), receive)),
            Err(e) => {
                self.drawn = Some((recipe.clone(), None));
                self.message = Err(format!("aperçu impossible : {e}"));
            }
        }
    }

    /// L'aperçu montre les réglages actuels.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.growing.is_none()
            && (self.drawn.as_ref())
                .is_some_and(|(r, t)| t.is_some() && Some(r) == self.recipe.as_ref())
    }

    /// Réglages actuels.
    #[must_use]
    pub fn recipe(&self) -> Option<&Recipe> {
        self.recipe.as_ref()
    }

    fn preview_ui(&self, ui: &mut Ui) {
        let side = ui.available_width().clamp(120.0, PREVIEW as f32);
        ui.vertical_centered(|ui| {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
            ui.painter()
                .rect_filled(rect, 6.0, Color32::from_rgb(176, 196, 214));
            if let Some((_, Some(texture))) = &self.drawn {
                let all = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
                ui.painter().image(texture.id(), rect, all, Color32::WHITE);
            }
            if self.growing.is_some() {
                let corner =
                    egui::Rect::from_min_size(rect.min + Vec2::splat(8.0), Vec2::splat(18.0));
                egui::Spinner::new().paint_at(ui, corner);
            }
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Image, true, "Aperçu de l'arbre")
            });
        });
    }
}

/// Espèce, âge, saison, santé, neige, vent et graine.
fn settings_ui(ui: &mut Ui, recipe: &mut Recipe) {
    let Ok(kind) = recipe.kind() else { return };
    egui::Grid::new("arbre-reglages")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Espèce");
            ComboBox::from_id_salt("arbre-espece")
                .selected_text(kind.label)
                .show_ui(ui, |ui| {
                    for other in TREES {
                        if ui
                            .selectable_label(other.name == kind.name, other.label)
                            .clicked()
                        {
                            // L'âge suit l'espèce, au même point de sa vie.
                            recipe.age = (recipe.age * other.ages[1] / kind.ages[1])
                                .clamp(1.0, other.oldest);
                            other.name.clone_into(&mut recipe.species);
                        }
                    }
                });
            ui.end_row();
            ui.label("Âge");
            ui.add(
                Slider::new(&mut recipe.age, 1.0..=kind.oldest)
                    .suffix(" ans")
                    .fixed_decimals(0)
                    .logarithmic(true),
            );
            ui.end_row();
            ui.label("Saison");
            ui.horizontal_wrapped(|ui| {
                for (season, label) in SEASONS {
                    ui.selectable_value(&mut recipe.season, season, label);
                }
            });
            ui.end_row();
            ui.label("Santé");
            ui.add(Slider::new(&mut recipe.health, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
            ui.label("Neige");
            ui.add(
                Slider::new(&mut recipe.snow, 0.0..=100.0)
                    .suffix(" cm")
                    .fixed_decimals(0),
            );
            ui.end_row();
            ui.label("Penché par le vent");
            ui.add(Slider::new(&mut recipe.wind, 0.0..=1.0).fixed_decimals(2));
            ui.end_row();
        });
    if let Ok((height, trunk)) = recipe.stature() {
        let size = kind.size_at(recipe.age);
        ui.label(format!(
            "{height:.1} m de haut, tronc de {:.0} cm",
            trunk * 100.0
        ))
        .on_hover_text(format!(
            "Mesuré dans la nature à cet âge : {:.0} à {:.0} m, {:.0} à {:.0} cm.\n{}",
            size.height[0], size.height[1], size.trunk[0], size.trunk[1], kind.source
        ));
    }
}

impl Viewer<'_> {
    pub(super) fn trees_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let picked = self.selected_tree();
        egui::ScrollArea::vertical()
            .id_salt("arbres-scroll")
            .show(ui, |ui| {
                let panel = &mut self.ui_state.trees;
                theme::section(ui, "Un arbre d'une phrase");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut panel.text)
                        .hint_text("un vieux sapin enneigé…")
                        .desired_width(f32::INFINITY),
                );
                if field.changed() {
                    panel.read();
                }
                ui.horizontal_wrapped(|ui| {
                    for example in EXAMPLES {
                        if ui.small_button(example).clicked() {
                            example.clone_into(&mut panel.text);
                            panel.read();
                        }
                    }
                });
                panel.draw(&ctx);
                panel.preview_ui(ui);
                if let Some(recipe) = &mut panel.recipe {
                    settings_ui(ui, recipe);
                }
                self.trees_actions(ui, picked);
                let message = &self.ui_state.trees.message;
                let (text, tint) = match message {
                    Ok(text) => (text, color::muted()),
                    Err(text) => (text, color::error()),
                };
                if !text.is_empty() {
                    ui.label(RichText::new(text).color(tint));
                }
            });
    }

    /// L'arbre sélectionné dans la scène, s'il y en a un seul.
    fn selected_tree(&mut self) -> Option<(EntityId, Recipe)> {
        let [id] = self.state.selection()[..] else {
            return None;
        };
        let entity = self.state.entity(id)?;
        let tree = self.state.engine.world.get::<GrownTree>(entity)?;
        Some((id, tree.recipe.clone()))
    }

    fn trees_actions(&mut self, ui: &mut Ui, picked: Option<(EntityId, Recipe)>) {
        let Some(recipe) = self.ui_state.trees.recipe.clone() else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Un autre")
                .on_hover_text("Même demande, autre arbre de la même famille")
                .clicked()
                && let Some(recipe) = &mut self.ui_state.trees.recipe
            {
                recipe.seed = recipe.seed.wrapping_add(1) % (1 << 32);
            }
            if theme::accent_button(ui, "Poser cet arbre").clicked() {
                let at = self.viewport.orbit.unwrap_or_default().target.as_vec3();
                let mut args = arguments(&recipe);
                args["x"] = json!(at.x);
                args["z"] = json!(at.z);
                if let Some(out) = self.trees_call("trees_grow", args, "Arbre posé.")
                    && let Some(id) = out["result"]["entity"].as_u64()
                {
                    self.state.select([EntityId(id)]);
                }
            }
            if let Some((id, old)) = picked {
                if ui
                    .button("Reprendre ses réglages")
                    .on_hover_text("Ceux de l'arbre sélectionné")
                    .clicked()
                {
                    let panel = &mut self.ui_state.trees;
                    panel.text.clone_from(&old.phrase);
                    panel.recipe = Some(old);
                }
                if ui
                    .button("Changer l'arbre sélectionné")
                    .on_hover_text("Il prend ces réglages, à la même place")
                    .clicked()
                {
                    let mut args = arguments(&recipe);
                    args["entity"] = json!(id.0);
                    self.trees_call("trees_change", args, "Arbre changé.");
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, ext, help) in [
                (
                    "Enregistrer la recette",
                    "setree",
                    "Un fichier .setree de quelques lignes, à poser ou à planter en forêt",
                ),
                (
                    "Exporter l'arbre en .glb",
                    "glb",
                    "Triangles et images, pour Blender ou un autre logiciel",
                ),
            ] {
                if ui.button(label).on_hover_text(help).clicked() {
                    let assets = &self.state.assets_root;
                    let name = |n: u32| match n {
                        1 => format!("arbres/{}.{ext}", recipe.species),
                        n => format!("arbres/{}_{n}.{ext}", recipe.species),
                    };
                    // Le premier nom libre : rien n'est écrasé.
                    let Some(out) = (1..10_000).map(name).find(|n| !assets.join(n).exists()) else {
                        continue;
                    };
                    let done = format!("« {out} » écrit dans les fichiers du projet.");
                    let args = json!({ "out": out, "recipe": recipe });
                    self.trees_call("tree_export", args, &done);
                }
            }
        });
    }

    fn trees_call(&mut self, tool: &str, args: Value, done: &str) -> Option<Value> {
        let reply = self.state.run_tool(tool, args);
        let panel = &mut self.ui_state.trees;
        match reply {
            Ok(content) => {
                panel.message = Ok(done.to_owned());
                content.into_iter().find_map(|c| match c {
                    ToolContent::Json(v) => Some(v),
                    ToolContent::Text(t) => serde_json::from_str(&t).ok(),
                    ToolContent::Png(_) => None,
                })
            }
            Err(e) => {
                panel.message = Err(e);
                None
            }
        }
    }
}

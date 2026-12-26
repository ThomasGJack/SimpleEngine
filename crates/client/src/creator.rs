//! Créateur de personnage en jeu (phase 32) : UI `se_ui` (taffy, jamais egui) à gauche,
//! aperçu 3D animé à droite. Le personnage vit dans l'ECS d'un [`Engine`] ; chaque choix est
//! une `Command` (annulable, journalisée), comme pour l'éditeur et l'IA (MCP).
//!
//! Pilotable sans fenêtre : [`CharacterCreator::apply`] reçoit les mêmes actions que le
//! clavier / la manette, [`CharacterCreator::render`] rend l'image hors écran.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glam::{Mat4, Vec2, Vec3};
use se_character::{Catalog, Character, LipSync, SLOTS};
use se_command::{Command, CommandHistory, CommandSource, EntityId, entity_by_id};
use se_core::Engine;
use se_render::{Camera2d, ImageData, Sprite, TextureId};
use se_ui::{
    ButtonStyle, Font, PanelStyle, TextStyle, TextureLoader, Ui, UiInput, UiRenderer, WidgetId,
};
use serde_json::{Value, json};

use crate::character_view::{CharacterRenderer, portrait_camera};

/// Action de l'utilisateur (clavier, manette, souris, test).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreatorAction {
    /// Ligne précédente.
    Up,
    /// Ligne suivante.
    Down,
    /// Valeur précédente.
    Left,
    /// Valeur suivante (ou activer).
    Right,
    /// Valider / activer.
    Accept,
    /// Quitter.
    Back,
    /// Annuler la dernière modification.
    Undo,
}

#[derive(Debug, Clone, PartialEq)]
enum Row {
    Part(&'static str),
    Color(&'static str),
    Morph(&'static str),
    Proportion(&'static str),
    Randomize,
    Speak,
    Save,
    Quit,
}

const COLORS: [&str; 4] = ["peau", "cheveux", "haut", "bas"];
const MORPHS: [&str; 4] = ["corpulence", "sourire", "nez", "machoire"];
const PROPORTIONS: [&str; 3] = ["taille", "largeur", "tete"];
const SKIN: [&str; 8] = [
    "#f6d7c3", "#eac2a5", "#d9a47f", "#c68863", "#a86b4a", "#8d5536", "#6b3e26", "#4a2a1a",
];
const PALETTE: [&str; 14] = [
    "#1c1410", "#6a4428", "#d8b26a", "#8c2f1e", "#9a9a9a", "#f2f2f2", "#c0392b", "#e67e22",
    "#f1c40f", "#27ae60", "#16a085", "#2980b9", "#8e44ad", "#2c3e50",
];

/// Fond de l'aperçu (linéaire) : gris bleuté.
const BACKGROUND: [f64; 4] = [0.05, 0.07, 0.1, 1.0];

/// Créateur de personnage.
pub struct CharacterCreator {
    /// Moteur : le personnage est l'entité [`Self::entity`].
    pub engine: Engine,
    /// Historique des commandes (Ctrl+Z).
    pub history: CommandHistory,
    entity: EntityId,
    catalog: Catalog,
    assets: PathBuf,
    ui: Ui,
    rows: Vec<(WidgetId, Row)>,
    focus_row: usize,
    status: String,
    seed: u64,
    quit: bool,
    preview: CharacterRenderer,
    texture: Option<(TextureId, (u32, u32))>,
}

fn source() -> CommandSource {
    CommandSource::Editor
}

impl CharacterCreator {
    /// Créateur sur les assets de `assets` (catalogue, police), personnage de départ `seed`.
    ///
    /// # Errors
    /// Catalogue ou police introuvable.
    pub fn new(assets: &Path, seed: u64) -> Result<Self> {
        let catalog = Catalog::load(assets)?;
        let mut engine = Engine::new(20.0)?;
        se_character::install_character(&mut engine)?;
        let mut history = CommandHistory::default();
        let character = Character::random(&catalog, seed);
        let mut components = se_ecs::SerializedComponents::new();
        components.insert(
            "Transform3d".into(),
            json!({ "translation": [0.0, 0.0, 0.0] }),
        );
        components.insert("Animator".into(), json!({ "clip": "repos" }));
        components.insert("Character".into(), serde_json::to_value(&character)?);
        let out = history.execute(
            &mut engine.world,
            &engine.registry,
            source(),
            Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            },
        )?;
        let entity = out.entity.context("entité du personnage non créée")?;
        // L'état de départ n'est pas annulable.
        history = CommandHistory::default();
        let font = Font::from_file(assets.join("fonts/Manrope.ttf"))?;
        let mut preview = CharacterRenderer::new(assets);
        preview.clear_color = BACKGROUND;
        let mut creator = Self {
            engine,
            history,
            entity,
            catalog,
            assets: assets.to_owned(),
            ui: Ui::new(font),
            rows: Vec::new(),
            focus_row: 0,
            status: "Flèches : choisir · Gauche/Droite : changer · Entrée : valider".into(),
            seed,
            quit: false,
            preview,
            texture: None,
        };
        creator.rebuild();
        Ok(creator)
    }

    /// Personnage en cours (lu dans l'ECS).
    #[must_use]
    pub fn character(&mut self) -> Option<Character> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, self.entity).ok()?;
        world.get::<Character>(entity).cloned()
    }

    /// Entité du personnage.
    #[must_use]
    pub fn entity(&self) -> EntityId {
        self.entity
    }

    /// `true` après « Quitter ».
    #[must_use]
    pub fn wants_quit(&self) -> bool {
        self.quit
    }

    /// Message d'état (dernière action, erreur lisible).
    #[must_use]
    pub fn status(&self) -> &str {
        &self.status
    }

    /// Libellé de la ligne qui a le focus.
    #[must_use]
    pub fn focused_label(&self) -> Option<&str> {
        self.rows
            .get(self.focus_row)
            .and_then(|(id, _)| self.ui.text_of(*id))
    }

    /// Met le focus sur la première ligne dont le libellé commence par `prefix`.
    pub fn focus(&mut self, prefix: &str) -> bool {
        let found = self
            .rows
            .iter()
            .position(|(id, _)| self.ui.text_of(*id).is_some_and(|t| t.starts_with(prefix)));
        if let Some(i) = found {
            self.focus_row = i;
            self.ui.set_focus(Some(self.rows[i].0));
        }
        found.is_some()
    }

    fn label(&self, row: &Row, c: &Character) -> String {
        let value = |v: Option<&String>| v.map_or("aucun".to_owned(), Clone::clone);
        match row {
            Row::Part(slot) => format!("{} : {}", capitalize(slot), value(c.parts.get(*slot))),
            Row::Color(key) => format!("Couleur {key} : {}", value(c.colors.get(*key))),
            Row::Morph(name) => {
                format!(
                    "{} : {:.1}",
                    capitalize(name),
                    c.morphs.get(*name).copied().unwrap_or(0.0)
                )
            }
            Row::Proportion(name) => {
                let p = c.proportions;
                let v = match *name {
                    "taille" => p.taille,
                    "largeur" => p.largeur,
                    _ => p.tete,
                };
                format!("Proportion {name} : {v:.2}")
            }
            Row::Randomize => "Aléatoire".into(),
            Row::Speak => "Parler".into(),
            Row::Save => "Sauvegarder".into(),
            Row::Quit => "Quitter".into(),
        }
    }

    fn rebuild(&mut self) {
        let Some(character) = self.character() else {
            return;
        };
        self.ui.clear();
        let root = self.ui.root();
        let mut layout = PanelStyle::row(0.0);
        layout.layout.size.width = taffy::prelude::percent(1.0);
        layout.layout.size.height = taffy::prelude::percent(1.0);
        layout.layout.justify_content = taffy::JustifyContent::FLEX_START;
        let screen = self.ui.panel(root, layout);
        let mut column = PanelStyle::column(3.0).with_background(se_ui::hex(0x15161a, 0.92), 14.0);
        column.layout.margin.left = taffy::prelude::length(18.0);
        let panel = self.ui.panel(screen, column);
        self.ui
            .text(panel, "Créateur de personnage", TextStyle::new(26.0));
        let button = ButtonStyle {
            text_size: 15.0,
            min_width: 330.0,
            padding: (12.0, 3.0),
            border: 2.0,
            ..ButtonStyle::default()
        };
        let mut rows: Vec<Row> = SLOTS.iter().map(|s| Row::Part(s)).collect();
        rows.extend(COLORS.iter().map(|k| Row::Color(k)));
        rows.extend(MORPHS.iter().map(|m| Row::Morph(m)));
        rows.extend(PROPORTIONS.iter().map(|p| Row::Proportion(p)));
        rows.extend([Row::Randomize, Row::Speak, Row::Save, Row::Quit]);
        self.rows = rows
            .into_iter()
            .map(|row| {
                let label = self.label(&row, &character);
                (self.ui.button(panel, label, button), row)
            })
            .collect();
        self.ui.text(
            panel,
            self.status.clone(),
            TextStyle::new(13.0).color(se_ui::hex(0xffc08a, 1.0)),
        );
        self.focus_row = self.focus_row.min(self.rows.len().saturating_sub(1));
        self.ui
            .set_focus(self.rows.get(self.focus_row).map(|r| r.0));
    }

    fn set_character(&mut self, next: Character) -> Result<()> {
        next.validate(&self.catalog)?;
        self.history.execute(
            &mut self.engine.world,
            &self.engine.registry,
            source(),
            Command::SetComponent {
                id: self.entity,
                name: "Character".into(),
                value: serde_json::to_value(&next)?,
            },
        )?;
        Ok(())
    }

    fn patch(&mut self, patch: &Value) -> Result<()> {
        let current = self.character().context("personnage introuvable")?;
        let next = current.patched(patch, &self.catalog)?;
        self.set_character(next)
    }

    fn change(&mut self, row: &Row, step: i32) -> Result<()> {
        let c = self.character().context("personnage introuvable")?;
        let cycle = |list: &[String], current: Option<&String>| -> Option<String> {
            let n = list.len() as i32;
            let i = current
                .and_then(|v| list.iter().position(|x| x == v))
                .map_or(-1, |i| i as i32);
            list.get((i + step).rem_euclid(n.max(1)) as usize).cloned()
        };
        match row {
            Row::Part(slot) => {
                let mut ids: Vec<String> =
                    self.catalog.parts_in(slot).map(|p| p.id.clone()).collect();
                let optional = !se_character::REQUIRED_SLOTS.contains(slot);
                if optional {
                    ids.push(String::new());
                }
                let next = cycle(&ids, Some(c.parts.get(*slot).unwrap_or(&String::new())))
                    .unwrap_or_default();
                let value = if next.is_empty() {
                    Value::Null
                } else {
                    json!(next)
                };
                // Les blend shapes des pièces retirées disparaissent avec elles.
                let mut candidate = c.clone();
                if next.is_empty() {
                    candidate.parts.remove(*slot);
                } else {
                    candidate.parts.insert((*slot).to_owned(), next.clone());
                }
                let available = candidate.available_morphs(&self.catalog);
                let morphs: serde_json::Map<String, Value> = c
                    .morphs
                    .keys()
                    .filter(|m| !available.contains(m))
                    .map(|m| (m.clone(), Value::Null))
                    .collect();
                self.patch(&json!({ "parts": { *slot: value }, "morphs": morphs }))?;
                self.status = format!("{slot} : {}", if next.is_empty() { "aucun" } else { &next });
            }
            Row::Color(key) => {
                let list: Vec<String> = if *key == "peau" {
                    &SKIN[..]
                } else {
                    &PALETTE[..]
                }
                .iter()
                .map(|s| (*s).to_owned())
                .collect();
                let next = cycle(&list, c.colors.get(*key)).unwrap_or_default();
                self.patch(&json!({ "colors": { *key: next } }))?;
            }
            Row::Morph(name) => {
                if !c.available_morphs(&self.catalog).iter().any(|m| m == name) {
                    anyhow::bail!("« {name} » n'existe pas sur les pièces choisies");
                }
                let v = c.morphs.get(*name).copied().unwrap_or(0.0);
                let next = ((v + 0.1 * step as f32) * 10.0).round() / 10.0;
                self.patch(&json!({ "morphs": { *name: next.clamp(0.0, 1.0) } }))?;
            }
            Row::Proportion(name) => {
                let p = c.proportions;
                let v = match *name {
                    "taille" => p.taille,
                    "largeur" => p.largeur,
                    _ => p.tete,
                };
                let (lo, hi) = se_character::PROPORTION_RANGE;
                let next = ((v + 0.05 * step as f32) * 100.0).round() / 100.0;
                self.patch(&json!({ "proportions": { *name: next.clamp(lo, hi) } }))?;
            }
            Row::Randomize => {
                self.seed = self.seed.wrapping_add(1);
                self.set_character(Character::random(&self.catalog, self.seed))?;
                self.status = format!("tirage n° {}", self.seed);
            }
            Row::Speak => {
                let text = format!("Bonjour, je m'appelle {} !", c.name);
                let lip = LipSync::from_text(&text, 1.0);
                self.history.execute(
                    &mut self.engine.world,
                    &self.engine.registry,
                    source(),
                    Command::SetComponent {
                        id: self.entity,
                        name: "LipSync".into(),
                        value: serde_json::to_value(&lip)?,
                    },
                )?;
                self.status = format!("« {text} »");
            }
            Row::Save => {
                let slug: String = c
                    .name
                    .to_lowercase()
                    .chars()
                    .map(|ch| if ch.is_alphanumeric() { ch } else { '_' })
                    .collect();
                let rel = format!("characters/crees/{slug}.secharacter");
                self.history.execute(
                    &mut self.engine.world,
                    &self.engine.registry,
                    source(),
                    Command::WriteFile {
                        path: self.assets.join(&rel).display().to_string(),
                        contents: Some((c.to_pretty_json() + "\n").into_bytes()),
                    },
                )?;
                self.status = format!("sauvegardé : {rel}");
            }
            Row::Quit => self.quit = true,
        }
        Ok(())
    }

    /// Applique une action ; la logique (lip sync, animation) avance de `dt` secondes.
    pub fn apply(&mut self, action: CreatorAction) {
        self.frame_input(Some(action), None, false);
    }

    /// Une image : actions, souris (`pointer` en pixels de `screen`), avance du temps.
    pub fn frame_input(
        &mut self,
        action: Option<CreatorAction>,
        pointer: Option<(Vec2, Vec2)>,
        click: bool,
    ) {
        if action == Some(CreatorAction::Undo) {
            let undone = self
                .history
                .undo(&mut self.engine.world, &self.engine.registry, source());
            self.status = match undone {
                Ok(_) => "annulé".into(),
                Err(e) => e.to_string(),
            };
            self.rebuild();
            return;
        }
        let _ = self
            .ui
            .layout(self.ui.size().x.max(1.0), self.ui.size().y.max(1.0));
        let input = UiInput {
            up: action == Some(CreatorAction::Up),
            down: action == Some(CreatorAction::Down),
            left: action == Some(CreatorAction::Left),
            right: action == Some(CreatorAction::Right),
            accept: action == Some(CreatorAction::Accept),
            back: action == Some(CreatorAction::Back),
            pointer: pointer.map(|(p, screen)| self.ui.screen_to_ui(p, screen)),
            click,
        };
        let response = self.ui.handle_input(&input);
        if let Some(i) = self
            .ui
            .focus()
            .and_then(|f| self.rows.iter().position(|(id, _)| *id == f))
        {
            self.focus_row = i;
        }
        let step = if response.activated.is_some() {
            1
        } else {
            // Gauche / droite sur une ligne de valeur : précédente / suivante.
            response.adjust
        };
        if response.back {
            self.quit = true;
        }
        if step != 0
            && let Some((_, row)) = self.rows.get(self.focus_row).cloned()
        {
            let is_value = !matches!(row, Row::Randomize | Row::Speak | Row::Save | Row::Quit);
            if is_value || response.activated.is_some() {
                if let Err(e) = self.change(&row, step) {
                    self.status = format!("{e:#}");
                }
                self.rebuild();
            }
        }
    }

    /// Avance la logique (animation, lip sync) de `dt` secondes.
    pub fn update(&mut self, dt: f64) {
        // Par tranches : l'horloge du moteur borne le rattrapage d'un seul appel.
        let mut left = dt.max(0.0);
        while left > 0.0 {
            let chunk = left.min(0.1);
            self.engine
                .advance(std::time::Duration::from_secs_f64(chunk));
            left -= chunk;
        }
    }

    /// Image 3D de l'aperçu (le personnage à droite de l'écran).
    ///
    /// # Errors
    /// Pas de GPU, pièce introuvable.
    pub fn render_preview(&mut self, size: (u32, u32)) -> Result<ImageData> {
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, self.entity)?;
        let character = world
            .get::<Character>(entity)
            .cloned()
            .context("personnage introuvable")?;
        let lip = world.get::<LipSync>(entity).cloned();
        let time = world
            .get::<se_ecs::Animator>(entity)
            .map_or(0.0, |a| a.time);
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let mut camera = portrait_camera(&character, Mat4::IDENTITY, aspect);
        // Décale la vue : le personnage se place dans la moitié droite, à côté du panneau.
        let forward = (camera.target - camera.position).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let half_width =
            (camera.fov_y * 0.5).tan() * camera.position.distance(camera.target) * aspect;
        let shift = right * (-0.32 * half_width);
        camera.position += shift;
        camera.target += shift;
        self.preview.render(
            size,
            &[(character, Mat4::IDENTITY, lip)],
            None,
            Some(("repos", time)),
            Some(camera),
        )
    }

    /// Sprites de l'image : aperçu 3D plein écran puis UI par-dessus.
    ///
    /// # Errors
    /// Pas de GPU, texture impossible.
    pub fn sprites(
        &mut self,
        loader: &mut dyn CreatorTextures,
        ui_renderer: &mut UiRenderer,
        screen: (u32, u32),
    ) -> Result<(Camera2d, Vec<Sprite>)> {
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let ui_size = Vec2::new(
            se_ui::DEFAULT_VIRTUAL_HEIGHT * aspect,
            se_ui::DEFAULT_VIRTUAL_HEIGHT,
        );
        self.ui.layout(ui_size.x, ui_size.y)?;
        let image = self.render_preview(screen)?;
        let texture = match self.texture {
            Some((id, size)) if size == screen => {
                loader.replace(id, &image)?;
                id
            }
            _ => {
                let id = loader.load(&image)?;
                self.texture = Some((id, screen));
                id
            }
        };
        let camera = Camera2d::new(Vec2::ZERO, 10.0);
        let visible = camera.visible_size(aspect);
        let mut sprites = vec![Sprite::new(texture, Vec2::ZERO, visible)];
        sprites.extend(ui_renderer.sprites(loader.as_loader(), &self.ui, &camera, screen)?);
        Ok((camera, sprites))
    }

    /// Rend l'écran complet hors fenêtre (tests, captures, IA).
    ///
    /// # Errors
    /// Pas de GPU.
    pub fn render(
        &mut self,
        renderer: &mut se_render::OffscreenRenderer,
        ui_renderer: &mut UiRenderer,
        size: (u32, u32),
    ) -> Result<ImageData> {
        let (camera, sprites) = self.sprites(renderer, ui_renderer, size)?;
        Ok(renderer.render(&camera, &sprites)?)
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().collect::<String>() + chars.as_str())
        .unwrap_or_default()
}

/// Chargement / remplacement de textures (fenêtre ou hors écran).
pub trait CreatorTextures {
    /// Nouvelle texture.
    ///
    /// # Errors
    /// Erreur GPU.
    fn load(&mut self, image: &ImageData) -> Result<TextureId>;
    /// Remplace une texture.
    ///
    /// # Errors
    /// Erreur GPU.
    fn replace(&mut self, id: TextureId, image: &ImageData) -> Result<()>;
    /// Vu comme chargeur de l'UI.
    fn as_loader(&mut self) -> &mut dyn TextureLoader;
}

impl CreatorTextures for se_render::OffscreenRenderer {
    fn load(&mut self, image: &ImageData) -> Result<TextureId> {
        Ok(self.load_texture(image)?)
    }
    fn replace(&mut self, id: TextureId, image: &ImageData) -> Result<()> {
        Ok(self.replace_texture(id, image)?)
    }
    fn as_loader(&mut self) -> &mut dyn TextureLoader {
        self
    }
}

impl CreatorTextures for se_render::WindowRenderer {
    fn load(&mut self, image: &ImageData) -> Result<TextureId> {
        Ok(self.load_texture(image)?)
    }
    fn replace(&mut self, id: TextureId, image: &ImageData) -> Result<()> {
        Ok(self.replace_texture(id, image)?)
    }
    fn as_loader(&mut self) -> &mut dyn TextureLoader {
        self
    }
}

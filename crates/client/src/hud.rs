//! Phase 43 : HUD minimal — les composants [`UiLabel`] de la scène dessinés par-dessus le
//! rendu (fenêtre et capture d'écran), avec `se_ui`.
//!
//! L'outil MCP `read_ui` lit les mêmes composants : l'IA lit ce que voit le joueur.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glam::Vec2;
use se_access::{CommandSets, PlayerAssist, SoundRadar};
use se_core::Engine;
use se_ecs::world::World;
use se_ecs::{LabelAnchor, UiLabel};
use se_render::{Camera2d, Sprite};
use se_ui::taffy::{
    self,
    style_helpers::{auto, length},
};
use se_ui::{
    AccessibilitySettings, DrawCmd, Font, PanelStyle, Rect, Subtitles, TextStyle, TextureLoader,
    Ui, UiRenderer, hex, srgb,
};

use crate::split_view::{self, PlacedLabel};

/// Taille des sous-titres et distance au bas de l'écran (pixels virtuels).
const SUBTITLE_SIZE: f32 = 24.0;
const SUBTITLE_BOTTOM: f32 = 56.0;

/// Textes à l'écran, dans l'ordre de la scène, placés dans la vue de leur joueur.
#[must_use]
pub fn visible_labels(engine: &mut Engine) -> Vec<PlacedLabel> {
    // Chaque image : ne parcourt pas les dizaines de milliers d'entités d'une ville.
    let entities = se_core::scene_entities_with::<UiLabel>(&mut engine.world);
    let labels: Vec<UiLabel> = entities
        .into_iter()
        .filter_map(|e| engine.world.get::<UiLabel>(e).cloned())
        .filter(|l| l.visible && !l.text.is_empty())
        .collect();
    let mut labels = labels;
    // Phase 169 : tableau de bord de l'aéronef piloté ici.
    labels.extend(se_vehicle::instruments::local_labels(&mut engine.world));
    // Phase 175 : réglage automatique en cours.
    labels.extend(crate::auto_tune::label(&engine.world));
    if labels.is_empty() {
        return Vec::new();
    }
    let views = split_view::views(&mut engine.world);
    split_view::place_labels(labels, &views)
}

/// Relit les sons à montrer à l'écran, si le joueur l'a demandé ; `dt` secondes après la dernière
/// fois. Leur nom vient de la clé `sound.<fichier>` des traductions du jeu, sinon du fichier.
pub fn listen(world: &mut World, dt: f32) {
    if !world
        .get_resource::<AccessibilitySettings>()
        .is_some_and(|s| s.sound_captions)
    {
        world.remove_resource::<SoundRadar>();
        return;
    }
    let mut radar = world.remove_resource::<SoundRadar>().unwrap_or_default();
    let i18n = world.get_resource::<se_script::ScriptI18n>();
    let translate = |key: &str| i18n.and_then(|t| t.0.get(key)).map(str::to_owned);
    radar.update(world, &translate, dt);
    world.insert_resource(radar);
}

/// Dessine les [`UiLabel`] par-dessus la scène.
pub struct Hud {
    asset_root: PathBuf,
    ui: Option<Ui>,
    renderer: UiRenderer,
    shown: (Vec<PlacedLabel>, f32),
    access: AccessibilitySettings,
    subtitles: Subtitles,
    sounds: SoundRadar,
    sets: Option<CommandSets>,
}

/// Police des textes d'un jeu : celles du projet, ou celles du moteur (toutes les écritures) si
/// le projet n'en a pas (cas d'un projet créé depuis un modèle).
///
/// # Errors
/// Police du projet illisible.
pub fn project_font(assets: &Path) -> Result<Font> {
    Font::for_project(assets).context("police du projet illisible")
}

impl Hud {
    /// HUD dont la police est cherchée dans `<asset_root>/fonts/Manrope.ttf` (ou celle du
    /// moteur si le projet n'en a pas).
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
            shown: (Vec::new(), 0.0),
            access: AccessibilitySettings::default(),
            subtitles: Subtitles::default(),
            sounds: SoundRadar::default(),
            sets: None,
        }
    }

    /// Prend dans le monde l'accessibilité du joueur et les sous-titres du moment. À appeler
    /// avant [`Hud::sprites`].
    pub fn sync(&mut self, world: &World) {
        if let Some(settings) = world.get_resource::<AccessibilitySettings>()
            && self.access != *settings
        {
            self.access = settings.clone();
            self.ui = None;
            self.shown = (Vec::new(), 0.0);
        }
        let subtitles = world.get_resource::<Subtitles>();
        if subtitles.is_none_or(|s| !s.same_text(&self.subtitles)) {
            self.subtitles = subtitles.cloned().unwrap_or_default();
            self.shown = (Vec::new(), 0.0);
        }
        match world.get_resource::<SoundRadar>() {
            Some(sounds) => self.sounds.clone_from(sounds),
            None => self.sounds = SoundRadar::default(),
        }
        self.sets = world
            .get_resource::<PlayerAssist>()
            .and_then(|a| a.sets.clone());
    }

    /// Dessins par-dessus les textes : sons à l'écran, jeu de commandes actif.
    fn overlay(&self, font: &Font, size: Vec2) -> Vec<DrawCmd> {
        let mut out = self.sounds.draw(font, &self.access, size);
        if let Some(sets) = &self.sets {
            let text = format!(
                "Commandes {} / 2   ·   {} : changer",
                if sets.second { 2 } else { 1 },
                sets.switch
            );
            let text_size = 14.0 * self.access.text_scale;
            let (w, h) = font.measure(&text, text_size);
            let rect = Rect {
                x: (size.x - w) * 0.5 - 12.0,
                y: size.y - h - 18.0,
                w: w + 24.0,
                h: h + 10.0,
            };
            out.push(DrawCmd::RoundRect {
                rect,
                color: hex(0x14_14_18, if sets.second { 1.0 } else { 0.94 }),
                radius: 8.0,
            });
            out.push(DrawCmd::Text {
                rect: Rect {
                    x: rect.x + 12.0,
                    y: rect.y + 5.0,
                    w,
                    h,
                },
                text,
                size: text_size,
                color: hex(if sets.second { 0xff_e0_8a } else { 0xff_ff_ff }, 1.0),
            });
        }
        out
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    fn rebuild(&mut self, labels: &[PlacedLabel], width: f32, height: f32) -> Result<()> {
        if self.ui.is_none() {
            let mut ui = Ui::new(project_font(&self.asset_root)?);
            self.access.apply_to_ui(&mut ui);
            self.ui = Some(ui);
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(());
        };
        ui.clear();
        let root = ui.root();
        for (label, view) in labels {
            let [x, y] = label.position;
            let (left, top) = (view.x * width, view.y * height);
            let mut style = PanelStyle::column(0.0);
            if label.background {
                style = style.with_background(hex(UiLabel::BACK.0, UiLabel::BACK.1), 10.0);
            }
            let inset = |left: f32, top: f32| taffy::Rect {
                left: length(left),
                top: length(top),
                right: auto(),
                bottom: auto(),
            };
            let parent = match label.anchor {
                LabelAnchor::TopLeft => {
                    style.layout.position = taffy::Position::Absolute;
                    style.layout.inset = inset(left + x, top + y);
                    root
                }
                LabelAnchor::Center => {
                    // Boîte invisible de la taille de la vue, qui centre le texte.
                    let mut frame = PanelStyle::column(0.0);
                    frame.layout.position = taffy::Position::Absolute;
                    frame.layout.inset = inset(left + x, top + y);
                    frame.layout.size = taffy::Size {
                        width: length(view.width * width),
                        height: length(view.height * height),
                    };
                    frame.layout.align_items = taffy::AlignItems::CENTER;
                    frame.layout.justify_content = taffy::JustifyContent::CENTER;
                    ui.panel(root, frame)
                }
            };
            if label.anchor == LabelAnchor::Center {
                style.layout.align_items = taffy::AlignItems::CENTER;
            }
            let panel = ui.panel(parent, style);
            let [r, g, b, a] = label.color;
            // Une ligne de texte par ligne du composant (tableau des scores, liste d'objectifs).
            for line in label.text.lines() {
                let mut style = TextStyle::new(label.size).color(srgb(r, g, b, a));
                style.rich = label.rich;
                ui.text(panel, line.to_owned(), style);
            }
        }
        // Sous-titres : en bas au centre, au-dessus de tout le reste du HUD.
        if !self.subtitles.visible(&self.access).is_empty() {
            let mut frame = PanelStyle::column(0.0);
            frame.layout.position = taffy::Position::Absolute;
            frame.layout.inset = taffy::Rect {
                left: length(0.0),
                top: auto(),
                right: length(0.0),
                bottom: length(SUBTITLE_BOTTOM),
            };
            frame.layout.align_items = taffy::AlignItems::CENTER;
            let frame = ui.panel(root, frame);
            self.subtitles.build(ui, frame, &self.access, SUBTITLE_SIZE);
        }
        Ok(())
    }

    /// Sprites du HUD pour l'image courante (vide s'il n'y a aucun texte).
    ///
    /// # Errors
    /// Police illisible, mise en page ou texture impossible.
    pub fn sprites(
        &mut self,
        labels: &[PlacedLabel],
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        let quiet = self.subtitles.visible(&self.access).is_empty();
        let quiet = quiet
            && self.sets.is_none()
            && (!self.access.sound_captions || self.sounds.signs().is_empty());
        if labels.is_empty() && quiet {
            self.shown.0.clear();
            return Ok(Vec::new());
        }
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        let width = height * aspect;
        if self.shown.0 != labels || self.shown.1 != width {
            self.rebuild(labels, width, height)?;
            self.shown = (labels.to_vec(), width);
        }
        let overlay = self.ui.as_ref().map(|ui| ui.font().clone());
        let overlay = overlay.map(|font| self.overlay(&font, Vec2::new(width, height)));
        let Some(ui) = self.ui.as_mut() else {
            return Ok(Vec::new());
        };
        ui.set_overlay(overlay.unwrap_or_default());
        ui.layout(width, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

//! Phase 43 : HUD minimal — les composants [`UiLabel`] de la scène dessinés par-dessus le
//! rendu (fenêtre et capture d'écran), avec `se_ui`.
//!
//! L'outil MCP `read_ui` lit les mêmes composants : l'IA lit ce que voit le joueur.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use se_core::Engine;
use se_ecs::{LabelAnchor, UiLabel};
use se_render::{Camera2d, Sprite};
use se_ui::taffy::{
    self,
    style_helpers::{auto, length},
};
use se_ui::{DEFAULT_FONT, Font, PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex, srgb};

use crate::split_view::{self, PlacedLabel};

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
    if labels.is_empty() {
        return Vec::new();
    }
    let views = split_view::views(&mut engine.world);
    split_view::place_labels(labels, &views)
}

/// Dessine les [`UiLabel`] par-dessus la scène.
pub struct Hud {
    asset_root: PathBuf,
    ui: Option<Ui>,
    renderer: UiRenderer,
    shown: (Vec<PlacedLabel>, f32),
}

/// Police des textes d'un jeu : `<assets>/fonts/Manrope.ttf`, ou celle du moteur si le projet
/// n'en a pas (cas d'un projet créé depuis un modèle).
///
/// # Errors
/// Police du projet illisible.
pub fn project_font(assets: &Path) -> Result<Font> {
    let own = assets.join(DEFAULT_FONT);
    if own.exists() {
        return Font::default_with_fallbacks(assets)
            .with_context(|| format!("police « {} » illisible", own.display()));
    }
    Ok(Font::from_bytes(
        include_bytes!("../../../assets/fonts/Manrope.ttf").to_vec(),
        "Manrope.ttf (moteur)",
    )?)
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
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    fn rebuild(&mut self, labels: &[PlacedLabel], width: f32, height: f32) -> Result<()> {
        if self.ui.is_none() {
            self.ui = Some(Ui::new(project_font(&self.asset_root)?));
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
                style = style.with_background(hex(0x14_14_18, 0.72), 10.0);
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
                ui.text(
                    panel,
                    line.to_owned(),
                    TextStyle::new(label.size).color(srgb(r, g, b, a)),
                );
            }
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
        if labels.is_empty() {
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
        let Some(ui) = self.ui.as_mut() else {
            return Ok(Vec::new());
        };
        ui.layout(width, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

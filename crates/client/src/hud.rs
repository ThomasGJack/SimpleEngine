//! Phase 43 : HUD minimal — les composants [`UiLabel`] de la scène dessinés par-dessus le
//! rendu (fenêtre et capture d'écran), avec `se_ui`.
//!
//! L'outil MCP `read_ui` lit les mêmes composants : l'IA lit ce que voit le joueur.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use se_core::Engine;
use se_ecs::UiLabel;
use se_render::{Camera2d, Sprite};
use se_ui::taffy::{self, style_helpers::length};
use se_ui::{DEFAULT_FONT, Font, PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex, srgb};

/// Textes à l'écran, dans l'ordre de la scène.
#[must_use]
pub fn visible_labels(engine: &mut Engine) -> Vec<UiLabel> {
    let entities = se_core::scene_entities(&mut engine.world, &engine.registry);
    entities
        .into_iter()
        .filter_map(|e| engine.world.get::<UiLabel>(e).cloned())
        .filter(|l| l.visible && !l.text.is_empty())
        .collect()
}

/// Dessine les [`UiLabel`] par-dessus la scène.
pub struct Hud {
    asset_root: PathBuf,
    ui: Option<Ui>,
    renderer: UiRenderer,
    shown: Vec<UiLabel>,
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
            shown: Vec::new(),
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    fn rebuild(&mut self, labels: &[UiLabel]) -> Result<()> {
        if self.ui.is_none() {
            self.ui = Some(Ui::new(project_font(&self.asset_root)?));
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(());
        };
        ui.clear();
        let root = ui.root();
        for label in labels {
            let mut style = PanelStyle::column(0.0).with_background(hex(0x14_14_18, 0.72), 10.0);
            style.layout.position = taffy::Position::Absolute;
            style.layout.inset = taffy::Rect {
                left: length(label.position[0]),
                top: length(label.position[1]),
                right: taffy::LengthPercentageAuto::auto(),
                bottom: taffy::LengthPercentageAuto::auto(),
            };
            let panel = ui.panel(root, style);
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
        labels: &[UiLabel],
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        if labels.is_empty() {
            self.shown.clear();
            return Ok(Vec::new());
        }
        if self.shown != labels {
            self.rebuild(labels)?;
            self.shown = labels.to_vec();
        }
        let Some(ui) = self.ui.as_mut() else {
            return Ok(Vec::new());
        };
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let height = se_ui::DEFAULT_VIRTUAL_HEIGHT;
        ui.layout(height * aspect, height)?;
        Ok(self.renderer.sprites(loader, ui, camera, screen)?)
    }
}

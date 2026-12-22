//! Écran de mise à jour du cœur (phase 13) : bandeau de compte à rebours, puis écran plein
//! pendant le redémarrage du serveur et la reconnexion automatique.
//!
//! Phase 64 : textes du moteur traduits dans les 10 langues (langue du système par défaut).

use std::path::PathBuf;

use anyhow::{Context, Result};
use se_i18n::{SUPPORTED_LANGUAGES, Translator, detect_language, engine_translator};
use se_net::UpdateNotice;
use se_render::{Camera2d, Sprite};
use se_ui::{AccessibilitySettings, PanelStyle, TextStyle, TextureLoader, Ui, UiRenderer, hex};

/// Construit et dessine l'écran de mise à jour avec l'UI en jeu (`se_ui`).
pub struct UpdateScreen {
    asset_root: PathBuf,
    ui: Option<Ui>,
    access: AccessibilitySettings,
    renderer: UiRenderer,
    shown: Option<(bool, String)>,
    tr: Option<Translator>,
}

impl UpdateScreen {
    /// Écran pour les assets de `asset_root` (police `fonts/Manrope.ttf`).
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: UiRenderer::new(&asset_root),
            asset_root,
            ui: None,
            access: AccessibilitySettings::default(),
            shown: None,
            tr: None,
        }
    }

    /// Réglages d'accessibilité du joueur (taille des textes, contraste).
    pub fn set_accessibility(&mut self, settings: &AccessibilitySettings) {
        if self.access != *settings {
            self.access = settings.clone();
            self.ui = None;
            self.shown = None;
        }
    }

    /// Le GPU a été perdu : les textures seront recréées au prochain dessin (phase 120).
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
    }

    /// Change la langue des textes (`fr`, `ja`…) ; langue non livrée → anglais.
    ///
    /// # Errors
    /// Textes du moteur illisibles (bogue de build).
    pub fn set_language(&mut self, language: &str) -> Result<()> {
        self.tr = Some(engine_translator(language)?);
        self.shown = None;
        Ok(())
    }

    fn translator(&mut self) -> Result<&Translator> {
        if self.tr.is_none() {
            let codes: Vec<String> = SUPPORTED_LANGUAGES
                .iter()
                .map(|l| l.code.to_owned())
                .collect();
            self.tr = Some(engine_translator(&detect_language(&codes, "fr"))?);
        }
        self.tr.as_ref().context("textes du moteur indisponibles")
    }

    fn rebuild(&mut self, notice: &UpdateNotice) -> Result<()> {
        if self.ui.is_none() {
            let font = crate::hud::project_font(&self.asset_root)?;
            let mut ui = Ui::new(font);
            self.access.apply_to_ui(&mut ui);
            self.ui = Some(ui);
        }
        let tr = self.translator()?.clone();
        let Some(ui) = self.ui.as_mut() else {
            return Ok(());
        };
        ui.clear();
        ui.set_right_to_left(se_i18n::is_right_to_left(tr.language()));
        let root = ui.root();
        if notice.restarting {
            // Écran plein : le monde est figé pendant le redémarrage.
            let mut style = PanelStyle::column(24.0).with_background(hex(0x14_14_18, 0.92), 48.0);
            style.layout.size = se_ui::taffy::Size {
                width: se_ui::taffy::style_helpers::percent(1.0),
                height: se_ui::taffy::style_helpers::percent(1.0),
            };
            let screen = ui.panel(root, style);
            ui.text(screen, tr.t("engine.update.title"), TextStyle::new(56.0));
            ui.text(
                screen,
                notice.message.clone(),
                TextStyle::new(28.0).color(hex(0xf0_8a_3c, 1.0)),
            );
            ui.text(
                screen,
                tr.t("engine.update.details"),
                TextStyle::new(24.0).color(hex(0xc8_c8_d0, 1.0)),
            );
        } else {
            let banner = ui.panel(
                root,
                PanelStyle::column(8.0).with_background(hex(0x14_14_18, 0.94), 20.0),
            );
            ui.text(
                banner,
                tr.t_args(
                    "engine.update.countdown",
                    &[("seconds", &format!("{}", notice.seconds_left().ceil()))],
                ),
                TextStyle::new(36.0).color(hex(0xf0_8a_3c, 1.0)),
            );
            ui.text(banner, notice.message.clone(), TextStyle::new(24.0));
        }
        Ok(())
    }

    /// Sprites de l'écran à dessiner par-dessus la scène (vide sans mise à jour).
    ///
    /// # Errors
    /// Police introuvable, texte impossible à rastériser.
    pub fn sprites(
        &mut self,
        notice: Option<&UpdateNotice>,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>> {
        let Some(notice) = notice else {
            self.shown = None;
            return Ok(Vec::new());
        };
        let key = (notice.restarting, notice.text());
        if self.shown.as_ref() != Some(&key) {
            self.rebuild(notice)?;
            self.shown = Some(key);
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

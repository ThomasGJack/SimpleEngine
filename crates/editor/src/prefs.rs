//! Préférences d'affichage de la personne : thème, affichage simple ou complet, animations, taille.
//!
//! Elles vivent à côté de la liste des projets récents, hors des projets : ouvrir le jeu d'un
//! autre ne change pas votre éditeur.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::play_place::{GameWindow, PlayPlace};
use crate::quality::PreviewQuality;
use crate::shot::ShotPrefs;

/// Thème voulu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Gris sombre.
    #[default]
    Dark,
    /// Clair.
    Light,
    /// Celui du système.
    System,
}

impl Look {
    /// Choix proposés, avec leur nom.
    pub const ALL: [(Self, &'static str); 3] = [
        (Self::Dark, "Sombre"),
        (Self::Light, "Clair"),
        (Self::System, "Comme le système"),
    ];
}

/// Préférences d'affichage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Version du format.
    pub version: u32,
    /// Thème.
    pub look: Look,
    /// Affichage simple : réglages courants, textes et boutons plus grands.
    pub simple: bool,
    /// Animations et effets.
    pub motion: bool,
    /// Taille de l'interface (1 : normale).
    pub zoom: f32,
    /// Qualité de l'image de la scène et de l'essai.
    pub quality: PreviewQuality,
    /// Captures d'écran.
    pub shot: ShotPrefs,
    /// Où le jeu se lance.
    pub play_place: PlayPlace,
    /// Dernière place de la fenêtre du jeu.
    pub game_window: Option<GameWindow>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            version: 1,
            look: Look::Dark,
            simple: true,
            motion: true,
            zoom: 1.0,
            quality: PreviewQuality::default(),
            shot: ShotPrefs::default(),
            play_place: PlayPlace::default(),
            game_window: None,
        }
    }
}

/// Bornes de [`Prefs::zoom`].
pub const ZOOM: std::ops::RangeInclusive<f32> = 0.8..=2.0;

impl Prefs {
    /// Fichier des préférences, voisin de la liste des projets récents.
    #[must_use]
    pub fn file(recent: &Path) -> PathBuf {
        recent.with_file_name("affichage.json")
    }

    /// Lit les préférences ; un fichier absent ou abîmé rend celles de départ.
    #[must_use]
    pub fn load(file: &Path) -> Self {
        let mut prefs: Self = std::fs::read_to_string(file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        prefs.zoom = if prefs.zoom.is_finite() {
            prefs.zoom.clamp(*ZOOM.start(), *ZOOM.end())
        } else {
            1.0
        };
        prefs
    }

    /// Enregistre les préférences.
    ///
    /// # Errors
    /// Dossier ou fichier impossible à écrire.
    pub fn save(&self, file: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
        }
        se_core::write_atomic(file, &text).map_err(|e| format!("« {} » : {e}", file.display()))
    }

    /// Thème clair en ce moment.
    #[must_use]
    pub fn light(&self, ctx: &egui::Context) -> bool {
        match self.look {
            Look::Dark => false,
            Look::Light => true,
            Look::System => ctx.system_theme() == Some(egui::Theme::Light),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn preferences_survive_a_restart_and_a_damaged_file() {
        let dir = std::env::temp_dir().join(format!("se_prefs_{}", std::process::id()));
        let file = Prefs::file(&dir.join("projets.json"));
        assert_eq!(Prefs::load(&file), Prefs::default());
        let mine = Prefs {
            look: Look::Light,
            simple: false,
            motion: false,
            zoom: 1.5,
            quality: PreviewQuality {
                scene: Some(se_ecs::RenderQuality::Low),
                play: None,
            },
            shot: ShotPrefs {
                size: crate::shot::ShotSize::UltraHd,
                with_editor: false,
                all_pixels: true,
                shortcut: crate::shot::Shortcut::parse("Ctrl+J").unwrap(),
            },
            play_place: PlayPlace::Window,
            game_window: Some(GameWindow {
                at: [-1920, 40],
                size: [1280, 720],
                maximized: true,
                fullscreen: false,
            }),
            ..Prefs::default()
        };
        mine.save(&file).unwrap();
        assert_eq!(Prefs::load(&file), mine);
        std::fs::write(&file, r#"{"zoom": 90, "look": "light"}"#).unwrap();
        assert!((Prefs::load(&file).zoom - 2.0).abs() < 1e-6);
        std::fs::write(&file, "{").unwrap();
        assert_eq!(Prefs::load(&file), Prefs::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

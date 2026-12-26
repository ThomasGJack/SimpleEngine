//! Qualité de l'image dans l'éditeur : un choix pour se promener dans la scène, un autre pour
//! l'essai (« Jouer »).
//!
//! Ce sont des préférences de la personne sur cet ordinateur : ni le projet ni le jeu exporté
//! ne changent, et les captures de l'IA gardent la qualité du jeu.

use client::player_options::PlayerOptions;
use client::view_quality::ViewQuality;
use se_ecs::RenderQuality;
use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;
use crate::state::{EditorState, PlayMode};

/// Choix proposés : valeur (`None` : celle du jeu), nom dans l'outil MCP, nom affiché.
pub const CHOICES: [(Option<RenderQuality>, &str, &str); 5] = [
    (None, "game", "Comme le jeu"),
    (Some(RenderQuality::Low), "low", "Faible"),
    (Some(RenderQuality::Medium), "medium", "Moyenne"),
    (Some(RenderQuality::High), "high", "Haute"),
    (Some(RenderQuality::Ultra), "ultra", "Ultra"),
];

/// Qualités choisies ; `None` : celle du jeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewQuality {
    /// Vue de la scène.
    pub scene: Option<RenderQuality>,
    /// Pendant « Jouer ».
    pub play: Option<RenderQuality>,
}

/// Nom d'un choix dans l'outil MCP, aussi celui de l'option `--quality` du jeu.
#[must_use]
pub fn name(quality: Option<RenderQuality>) -> &'static str {
    CHOICES
        .iter()
        .find(|c| c.0 == quality)
        .map_or("auto", |c| c.1)
}

/// Nom affiché d'un choix.
#[must_use]
pub fn label(quality: Option<RenderQuality>) -> &'static str {
    CHOICES
        .iter()
        .find(|c| c.0 == quality)
        .map_or("Automatique", |c| c.2)
}

/// Choix de ce nom.
///
/// # Errors
/// Nom inconnu ; le message donne ceux qui existent.
pub fn parse(text: &str) -> Result<Option<RenderQuality>, String> {
    CHOICES
        .iter()
        .find(|c| c.1 == text)
        .map(|c| c.0)
        .ok_or_else(|| {
            let known = CHOICES.map(|c| c.1).join(", ");
            format!("qualité « {text} » inconnue, valeurs possibles : {known}")
        })
}

impl EditorState {
    /// Qualités choisies, lues dans les préférences la première fois.
    pub fn quality(&mut self) -> PreviewQuality {
        let file = &self.recent_file;
        *self
            .quality
            .get_or_insert_with(|| Prefs::load(&Prefs::file(file)).quality)
    }

    /// Change les qualités. L'interface les enregistre dans les préférences.
    pub fn set_quality(&mut self, new: PreviewQuality) {
        let old = self.quality();
        self.quality = Some(new);
        // Le dernier choix gagne sur celui fait dans le menu d'options du jeu essayé.
        if old.play != new.play
            && let Some(mut player) = self.engine.world.get_resource_mut::<PlayerOptions>()
        {
            player.forget_quality();
        }
        self.follow_quality();
    }

    /// Donne au rendu la qualité du moment : celle de la scène, ou celle de l'essai.
    pub(crate) fn follow_quality(&mut self) {
        let chosen = self.quality();
        let playing = self.mode() != PlayMode::Edit;
        let quality = if playing { chosen.play } else { chosen.scene };
        let world = &mut self.engine.world;
        match quality {
            Some(quality) => {
                let view = ViewQuality { quality, playing };
                if world.get_resource() != Some(&view) {
                    world.insert_resource(view);
                }
            }
            None => {
                world.remove_resource::<ViewQuality>();
            }
        }
    }
}

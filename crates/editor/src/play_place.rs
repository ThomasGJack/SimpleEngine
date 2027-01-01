//! Où le jeu se lance : dans la vue de la scène, à côté d'elle, ou dans sa propre fenêtre.
//!
//! Hors de la scène, celle-ci reste un éditeur pendant que le jeu tourne : caméra libre, objets
//! à déplacer, réglages en direct (voir [`crate::live_edits`]).

use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;
use crate::state::{EditorState, PlayMode};

/// Endroit où le jeu s'affiche pendant l'essai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayPlace {
    /// Dans la vue de la scène, qui devient le jeu.
    #[default]
    Here,
    /// Dans un panneau « Jeu » à côté de la scène.
    Beside,
    /// Dans sa propre fenêtre, sur un autre écran s'il y en a un.
    Window,
}

impl PlayPlace {
    /// Choix proposés : valeur, nom pour l'IA, nom affiché, explication.
    pub const CHOICES: [(Self, &'static str, &'static str, &'static str); 3] = [
        (
            Self::Here,
            "here",
            "Dans la scène",
            "Le jeu prend la place de la scène",
        ),
        (
            Self::Beside,
            "beside",
            "À côté de la scène",
            "La scène reste modifiable pendant que le jeu tourne",
        ),
        (
            Self::Window,
            "window",
            "Dans sa fenêtre",
            "Sur ton deuxième écran si tu en as un ; la scène reste modifiable",
        ),
    ];

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        Self::CHOICES
            .iter()
            .find(|c| c.0 == self)
            .map_or("", |c| c.2)
    }

    /// Choix de ce nom.
    ///
    /// # Errors
    /// Nom inconnu ; le message donne ceux qui existent.
    pub fn parse(text: &str) -> Result<Self, String> {
        Self::CHOICES
            .iter()
            .find(|c| c.1 == text)
            .map(|c| c.0)
            .ok_or_else(|| {
                let known = Self::CHOICES.map(|c| c.1).join(", ");
                format!("place « {text} » inconnue, valeurs possibles : {known}")
            })
    }
}

/// Dernière place de la fenêtre du jeu, en pixels de l'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameWindow {
    /// Coin haut gauche.
    pub at: [i32; 2],
    /// Taille de l'intérieur.
    pub size: [u32; 2],
    /// Agrandie.
    #[serde(default)]
    pub maximized: bool,
    /// Plein écran (F11).
    #[serde(default)]
    pub fullscreen: bool,
}

impl EditorState {
    /// Place choisie, lue dans les préférences la première fois.
    pub fn play_place(&mut self) -> PlayPlace {
        let file = &self.recent_file;
        *self
            .play_place
            .get_or_insert_with(|| Prefs::load(&Prefs::file(file)).play_place)
    }

    /// Change la place du jeu, tout de suite si une partie tourne. L'interface l'enregistre dans
    /// les préférences.
    pub fn set_play_place(&mut self, place: PlayPlace) {
        self.play_place = Some(place);
    }

    /// Place du jeu en cours hors de la scène ; `None` : aucune partie, ou dans la scène.
    pub fn game_apart(&mut self) -> Option<PlayPlace> {
        if !self.snapshot_taken() {
            return None;
        }
        Some(self.play_place()).filter(|p| *p != PlayPlace::Here)
    }

    /// Le jeu tourne dans la vue de la scène, qui n'est donc pas modifiable à la souris.
    pub fn playing_in_scene(&mut self) -> bool {
        self.mode() == PlayMode::Playing && self.game_apart().is_none()
    }
}

//! Une partie jouée, telle qu'elle est envoyée au créateur.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Version du format d'une partie.
pub const SESSION_VERSION: u32 = 1;

/// Machine du joueur : ce qu'il faut pour comprendre les images par seconde, rien de plus.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Machine {
    /// Système (« windows », « linux », « macos »).
    pub os: String,
    /// Carte graphique.
    pub gpu: String,
    /// Fils du processeur.
    pub cpu_threads: u32,
    /// Définition de la fenêtre.
    pub resolution: [u32; 2],
}

/// Passage dans un niveau.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelVisit {
    /// Nom du niveau.
    pub name: String,
    /// Temps passé (s).
    pub seconds: f32,
    /// Le joueur l'a fini.
    #[serde(default)]
    pub finished: bool,
}

/// Images par seconde.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Fps {
    /// Moyenne.
    pub average: f32,
    /// Moyenne du pour cent d'images les plus lentes.
    pub low: f32,
}

/// Une partie, du lancement à la fermeture du jeu.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PlaySession {
    /// Version du format ([`SESSION_VERSION`]).
    pub version: u32,
    /// Numéro au hasard de la partie : un second envoi remplace le premier.
    pub id: String,
    /// Numéro au hasard du joueur.
    pub player: String,
    /// Version du jeu.
    pub game_version: String,
    /// Début, arrondi à l'heure (secondes Unix).
    pub started: u64,
    /// Durée (s).
    pub seconds: f32,
    /// Machine.
    pub machine: Machine,
    /// Images par seconde.
    pub fps: Fps,
    /// Niveaux, dans l'ordre joué.
    pub levels: Vec<LevelVisit>,
    /// Le jeu s'est fermé normalement.
    #[serde(default)]
    pub closed: bool,
    /// Outils utilisés et combien de fois (éditeur du moteur seulement).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<String, u32>,
}

/// Bornes d'une partie reçue.
const MAX_LEVELS: usize = 1000;
const MAX_TEXT: usize = 120;
pub(crate) const MAX_TOOLS: usize = 500;

impl PlaySession {
    /// Vérifie une partie reçue par le réseau.
    ///
    /// # Errors
    /// Le champ en cause et sa limite.
    pub fn check(&self) -> Result<(), String> {
        if self.version != SESSION_VERSION {
            return Err(format!(
                "version {} de partie inconnue (attendue : {SESSION_VERSION})",
                self.version
            ));
        }
        for (what, id) in [("id", &self.id), ("player", &self.player)] {
            if !crate::is_hex(id, 32) {
                return Err(format!("« {what} » : 32 chiffres hexadécimaux attendus"));
            }
        }
        if self.levels.len() > MAX_LEVELS {
            return Err(format!("trop de niveaux ({MAX_LEVELS} au plus)"));
        }
        if self.tools.len() > MAX_TOOLS {
            return Err(format!("trop d'outils ({MAX_TOOLS} au plus)"));
        }
        let texts = [&self.game_version, &self.machine.os, &self.machine.gpu];
        if texts
            .into_iter()
            .chain(self.levels.iter().map(|l| &l.name))
            .chain(self.tools.keys())
            .any(|t| t.chars().count() > MAX_TEXT)
        {
            return Err(format!("texte trop long ({MAX_TEXT} caractères au plus)"));
        }
        let durations = self.levels.iter().map(|l| l.seconds).chain([
            self.seconds,
            self.fps.average,
            self.fps.low,
        ]);
        for x in durations {
            if !x.is_finite() || !(0.0..=1e7).contains(&x) {
                return Err(format!("durée ou mesure hors limites : {x}"));
            }
        }
        Ok(())
    }
}

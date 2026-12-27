//! Les défauts que le testeur sait reconnaître, et ce qu'il en dit.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::player::Player;
use crate::press::Moves;

/// Gravité, de la pire à la plus légère.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Empêche de finir ou de continuer le jeu.
    Blocking,
    /// Gâche la partie.
    Serious,
    /// Se remarque, sans gêner.
    Minor,
}

impl Severity {
    /// Mot affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Blocking => "Bloquant",
            Self::Serious => "Gênant",
            Self::Minor => "Léger",
        }
    }
}

/// Sorte de défaut.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Une partie du moteur ou du jeu s'arrête, ou une position devient impossible.
    Crash,
    /// Un objectif que personne n'arrive à remplir.
    Impossible,
    /// Un endroit d'où l'on ne ressort pas.
    Trap,
    /// Plus aucun bouton ne fait bouger le joueur.
    Stuck,
    /// Le joueur tombe sans fin.
    EndlessFall,
    /// Le joueur sort du monde.
    OffMap,
    /// Un décor se traverse alors que ses semblables arrêtent le joueur.
    Hole,
    /// Une erreur dans un script.
    ScriptError,
    /// Le jeu ralentit.
    Slow,
    /// La difficulté monte trop vite.
    TooHard,
    /// Recommencer ne remet pas tout à zéro.
    BadRestart,
    /// Un bouton prévu ne fait rien.
    DeadButton,
    /// Une image ou un modèle manque.
    MissingImage,
    /// Un son manque.
    MissingSound,
    /// Un texte est coupé ou en recouvre un autre.
    CutText,
    /// Un texte affiche une valeur de programme.
    BrokenText,
}

impl Kind {
    /// Gravité.
    #[must_use]
    pub fn severity(self) -> Severity {
        match self {
            Self::Crash | Self::Impossible | Self::Trap | Self::Stuck | Self::EndlessFall => {
                Severity::Blocking
            }
            Self::OffMap
            | Self::Hole
            | Self::ScriptError
            | Self::Slow
            | Self::TooHard
            | Self::BadRestart => Severity::Serious,
            Self::DeadButton
            | Self::MissingImage
            | Self::MissingSound
            | Self::CutText
            | Self::BrokenText => Severity::Minor,
        }
    }

    /// Nom simple.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Crash => "Plantage",
            Self::Impossible => "Objectif impossible",
            Self::Trap => "Piège sans sortie",
            Self::Stuck => "Joueur coincé",
            Self::EndlessFall => "Chute sans fin",
            Self::OffMap => "Sortie du monde",
            Self::Hole => "Trou dans le décor",
            Self::ScriptError => "Erreur de script",
            Self::Slow => "Ralentissement",
            Self::TooHard => "Difficulté trop brutale",
            Self::BadRestart => "Partie mal recommencée",
            Self::DeadButton => "Bouton sans effet",
            Self::MissingImage => "Image absente",
            Self::MissingSound => "Son absent",
            Self::CutText => "Texte coupé",
            Self::BrokenText => "Texte incorrect",
        }
    }
}

/// Un défaut soupçonné pendant une partie. Il n'est annoncé que s'il revient quand on refait les
/// mêmes gestes.
#[derive(Debug, Clone)]
pub struct Suspect {
    /// Sorte.
    pub kind: Kind,
    /// Ce qui distingue ce défaut des autres de la même sorte.
    pub key: String,
    /// Où est le joueur.
    pub place: Option<Vec3>,
    /// Objet en cause.
    pub about: Option<u64>,
    /// Ce qui arrive, en une phrase.
    pub what: String,
    /// Cause probable.
    pub cause: String,
    /// Gestes depuis le départ, jusqu'au défaut.
    pub moves: Moves,
    /// Qui l'a trouvé.
    pub player: Player,
}

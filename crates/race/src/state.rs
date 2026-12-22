//! Composants vivants d'une partie : phase, progression de chaque voiture, affichage, caméra.

use bevy_ecs::component::Component;
use se_ecs::{ComponentRegistry, DriveView, EcsError};
use serde::{Deserialize, Serialize};

use crate::settings::{RaceGame, TrackPoint};

/// Élément calculé d'après le tracé : remplacé quand la route change.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RacePiece {
    /// Sorte de morceau.
    pub kind: PieceKind,
    /// Rayon solide au sol (m) d'un décor, 0 : on passe au travers.
    #[serde(skip_serializing_if = "is_zero")]
    pub solid: f32,
    /// Empreinte des réglages qui ont produit la route (sur le morceau `route`).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Sorte de morceau calculé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    /// Chaussée, lignes, glissières.
    Route,
    /// Relief.
    Terrain,
    /// Mer.
    Mer,
    /// Objet de décor.
    #[default]
    Decor,
}

/// Voiture de la grille ou de la circulation.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RaceCar {
    /// Place sur la grille (0 : le joueur en solo).
    pub slot: u32,
    /// Nom au classement.
    pub name: String,
    /// Voiture de la circulation : ne court pas.
    pub traffic: bool,
}

/// Étape de la partie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// Voitures sur la grille, menu affiché.
    #[default]
    Menu,
    /// Compte à rebours.
    Countdown,
    /// Partie en cours.
    Racing,
    /// Résultats.
    Finished,
}

impl Phase {
    /// Nom en français, pour les messages.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Menu => "menu",
            Self::Countdown => "compte à rebours",
            Self::Racing => "en course",
            Self::Finished => "terminée",
        }
    }
}

/// Partie en cours, sur l'entité du jeu.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RaceState {
    /// Étape.
    pub phase: Phase,
    /// Temps passé dans cette étape (s).
    pub clock: f32,
    /// La voiture du joueur est conduite par l'IA.
    pub autopilot: bool,
    /// Partie suspendue (menu de pause).
    pub paused: bool,
    /// Poursuite : temps passé coincé près d'un poursuivant (s).
    pub caught: f32,
    /// Poursuite : le joueur a gagné.
    pub escaped: bool,
    /// Touches « replacer » (1) et « caméra » (2) tenues au tick d'avant.
    pub held: u8,
}

/// Progression d'une voiture.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RaceProgress {
    /// Distance le long de la route (m depuis le départ).
    pub s: f32,
    /// Écart au milieu de la route (m).
    pub lateral: f32,
    /// Distance parcourue depuis la ligne (négative sur la grille).
    pub travelled: f32,
    /// Tours finis.
    pub laps: u32,
    /// Heure de début du tour en cours (s).
    pub lap_start: f32,
    /// Dernier tour (s), 0 : aucun.
    pub last_lap: f32,
    /// Meilleur tour (s), 0 : aucun.
    pub best_lap: f32,
    /// Temps à l'arrivée (s), 0 : pas arrivée.
    pub finish: f32,
    /// Place au classement (1 : première).
    pub rank: u32,
    /// Points de dérapage.
    pub score: f32,
    /// Temps passé bloquée ou hors de la route (s).
    pub lost: f32,
    /// Temps à contresens (s).
    pub wrong: f32,
    /// Replacée sur la route.
    pub respawns: u32,
    /// Conduite par un humain.
    pub human: bool,
    /// Mémoire du volant du pilote automatique.
    pub debt: f32,
}

/// Textes et valeurs lus par l'affichage en jeu (`Course.RaceHud.speed`…).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RaceHud {
    /// Titre du jeu.
    pub title: String,
    /// Résumé du jeu, au menu.
    pub subtitle: String,
    /// Vitesse (km/h).
    pub speed: u32,
    /// Vitesse, de 0 à 100 de la vitesse maximale.
    pub speed_percent: f32,
    /// Vitesse maximale du cadran (km/h).
    pub speed_max: u32,
    /// Régime (tr/min).
    pub rpm: u32,
    /// Régime maximal du cadran (tr/min).
    pub rpm_max: u32,
    /// Début de la zone rouge (tr/min).
    pub rpm_red: u32,
    /// Rapport (« R », « N », « 1 »…).
    pub gear: String,
    /// Place (« 3 »).
    pub position: String,
    /// Nombre de voitures (« / 8 »).
    pub of: String,
    /// Tour (« Tour 2 / 3 »), distance, points ou temps restant selon le jeu.
    pub lap: String,
    /// Chronomètre.
    pub time: String,
    /// Meilleur tour.
    pub best: String,
    /// Grand message au centre (« 3 », « Partez ! », « Contresens »).
    pub message: String,
    /// Lignes du classement.
    pub standings: Vec<String>,
    /// Titre de l'écran de fin.
    pub result: String,
    /// Détail de l'écran de fin.
    pub result_detail: String,
}

/// Vue de la caméra de course.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CameraView {
    /// Derrière la voiture.
    #[default]
    Poursuite,
    /// Sur le capot.
    Capot,
    /// À la place du conducteur.
    Interieur,
    /// De haut, le nord en haut.
    Haut,
}

impl From<DriveView> for CameraView {
    fn from(view: DriveView) -> Self {
        match view {
            DriveView::Chase => Self::Poursuite,
            DriveView::Hood => Self::Capot,
            DriveView::Interior => Self::Interieur,
            DriveView::Top => Self::Haut,
        }
    }
}

impl From<CameraView> for DriveView {
    fn from(view: CameraView) -> Self {
        match view {
            CameraView::Poursuite => Self::Chase,
            CameraView::Capot => Self::Hood,
            CameraView::Interieur => Self::Interior,
            CameraView::Haut => Self::Top,
        }
    }
}

impl CameraView {
    /// Vue suivante (touche C).
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Poursuite => Self::Capot,
            Self::Capot => Self::Interieur,
            Self::Interieur => Self::Haut,
            Self::Haut => Self::Poursuite,
        }
    }
}

/// Caméra qui suit la voiture du joueur. Posée sur l'entité qui porte `Camera3d`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RaceCamera {
    /// Vue.
    pub view: CameraView,
    /// Distance derrière la voiture (m).
    pub distance: f32,
    /// Hauteur au-dessus de la voiture (m).
    pub height: f32,
    /// Lacet de la voiture suivie (degrés), tenu par le moteur.
    #[serde(skip_serializing_if = "is_zero")]
    pub yaw: f32,
}

impl Default for RaceCamera {
    fn default() -> Self {
        Self {
            view: CameraView::default(),
            distance: 6.2,
            height: 2.3,
            yaw: 0.0,
        }
    }
}

/// Enregistre les composants des jeux de voiture. Sans effet si déjà fait.
///
/// # Errors
/// Nom de composant déjà pris.
pub fn register_race_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("RaceGame") {
        return Ok(());
    }
    registry.register::<RaceGame>("RaceGame")?;
    registry.register::<TrackPoint>("TrackPoint")?;
    registry.register::<RacePiece>("RacePiece")?;
    registry.register::<RaceCar>("RaceCar")?;
    registry.register::<RaceState>("RaceState")?;
    registry.register::<RaceProgress>("RaceProgress")?;
    registry.register::<RaceHud>("RaceHud")?;
    registry.register::<RaceCamera>("RaceCamera")
}

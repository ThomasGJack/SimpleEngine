//! Composants ECS de Sillage : relecture, enregistrement, obstacles.

use bevy_ecs::prelude::Component;
use se_ecs::{ComponentRegistry, EcsError};
use se_vehicle::VehicleState;
use serde::{Deserialize, Serialize};

use crate::{TrailKind, TrailSample};

/// Façon de rejouer un trajet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrailMode {
    /// Pose de chaque tick reprise à l'identique (toute entité).
    #[default]
    Exact,
    /// Véhicule : état de départ restauré puis entrées enregistrées rejouées dans la
    /// physique déterministe (le véhicule réagit aux chocs comme en vrai).
    Inputs,
    /// Mode mixte : suit le trajet à la vitesse enregistrée, s'écarte des obstacles
    /// (`TrailObstacle`) puis rejoint le trajet.
    Mixed,
}

impl TrailMode {
    /// Tous les modes.
    pub const ALL: [Self; 3] = [Self::Exact, Self::Inputs, Self::Mixed];

    /// Nom en texte.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Inputs => "inputs",
            Self::Mixed => "mixed",
        }
    }

    /// Lit un nom.
    ///
    /// # Errors
    /// Nom inconnu (la liste est dans le message).
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|m| m.name() == name)
            .ok_or_else(|| {
                format!(
                    "mode « {name} » inconnu ; modes : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }
}

/// Où en est une relecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrailStatus {
    /// Pas encore commencée (premier tick à venir).
    #[default]
    Waiting,
    /// Sur le trajet.
    Following,
    /// S'écarte d'un obstacle (mode mixte).
    Avoiding,
    /// Revient sur le trajet après un obstacle (mode mixte).
    Rejoining,
    /// Arrivée au bout (sans boucle).
    Finished,
    /// Trajet introuvable ou invalide (voir `message`).
    Error,
}

/// Rejoue un trajet `.setrail` sur l'entité, au pas fixe (serveur autoritaire : les
/// clients reçoivent les positions par la réplication habituelle).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrailPlayback {
    /// Fichier `.setrail`, relatif aux assets.
    pub trail: String,
    /// Façon de rejouer.
    pub mode: TrailMode,
    /// Recommence au début une fois au bout.
    #[serde(rename = "loop")]
    pub looped: bool,
    /// Ticks écoulés depuis le début.
    pub tick: u32,
    /// Mode mixte : distance parcourue le long du trajet (m).
    pub distance: f32,
    /// Mode mixte : écart latéral actuel (m, positif = à droite du trajet).
    pub lateral: f32,
    /// Mode mixte : demi-largeur de l'entité, ajoutée au rayon des obstacles (m).
    pub clearance: f32,
    /// Mode mixte : vitesse d'écart maximale (m/s).
    pub lateral_speed: f32,
    /// État.
    pub status: TrailStatus,
    /// Nombre d'obstacles évités depuis le début.
    pub avoided: u32,
    /// Erreur lisible (`status = error`).
    pub message: String,
}

impl Default for TrailPlayback {
    fn default() -> Self {
        Self {
            trail: String::new(),
            mode: TrailMode::Exact,
            looped: false,
            tick: 0,
            distance: 0.0,
            lateral: 0.0,
            clearance: 1.2,
            lateral_speed: 4.0,
            status: TrailStatus::Waiting,
            avoided: 0,
            message: String::new(),
        }
    }
}

impl TrailPlayback {
    /// Relecture de `trail` dans le mode donné.
    #[must_use]
    pub fn new(trail: &str, mode: TrailMode) -> Self {
        Self {
            trail: trail.to_owned(),
            mode,
            ..Self::default()
        }
    }
}

/// Enregistre la trajectoire de l'entité, un échantillon par tick (position, rotation,
/// vitesse, entrées de conduite tenues). Les échantillons restent en mémoire et sont
/// écrits par l'outil `trail_record_stop` (ou [`crate::finish_recording`]).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrailRecorder {
    /// Fichier `.setrail` à écrire, relatif aux assets.
    pub trail: String,
    /// Nom affiché du trajet.
    pub name: String,
    /// Ce qui est enregistré.
    pub kind: TrailKind,
    /// Plafond d'échantillons (défaut : 10 minutes à 20 Hz).
    pub max_samples: u32,
    /// Échantillons (jamais sauvegardés dans les scènes).
    #[serde(skip)]
    pub samples: Vec<TrailSample>,
    /// État du véhicule au premier échantillon.
    #[serde(skip)]
    pub start_state: Option<VehicleState>,
}

impl Default for TrailRecorder {
    fn default() -> Self {
        Self {
            trail: String::new(),
            name: String::new(),
            kind: TrailKind::Vehicle,
            max_samples: 12_000,
            samples: Vec::new(),
            start_state: None,
        }
    }
}

/// Obstacle que le mode mixte contourne (voiture garée, barrage, joueur…).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrailObstacle {
    /// Rayon (m).
    pub radius: f32,
}

impl Default for TrailObstacle {
    fn default() -> Self {
        Self { radius: 1.5 }
    }
}

/// Enregistre « TrailPlayback », « TrailRecorder » et « TrailObstacle ». Sans effet s'ils
/// le sont déjà.
///
/// # Errors
/// Nom déjà pris par un autre composant.
pub fn register_trail_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("TrailPlayback") {
        return Ok(());
    }
    registry.register::<TrailPlayback>("TrailPlayback")?;
    registry.register::<TrailRecorder>("TrailRecorder")?;
    registry.register::<TrailObstacle>("TrailObstacle")?;
    Ok(())
}

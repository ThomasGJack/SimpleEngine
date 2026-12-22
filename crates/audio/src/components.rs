//! Composants ECS de l'audio spatial, enregistrés sous leur nom pour les scènes et MCP :
//! `AudioListener`, `AudioEmitter`, `ReverbZone`, `AudioOccluder`, `MusicTrigger`.
//!
//! Chacun est placé par le `Transform3d` de son entité (ou par le `Transform` 2D, à z = 0).

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::{EntityRef, World};
use glam::{DVec3, Vec3};
use se_ecs::{Camera3d, ComponentRegistry, EcsError, Transform, Transform3d};
use serde::{Deserialize, Serialize};

use crate::acoustics::{Aabb, Acoustics, Listener, Obstacle, Zone, reverb_preset};

fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.0
}
fn default_max_distance() -> f32 {
    30.0
}
fn default_bus() -> String {
    "effects".to_owned()
}
fn default_preset() -> String {
    "room".to_owned()
}
fn default_radius() -> f32 {
    15.0
}

/// L'oreille du jeu (joueur local ou caméra). Sans auditeur, la caméra 3D sert d'oreille.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioListener {
    /// Auditeur actif (le premier actif est utilisé).
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Default for AudioListener {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Une source sonore placée dans le monde (radio, feu de camp, moteur…).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioEmitter {
    /// Son (.ogg / .wav) relatif aux assets.
    pub sound: String,
    /// Bus : `effects` (défaut), `music` ou `ui`.
    #[serde(default = "default_bus")]
    pub bus: String,
    /// Volume propre (0 à 1).
    #[serde(default = "one")]
    pub volume: f32,
    /// Joue en boucle (défaut) ou une seule fois.
    #[serde(default = "yes")]
    pub looping: bool,
    /// Volume plein en dessous de cette distance (m).
    #[serde(default = "one")]
    pub min_distance: f32,
    /// Silence au-delà de cette distance (m).
    #[serde(default = "default_max_distance")]
    pub max_distance: f32,
    /// `false` coupe la source sans la supprimer.
    #[serde(default = "yes")]
    pub playing: bool,
    /// Vitesse de lecture : 1 = normale, 2 = une octave plus haut (régime d'un moteur).
    #[serde(default = "one")]
    pub pitch: f32,
}

impl AudioEmitter {
    /// Source en boucle avec les réglages par défaut.
    #[must_use]
    pub fn new(sound: impl Into<String>) -> Self {
        Self {
            sound: sound.into(),
            bus: default_bus(),
            volume: 1.0,
            looping: true,
            min_distance: 1.0,
            max_distance: default_max_distance(),
            playing: true,
            pitch: 1.0,
        }
    }
}

/// Une pièce : la réverbération y suit un préréglage (`room`, `bathroom`, `hall`, `cave`…).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReverbZone {
    /// Taille totale de la pièce (m), centrée sur l'entité.
    pub size: Vec3,
    /// Préréglage de réverbération.
    #[serde(default = "default_preset")]
    pub preset: String,
    /// Part de son réverbéré (0 à 1) ; absent = celle du préréglage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mix: Option<f32>,
}

/// Matériaux d'obstacles et leur absorption (0 = transparent, 1 = bloque tout).
pub const OCCLUDER_MATERIALS: [(&str, f32); 7] = [
    ("open", 0.0),
    ("cloth", 0.25),
    ("glass", 0.35),
    ("wood", 0.55),
    ("door", 0.6),
    ("brick", 0.8),
    ("concrete", 0.9),
];

/// Un obstacle au son : mur, porte, cloison. Boîte centrée sur l'entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioOccluder {
    /// Taille totale (m).
    pub size: Vec3,
    /// Matériau (voir [`OCCLUDER_MATERIALS`]) ; défaut `brick`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Absorption explicite (0 à 1), prioritaire sur le matériau.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption: Option<f32>,
}

impl AudioOccluder {
    /// Absorption effective : explicite, sinon celle du matériau, sinon brique.
    ///
    /// # Errors
    /// Matériau inconnu : message avec la liste des matériaux.
    pub fn effective_absorption(&self) -> Result<f32, String> {
        if let Some(a) = self.absorption {
            return Ok(a.clamp(0.0, 1.0));
        }
        let material = self.material.as_deref().unwrap_or("brick");
        OCCLUDER_MATERIALS
            .iter()
            .find(|(m, _)| *m == material)
            .map(|(_, a)| *a)
            .ok_or_else(|| {
                format!(
                    "matériau « {material} » inconnu ; matériaux : {}",
                    OCCLUDER_MATERIALS
                        .iter()
                        .map(|(m, _)| *m)
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })
    }
}

/// Déclencheur de musique : quand l'auditeur est à moins de `radius` m, l'état musical
/// `state` est déclenché (ex. un ennemi porte `{"state": "combat", "radius": 15}`).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusicTrigger {
    /// État musical déclenché (défini dans `music.toml`).
    pub state: String,
    /// Distance de déclenchement (m).
    #[serde(default = "default_radius")]
    pub radius: f32,
}

/// Enregistre les composants audio dans le registre des scènes.
///
/// # Errors
/// [`EcsError::DuplicateName`] si l'un d'eux est déjà enregistré.
pub fn register_audio_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("AudioListener") {
        return Ok(());
    }
    registry.register::<AudioListener>("AudioListener")?;
    registry.register::<AudioEmitter>("AudioEmitter")?;
    registry.register::<ReverbZone>("ReverbZone")?;
    registry.register::<AudioOccluder>("AudioOccluder")?;
    registry.register::<MusicTrigger>("MusicTrigger")
}

/// Position et direction « droite » d'une entité (Transform3d, sinon Transform 2D à z = 0).
#[must_use]
pub fn entity_pose(entity: &EntityRef<'_>) -> Option<(Vec3, Vec3)> {
    entity_pose_from(entity, DVec3::ZERO)
}

/// Comme [`entity_pose`], position mesurée depuis le point `origin` du monde : exacte aussi à
/// 100 km du centre.
#[must_use]
pub fn entity_pose_from(entity: &EntityRef<'_>, origin: DVec3) -> Option<(Vec3, Vec3)> {
    if let Some(t) = entity.get::<Transform3d>() {
        let right = t.forward().cross(Vec3::Y).normalize_or(Vec3::X);
        return Some((t.seen_from(origin).translation, right));
    }
    entity.get::<Transform>().map(|t| {
        let at = t.translation.extend(0.0).as_dvec3() - origin;
        (at.as_vec3(), Vec3::X)
    })
}

fn entity_scale(entity: &EntityRef<'_>) -> Vec3 {
    entity
        .get::<Transform3d>()
        .map_or(Vec3::ONE, |t| t.scale.abs())
}

fn entity_label(world: &World, entity: Entity, fallback: &str) -> String {
    world
        .get::<se_ecs::Name>(entity)
        .map_or_else(|| fallback.to_owned(), |n| n.0.clone())
}

/// L'auditeur du monde : premier `AudioListener` actif, sinon la caméra 3D, sinon l'origine.
#[must_use]
pub fn find_listener(world: &World) -> Listener {
    listener_entity(world)
        .and_then(|e| entity_pose(&e))
        .map_or(NO_LISTENER, |(position, right)| Listener {
            position,
            right,
        })
}

/// Point du monde où se trouve l'auditeur, et l'auditeur mesuré depuis ce point.
#[must_use]
pub fn local_listener(world: &World) -> (DVec3, Listener) {
    let Some(entity) = listener_entity(world) else {
        return (DVec3::ZERO, NO_LISTENER);
    };
    let origin = entity.get::<Transform3d>().map_or_else(
        || {
            entity
                .get::<Transform>()
                .map_or(DVec3::ZERO, |t| t.translation.extend(0.0).as_dvec3())
        },
        Transform3d::position,
    );
    let right = entity_pose(&entity).map_or(Vec3::X, |(_, right)| right);
    (
        origin,
        Listener {
            position: Vec3::ZERO,
            right,
        },
    )
}

/// Auditeur d'un monde qui n'a ni `AudioListener` ni caméra 3D.
const NO_LISTENER: Listener = Listener {
    position: Vec3::ZERO,
    right: Vec3::X,
};

fn listener_entity(world: &World) -> Option<EntityRef<'_>> {
    let mut fallback = None;
    for e in world.iter_entities() {
        if !e.contains::<Transform3d>() && !e.contains::<Transform>() {
            continue;
        }
        if e.get::<AudioListener>().is_some_and(|l| l.enabled) {
            return Some(e);
        }
        if fallback.is_none() && e.contains::<Camera3d>() {
            fallback = Some(e);
        }
    }
    fallback
}

/// Construit la scène acoustique (pièces + obstacles) depuis le monde.
/// Les composants invalides sont ignorés et décrits dans la liste d'avertissements.
#[must_use]
pub fn collect_acoustics(world: &World) -> (Acoustics, Vec<String>) {
    collect_acoustics_from(world, DVec3::ZERO)
}

/// Comme [`collect_acoustics`], positions mesurées depuis le point `origin` du monde.
#[must_use]
pub fn collect_acoustics_from(world: &World, origin: DVec3) -> (Acoustics, Vec<String>) {
    let mut acoustics = Acoustics::default();
    let mut warnings = Vec::new();
    for e in world.iter_entities() {
        let Some((position, _)) = entity_pose_from(&e, origin) else {
            if e.contains::<ReverbZone>() || e.contains::<AudioOccluder>() {
                warnings.push(format!(
                    "entité {:?} : ReverbZone/AudioOccluder sans Transform3d ni Transform, ignoré",
                    e.id()
                ));
            }
            continue;
        };
        let scale = entity_scale(&e);
        if let Some(zone) = e.get::<ReverbZone>() {
            match reverb_preset(&zone.preset) {
                Ok(mut reverb) => {
                    if let Some(mix) = zone.mix {
                        reverb.mix = mix.clamp(0.0, 1.0);
                    }
                    acoustics.zones.push(Zone {
                        name: entity_label(world, e.id(), &zone.preset),
                        bounds: Aabb::new(position, zone.size * scale),
                        reverb,
                    });
                }
                Err(err) => warnings.push(err.to_string()),
            }
        }
        if let Some(occ) = e.get::<AudioOccluder>() {
            match occ.effective_absorption() {
                Ok(absorption) => acoustics.obstacles.push(Obstacle {
                    bounds: Aabb::new(position, occ.size * scale),
                    absorption,
                }),
                Err(err) => warnings.push(err),
            }
        }
    }
    (acoustics, warnings)
}

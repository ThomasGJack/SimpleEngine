//! Composants ECS de l'audio spatial, enregistrés sous leur nom pour les scènes et MCP :
//! `AudioListener`, `AudioEmitter`, `ReverbZone`, `AudioOccluder`, `MusicTrigger`.
//!
//! Chacun est placé par le `Transform3d` de son entité (ou par le `Transform` 2D, à z = 0).

use glam::{DVec3, Quat, Vec2, Vec3};
use se_command::MatterLibrary;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::{EntityRef, World};
use se_ecs::{
    Camera3d, ComponentRegistry, EcsError, RealMaterial, Transform, Transform3d, Water,
    local_origin, root_of,
};
use se_matter::Library;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3d, RigidBody3d};
use serde::{Deserialize, Serialize};

use crate::acoustics::{Aabb, Acoustics, Listener, Obstacle, WaterVolume, Zone, reverb_preset};
use crate::geometry::{Block, is_usable};
use crate::surface::{DOOR_GAP, Surface};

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
    /// Ce qu'on lit à l'écran quand le joueur demande la légende des sons : texte ou clé de
    /// traduction (`@son.porte`). Absent : le nom du fichier ; vide : jamais montré.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caption: Option<String>,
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
            caption: None,
        }
    }
}

/// Préréglage d'une pièce dont la réverbération est calculée depuis ses murs.
pub const AUTO_PRESET: &str = "auto";

/// Une pièce : la réverbération y suit un préréglage (`room`, `bathroom`, `hall`, `cave`…), ou
/// est calculée depuis la forme et la matière de ses murs avec `auto`. Sans `ReverbZone`, elle
/// est toujours calculée.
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

/// Matières d'obstacles (`AudioOccluder.material`), de la plus légère à la plus lourde. La
/// part de son bloquée suit la masse : voir [`Surface::named`].
pub const OCCLUDER_MATERIALS: [&str; 7] = [
    "open", "cloth", "glass", "wood", "door", "brick", "concrete",
];

/// Un obstacle au son : mur, porte, cloison. Boîte centrée sur l'entité, tournée avec elle.
///
/// Facultatif : les `Collider3d` fixes en forme de mur arrêtent déjà le son, selon leur
/// `RealMaterial`. Il sert à choisir une autre matière, ou à un mur sans collision.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioOccluder {
    /// Taille totale (m).
    pub size: Vec3,
    /// Matière (voir [`OCCLUDER_MATERIALS`]) ; défaut : `RealMaterial` de l'entité, sinon
    /// `brick`. L'épaisseur est le plus petit côté de `size`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Part bloquée à 500 Hz (0 à 1), prioritaire sur la matière.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub absorption: Option<f32>,
    /// Hauteur du jour sous la porte (m) : le son s'y glisse. Défaut : 2 mm pour `door`, rien
    /// pour le reste.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gap: Option<f32>,
}

impl AudioOccluder {
    /// Paroi obtenue pour un obstacle de cette épaisseur et de cette hauteur ; `None` s'il
    /// laisse tout passer.
    ///
    /// # Errors
    /// Matière inconnue : message avec la liste.
    pub fn surface(
        &self,
        real: Option<(&Library, &RealMaterial)>,
        thickness: f32,
        height: f32,
    ) -> Result<Option<Surface>, String> {
        let surface = if let Some(material) = &self.material
            && self.absorption.is_none()
        {
            if material == "open" {
                return Ok(None);
            }
            Surface::named(material, thickness).ok_or_else(|| {
                format!(
                    "matière d'obstacle « {material} » inconnue ; matières : {}",
                    OCCLUDER_MATERIALS.join(", ")
                )
            })?
        } else if let Some((library, real)) = real {
            let material = library
                .material(&real.material)
                .map_err(|e| e.to_string())?;
            Surface::real(library, material, thickness)
        } else if let Some(absorption) = self.absorption {
            if absorption <= 0.0 {
                return Ok(None);
            }
            Surface::blocking(absorption)
        } else {
            Surface::named("brick", thickness).unwrap_or_else(Surface::plain)
        };
        let door = self.material.as_deref() == Some("door");
        let gap = self.gap.unwrap_or(if door { DOOR_GAP } else { 0.0 });
        Ok(Some(surface.with_leak(gap.max(0.0) / height.max(0.1))))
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
    registry.register::<crate::contact::ContactSound>("ContactSound")?;
    registry.register::<crate::motor::EngineSound>("EngineSound")?;
    registry.register::<crate::horn::Horn>("Horn")?;
    registry.register::<MusicTrigger>("MusicTrigger")
}

/// Position et direction « droite » d'une entité (Transform3d, sinon Transform 2D à z = 0).
#[must_use]
pub fn entity_pose(entity: &EntityRef<'_>) -> Option<(Vec3, Vec3)> {
    entity_pose_from(entity, DVec3::ZERO)
}

/// Comme [`entity_pose`], position mesurée depuis le point `origin` du monde : elle reste
/// précise loin du centre (phase 113).
#[must_use]
pub fn entity_pose_from(entity: &EntityRef<'_>, origin: DVec3) -> Option<(Vec3, Vec3)> {
    if let Some(t) = entity.get::<Transform3d>() {
        let right = t.forward().cross(Vec3::Y).normalize_or(Vec3::X);
        return Some((t.seen_from(origin).translation, right));
    }
    entity
        .get::<Transform>()
        .map(|t| (t.translation.extend(0.0) - origin.as_vec3(), Vec3::X))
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

/// Entités qui portent `C`, sans parcourir tout le monde.
pub(crate) fn holders<C: Component>(world: &World) -> Vec<EntityRef<'_>> {
    world
        .try_query::<(Entity, &C)>()
        .map(|mut q| q.iter(world).map(|(e, _)| world.entity(e)).collect())
        .unwrap_or_default()
}

fn listener_at(entity: &EntityRef<'_>, origin: DVec3) -> Option<Listener> {
    let (position, right) = entity_pose_from(entity, origin).filter(|(p, _)| is_usable(*p))?;
    let Some(t) = entity.get::<Transform3d>() else {
        return Some(Listener::flat(position));
    };
    Some(Listener {
        forward: t.forward().normalize_or(Vec3::NEG_Z),
        ..Listener::new(position, right)
    })
}

/// L'auditeur du monde et son entité : premier `AudioListener` actif, sinon la caméra 3D, sinon
/// l'origine.
#[must_use]
pub fn find_listener_entity(world: &World) -> (Option<Entity>, Listener) {
    listener_from(world, |_| DVec3::ZERO)
        .map_or((None, Listener::new(Vec3::ZERO, Vec3::X)), |(e, _, l)| {
            (Some(e), l)
        })
}

/// Comme [`find_listener_entity`], avec le point du monde d'où mesurer les positions pour
/// qu'elles restent précises loin du centre ([`se_ecs::local_origin`]) ; l'auditeur rendu est
/// déjà mesuré depuis ce point.
#[must_use]
pub fn local_listener(world: &World) -> (DVec3, Option<Entity>, Listener) {
    listener_from(world, local_origin).map_or(
        (DVec3::ZERO, None, Listener::new(Vec3::ZERO, Vec3::X)),
        |(e, origin, l)| (origin, Some(e), l),
    )
}

fn listener_from(
    world: &World,
    origin_of: impl Fn(DVec3) -> DVec3,
) -> Option<(Entity, DVec3, Listener)> {
    let place = |e: &EntityRef<'_>| {
        let origin = origin_of(
            e.get::<Transform3d>()
                .map_or(DVec3::ZERO, Transform3d::position),
        );
        Some((e.id(), origin, listener_at(e, origin)?))
    };
    let ears = holders::<AudioListener>(world);
    let active = ears
        .iter()
        .filter(|e| e.get::<AudioListener>().is_some_and(|l| l.enabled))
        .find_map(place);
    active.or_else(|| {
        let cameras = holders::<Camera3d>(world);
        cameras.iter().find_map(|e| {
            let (id, origin, mut listener) = place(e)?;
            // Une caméra peut viser un point au lieu de suivre sa rotation.
            if let Some(target) = e.get::<Camera3d>().and_then(|c| c.target) {
                let target = (target.as_dvec3() - origin).as_vec3();
                let look = (target - listener.position).normalize_or(listener.forward);
                listener.forward = look;
                listener.right = look.cross(Vec3::Y).normalize_or(listener.right);
            }
            Some((id, origin, listener))
        })
    })
}

/// L'auditeur du monde.
#[must_use]
pub fn find_listener(world: &World) -> Listener {
    find_listener_entity(world).1
}

/// Construit la scène acoustique (pièces, murs, eau) depuis le monde.
/// Les composants invalides sont ignorés et décrits dans la liste d'avertissements.
#[must_use]
pub fn collect_acoustics(world: &World) -> (Acoustics, Vec<String>) {
    let mut acoustics = Acoustics::default();
    let warnings = refresh_acoustics(world, &mut acoustics);
    (acoustics, warnings)
}

/// Met à jour une scène acoustique ; rien n'est recalculé si aucun mur n'a bougé.
#[must_use]
pub fn refresh_acoustics(world: &World, acoustics: &mut Acoustics) -> Vec<String> {
    refresh_acoustics_from(world, acoustics, DVec3::ZERO)
}

/// Comme [`refresh_acoustics`], positions mesurées depuis le point `origin` du monde.
#[must_use]
pub fn refresh_acoustics_from(
    world: &World,
    acoustics: &mut Acoustics,
    origin: DVec3,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut zones = collect_zones(world, origin, &mut warnings);
    let waters = holders::<Water>(world)
        .iter()
        .filter_map(|e| {
            let t = e.get::<Transform3d>()?;
            let half = Vec2::from(e.get::<Water>()?.size) * 0.5;
            Some(WaterVolume {
                center: t.seen_from(origin).translation,
                half: half * Vec2::new(t.scale.x, t.scale.z).abs(),
            })
        })
        .collect();
    let waters = with_real_waters(world, origin, waters);
    let mut obstacles = collect_obstacles(world, origin, &mut warnings);
    // Une échelle ou une position illisible ferait échouer le calcul de tous les sons.
    obstacles.retain(|o| o.block.is_usable());
    zones.retain(|z| is_usable(z.bounds.center) && is_usable(z.bounds.half));
    if acoustics.same_walls(&obstacles) {
        acoustics.set_zones(zones, waters);
    } else {
        *acoustics = Acoustics::new(zones, obstacles, waters);
    }
    warnings
}

/// Ajoute l'eau qui coule et celle des cuves (phases 153 et 161) là où quelqu'un écoute et où un
/// son est joué : leur surface change d'un endroit et d'un instant à l'autre.
fn with_real_waters(
    world: &World,
    origin: DVec3,
    mut waters: Vec<WaterVolume>,
) -> Vec<WaterVolume> {
    /// Demi-côté (m) de l'eau retenue autour d'un point.
    const AROUND: f32 = 0.05;
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return waters;
    };
    let ear = find_listener(world).position;
    let sources = holders::<AudioEmitter>(world)
        .into_iter()
        .filter_map(|e| entity_pose(&e))
        .map(|(p, _)| p);
    for p in std::iter::once(ear).chain(sources) {
        let place = (p.as_dvec3() - origin).as_vec3();
        if waters.iter().any(|w| w.contains(place)) {
            continue;
        }
        if let Some(water) = physics.water_at(p).filter(|w| w.surface > p.y) {
            waters.push(WaterVolume {
                center: place.with_y((f64::from(water.surface) - origin.y) as f32),
                half: Vec2::splat(AROUND),
            });
        }
    }
    waters
}

fn unplaced(entity: Entity, what: &str) -> String {
    format!("entité {entity:?} : {what} sans Transform3d ni Transform, ignoré")
}

fn collect_zones(world: &World, origin: DVec3, warnings: &mut Vec<String>) -> Vec<Zone> {
    let mut zones = Vec::new();
    for e in holders::<ReverbZone>(world) {
        let Some(zone) = e.get::<ReverbZone>() else {
            continue;
        };
        let Some((position, _)) = entity_pose_from(&e, origin) else {
            warnings.push(unplaced(e.id(), "ReverbZone"));
            continue;
        };
        let reverb = if zone.preset == AUTO_PRESET {
            None
        } else {
            match reverb_preset(&zone.preset) {
                Ok(mut reverb) => {
                    if let Some(mix) = zone.mix {
                        reverb.mix = mix.clamp(0.0, 1.0);
                    }
                    Some(reverb)
                }
                Err(err) => {
                    warnings.push(err.to_string());
                    continue;
                }
            }
        };
        zones.push(Zone {
            name: entity_label(world, e.id(), &zone.preset),
            bounds: Aabb::new(position, zone.size * entity_scale(&e)),
            reverb,
        });
    }
    zones
}

/// Taille à partir de laquelle un collider compte comme un mur : une caisse ou une chaise ne
/// cachent pas le son.
const WALL_SIDE: f32 = 1.0;

/// `true` si un obstacle de cette taille (m) arrête le son : au moins 1 m sur deux côtés.
#[must_use]
pub fn is_wall(size: Vec3) -> bool {
    size.to_array().iter().filter(|s| **s >= WALL_SIDE).count() >= 2
}

fn collect_obstacles(world: &World, origin: DVec3, warnings: &mut Vec<String>) -> Vec<Obstacle> {
    let project = world.get_resource::<MatterLibrary>().map(|l| &l.0);
    let library = || project.or_else(|| Library::builtin().ok());
    let mut obstacles = Vec::new();
    for e in holders::<AudioOccluder>(world) {
        let Some(occluder) = e.get::<AudioOccluder>() else {
            continue;
        };
        let Some((position, _)) = entity_pose_from(&e, origin) else {
            warnings.push(unplaced(e.id(), "AudioOccluder"));
            continue;
        };
        let rotation = e
            .get::<Transform3d>()
            .map_or(Quat::IDENTITY, Transform3d::quat);
        let block = Block::new(position, occluder.size * entity_scale(&e), rotation);
        let real = e
            .get::<RealMaterial>()
            .and_then(|real| Some((library()?, real)));
        let height = block.bounds().half.y * 2.0;
        match occluder.surface(real, block.thickness(), height) {
            Ok(Some(surface)) => obstacles.push(Obstacle {
                owner: Some(root_of(world, e.id())),
                ..Obstacle::new(block, surface)
            }),
            Ok(None) => {}
            Err(err) => warnings.push(err),
        }
    }
    for e in holders::<Collider3d>(world) {
        let (Some(collider), Some(t)) = (e.get::<Collider3d>(), e.get::<Transform3d>()) else {
            continue;
        };
        let ColliderShape3d::Box { half_extents } = collider.shape else {
            continue;
        };
        let moves = e
            .get::<RigidBody3d>()
            .is_some_and(|b| b.kind == BodyKind::Dynamic);
        let size = half_extents * 2.0 * t.scale.abs();
        if collider.sensor || moves || !is_wall(size) || e.contains::<AudioOccluder>() {
            continue;
        }
        let block = Block::new(
            t.seen_from(origin).translation + t.quat() * (collider.offset * t.scale),
            size,
            t.quat(),
        );
        let real = e.get::<RealMaterial>().and_then(|real| {
            let library = library()?;
            let material = library.material(&real.material).ok()?;
            Some(Surface::real(library, material, block.thickness()))
        });
        obstacles.push(Obstacle {
            owner: Some(root_of(world, e.id())),
            explicit: false,
            ..Obstacle::new(block, real.unwrap_or_else(Surface::plain))
        });
    }
    if let Some(physics) = world.get_resource::<Physics3d>() {
        for (owner, center, half, rotation) in physics.static_boxes() {
            if is_wall(half * 2.0) {
                obstacles.push(Obstacle {
                    block: Block::new((center - origin).as_vec3(), half * 2.0, rotation),
                    surface: Surface::plain(),
                    owner: Some(owner),
                    explicit: false,
                });
            }
        }
    }
    obstacles
}

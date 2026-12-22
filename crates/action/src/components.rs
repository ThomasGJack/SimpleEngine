//! Objet à ramasser, et recherche de ce qu'un joueur a sous la main. Les mêmes distances sont
//! calculées chez le joueur (pour choisir) et au serveur (pour vérifier).

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_ecs::{ComponentRegistry, EcsError, Transform, Transform3d};
use se_nav::NavDoor;
use se_net::NetId;
use se_xr::{Grabbable, Held, HoldSlot, USE_REACH};
use serde::{Deserialize, Serialize};

/// Objet posé dans le monde que « use » met dans l'inventaire.
/// `{"Pickup": {"item": "pain", "count": 1}}`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Pickup {
    /// Objet (une définition de `items.json` des ressources).
    pub item: String,
    /// Quantité.
    pub count: u32,
    /// Portée (m) depuis le haut du corps.
    pub reach: f32,
}

impl Default for Pickup {
    fn default() -> Self {
        Self {
            item: String::new(),
            count: 1,
            reach: USE_REACH,
        }
    }
}

/// Composants à ajouter au `ReplicationRegistry` du serveur : le client choisit et prédit avec.
pub const ACTION_REPLICATED: [&str; 5] = ["NavDoor", "Pickup", "Grabbable", "Weapon", "HitBody"];

/// Enregistre `Pickup`, et les composants des portes, des objets saisis et des armes s'ils ne
/// le sont pas encore.
///
/// # Errors
/// Nom déjà pris par un autre composant.
pub fn register_action_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("Pickup") {
        registry.register::<Pickup>("Pickup")?;
    }
    se_nav::register_nav_components(registry)?;
    se_xr::register_xr_components(registry)?;
    if !registry.contains("Weapon") {
        se_combat::register_components(registry)?;
    }
    Ok(())
}

/// Ce que « use » peut faire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// Porte ; `open` si elle est ouverte ou en train de s'ouvrir.
    Door {
        /// Ouverte.
        open: bool,
        /// Verrouillée.
        locked: bool,
    },
    /// Objet à ramasser.
    Pickup,
    /// Objet à prendre dans ses bras.
    Grab,
}

/// Objet utilisable.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Target {
    /// Entité.
    pub entity: Entity,
    /// Identifiant réseau (0 dans un monde sans réseau).
    pub net_id: u32,
    /// Sorte.
    pub kind: TargetKind,
    /// Portée (m).
    pub reach: f32,
}

/// Position d'une entité, en 3D ou dans le plan 2D `(x, −y)`.
#[must_use]
pub(crate) fn position_of(world: &World, entity: Entity) -> Option<Vec3> {
    if let Some(t) = world.get::<Transform3d>(entity) {
        return Some(t.translation);
    }
    let t = world.get::<Transform>(entity)?;
    Some(Vec3::new(t.translation.x, 0.0, -t.translation.y))
}

/// Point d'où un avatar atteint les objets : le haut de son corps en 3D, son centre en 2D.
#[must_use]
pub fn chest_of(world: &World, avatar: Entity) -> Option<Vec3> {
    let up = if world.get::<Transform3d>(avatar).is_some() {
        Vec3::Y
    } else {
        Vec3::ZERO
    };
    position_of(world, avatar).map(|p| p + up)
}

/// Distance (m) de `from` à l'objet : au battant fermé pour une porte, au centre sinon.
#[must_use]
pub fn target_distance(world: &World, entity: Entity, from: Vec3) -> Option<f32> {
    if let (Some(door), Some(t)) = (
        world.get::<NavDoor>(entity),
        world.get::<Transform3d>(entity),
    ) {
        let rest = door.rest_of(t);
        let local = Quat::from_rotation_y(-rest[3].to_radians())
            * (from - Vec3::new(rest[0], rest[1], rest[2]));
        let nearest = local.clamp(-door.half_extents, door.half_extents);
        return Some(local.distance(nearest));
    }
    position_of(world, entity).map(|p| p.distance(from))
}

/// Tout ce qui est utilisable dans le monde, dans l'ordre des identifiants. Un objet porté par
/// un joueur PC n'en fait pas partie ; tendu par une main VR, si.
pub fn targets(world: &mut World) -> Vec<Target> {
    let mut query = world.query::<(
        Entity,
        Option<&NetId>,
        Option<&NavDoor>,
        Option<&Pickup>,
        Option<&Grabbable>,
        Option<&Held>,
    )>();
    let mut list: Vec<Target> = query
        .iter(world)
        .filter_map(|(entity, id, door, pickup, grab, held)| {
            let (kind, reach) = if let Some(d) = door {
                let kind = TargetKind::Door {
                    open: d.latched || d.open > 0.5,
                    locked: d.locked,
                };
                (kind, USE_REACH)
            } else if let Some(p) = pickup {
                (TargetKind::Pickup, p.reach)
            } else {
                let grab = grab?;
                if held.is_some_and(|h| h.slot == HoldSlot::Carry) {
                    return None;
                }
                (TargetKind::Grab, USE_REACH + grab.reach)
            };
            Some(Target {
                entity,
                net_id: id.map_or(0, |id| id.0),
                kind,
                reach,
            })
        })
        .collect();
    list.sort_by_key(|t| (t.net_id, t.entity));
    list
}

/// Objet utilisable le plus proche de `from`, à sa portée, parmi ceux que `usable` garde.
pub fn nearest_target(
    world: &mut World,
    from: Vec3,
    usable: &dyn Fn(&Target) -> bool,
) -> Option<Target> {
    targets(world)
        .into_iter()
        .filter(usable)
        .filter_map(|t| {
            let d = target_distance(world, t.entity, from)?;
            (d <= t.reach).then_some((d, t))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, t)| t)
}

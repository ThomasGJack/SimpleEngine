//! Phase 135 : zones de détection (`Zone`) et étiquette de joueur (`Player`).
//!
//! Une zone est un volume invisible autour d'une entité. Quand une entité surveillée y entre
//! ou en sort, un signal est déposé et les scripts reçoivent `on_enter` / `on_exit`. Aucune
//! physique n'est nécessaire : seule compte la position de l'entité.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, With, Without};
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_command::{EntityId, Signal, Signals};
use se_ecs::{ComponentRegistry, Transform, Transform3d};
use serde::{Deserialize, Serialize};

use crate::Script;

/// Marge d'entrée, en mètres : un personnage posé sur le sol peut s'y enfoncer d'un
/// centimètre, ce qui ne doit pas le faire sortir d'une zone posée au sol.
const TOLERANCE: f32 = 0.02;

/// Zone de détection : boîte (`size`) ou sphère (`radius`), centrée sur l'entité.
///
/// En 2D (entité avec `Transform`), la troisième dimension est ignorée.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Zone {
    /// Dimensions de la boîte en mètres (largeur, hauteur, profondeur), tournée avec l'entité.
    pub size: [f32; 3],
    /// Rayon en mètres : remplace la boîte par une sphère (un cercle en 2D).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radius: Option<f32>,
    /// Décalage du centre par rapport à l'entité, en mètres.
    pub offset: [f32; 3],
    /// Centre fixe dans le monde : la zone ne suit plus l'entité (porte qui coulisse).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub center: Option<[f32; 3]>,
    /// Composants surveillés, ex. `["Player"]` ou `["RigidBody3d"]` : l'entité doit porter
    /// l'un d'eux. Vide = les joueurs et les entités à script (hors zones).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub detects: Vec<String>,
}

impl Default for Zone {
    fn default() -> Self {
        Self {
            size: [2.0; 3],
            radius: None,
            offset: [0.0; 3],
            center: None,
            detects: Vec::new(),
        }
    }
}

/// Étiquette « cette entité est un joueur ». Posée par le serveur à chaque connexion ; en
/// solo, à ajouter au personnage du joueur.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Player {
    /// Nom du joueur.
    pub name: String,
}

/// Entités actuellement dans la zone (état interne, recalculé au chargement d'une scène).
#[derive(Component, Debug, Clone, Default, PartialEq, Eq)]
pub struct ZoneOccupants(pub BTreeSet<EntityId>);

/// Zone prête à tester.
struct Volume {
    entity: Entity,
    id: EntityId,
    center: Vec3,
    inverse: Quat,
    half: Vec3,
    radius: Option<f32>,
    flat: bool,
    detects: Vec<String>,
}

impl Volume {
    fn new(
        entity: Entity,
        id: EntityId,
        zone: &Zone,
        flat: Option<&Transform>,
        deep: Option<&Transform3d>,
    ) -> Option<Self> {
        let (position, rotation) = match (deep, flat) {
            (Some(t), _) => (t.translation, t.quat()),
            (None, Some(t)) => (t.translation.extend(0.0), Quat::from_rotation_z(t.rotation)),
            // Sans position, seule une zone au centre fixe a un sens (3D).
            (None, None) => (Vec3::from(zone.center?), Quat::IDENTITY),
        };
        let center = match zone.center {
            Some(c) => Vec3::from(c),
            None => position + rotation * Vec3::from(zone.offset),
        };
        Some(Self {
            entity,
            id,
            center,
            inverse: rotation.inverse(),
            half: Vec3::from(zone.size).abs() * 0.5,
            radius: zone.radius,
            flat: deep.is_none() && flat.is_some(),
            detects: zone.detects.clone(),
        })
    }

    /// Demi-largeur de la zone sur l'axe X du monde, quelle que soit sa rotation.
    fn reach(&self) -> f32 {
        TOLERANCE + self.radius.unwrap_or_else(|| self.half.length())
    }

    fn contains(&self, point: Vec3) -> bool {
        let mut d = point - self.center;
        if self.flat {
            d.z = 0.0;
        }
        if let Some(r) = self.radius {
            return d.length() <= r + TOLERANCE;
        }
        let local = (self.inverse * d).abs();
        local.x <= self.half.x + TOLERANCE
            && local.y <= self.half.y + TOLERANCE
            && (self.flat || local.z <= self.half.z + TOLERANCE)
    }
}

/// Entité surveillée : position, ID, 2D ou 3D.
type Candidate = (Vec3, EntityId, bool);

fn candidates(
    world: &mut World,
    registry: &ComponentRegistry,
    detects: &[String],
) -> Vec<Candidate> {
    type Position<'a> = (
        Entity,
        &'a EntityId,
        Option<&'a Transform>,
        Option<&'a Transform3d>,
    );
    fn place(
        (entity, id, flat, deep): (Entity, &EntityId, Option<&Transform>, Option<&Transform3d>),
    ) -> Option<(Entity, Candidate)> {
        match (deep, flat) {
            (Some(t), _) => Some((entity, (t.translation, *id, false))),
            (None, Some(t)) => Some((entity, (t.translation.extend(0.0), *id, true))),
            (None, None) => None,
        }
    }
    let mut out: Vec<Candidate> = if detects.is_empty() {
        world
            .query_filtered::<Position, Or<(With<Player>, (With<Script>, Without<Zone>))>>()
            .iter(world)
            .filter_map(place)
            .map(|(_, c)| c)
            .collect()
    } else {
        let mut query = world.query::<Position>();
        let all: Vec<(Entity, Candidate)> = query.iter(world).filter_map(place).collect();
        all.into_iter()
            .filter(|(e, _)| detects.iter().any(|n| registry.has(world, *e, n)))
            .map(|(_, c)| c)
            .collect()
    };
    // Tri par X : chaque zone ne teste que les entités à sa hauteur sur cet axe.
    out.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x).then(a.1.cmp(&b.1)));
    out
}

/// Met à jour les occupants de toutes les zones et dépose les entrées et sorties dans
/// [`Signals`]. Sans effet si rien n'a bougé : peut être appelé plusieurs fois par tick.
pub fn update_zones(world: &mut World, registry: &ComponentRegistry) {
    let mut volumes: Vec<Volume> = world
        .query::<(
            Entity,
            &EntityId,
            &Zone,
            Option<&Transform>,
            Option<&Transform3d>,
        )>()
        .iter(world)
        .filter_map(|(e, id, zone, flat, deep)| Volume::new(e, *id, zone, flat, deep))
        .collect();
    if volumes.is_empty() {
        return;
    }
    volumes.sort_unstable_by_key(|v| v.id);
    let mut lists: BTreeMap<Vec<String>, Vec<Candidate>> = BTreeMap::new();
    let mut signals = Vec::new();
    for zone in &volumes {
        if !lists.contains_key(&zone.detects) {
            let list = candidates(world, registry, &zone.detects);
            lists.insert(zone.detects.clone(), list);
        }
        let list = lists.get(&zone.detects).map_or(&[][..], Vec::as_slice);
        let reach = zone.reach();
        let start = list.partition_point(|c| c.0.x < zone.center.x - reach);
        let now: BTreeSet<EntityId> = list[start..]
            .iter()
            .take_while(|c| c.0.x <= zone.center.x + reach)
            .filter(|(point, id, flat)| {
                *flat == zone.flat && *id != zone.id && zone.contains(*point)
            })
            .map(|(_, id, _)| *id)
            .collect();
        let before = world.get::<ZoneOccupants>(zone.entity);
        if before.is_some_and(|b| b.0 == now) || (before.is_none() && now.is_empty()) {
            continue;
        }
        let before = before.map(|b| b.0.clone()).unwrap_or_default();
        let mut push = |other: EntityId, entered: bool| {
            signals.push(Signal::Zone {
                zone: zone.id,
                other,
                entered,
            });
        };
        for &other in before.difference(&now) {
            push(other, false);
        }
        for &other in now.difference(&before) {
            push(other, true);
        }
        world.entity_mut(zone.entity).insert(ZoneOccupants(now));
    }
    if !signals.is_empty() {
        let mut queue = world.get_resource_or_insert_with(Signals::default);
        for s in signals {
            queue.push(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rig() -> (World, ComponentRegistry) {
        let mut registry = ComponentRegistry::with_base_components();
        crate::register_script_component(&mut registry).unwrap();
        (World::new(), registry)
    }

    fn drain(world: &mut World, cursor: &mut u64) -> Vec<(u64, bool)> {
        let Some(s) = world.get_resource::<Signals>() else {
            return Vec::new();
        };
        let out = s
            .since(*cursor)
            .0
            .map(|s| match s {
                Signal::Zone { other, entered, .. } => (other.0, *entered),
                other => panic!("{other:?}"),
            })
            .collect();
        *cursor = s.last_seq();
        out
    }

    #[test]
    fn enter_and_exit_once_each() {
        let (mut world, registry) = rig();
        world.spawn((
            EntityId(1),
            Transform3d::IDENTITY,
            Zone {
                size: [4.0, 3.0, 2.0],
                ..Zone::default()
            },
        ));
        let hero = world
            .spawn((
                EntityId(2),
                Player::default(),
                Transform3d::from_xyz(5.0, 0.0, 0.0),
            ))
            .id();
        // Ni script ni joueur : ignoré.
        world.spawn((EntityId(3), Transform3d::IDENTITY));
        let mut cursor = 0;
        update_zones(&mut world, &registry);
        assert!(drain(&mut world, &mut cursor).is_empty());
        world.get_mut::<Transform3d>(hero).unwrap().translation.x = 1.9;
        update_zones(&mut world, &registry);
        update_zones(&mut world, &registry);
        assert_eq!(drain(&mut world, &mut cursor), vec![(2, true)]);
        world.despawn(hero);
        update_zones(&mut world, &registry);
        assert_eq!(drain(&mut world, &mut cursor), vec![(2, false)]);
    }

    #[test]
    fn box_turns_with_the_entity_and_center_can_be_fixed() {
        let (mut world, registry) = rig();
        let zone = world
            .spawn((
                EntityId(1),
                Transform3d {
                    rotation: Vec3::new(0.0, 90.0, 0.0),
                    ..Transform3d::IDENTITY
                },
                Zone {
                    size: [10.0, 2.0, 1.0],
                    ..Zone::default()
                },
            ))
            .id();
        world.spawn((
            EntityId(2),
            Player::default(),
            Transform3d::from_xyz(0.0, 0.0, 4.0),
        ));
        world.spawn((
            EntityId(3),
            Player::default(),
            Transform3d::from_xyz(4.0, 0.0, 0.0),
        ));
        update_zones(&mut world, &registry);
        let inside = |w: &World| w.get::<ZoneOccupants>(zone).map(|o| o.0.clone());
        assert_eq!(inside(&world), Some(BTreeSet::from([EntityId(2)])));
        world.get_mut::<Zone>(zone).unwrap().center = Some([4.0, 0.0, 0.0]);
        update_zones(&mut world, &registry);
        assert_eq!(inside(&world), Some(BTreeSet::from([EntityId(3)])));
    }

    #[test]
    fn flat_circle_filters_by_component() {
        let (mut world, registry) = rig();
        let zone = world
            .spawn((
                EntityId(1),
                Transform::from_xy(1.0, 1.0),
                Zone {
                    radius: Some(2.0),
                    detects: vec!["Name".into()],
                    ..Zone::default()
                },
            ))
            .id();
        world.spawn((
            EntityId(2),
            se_ecs::Name::new("caisse"),
            Transform::from_xy(2.0, 2.0),
        ));
        world.spawn((EntityId(3), Player::default(), Transform::from_xy(1.0, 1.0)));
        world.spawn((
            EntityId(4),
            se_ecs::Name::new("loin"),
            Transform::from_xy(2.9, 2.9),
        ));
        update_zones(&mut world, &registry);
        let o = world.get::<ZoneOccupants>(zone).unwrap();
        assert_eq!(o.0, BTreeSet::from([EntityId(2)]));
    }
}

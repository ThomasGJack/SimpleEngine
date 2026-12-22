//! Marcher dans un vaisseau en vol.
//!
//! À 7 670 m/s, un sol qui avance de 380 m par tick ferait trembler n'importe quel personnage.
//! Les solides de l'intérieur sont donc copiés dans une « baie », un endroit immobile du monde,
//! loin sous la carte. Les passagers y marchent vraiment : la physique, le réseau et la
//! prédiction n'ont rien de spécial à faire et rien ne peut trembler. Seule l'image les montre
//! dans le vaisseau ([`crate::view`]).

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use se_ecs::{EntityId, LocalTransform, Parent, Transform3d, children_of};
use se_physics::{Collider3d, GravityZone, GravityZones};

use crate::components::{CabinSolid, MAGNETIC_SOLES, SpaceFlight, Spaceship};

/// Profondeur des baies (m).
const DEPTH: f64 = -50_000.0;
/// Distance entre deux baies (m), bien plus que la portée du réseau et des sons.
const SPACING: f64 = 1_000.0;
/// Baies par rangée.
const ROW: u32 = 200;
/// Un point à moins de cette distance du centre d'une baie (m) est à bord.
pub const REACH: f64 = 400.0;

/// Centre de la baie numéro `number`. L'origine du vaisseau, son nez, y est toujours au même endroit.
#[must_use]
pub fn bay(number: u32) -> DVec3 {
    let (column, row) = (number % ROW, number / ROW % ROW);
    let half = f64::from(ROW) / 2.0;
    DVec3::new(
        (f64::from(column) - half) * SPACING,
        DEPTH,
        (f64::from(row) - half) * SPACING,
    )
}

/// `position` est-elle dans une baie ? Donne le centre de cette baie.
#[must_use]
pub fn bay_around(position: DVec3) -> Option<DVec3> {
    if (position.y - DEPTH).abs() > REACH {
        return None;
    }
    let snap = |v: f64| (v / SPACING).round() * SPACING;
    let center = DVec3::new(snap(position.x), DEPTH, snap(position.z));
    let edge = f64::from(ROW) / 2.0 * SPACING;
    (center.distance(position) <= REACH && center.x.abs() <= edge && center.z.abs() <= edge)
        .then_some(center)
}

/// Copies de l'intérieur d'un vaisseau.
struct Copied {
    ship: Entity,
    /// Solides copiés et ce qui a été copié.
    solids: Vec<(Entity, Transform3d, Collider3d)>,
    copies: Vec<Entity>,
}

/// Intérieurs copiés, refaits quand une pièce change.
#[derive(Resource, Default)]
pub struct Cabins {
    ships: Vec<Copied>,
}

/// Solides de l'intérieur, dans les axes du vaisseau.
fn solids_of(world: &World, ship: Entity) -> Vec<(Entity, Transform3d, Collider3d)> {
    let mut out = Vec::new();
    let mut waiting: Vec<(Entity, LocalTransform)> = children_of(world, ship)
        .into_iter()
        .map(|c| (c, LocalTransform::D3(Transform3d::IDENTITY)))
        .collect();
    while let Some((entity, above)) = waiting.pop() {
        let Some(local) = world.get::<Parent>(entity).and_then(|p| p.local) else {
            continue;
        };
        let Some(placed) = above.compose(&local) else {
            continue;
        };
        if let (LocalTransform::D3(t), Some(collider)) = (placed, world.get::<Collider3d>(entity)) {
            out.push((entity, t, collider.clone()));
        }
        waiting.extend(children_of(world, entity).into_iter().map(|c| (c, placed)));
    }
    out.sort_unstable_by_key(|(e, ..)| *e);
    out
}

/// Vaisseau habitable, sa baie et sa pesanteur.
type Hosted = (Entity, u32, f32);

/// Donne à chaque vaisseau la première baie libre ; il la garde, même rechargé.
fn number_bays(world: &mut World, ships: &mut Vec<Hosted>) {
    let mut taken = std::collections::BTreeSet::new();
    for (ship, number, _) in ships {
        let mut own = world.get::<SpaceFlight>(*ship).and_then(|f| f.bay);
        if own.is_none_or(|n| !taken.insert(n)) {
            let free = (0..).find(|n| !taken.contains(n)).unwrap_or(0);
            taken.insert(free);
            own = Some(free);
            if let Some(mut flight) = world.get_mut::<SpaceFlight>(*ship) {
                flight.bay = own;
            }
        }
        *number = own.unwrap_or(0);
    }
}

/// Tient les baies à jour et la pesanteur qui y règne. `mark` ajoute aux copies ce qu'il faut
/// pour les envoyer aux clients.
pub fn update_cabins(world: &mut World, mark: Option<fn(&mut World, Entity)>) {
    let mut ships: Vec<(u64, Entity, f32)> = world
        .query::<(Entity, &EntityId, &Spaceship, &SpaceFlight)>()
        .iter(world)
        .filter_map(|(e, id, ship, flight)| Some((id.0, e, gravity_on_board(ship, Some(flight))?)))
        .collect();
    ships.sort_unstable_by_key(|(id, ..)| *id);
    let mut ships: Vec<Hosted> = ships.into_iter().map(|(_, e, g)| (e, 0, g)).collect();
    number_bays(world, &mut ships);
    if ships.is_empty()
        && world
            .get_resource::<Cabins>()
            .is_none_or(|c| c.ships.is_empty())
    {
        return;
    }
    let mut cabins = world.remove_resource::<Cabins>().unwrap_or_default();
    cabins.ships.retain(|c| {
        let kept = ships.iter().any(|(e, ..)| *e == c.ship);
        if !kept {
            clear(world, &c.copies);
        }
        kept
    });
    for (ship, number, _) in &ships {
        let solids = solids_of(world, *ship);
        let known = cabins.ships.iter().position(|c| c.ship == *ship);
        if known.is_some_and(|i| {
            cabins.ships[i].solids == solids
                && (cabins.ships[i].copies.iter()).all(|c| world.get_entity(*c).is_ok())
        }) {
            continue;
        }
        if let Some(i) = known {
            clear(world, &cabins.ships.remove(i).copies);
        }
        let center = bay(*number);
        let copies = solids
            .iter()
            .map(|(_, local, collider)| {
                let mut at = *local;
                at.set_position(center + local.position());
                let copy = world
                    .spawn((CabinSolid, se_core::Derived, at, collider.clone()))
                    .id();
                if let Some(mark) = mark {
                    mark(world, copy);
                }
                copy
            })
            .collect();
        cabins.ships.push(Copied {
            ship: *ship,
            solids,
            copies,
        });
    }
    set_zones(world, ships.iter().map(|(_, number, g)| (*number, *g)));
    world.insert_resource(cabins);
}

fn clear(world: &mut World, copies: &[Entity]) {
    for copy in copies {
        if world.get::<CabinSolid>(*copy).is_some() {
            world.despawn(*copy);
        }
    }
}

/// Pesanteur à bord (m/s²).
#[must_use]
pub fn gravity_on_board(ship: &Spaceship, flight: Option<&SpaceFlight>) -> Option<f32> {
    let cabin = ship.cabin?;
    if !cabin.felt {
        return Some(cabin.gravity);
    }
    let felt = flight.map_or(0.0, |f| f.reading.felt.y as f32);
    // Au centième près : la pesanteur ne repart pas sur le réseau à chaque tick.
    Some((felt * 20.0).round() / 20.0).map(|g| g.max(MAGNETIC_SOLES))
}

/// Donne leur pesanteur aux baies.
pub fn set_zones(world: &mut World, cabins: impl Iterator<Item = (u32, f32)>) {
    let zones: Vec<GravityZone> = cabins
        .map(|(number, gravity)| GravityZone {
            center: bay(number),
            reach: REACH,
            gravity,
        })
        .collect();
    if world.get_resource::<GravityZones>().map(|z| &z.0) != Some(&zones) {
        world.insert_resource(GravityZones(zones));
    }
}

/// Vaisseau à bord duquel se trouve `entity`.
#[must_use]
pub fn ship_of(world: &mut World, entity: Entity) -> Option<(Entity, EntityId)> {
    let center = bay_around(world.get::<Transform3d>(entity)?.position())?;
    world
        .query::<(Entity, &EntityId, &SpaceFlight)>()
        .iter(world)
        .find(|(.., flight)| flight.bay.is_some_and(|n| bay(n) == center))
        .map(|(e, id, _)| (e, *id))
}

/// Fait monter `entity` à bord de `ship`, à `at` (axes du vaisseau) ou à la porte.
///
/// # Errors
/// Pas de vaisseau, pas d'intérieur, ou `entity` sans position 3D.
pub fn board(
    world: &mut World,
    entity: Entity,
    ship: EntityId,
    at: Option<Vec3>,
) -> Result<DVec3, String> {
    let place = berth(world, ship, at)?;
    move_to(world, entity, place)?;
    Ok(place)
}

/// Où se tient quelqu'un à bord de `ship`, à `at` (axes du vaisseau) ou à la porte.
///
/// # Errors
/// Pas de vaisseau ou pas d'intérieur.
pub fn berth(world: &mut World, ship: EntityId, at: Option<Vec3>) -> Result<DVec3, String> {
    let found = se_ecs::find_entity(world, ship);
    if let Some(entity) = found {
        crate::system::ready(world, entity);
    }
    let vessel = found
        .and_then(|e| world.get::<Spaceship>(e))
        .ok_or_else(|| format!("l'entité {} n'est pas un vaisseau", ship.0))?;
    let cabin = vessel.cabin.ok_or_else(|| {
        format!(
            "le vaisseau {} n'a pas d'intérieur : donnez-lui « cabin »",
            ship.0
        )
    })?;
    let number = found.and_then(|e| world.get::<SpaceFlight>(e)?.bay).ok_or(
        "ce vaisseau n'est pas prêt : son plan ou le système d'astres est faux (voir space_state)",
    )?;
    Ok(bay(number) + at.unwrap_or(cabin.door).as_dvec3())
}

/// Fait descendre `entity` du vaisseau, au pied de celui-ci.
///
/// # Errors
/// `entity` n'est pas à bord, ou le vaisseau est en vol.
pub fn leave(world: &mut World, entity: Entity) -> Result<DVec3, String> {
    let place = foot(world, entity)?;
    move_to(world, entity, place)?;
    Ok(place)
}

/// Où descend `entity` : au pied de son vaisseau posé.
///
/// # Errors
/// `entity` n'est pas à bord, ou le vaisseau est en vol.
pub fn foot(world: &mut World, entity: Entity) -> Result<DVec3, String> {
    let (ship, id) = ship_of(world, entity).ok_or("cette entité n'est à bord d'aucun vaisseau")?;
    let flight = world
        .get::<SpaceFlight>(ship)
        .filter(|f| f.state.landed)
        .ok_or_else(|| format!("le vaisseau {} vole : attendez qu'il soit posé", id.0))?;
    let plan = world
        .get::<Spaceship>(ship)
        .map(|s| s.plan.clone())
        .unwrap_or_default();
    let length = plan.length(&flight.state);
    let nose = world
        .get::<Transform3d>(ship)
        .map(Transform3d::position)
        .unwrap_or_default();
    Ok(nose + DVec3::new(plan.width / 2.0 + 1.5, 0.05 - length, 0.0))
}

fn move_to(world: &mut World, entity: Entity, place: DVec3) -> Result<(), String> {
    let mut entity = world
        .get_entity_mut(entity)
        .map_err(|_| "entité disparue".to_owned())?;
    let Some(mut t) = entity.get_mut::<Transform3d>() else {
        return Err("cette entité n'a pas de position 3D (Transform3d)".to_owned());
    };
    t.set_position(place);
    let now = *t;
    entity.insert(se_core::PreviousTransform3d(now));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ship_has_its_own_bay() {
        let mut seen = std::collections::HashSet::new();
        for id in 0..ROW * ROW {
            let center = bay(id);
            assert!(seen.insert(center.to_array().map(f64::to_bits)));
            let inside = center + DVec3::new(20.0, -60.0, 14.0);
            assert_eq!(bay_around(inside), Some(center));
        }
        assert_eq!(bay_around(DVec3::new(3.0, 1.0, 9.0)), None);
        assert_eq!(bay_around(DVec3::new(500.0, DEPTH, 0.0)), None);
    }
}

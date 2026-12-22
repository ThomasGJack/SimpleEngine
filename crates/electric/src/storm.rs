//! Foudre : où elle tombe, ce qu'elle traverse et ce qu'elle blesse.
//!
//! Un traceur descend du nuage ; le premier objet à portée de son étincelle (10·I^0,65 mètres)
//! l'attire. Un arbre ou un paratonnerre protège donc ce qui l'entoure. Le courant s'étale
//! ensuite dans le sol : la tension entre deux pieds y baisse avec la distance.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_combat::Health;
use se_command::EntityId;
use se_ecs::{Bolt, BulbKind, Device, Electric, Fault, RealMaterial, Transform3d};
use se_heat::Block;
use se_physics::Collider3d;
use serde::Serialize;

use crate::{Cache, shock, surround};

/// Courant médian (kA) d'un premier éclair.
pub const MEDIAN: f32 = 30.0;
/// Résistivité (Ω·m) du sol.
const GROUND: f64 = 100.0;
/// Durée (s) équivalente du courant pour son énergie (onde 10/350 µs).
const PULSE: f64 = 250e-6;
/// Écart (m) entre deux pieds.
const STEP: f64 = 0.5;
/// Résistance (Ω) d'une jambe à l'autre.
const LEGS: f64 = 1000.0;
/// Au-delà (m), le courant dans le sol ne blesse plus.
const FAR: f64 = 60.0;
/// Hauteur (m) d'où part l'éclair dessiné.
const CLOUD: f32 = 400.0;

/// Ce que la foudre a fait.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Strike {
    /// Point frappé (m).
    pub at: [f32; 3],
    /// Objet ou personne frappé ; absent : le sol.
    pub target: Option<EntityId>,
    /// Courant (kA).
    pub kiloamps: f32,
    /// Personnes blessées et points de vie retirés.
    pub hurt: Vec<(EntityId, f32)>,
    /// Objets qui prennent feu.
    pub ignited: Vec<EntityId>,
    /// Appareils grillés.
    pub burnt: Vec<EntityId>,
}

/// Portée (m) de l'étincelle d'un éclair de `kiloamps`.
#[must_use]
pub fn reach(kiloamps: f64) -> f64 {
    10.0 * kiloamps.powf(0.65)
}

/// Part de dose mortelle reçue par quelqu'un debout à `distance` mètres du point frappé.
#[must_use]
pub fn ground_dose(kiloamps: f64, distance: f64) -> f64 {
    let d = distance.max(0.3);
    let volts = GROUND * kiloamps * 1000.0 / std::f64::consts::TAU * (1.0 / d - 1.0 / (d + STEP));
    (volts / LEGS).powi(2) * PULSE / shock::FATAL
}

/// Fait tomber la foudre près de `around` et rend ce qu'elle a fait.
fn strike(world: &mut World, around: Vec3, kiloamps: f32) -> Strike {
    let radius = reach(f64::from(kiloamps)) as f32;
    let mut query = world.query::<(
        Entity,
        &Transform3d,
        Option<&Collider3d>,
        Option<&Health>,
        Option<&EntityId>,
    )>();
    // Hauteur du traceur quand il atteint le sommet de chaque objet : le plus haut gagne.
    let mut best: Option<(f32, u64, Entity, Vec3)> = None;
    for (entity, t, collider, health, id) in query.iter(world) {
        let top = match (health, collider) {
            (Some(h), _) if h.alive() => t.translation + Vec3::Y * 1.8,
            (_, Some(_)) => {
                let block = Block::new(entity, t, collider);
                let axes = [Vec3::X, Vec3::Y, Vec3::Z].map(|a| block.rotation * a);
                let height: f32 = (axes.iter().zip(block.half.to_array()))
                    .map(|(a, h)| a.y.abs() * h)
                    .sum();
                // Un sol ou un grand toit est frappé là où tombe l'éclair, pas en son centre.
                let local = block
                    .local(Vec3::new(around.x, block.center.y, around.z))
                    .clamp(-block.half, block.half);
                let p = block.world(local);
                Vec3::new(p.x, block.center.y + height, p.z)
            }
            _ => continue,
        };
        let aside = Vec3::new(top.x - around.x, 0.0, top.z - around.z).length();
        if !top.is_finite() || aside >= radius {
            continue;
        }
        let meets = top.y + (radius * radius - aside * aside).sqrt();
        let rank = id.map_or(u64::MAX, |i| i.0);
        let better = best.is_none_or(|(h, r, ..)| {
            meets.total_cmp(&h).then(r.cmp(&rank)) == std::cmp::Ordering::Greater
        });
        if better {
            best = Some((meets, rank, entity, top));
        }
    }
    let at = best.map_or(around, |b| b.3);
    let mut out = Strike {
        at: at.to_array(),
        target: best.and_then(|b| world.get::<EntityId>(b.2).copied()),
        kiloamps,
        ..Strike::default()
    };
    if let Some((.., entity, _)) = best {
        hit(world, entity, &mut out);
    }
    let struck = best.map(|b| b.2);
    let mut people = world.query::<(Entity, &Health, &Transform3d)>();
    let mut near: Vec<(Entity, f64)> = people
        .iter(world)
        .filter(|(e, h, _)| h.alive() && Some(*e) != struck)
        .map(|(e, _, t)| {
            let flat = Vec3::new(t.translation.x - at.x, 0.0, t.translation.z - at.z);
            (e, f64::from(flat.length()))
        })
        .filter(|(_, d)| *d < FAR)
        .collect();
    near.sort_by_key(|n| n.0);
    for (person, distance) in near {
        wound(
            world,
            person,
            ground_dose(f64::from(kiloamps), distance),
            &mut out,
        );
    }
    out
}

fn wound(world: &mut World, person: Entity, dose: f64, out: &mut Strike) {
    let damage = surround::strike(world, person, dose);
    if damage >= 0.1
        && let Some(id) = world.get::<EntityId>(person).copied()
    {
        out.hurt.push((id, damage));
    }
}

/// Effets sur l'objet frappé lui-même.
fn hit(world: &mut World, entity: Entity, out: &mut Strike) {
    // Frappé de plein fouet : mortel.
    wound(world, entity, 1.0, out);
    let id = world.get::<EntityId>(entity).copied();
    if let Some(material) = world
        .get::<RealMaterial>(entity)
        .map(|m| m.material.clone())
    {
        let library = se_command::MatterLibrary::of(world).ok();
        if surround::flame(world, library.as_ref(), entity, &material, 20.0) {
            out.ignited.extend(id);
        }
    }
    // La surtension suit les câbles jusqu'aux appareils du même circuit ; un interrupteur ou
    // un disjoncteur ouvert l'arrête.
    let Some(mut cache) = world.remove_resource::<Cache>() else {
        return;
    };
    for u in cache.circuit.reached(entity) {
        let unit = &cache.circuit.units[u];
        let fragile = matches!(
            unit.electric.map(|e| e.device),
            Some(
                Device::Lamp {
                    kind: BulbKind::Led,
                    ..
                } | Device::Appliance { .. }
                    | Device::Fuse { .. }
                    | Device::Breaker { .. }
            )
        );
        if fragile && unit.electric.is_some_and(|e| !e.burnt) {
            let breaker = matches!(
                unit.electric.map(|e| e.device),
                Some(Device::Breaker { .. })
            );
            let fault = if breaker {
                Fault::Overload
            } else {
                Fault::Burnt
            };
            let target = EntityId(unit.id);
            cache.circuit.cut(u, fault);
            cache.circuit.wake_unit(u);
            if !breaker {
                out.burnt.push(target);
            }
        }
    }
    world.insert_resource(cache);
}

impl crate::Circuit {
    /// Appareils atteints par une surtension partie de `entity` (appareil, objet relié ou câble).
    fn reached(&self, entity: Entity) -> Vec<usize> {
        let mut near: Vec<Vec<usize>> = vec![Vec::new(); self.units.len()];
        for wire in self.wires.iter().filter(|w| !w.cable.cut) {
            near[wire.units[0]].push(wire.units[1]);
            near[wire.units[1]].push(wire.units[0]);
        }
        let mut found: Vec<usize> = (self.units.iter().enumerate())
            .filter(|(_, u)| u.entity == entity)
            .map(|(i, _)| i)
            .collect();
        for wire in self.wires.iter().filter(|w| w.entity == entity) {
            found.extend(wire.units);
        }
        found.sort_unstable();
        found.dedup();
        let mut seen = vec![false; self.units.len()];
        for u in &found {
            seen[*u] = true;
        }
        let mut next = 0;
        while next < found.len() {
            let u = found[next];
            next += 1;
            if self.units[u].electric.is_some_and(isolates) {
                continue;
            }
            for v in &near[u] {
                if !std::mem::replace(&mut seen[*v], true) {
                    found.push(*v);
                }
            }
        }
        found
    }
}

/// L'appareil est ouvert : rien ne le traverse.
fn isolates(electric: Electric) -> bool {
    electric.burnt
        || matches!(
            electric.device,
            Device::Switch { closed: false } | Device::Breaker { closed: false, .. }
        )
}

/// Fait tomber les éclairs qui attendent et efface les anciens.
pub(crate) fn step(world: &mut World, dt: f64) {
    let mut query = world.query::<(Entity, &mut Bolt, &Transform3d)>();
    let mut gone = Vec::new();
    let mut falling = Vec::new();
    for (entity, mut bolt, t) in query.iter_mut(world) {
        if bolt.to.is_none() {
            falling.push((entity, t.translation, bolt.kiloamps));
            continue;
        }
        bolt.seconds -= dt as f32;
        if bolt.seconds <= 0.0 {
            gone.push(entity);
        }
    }
    for entity in gone {
        world.despawn(entity);
    }
    falling.sort_by_key(|f| f.0);
    for (entity, around, kiloamps) in falling {
        let kiloamps = if kiloamps.is_finite() {
            kiloamps.clamp(1.0, 300.0)
        } else {
            MEDIAN
        };
        let done = strike(world, around, kiloamps);
        let at = Vec3::from_array(done.at);
        if let Some(mut bolt) = world.get_mut::<Bolt>(entity) {
            bolt.to = Some(done.at);
        }
        if let Some(mut t) = world.get_mut::<Transform3d>(entity) {
            // Départ décalé : un éclair n'est jamais vertical.
            let aside = Vec3::new((at.x * 7.3).sin(), 0.0, (at.z * 5.1).cos()) * 60.0;
            t.set_position((at + Vec3::Y * CLOUD + aside).as_dvec3());
        }
        if let Some(mut report) = world.get_resource_mut::<crate::ElectricReport>() {
            report.strike = Some(done);
        }
    }
}

/// Une décharge aussi brève ne chauffe pas un fil de cuivre assez pour le fondre : utile aux
/// paratonnerres. Section (mm²) minimale d'un fil de `ohm_metres` pour rester sous `rise` K.
#[must_use]
pub fn conductor_section(
    kiloamps: f64,
    ohm_metres: f64,
    density: f64,
    specific_heat: f64,
    rise: f64,
) -> f64 {
    let energy = (kiloamps * 1000.0).powi(2) * PULSE;
    (energy * ohm_metres / (density * specific_heat * rise)).sqrt() * 1e6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standing_near_a_strike_is_deadly_and_far_is_safe() {
        assert!((reach(30.0) - 91.2).abs() < 0.5);
        assert!(ground_dose(30.0, 2.0) > 1.0);
        assert!(ground_dose(30.0, 30.0) < 0.01);
    }

    #[test]
    fn a_lightning_rod_wire_survives() {
        // 50 mm² de cuivre, la section demandée par la norme, tient 200 kA.
        assert!(conductor_section(200.0, 1.7e-8, 8960.0, 385.0, 300.0) < 50.0);
    }
}

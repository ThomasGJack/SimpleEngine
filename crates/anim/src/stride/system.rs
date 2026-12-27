//! Foulée dans le moteur : chaque personnage avance d'un pas de temps d'après sa place.

use std::f32::consts::PI;
use std::sync::Arc;

use glam::{DVec3, Vec3};
use se_core::SimLod;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::{EntityRef, World};
use se_ecs::{AttachedTo, Gesture, Model3d, Sitting, Transform3d};
use se_physics::{Physics3d, QueryFilter3d};

use super::cycle::size_of;
use super::{GaitCache, ModelGait, Placed, Stride, StrideState};
use crate::active_ragdoll::ActiveRagdoll;
use crate::assets::AnimAssets;
use crate::emote::Emote;
use crate::foot_ik::{GroundProvider, GroundQuery, WorldGround};
use crate::gesture::off_its_feet;
use crate::ragdoll::Ragdoll;

/// Personnages avancés par morceau de travail.
const PER_JOB: usize = 8;
/// Vitesse verticale (m/s) au-delà de laquelle un corps sans sol dessous est en chute.
const FALLING: f64 = 0.5;
/// Un sol plus bas que cela sous le corps est hors de portée d'un pas (m, personne de taille de
/// référence) : au bord d'une berge ou d'un toit, le pied passe dans le vide, le bassin ne le
/// suit pas au fond.
const OUT_OF_REACH: f64 = 0.75;

/// Avance la foulée de toutes les entités [`Stride`], sur tous les cœurs.
pub(crate) fn step_strides(world: &mut World, provider: Option<GroundProvider>, dt: f32) {
    let mut query = world.query_filtered::<Entity, (With<Stride>, With<Model3d>)>();
    let entities: Vec<Entity> = query.iter(world).collect();
    if entities.is_empty() || dt <= 0.0 {
        return;
    }
    if !world.contains_resource::<GaitCache>() {
        world.insert_resource(GaitCache::default());
    }
    let shared: &World = world;
    let done = se_core::par_map(&entities, PER_JOB, |_, &e| {
        step_one(shared, provider, e, dt)
    });
    for (e, state) in entities.into_iter().zip(done) {
        let Ok(mut entity) = world.get_entity_mut(e) else {
            continue;
        };
        match state {
            Some(next) => match entity.get_mut::<StrideState>() {
                Some(mut state) => *state = next,
                None => {
                    entity.insert(next);
                }
            },
            None => {
                entity.remove::<StrideState>();
            }
        }
    }
}

/// Le corps est porté par autre chose que ses jambes.
fn is_carried(entity: &EntityRef<'_>) -> bool {
    entity.contains::<Sitting>()
        || off_its_feet(entity.get::<Gesture>())
        || entity.contains::<AttachedTo>()
        || entity
            .get::<ActiveRagdoll>()
            .is_some_and(ActiveRagdoll::drives_pose)
        || entity.get::<Ragdoll>().is_some_and(|r| r.active)
        // Une émote de tout le corps cache les pas : quand elle s'efface, tous les écrans
        // retrouvent le même personnage debout, quel que soit le pas où elle l'a pris.
        || entity
            .get::<Emote>()
            .is_some_and(|m| m.mask.is_empty() && m.time >= m.fade)
}

/// Place, lacet du modèle et échelle. Un modèle qui regarde vers +Z est retourné à l'affichage
/// (voir `eval::turned`) : son lacet aussi.
fn whereabouts(entity: &EntityRef<'_>, gait: &ModelGait) -> (DVec3, f32, f32) {
    let t = entity.get::<Transform3d>().copied().unwrap_or_default();
    let back = if gait.faces_back() { PI } else { 0.0 };
    (t.position(), t.rotation.y.to_radians() + back, t.scale.y)
}

fn step_one(
    world: &World,
    provider: Option<GroundProvider>,
    e: Entity,
    dt: f32,
) -> Option<StrideState> {
    let entity = world.get_entity(e).ok()?;
    let stride = entity.get::<Stride>().filter(|s| s.enabled)?;
    let model = entity.get::<Model3d>()?;
    let assets = world.get_resource::<AnimAssets>()?;
    let gait = world
        .get_resource::<GaitCache>()?
        .get(assets, &model.model)
        .ok()?;
    let (place, yaw, scale) = whereabouts(&entity, &gait);
    let mut state = match entity.get::<StrideState>() {
        Some(state) if Arc::ptr_eq(state.gait(), &gait) => state.clone(),
        _ => StrideState::standing(gait, place, yaw, scale),
    };
    if is_carried(&entity) {
        state.rest(place, yaw, scale);
        return Some(state);
    }
    // De loin, les marches ne se voient pas sous les pieds : pas de sol à chercher.
    let far = entity.get::<SimLod>().is_some_and(|l| l.period() != 1);
    let world_ground = WorldGround { world, provider };
    let below = |p: DVec3| {
        let near = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        world_ground
            .ground_height(near.x, near.z, near.y)
            .map(f64::from)
    };
    let size = f64::from(size_of(state.gait().walker.leg) * scale);
    let falls = ((place.y - state.now.place.y) / f64::from(dt)).abs() > FALLING;
    let floor = below(place + DVec3::Y * (0.4 * size));
    // Une scène sans sol solide : plan à la hauteur du personnage.
    let flat = far || (floor.is_none() && !falls);
    let ground = |p: DVec3| {
        if flat {
            Some(place.y)
        } else {
            below(p).filter(|y| place.y - y < OUT_OF_REACH * size)
        }
    };
    if !far {
        let under = floor_of(world, place + DVec3::Y * (0.4 * size));
        state.carried = None;
        if let (Some((was, from)), Some((is, to))) = (state.floor, under)
            && was == is
            && from != to
            && !state.airborne()
        {
            state.carry(from, to);
        }
        state.floor = under;
    }
    state.step(stride, (place, yaw, scale), dt, &ground);
    Some(state)
}

/// Objet sous les pieds et sa place : un ascenseur ou un pont de bateau emmène les appuis.
fn floor_of(world: &World, from: DVec3) -> Option<(Entity, Placed)> {
    let physics = world.get_resource::<Physics3d>()?;
    let hit = physics.ground_below(from.as_vec3(), 1.5, &QueryFilter3d::solid_ground())?;
    let t = world.get::<Transform3d>(hit.entity)?;
    Some((
        hit.entity,
        Placed {
            at: t.position(),
            yaw: t.rotation.y.to_radians(),
        },
    ))
}

/// Personnage debout, pour l'afficher avant son premier pas de temps (éditeur à l'arrêt).
pub(crate) fn standing_now(
    world: &World,
    assets: &AnimAssets,
    model: &str,
    entity: &EntityRef<'_>,
) -> Option<StrideState> {
    entity.get::<Stride>().filter(|s| s.enabled)?;
    let gait = world.get_resource::<GaitCache>()?.get(assets, model).ok()?;
    let (place, yaw, scale) = whereabouts(entity, &gait);
    let mut state = StrideState::standing(gait, place, yaw, scale);
    state.loose = true;
    Some(state)
}

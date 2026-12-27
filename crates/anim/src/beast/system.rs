//! Les bêtes à l'image : chacune fait ses pas d'après la place où elle est montrée.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{DVec3, Vec3};
use se_core::{FixedStep, PreviousTransform3d};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::{EntityRef, World};

use se_ecs::{Model3d, Transform3d};
use se_physics::{Physics3d, QueryFilter3d};
use serde::{Deserialize, Serialize};

use super::{BeastBones, BeastShape, BeastState, Doing, Shown};

/// Bêtes avancées par morceau de travail.
const PER_JOB: usize = 16;
/// Distance, en hauteurs au garrot, où les pieds cessent de chercher le sol.
const NEAR: f64 = 40.0;
/// Distance, en hauteurs au garrot, au-delà de laquelle la bête glisse sans bouger ses pattes.
const FAR: f64 = 130.0;
/// Vitesse au-delà de laquelle un déplacement est un saut de place (m/s).
const FASTEST: f32 = 40.0;

/// Donne à un modèle d'animal ses allures : pas, trot, galop, sabots plantés, tête et queue
/// vivantes. Sans effet sur un modèle qui n'est pas une bête.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BeastGait {
    /// Allures calculées (défaut : oui).
    pub enabled: bool,
    /// Ce qu'elle fait : `calm`, `graze`, `alert` ou `run`.
    pub doing: Doing,
}

impl Default for BeastGait {
    fn default() -> Self {
        Self {
            enabled: true,
            doing: Doing::Calm,
        }
    }
}

/// Pas de toutes les bêtes montrées. Rien n'est sauvegardé : chaque écran a les siens.
#[derive(Resource, Default)]
pub struct Beasts {
    states: HashMap<Entity, BeastState>,
    models: HashMap<String, Option<Arc<BeastBones>>>,
    /// Instant de la dernière image (s).
    last: Option<f64>,
}

impl Beasts {
    /// Pas de `entity`, si elle est assez proche pour en avoir.
    #[must_use]
    pub fn get(&self, entity: Entity) -> Option<&BeastState> {
        self.states.get(&entity)
    }

    /// Nombre de bêtes animées à cette image.
    #[must_use]
    pub fn len(&self) -> usize {
        self.states.len()
    }

    /// Aucune bête animée.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    fn bones(&mut self, model: &str) -> Option<Arc<BeastBones>> {
        if let Some(known) = self.models.get(model) {
            return known.clone();
        }
        let made = BeastShape::of(model).map(|shape| Arc::new(BeastBones::new(shape)));
        self.models.insert(model.to_owned(), made.clone());
        made
    }
}

/// Avance les bêtes de `shown` (place montrée à l'instant `now`, en secondes), vues de `eye`.
pub fn step_beasts(
    world: &mut World,
    shown: &[(Entity, Transform3d)],
    eye: Option<DVec3>,
    now: f64,
) {
    let mut beasts = world.remove_resource::<Beasts>().unwrap_or_default();
    let dt = beasts.last.map_or(0.0, |last| (now - last) as f32);
    // Une image redessinée au même instant garde ses pas ; un retour en arrière les reprend.
    beasts.last = Some(now);
    let followed = (-0.4..=0.4).contains(&dt);
    let tick = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut jobs = Vec::new();
    let mut seen = HashSet::new();
    for (entity, place) in shown {
        let Ok(it) = world.get_entity(*entity) else {
            continue;
        };
        let (Some(gait), Some(model)) = (it.get::<BeastGait>(), it.get::<Model3d>()) else {
            continue;
        };
        let Some(bones) = beasts.bones(&model.model).filter(|_| gait.enabled) else {
            continue;
        };
        let at = Shown {
            at: place.position(),
            yaw: place.rotation.y.to_radians(),
            scale: place.scale.y,
        };
        let size = f64::from((bones.shape.shoulder * at.scale).max(0.05));
        let away = eye.map_or(0.0, |eye| eye.distance(at.at) / size);
        if away > FAR {
            continue;
        }
        seen.insert(*entity);
        // Première image, ou retour après un trou : elle arrive déjà dans son allure.
        let known = beasts.states.remove(entity);
        let state = match known {
            Some(state) if followed && Arc::ptr_eq(&state.bones, &bones) => Seen::Before(state),
            _ => Seen::First(bones, velocity(&it, tick)),
        };
        jobs.push((*entity, state, at, gait.doing, away < NEAR));
    }
    beasts.states.retain(|e, _| seen.contains(e));
    let physics = world.get_resource::<Physics3d>();
    let filter = QueryFilter3d::solid_ground();
    let ground = |p: DVec3| {
        let p = Vec3::new(p.x as f32, p.y as f32, p.z as f32);
        (physics?.ground_below(p, 4.0, &filter)).map(|hit| f64::from(hit.point.y))
    };
    let done = se_core::par_map(&jobs, PER_JOB, |_, (entity, state, at, doing, near)| {
        let ground: Option<&dyn Fn(DVec3) -> Option<f64>> = near.then_some(&ground as _);
        match state {
            Seen::Before(state) => {
                let mut state = state.clone();
                state.step(*at, dt, *doing, ground);
                state
            }
            Seen::First(bones, velocity) => {
                let seed = entity.to_bits().wrapping_mul(7919);
                BeastState::arriving(Arc::clone(bones), *at, (*velocity, *doing), seed, ground)
            }
        }
    });
    for (job, state) in jobs.iter().zip(done) {
        beasts.states.insert(job.0, state);
    }
    world.insert_resource(beasts);
}

/// Une bête à montrer : déjà suivie, ou vue pour la première fois avec sa vitesse (m/s).
enum Seen {
    Before(BeastState),
    First(Arc<BeastBones>, Vec3),
}

/// Vitesse de `it` au dernier tick (m/s) ; nulle après un saut de place.
fn velocity(it: &EntityRef<'_>, tick: f32) -> Vec3 {
    let (Some(now), Some(before)) = (it.get::<Transform3d>(), it.get::<PreviousTransform3d>())
    else {
        return Vec3::ZERO;
    };
    let speed = (now.position() - before.0.position()).as_vec3() / tick.max(1e-3);
    if speed.length() < FASTEST {
        speed
    } else {
        Vec3::ZERO
    }
}

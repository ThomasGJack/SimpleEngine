//! Nuées, vols et bancs à l'écran (phase 199). Le serveur n'envoie que [`Flock`] ; chaque écran
//! calcule les individus autour du même chemin, vingt fois par seconde, et les dessine entre
//! deux pas.

use std::collections::{HashMap, HashSet};

use glam::{DVec3, Mat3, Mat4, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Flock, Transform3d};
use se_render::{FLOCK_POSES, ModelId, ModelInstance};
use se_seasons::flock::{hunter, wander};
use se_seasons::{FlockSim, flock_kind};

/// Durée d'un pas de calcul (s).
const STEP: f64 = 0.05;
/// Au-delà (m) du bord de son domaine, une nuée n'est ni calculée ni dessinée.
const SIGHT: f32 = 1500.0;

struct Kept {
    asked: Flock,
    sim: FlockSim,
    /// Instant du dernier pas (s).
    at: f64,
}

/// Nuées de l'image précédente.
#[derive(Default)]
pub struct FlockViews {
    kept: HashMap<Entity, Kept>,
}

pub(crate) fn any(world: &mut World) -> bool {
    let mut query = world.query::<&Flock>();
    query.iter(world).next().is_some()
}

/// Repère d'un corps qui avance vers `velocity`, tête vers −Z.
fn facing(velocity: Vec3) -> Mat3 {
    let back = -velocity.normalize_or(Vec3::NEG_Z);
    let right = Vec3::Y.cross(back).normalize_or(Vec3::X);
    Mat3::from_cols(right, back.cross(right), back)
}

impl FlockViews {
    /// Avance les nuées jusqu'à `now` (s) et ajoute leurs individus à `out`.
    pub fn draw<E>(
        &mut self,
        world: &mut World,
        (eye, origin): (Vec3, DVec3),
        now: f64,
        load: &mut impl FnMut(&str) -> Result<ModelId, E>,
        out: &mut Vec<ModelInstance>,
    ) -> Result<(), E> {
        let mut query = world.query::<(Entity, &Flock, Option<&Transform3d>)>();
        let mut seen = HashSet::new();
        for (entity, flock, place) in query.iter(world) {
            let Ok(kind) = flock_kind(&flock.species) else {
                continue;
            };
            let place = place.copied().unwrap_or_default();
            let home = (place.position() - origin).as_vec3();
            if home.distance(eye) > flock.radius + SIGHT {
                continue;
            }
            seen.insert(entity);
            let radius = flock.radius.max(1.0);
            let path = |t: f64| wander(kind, flock.seed, radius, t);
            let kept = self.kept.entry(entity);
            let fresh = || {
                let start = (now / STEP).floor() * STEP;
                Kept {
                    asked: flock.clone(),
                    sim: FlockSim::new(kind, flock.count as usize, flock.seed, path(start)),
                    at: start,
                }
            };
            let kept = kept.or_insert_with(fresh);
            if kept.asked != *flock || now < kept.at - STEP {
                *kept = fresh();
            }
            // Après un long arrêt, la nuée rejoint son chemin sans rejouer tout le temps passé.
            if now - kept.at > 1.0 {
                kept.at = ((now / STEP).floor() - 4.0) * STEP;
            }
            while kept.at < now {
                let goal = path(kept.at);
                let drift = (path(kept.at + 0.1) - goal) / 0.1;
                let danger = (flock.hunted)
                    .then(|| hunter(kind, flock.seed, radius, kept.at))
                    .flatten();
                kept.sim.step(STEP as f32, goal, drift, danger);
                kept.at += STEP;
            }
            let part = (1.0 - (kept.at - now) / STEP).clamp(0.0, 1.0) as f32;
            let mut poses = Vec::with_capacity(FLOCK_POSES);
            for k in 0..FLOCK_POSES {
                poses.push(load(&format!("{}{k}", kind.model))?);
            }
            out.reserve(kept.sim.count() + 1);
            for i in 0..kept.sim.count() {
                let (at, velocity) = kept.sim.shown(i, part);
                // Chacun bat à son rythme ; en montant, il bat plus vite.
                let own = i as f64 * 0.618_034;
                let beats = now * f64::from(kind.beat) * (1.0 + 0.08 * (own.fract() - 0.5)) + own;
                let pose = (beats.fract() * FLOCK_POSES as f64) as usize % FLOCK_POSES;
                out.push(ModelInstance::new(
                    poses[pose],
                    Mat4::from_mat3_translation(facing(velocity), home + at),
                ));
            }
            if flock.hunted
                && let Some(at) = hunter(kind, flock.seed, radius, now)
            {
                let ahead = hunter(kind, flock.seed, radius, now + 0.05).unwrap_or(at) - at;
                let model = if kind.swims { "@thon" } else { "@faucon" };
                let pose = ((now * 5.0).fract() * FLOCK_POSES as f64) as usize % FLOCK_POSES;
                let id = load(&format!("{model}{pose}"))?;
                out.push(ModelInstance::new(
                    id,
                    Mat4::from_mat3_translation(facing(ahead), home + at),
                ));
            }
        }
        self.kept.retain(|e, _| seen.contains(e));
        Ok(())
    }
}

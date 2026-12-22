//! Cohue (phase 81) : démarche des foules, un « Allure simplifié ».
//!
//! Allure (phase 79) cherche la meilleure pose dans une base de mouvements pour un
//! personnage proche. Pour des milliers de personnages animés sur le GPU, Cohue garde
//! l'idée sans le coût :
//!
//! - **Base minuscule** : quelques clips en place (repos, marche, course), chacun avec sa
//!   vitesse naturelle mesurée sur le pied d'appui ([`natural_speed`]), une fois par modèle.
//! - **Recherche** : la vitesse réelle du personnage (déplacement entre deux ticks, lissée)
//!   choisit le clip, avec hystérésis pour ne pas hésiter entre deux allures.
//! - **Pas de glissement** : la vitesse de lecture est ajustée pour que le pied d'appui
//!   avance à la vitesse du sol ; au changement de clip la **phase** du pas est gardée
//!   (même pied au sol), comme une transition d'Allure.
//! - Aucune pose calculée sur le CPU : seul l'`Animator` (clip, temps, vitesse) change, la
//!   foule reste sur le chemin GPU (phase 33).
//!
//! [`Stroll`] fait marcher un passant sur une boucle (vitesse et allure propres à chacun) :
//! foules d'ambiance et banc d'essai.

use std::collections::HashMap;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use se_command::EntityId;
use se_core::FixedStep;
use se_ecs::{Animator, Model3d, Transform3d};
use serde::{Deserialize, Serialize};

use crate::assets::AnimAssets;
use crate::pose::LocalPose;
use crate::retarget::standard_name;
use crate::skeleton::{AnimationClip, Skeleton};
use crate::system::AnimSettings;

/// Vitesse sous laquelle le personnage est à l'arrêt (m/s).
pub const STOP_SPEED: f32 = 0.15;
/// Lissage de la vitesse mesurée (constante de temps, secondes).
const SMOOTHING: f32 = 0.25;
/// Bornes de la vitesse de lecture ajustée.
const RATE_RANGE: (f32, f32) = (0.55, 1.7);

fn default_idle() -> String {
    "repos".to_owned()
}
fn default_walk() -> String {
    "marche".to_owned()
}
fn default_run() -> String {
    "course".to_owned()
}

/// Composant : choisit le clip et la vitesse de lecture d'après le déplacement réel.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrowdGait {
    /// Clip à l'arrêt.
    #[serde(default = "default_idle")]
    pub idle: String,
    /// Clip de marche.
    #[serde(default = "default_walk")]
    pub walk: String,
    /// Clip de course (ignoré si le modèle ne l'a pas).
    #[serde(default = "default_run")]
    pub run: String,
    /// Vitesse lissée (m/s), calculée.
    #[serde(default)]
    pub speed: f32,
    /// Dernière position vue (calculée, locale).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<[f32; 3]>,
}

impl Default for CrowdGait {
    fn default() -> Self {
        Self {
            idle: default_idle(),
            walk: default_walk(),
            run: default_run(),
            speed: 0.0,
            last: None,
        }
    }
}

/// Composant : passant qui suit une boucle (ellipse) autour de `center`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stroll {
    /// Centre de la boucle (x, z).
    pub center: [f32; 2],
    /// Demi-axes de l'ellipse (m).
    pub radius: [f32; 2],
    /// Vitesse de marche (m/s) ; 0 = immobile.
    pub speed: f32,
    /// Position sur la boucle (radians), avance avec le temps.
    #[serde(default)]
    pub angle: f32,
    /// Sens de rotation (+1 ou −1).
    #[serde(default = "plus_one")]
    pub direction: f32,
    /// Pause périodique : secondes d'arrêt toutes les 20 s (0 = jamais).
    #[serde(default)]
    pub pause: f32,
    /// Temps écoulé (calculé).
    #[serde(default)]
    pub time: f32,
}

fn plus_one() -> f32 {
    1.0
}

/// Vitesses naturelles des clips, par (modèle, clip) (ressource, calculée une fois).
#[derive(Resource, Default, Debug)]
pub struct GaitSpeeds(HashMap<(String, String), Option<f32>>);

/// Vitesse naturelle d'un clip en place (m/s) : vitesse moyenne, vers l'arrière, du bout de
/// semelle le plus bas (talon ou pointe : le pied d'appui roule sous le corps à la vitesse du
/// sol). Sans os de pied (LOD simplifiés), la cheville est estimée sous le genou. `None` sans
/// jambes.
#[must_use]
pub fn natural_speed(skeleton: &Skeleton, clip: &AnimationClip) -> Option<f32> {
    // Semelle (ou, sans pied, cheville estimée sous le genou au repos) de chaque jambe :
    // (nœud, talon et pointe dans le repère local de ce nœud).
    let find = |name: &str| {
        skeleton
            .nodes
            .iter()
            .position(|n| n.name == name || standard_name(&n.name) == Some(name))
    };
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let contact = |foot: &str, shin: &str| -> Option<(usize, [Vec3; 2])> {
        if let Some(i) = find(foot) {
            let m = rest.get(i)?;
            // Avant = −Z.
            let sole = [0.07, -0.17].map(|z| {
                let under = Vec3::new(m.w_axis.x, 0.0, m.w_axis.z + z);
                m.inverse().transform_point3(under)
            });
            return Some((i, sole));
        }
        let i = find(shin)?;
        let knee = rest.get(i)?.w_axis.truncate();
        let ankle = Vec3::new(knee.x, (knee.y * 0.1).min(0.08), knee.z);
        Some((i, [rest.get(i)?.inverse().transform_point3(ankle); 2]))
    };
    let (left, right) = (contact("pied.G", "tibia.G")?, contact("pied.D", "tibia.D")?);
    if clip.duration <= 0.0 {
        return None;
    }
    let samples = 60;
    let dt = clip.duration / samples as f32;
    let at = |t: f32| {
        let pose = LocalPose::sample(skeleton, clip, t, true);
        let g = pose.globals(skeleton, Mat4::IDENTITY);
        let p = |i: usize, local: Vec3| g.get(i).map_or(Vec3::ZERO, |m| m.transform_point3(local));
        [
            p(left.0, left.1[0]),
            p(left.0, left.1[1]),
            p(right.0, right.1[0]),
            p(right.0, right.1[1]),
        ]
    };
    // (distance, durée) semelle au sol, puis sur tout le cycle (clip qui ne touche pas le sol).
    let (mut grounded, mut whole) = ((0.0, 0.0), (0.0, 0.0));
    let mut prev = at(0.0);
    for s in 1..=samples {
        let now = at(dt * s as f32);
        let lowest = (0..prev.len())
            .min_by(|&a, &b| prev[a].y.total_cmp(&prev[b].y))
            .unwrap_or(0);
        let d = now[lowest] - prev[lowest];
        let far = Vec3::new(d.x, 0.0, d.z).length();
        whole = (whole.0 + far, whole.1 + dt);
        // Entre deux foulées d'une course, aucun pied ne donne la vitesse du sol.
        if prev[lowest].y.max(now[lowest].y) < 0.003 {
            grounded = (grounded.0 + far, grounded.1 + dt);
        }
        prev = now;
    }
    let (far, time) = if grounded.1 > 0.0 { grounded } else { whole };
    Some(far / time)
}

impl GaitSpeeds {
    fn get(&mut self, assets: &AnimAssets, model: &str, clip: &str) -> Option<f32> {
        *self
            .0
            .entry((model.to_owned(), clip.to_owned()))
            .or_insert_with(|| {
                let skeleton = assets.skeleton(model).ok()?;
                let c = assets.clip(model, clip).ok()?;
                natural_speed(&skeleton, &c).filter(|s| *s > 0.05)
            })
    }
}

/// Fait avancer les passants ([`Stroll`]) d'un tick.
fn step_strolls(world: &mut World, dt: f32) {
    let mut query = world.query::<(&mut Stroll, &mut Transform3d)>();
    for (mut stroll, mut transform) in query.iter_mut(world) {
        let cycle = 20.0;
        stroll.time = (stroll.time + dt) % cycle;
        let paused = stroll.pause > 0.0 && stroll.time < stroll.pause;
        if paused || stroll.speed <= 0.0 {
            continue;
        }
        let [a, b] = stroll.radius;
        let a = a.max(0.5);
        let b = b.max(0.5);
        // Pas angulaire pour avancer de `speed · dt` mètres sur l'ellipse.
        let (s, c) = stroll.angle.sin_cos();
        let tangent = Vec3::new(-a * s, 0.0, b * c);
        let step = stroll.speed * dt / tangent.length().max(1e-3);
        stroll.angle += step * stroll.direction;
        let (s, c) = stroll.angle.sin_cos();
        let pos = Vec3::new(
            stroll.center[0] + a * c,
            transform.translation.y,
            stroll.center[1] + b * s,
        );
        let heading = Vec3::new(-a * s, 0.0, b * c) * stroll.direction;
        transform.translation = pos;
        // Le personnage regarde vers −Z : lacet qui aligne −Z sur la direction de marche.
        transform.rotation.y = (-heading.x).atan2(-heading.z).to_degrees();
    }
}

/// Un tick de démarche : passants puis choix du clip et de la vitesse de lecture.
pub fn cohue_step(world: &mut World) {
    let Some(dt) = world.get_resource::<FixedStep>().map(|s| s.0) else {
        return;
    };
    if dt <= 0.0 {
        return;
    }
    let authority = world
        .get_resource::<AnimSettings>()
        .is_none_or(|s| s.authority);
    if !authority {
        return;
    }
    step_strolls(world, dt);
    if !world.contains_resource::<AnimAssets>() {
        return;
    }
    if !world.contains_resource::<GaitSpeeds>() {
        world.init_resource::<GaitSpeeds>();
    }
    let mut query = world.query::<(Entity, Option<&EntityId>, &CrowdGait)>();
    let mut entities: Vec<(u64, Entity)> = query
        .iter(world)
        .map(|(e, id, _)| (id.map_or(u64::MAX, |i| i.0), e))
        .collect();
    entities.sort();
    world.resource_scope(|world, mut speeds: bevy_ecs::world::Mut<GaitSpeeds>| {
        let Some(assets) = world.get_resource::<AnimAssets>() else {
            return;
        };
        let mut updates = Vec::with_capacity(entities.len());
        for (_, entity) in &entities {
            let Ok(e) = world.get_entity(*entity) else {
                continue;
            };
            let (Some(gait), Some(transform), Some(model), Some(animator)) = (
                e.get::<CrowdGait>(),
                e.get::<Transform3d>(),
                e.get::<Model3d>(),
                e.get::<Animator>(),
            ) else {
                continue;
            };
            let pos = transform.translation;
            let measured = gait.last.map_or(0.0, |last| {
                let d = pos - Vec3::from(last);
                Vec3::new(d.x, 0.0, d.z).length() / dt
            });
            let k = 1.0 - (-dt / SMOOTHING).exp();
            let speed = gait.speed + (measured - gait.speed) * k;
            let walk = speeds.get(assets, &model.model, &gait.walk);
            let run = speeds.get(assets, &model.model, &gait.run);
            let current_run = animator.clip == gait.run;
            let current_walk = animator.clip == gait.walk;
            let (clip, natural) = match (walk, run) {
                _ if speed
                    < STOP_SPEED
                        * if current_walk || current_run {
                            1.0
                        } else {
                            1.6
                        } =>
                {
                    (gait.idle.clone(), None)
                }
                (Some(w), Some(r)) => {
                    // Seuil au milieu des deux allures, ±10 % d'hystérésis.
                    let mid = (w + r) * 0.5 * if current_run { 0.9 } else { 1.1 };
                    if speed > mid {
                        (gait.run.clone(), Some(r))
                    } else {
                        (gait.walk.clone(), Some(w))
                    }
                }
                (Some(w), None) => (gait.walk.clone(), Some(w)),
                (None, Some(r)) => (gait.run.clone(), Some(r)),
                (None, None) => (gait.walk.clone(), None),
            };
            let rate = natural.map_or(1.0, |n| (speed / n).clamp(RATE_RANGE.0, RATE_RANGE.1));
            let mut next = animator.clone();
            if next.clip != clip {
                // Même phase du pas dans le nouveau clip : le même pied reste au sol.
                let old = assets
                    .clip(&model.model, &animator.clip)
                    .ok()
                    .map(|c| c.duration);
                let new = assets.clip(&model.model, &clip).ok().map(|c| c.duration);
                if let (Some(old), Some(new)) = (old, new)
                    && old > 0.0
                {
                    next.time = (animator.time / old).fract() * new;
                }
                next.clip = clip;
                next.looping = true;
            }
            next.speed = rate;
            updates.push((*entity, speed, pos, next));
        }
        for (entity, speed, pos, animator) in updates {
            if let Some(mut gait) = world.get_mut::<CrowdGait>(entity) {
                gait.speed = speed;
                gait.last = Some(pos.to_array());
            }
            if let Some(mut current) = world.get_mut::<Animator>(entity)
                && *current != animator
            {
                *current = animator;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn personnage_walk_has_a_plausible_speed() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/models/personnage.glb");
        let skel = crate::skeleton::load_skeleton_glb(&path).unwrap();
        let walk = &skel.clips[skel.clip_index("marche").unwrap()];
        let run = &skel.clips[skel.clip_index("course").unwrap()];
        let (w, r) = (
            natural_speed(&skel, walk).unwrap(),
            natural_speed(&skel, run).unwrap(),
        );
        assert!((0.5..2.5).contains(&w), "marche {w} m/s");
        assert!(r > w, "course {r} ≤ marche {w}");
    }
}

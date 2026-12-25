//! Analyse en direct : le composant [`GaitProbe`] mesure la marche d'un personnage pendant que
//! le jeu tourne. Sans ce composant, rien n'est calculé.

use glam::DVec3;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{With, Without};
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use serde::{Deserialize, Serialize};

use super::{GaitKind, GaitRecorder, GaitReport};
use crate::assets::AnimAssets;
use crate::eval::evaluate_entity;
use crate::foot_ik::{GroundProvider, GroundQuery, WorldGround};

/// Images mesurées par pas de temps : 120 par seconde à 20 Hz.
const FRAMES: usize = 6;
/// Temps entre deux résultats (s).
const EVERY: f32 = 0.5;

fn eight() -> f32 {
    8.0
}

/// Composant « GaitProbe » : mesure la marche du personnage, animé, physique ou les deux. Le
/// moteur remplit `result` deux fois par seconde ; retirer le composant arrête tout.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GaitProbe {
    /// Durée mesurée (s) : les dernières secondes.
    #[serde(default = "eight")]
    pub seconds: f32,
    /// Mesures (calculées), absentes pendant la première demi-seconde.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<GaitSummary>,
}

impl Default for GaitProbe {
    fn default() -> Self {
        Self {
            seconds: eight(),
            result: None,
        }
    }
}

/// Mesures d'une marche, en unités courantes. Une valeur absente n'a pas pu être mesurée.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GaitSummary {
    /// Allure reconnue.
    pub kind: GaitKind,
    /// Rien à signaler.
    pub good: bool,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Pas par minute.
    pub cadence: Option<f32>,
    /// Longueur de deux pas (m).
    pub stride: Option<f32>,
    /// Part du cycle où un pied porte (%).
    pub stance: Option<f32>,
    /// Part du cycle où les deux pieds portent (%).
    pub double_support: Option<f32>,
    /// Temps en l'air entre deux appuis (s).
    pub flight: f32,
    /// Plus forte flexion des genoux en vol, gauche et droite (degrés).
    pub knees: [f32; 2],
    /// Force du sol : moyenne et pic, en poids du corps.
    pub force_mean: Option<f32>,
    /// Voir `force_mean`.
    pub force_peak: f32,
    /// Glissement du pied le pire (cm par appui).
    pub slip_cm: f32,
    /// Ce qui cloche, en clair.
    pub problems: Vec<String>,
}

impl From<GaitReport> for GaitSummary {
    fn from(r: GaitReport) -> Self {
        Self {
            kind: r.kind,
            good: r.problems.is_empty(),
            speed: r.speed_m_s,
            cadence: r.cadence_steps_min,
            stride: r.stride_m,
            stance: r.stance_pct,
            double_support: r.double_support_pct,
            flight: r.flight_s,
            knees: r.knee_swing_deg,
            force_mean: r.mean_force_bw,
            force_peak: r.peak_force_bw,
            slip_cm: r.worst_slip_cm,
            problems: r.problems,
        }
    }
}

/// Enregistrement en cours d'un [`GaitProbe`] (jamais enregistré ni répliqué).
#[derive(Component)]
struct Tape {
    recorder: GaitRecorder,
    since: f32,
}

/// Mesure les personnages qui portent un [`GaitProbe`] pendant le pas de temps qui se termine.
pub(crate) fn watch_step(world: &mut World, provider: Option<GroundProvider>, dt: f32) {
    let left: Vec<Entity> = world
        .query_filtered::<Entity, (With<Tape>, Without<GaitProbe>)>()
        .iter(world)
        .collect();
    for e in left {
        world.entity_mut(e).remove::<Tape>();
    }
    let watched: Vec<(Entity, f32)> = world
        .query::<(Entity, &GaitProbe)>()
        .iter(world)
        .map(|(e, p)| (e, p.seconds.clamp(1.0, 60.0)))
        .collect();
    if watched.is_empty() || dt <= 0.0 {
        return;
    }
    for (e, seconds) in watched {
        let mut tape = world.entity_mut(e).take::<Tape>();
        record(world, provider, e, &mut tape, seconds, dt);
        let Some(mut tape) = tape else { continue };
        tape.since += dt;
        let result = (tape.since >= EVERY).then(|| {
            tape.since = 0.0;
            tape.recorder.report().map(GaitSummary::from)
        });
        let mut entity = world.entity_mut(e);
        entity.insert(tape);
        if let Some(result) = result
            && let Some(mut probe) = entity.get_mut::<GaitProbe>()
        {
            probe.result = result;
        }
    }
}

fn record(
    world: &World,
    provider: Option<GroundProvider>,
    e: Entity,
    tape: &mut Option<Tape>,
    seconds: f32,
    dt: f32,
) {
    let Ok(entity) = world.get_entity(e) else {
        return;
    };
    let Some(now) = entity.get::<Transform3d>().copied() else {
        return;
    };
    let ground = WorldGround { world, provider };
    for i in 0..FRAMES {
        let alpha = i as f32 / FRAMES as f32;
        let place = se_core::interpolated_transform3d(&entity, alpha).unwrap_or(now);
        let Some(pose) = evaluate_entity(world, e, alpha * dt, Some(place)) else {
            return;
        };
        if tape.is_none() {
            let sole = world
                .get_resource::<AnimAssets>()
                .zip(entity.get::<Model3d>())
                .and_then(|(assets, m)| assets.sole(&m.model));
            *tape =
                GaitRecorder::new(pose.skeleton.clone(), sole, dt / FRAMES as f32).map(|r| Tape {
                    recorder: r.keeping(seconds),
                    since: 0.0,
                });
        }
        let Some(tape) = tape else { return };
        let level = pose.root.w_axis.y;
        tape.recorder
            .push(&pose.globals, pose.root, pose.origin, &|p| {
                let at = pose.origin + p.as_dvec3();
                // Cherché depuis la hauteur du genou : ni un plafond, ni un toit.
                let from = at.y.max(place.position().y) + 0.4;
                ground
                    .ground_height(at.x as f32, at.z as f32, from as f32)
                    .map_or(level, |y| (DVec3::Y * f64::from(y) - pose.origin).y as f32)
            });
    }
}

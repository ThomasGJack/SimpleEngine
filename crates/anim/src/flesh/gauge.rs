//! Mesures d'un personnage étudié (composant `BodyStudy`) : chair calculée au rythme du jeu,
//! même sans fenêtre, force au sol, vitesse du bassin, tension des muscles et articulations.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{DVec3, Mat4, Vec3};
use se_physics::{Physics3d, QueryFilter3d};
use serde::Serialize;

use super::component::{BodyStudy, Flesh};
use super::field::FleshBody;
use super::muscles::MUSCLES;
use crate::active_ragdoll::{ActiveRagdoll, RagdollSim};
use crate::anatomy::BodyPart;
use crate::skeleton::Skeleton;

/// Pas de calcul de la chair entre deux ticks : un choc dure quelques centièmes de seconde.
const STEPS: usize = 4;

/// Mesure d'un membre.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LimbGauge {
    /// Nom du membre.
    pub limb: &'static str,
    /// Plus grand écart de la peau avec sa forme au repos, maintenant (mm).
    pub deformation_mm: f32,
    /// Le même, au pire moment depuis le début de la chute (mm).
    pub peak_mm: f32,
    /// Part de la course de l'articulation la plus proche d'une butée : 0 libre, 1 en butée.
    pub joint: f32,
}

/// Mesures d'un corps.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct BodyReport {
    /// Secondes depuis le début de la chute.
    pub seconds: f32,
    /// Vitesse du bassin (m/s), maintenant et la plus grande de la chute.
    pub pelvis_speed: f32,
    /// Voir [`Self::pelvis_speed`].
    pub peak_pelvis_speed: f32,
    /// Force reçue du sol et du décor (N), maintenant et la plus grande de la chute.
    pub ground_force: f32,
    /// Voir [`Self::ground_force`].
    pub peak_ground_force: f32,
    /// Membres, du bassin aux pieds.
    pub limbs: Vec<LimbGauge>,
    /// Muscles : identifiant, nom, tension (0 à 1) à droite puis à gauche.
    pub muscles: Vec<(&'static str, &'static str, [f32; 2])>,
}

impl BodyReport {
    /// Plus grande déformation (mm) de la chute.
    #[must_use]
    pub fn peak_deformation(&self) -> f32 {
        self.limbs.iter().map(|l| l.peak_mm).fold(0.0, f32::max)
    }
}

/// Chair et mesures d'un corps étudié.
pub struct Gauge {
    /// Chair au dernier tick, pour les captures.
    pub flesh: FleshBody,
    /// Mesures du dernier tick.
    pub report: BodyReport,
    skeleton: std::sync::Arc<Skeleton>,
    /// Os et place du personnage au dernier tick.
    last: Option<(DVec3, Mat4, Vec<Mat4>)>,
    falls: u32,
}

/// Mesures des personnages étudiés du monde.
#[derive(Resource, Default)]
pub struct BodyGauges(pub HashMap<Entity, Gauge>);

/// Un corps à mesurer : ses os dans le repère de `origin`, après le tick.
pub(crate) struct Measured<'a> {
    pub entity: Entity,
    pub skeleton: &'a std::sync::Arc<Skeleton>,
    pub origin: DVec3,
    pub root: Mat4,
    pub globals: Vec<Mat4>,
    pub ragdoll: &'a ActiveRagdoll,
    pub sim: Option<&'a RagdollSim>,
}

impl BodyGauges {
    /// Oublie les corps que plus rien n'étudie.
    pub(crate) fn keep_studied(&mut self, world: &World) {
        self.0.retain(|e, _| world.get::<BodyStudy>(*e).is_some());
    }

    /// Avance la chair et les mesures d'un corps de `dt` secondes.
    pub(crate) fn measure(
        &mut self,
        world: &World,
        physics: &Physics3d,
        m: &Measured<'_>,
        dt: f32,
    ) {
        let Some(skin) = m.skeleton.body.clone() else {
            return;
        };
        let build = (world.get::<Flesh>(m.entity).copied().unwrap_or_default()).build();
        let same = (self.0.get(&m.entity))
            .is_some_and(|g| std::sync::Arc::ptr_eq(&g.skeleton, m.skeleton));
        if !same {
            let Some(flesh) = FleshBody::new(m.skeleton, build) else {
                return;
            };
            let gauge = Gauge {
                flesh,
                report: BodyReport::default(),
                skeleton: m.skeleton.clone(),
                last: None,
                falls: m.ragdoll.falls,
            };
            self.0.insert(m.entity, gauge);
        }
        let Some(gauge) = self.0.get_mut(&m.entity) else {
            return;
        };
        gauge.flesh.set_build(build);
        // Le calcul se fait autour du point fixe du tick d'avant.
        let anchor = gauge.last.as_ref().map_or(m.origin, |l| l.0);
        let moved = Mat4::from_translation((m.origin - anchor).as_vec3());
        let root = moved * m.root;
        let globals: Vec<Mat4> = m.globals.iter().map(|g| moved * *g).collect();
        let (from_root, from) = match gauge.last.take() {
            Some((_, r, g)) if g.len() == globals.len() => (r, g),
            _ => (root, globals.clone()),
        };
        let filter = QueryFilter3d::solid_ground()
            .excluding(m.entity)
            .measured_from(anchor);
        let torques = m.sim.map(RagdollSim::torques);
        let effort = torques.as_deref().ok_or_else(|| m.ragdoll.bracing());
        let mut pose = Vec::new();
        let h = dt / STEPS as f32;
        for k in 1..=STEPS {
            let t = k as f32 / STEPS as f32;
            let mix = |a: &Mat4, b: &Mat4| *a + (*b - *a) * t;
            let root = mix(&from_root, &root);
            let bones: Vec<Mat4> = (from.iter().zip(&globals))
                .map(|(a, b)| mix(a, b))
                .collect();
            let back = root.inverse();
            let local: Vec<Mat4> = bones.iter().map(|g| back * *g).collect();
            pose.clear();
            crate::palette(m.skeleton, &local, &mut pose);
            gauge
                .flesh
                .look_around(&skin, physics.rapier(), &filter, &root, &pose);
            gauge
                .flesh
                .pull(effort, &skin, &root, &pose, m.ragdoll.mass, h);
            gauge.flesh.step(&skin, &root, &pose, h);
        }
        gauge.read(m, (&from, &globals), &pose, dt);
        gauge.last = Some((anchor, root, globals));
    }
}

impl Gauge {
    fn read(&mut self, m: &Measured<'_>, (from, to): (&[Mat4], &[Mat4]), pose: &[Mat4], dt: f32) {
        let report = &mut self.report;
        if m.ragdoll.falls != self.falls {
            self.falls = m.ragdoll.falls;
            *report = BodyReport::default();
        }
        report.seconds += dt;
        let pelvis = m.skeleton.node_index("bassin");
        let place = |g: &[Mat4]| {
            pelvis
                .and_then(|i| g.get(i))
                .map_or(Vec3::ZERO, |m| m.w_axis.truncate())
        };
        report.pelvis_speed = place(to).distance(place(from)) / dt;
        if let Some(sim) = m.sim {
            // La courbe du corps physique est plus fine que le tick.
            let trace = sim.trace();
            report.ground_force = trace.force();
            for [_, speed, force] in trace.curve() {
                report.peak_pelvis_speed = report.peak_pelvis_speed.max(speed);
                report.peak_ground_force = report.peak_ground_force.max(force);
            }
        } else {
            report.ground_force = m.ragdoll.mass * 9.81;
            report.peak_pelvis_speed = report.peak_pelvis_speed.max(report.pelvis_speed);
        }
        let flesh = &self.flesh;
        let before = std::mem::take(&mut report.limbs);
        report.limbs = (0..flesh.len())
            .map(|i| {
                let (part, side) = (flesh.part(i), flesh.side(i));
                let now = flesh.reach(i) * 1e3;
                LimbGauge {
                    limb: limb_name(part, side),
                    deformation_mm: now,
                    peak_mm: before.get(i).map_or(now, |b| b.peak_mm.max(now)),
                    joint: flesh.near_limit(part, side, pose),
                }
            })
            .collect();
        let [right, left] = flesh.tension();
        report.muscles = (MUSCLES.iter().enumerate())
            .map(|(i, muscle)| (muscle.key, muscle.name, [right[i], left[i]]))
            .collect();
    }
}

/// Membre en toutes lettres : le personnage regarde vers −Z, sa droite est du côté +X.
fn limb_name(part: BodyPart, side: f32) -> &'static str {
    let right = side > 0.0;
    match (part, right) {
        (BodyPart::Pelvis, _) => "bassin",
        (BodyPart::Torso, _) => "torse",
        (BodyPart::Head, _) => "tête",
        (BodyPart::UpperArm, true) => "bras droit",
        (BodyPart::UpperArm, false) => "bras gauche",
        (BodyPart::Forearm, true) => "avant-bras droit",
        (BodyPart::Forearm, false) => "avant-bras gauche",
        (BodyPart::Hand, true) => "main droite",
        (BodyPart::Hand, false) => "main gauche",
        (BodyPart::Thigh, true) => "cuisse droite",
        (BodyPart::Thigh, false) => "cuisse gauche",
        (BodyPart::Shank, true) => "jambe droite",
        (BodyPart::Shank, false) => "jambe gauche",
        (BodyPart::Foot, true) => "pied droit",
        (BodyPart::Foot, false) => "pied gauche",
    }
}

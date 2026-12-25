//! Cycles de marche et de course d'une vraie personne (phase 190), préparés pour un squelette.
//!
//! `data/humain.glb` : un cycle de marche, un cycle de course et une pose debout, sur 22 os.
//! Mouvements captés par l'université Carnegie Mellon : « The data used in this project was
//! obtained from mocap.cs.cmu.edu. The database was created with funding from NSF
//! EIA-0196217. » Voir `docs/references-calculees/docs/15_marche.md`.
//!
//! La trajectoire des pieds en sort sous une forme sans longueur ni durée ([`FootCurve`]) : elle
//! sert à toutes les vitesses et à toutes les tailles.

use std::collections::HashMap;
use std::f32::consts::PI;
use std::sync::{Arc, Mutex, OnceLock};

use bevy_ecs::resource::Resource;
use glam::{Mat4, Quat, Vec3};

use crate::assets::AnimAssets;
use crate::body::{position, rotation};
use crate::error::AnimError;
use crate::gait::{GRAVITY, Leg, REFERENCE_LEG, Sole, Walker, record_clip};
use crate::joints::MassModel;
use crate::pose::LocalPose;
use crate::retarget::{BoneMap, retarget_clip};
use crate::skeleton::{Skeleton, skeleton_from_glb_bytes};

const HUMAN: &[u8] = include_bytes!("../../data/humain.glb");
/// Points d'une courbe du pied.
const POINTS: usize = 32;
/// Poses gardées par cycle.
const POSES: usize = 48;
/// Part de sa longueur dont une jambe en appui peut s'étendre : le genou garde 6°.
pub(super) const STRAIGHT: f32 = 0.9986;

/// Position de la cheville d'un pied posé (repère du pied, sol à 0) quand il roule de `pitch`
/// (rad, pointe levée positive) : il pivote sur le talon ou sur l'avant, sans glisser.
pub(super) fn rolled(leg: &Leg, forward: Vec3, pitch: f32) -> Vec3 {
    let pivot = if pitch > 0.0 { leg.heel } else { leg.ball };
    let lifted = Vec3::Y * leg.ankle.y;
    pivot + lifted - Quat::from_axis_angle(forward.cross(Vec3::Y), pitch) * pivot
}

/// Trajet d'un pied, moyenne du gauche et du droit. Appui et vol vont chacun de 0 à 1.
#[derive(Debug, Clone, Default)]
pub(super) struct FootCurve {
    stance_pitch: Vec<f32>,
    swing_pitch: Vec<f32>,
    /// Part du trajet faite pendant le vol.
    ahead: Vec<f32>,
    /// Hauteur au-dessus du sol (m, taille de référence).
    lift: Vec<f32>,
    /// Écart vers l'extérieur (m).
    out: Vec<f32>,
}

/// Un point d'une [`FootCurve`] en vol.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Swing {
    pub pitch: f32,
    pub ahead: f32,
    pub lift: f32,
    pub out: f32,
}

fn read(curve: &[f32], x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0) * (curve.len().max(2) - 1) as f32;
    let i = (x as usize).min(curve.len().saturating_sub(2));
    match (curve.get(i), curve.get(i + 1)) {
        (Some(a), Some(b)) => a + (b - a) * (x - i as f32),
        _ => 0.0,
    }
}

impl FootCurve {
    pub(super) fn stance(&self, x: f32) -> f32 {
        read(&self.stance_pitch, x)
    }

    pub(super) fn swing(&self, x: f32) -> Swing {
        Swing {
            pitch: read(&self.swing_pitch, x),
            ahead: read(&self.ahead, x),
            lift: read(&self.lift, x),
            out: read(&self.out, x),
        }
    }
}

/// Un cycle capté : trajet des pieds et place du corps au-dessus d'eux.
#[derive(Debug, Clone, Default)]
pub(super) struct Cycle {
    pub curve: FootCurve,
    /// Instant de la pose du pied gauche, en part du clip.
    start: f32,
    /// Part du cycle où un pied porte.
    pub duty: f32,
    /// Avance du pied sur le corps au milieu de l'appui (m).
    pub mid: f32,
    /// Écart du pied au milieu du corps (m).
    pub side: f32,
}

/// La personne de référence.
struct Human {
    skeleton: Arc<Skeleton>,
    walk: Cycle,
    run: Cycle,
}

fn human() -> Option<&'static Human> {
    static HUMAN_GAIT: OnceLock<Option<Human>> = OnceLock::new();
    HUMAN_GAIT
        .get_or_init(|| {
            let skeleton = Arc::new(skeleton_from_glb_bytes(HUMAN).ok()?);
            Some(Human {
                walk: extract(&skeleton, "marche")?,
                run: extract(&skeleton, "course")?,
                skeleton,
            })
        })
        .as_ref()
}

fn extract(skeleton: &Arc<Skeleton>, name: &str) -> Option<Cycle> {
    let clip = skeleton.clips.get(skeleton.clip_index(name)?)?;
    let walker = Walker::of(skeleton, None)?;
    let report = record_clip(skeleton, clip, None).ok()?.report()?;
    let speed = crate::natural_speed(skeleton, clip)?;
    let period = clip.duration;
    let right = walker.forward.cross(Vec3::Y);
    let mut cycle = Cycle::default();
    let zero = || vec![0.0f32; POINTS + 1];
    let mut curve = FootCurve {
        stance_pitch: zero(),
        swing_pitch: zero(),
        ahead: zero(),
        lift: zero(),
        out: zero(),
    };
    for (side, foot) in ["gauche", "droite"].into_iter().enumerate() {
        let (strike, lift) = report
            .footfalls
            .iter()
            .filter(|f| f.foot == foot && f.start_s > 0.0)
            .find_map(|f| Some((f.start_s, f.end_s?)))?;
        if side == 0 {
            cycle.start = (strike / period).rem_euclid(1.0);
        }
        cycle.duty += (lift - strike) / period * 0.5;
        let leg = &walker.legs[side];
        let outward = if side == 0 { -right } else { right };
        // Pied à l'instant `t` : relevé de la pointe et point du sol sous la cheville, le
        // roulement retiré, dans un monde où le corps avance.
        let at = |t: f32| {
            let g = LocalPose::sample(skeleton, clip, t, true).globals(skeleton, Mat4::IDENTITY);
            let node = &g[leg.chain[2]];
            let sole = rotation(node) * leg.foot_rest.inverse() * (leg.ball - leg.heel);
            let pitch = sole.y.atan2(sole.dot(walker.forward));
            let place = position(node) - rolled(leg, walker.forward, pitch);
            (pitch, place + walker.forward * (speed * t))
        };
        let samples = |from: f32, to: f32| {
            (0..=POINTS).map(move |i| from + (to - from) * i as f32 / POINTS as f32)
        };
        let stance: Vec<_> = samples(strike, lift).map(at).collect();
        let place = stance.iter().map(|(_, p)| *p).sum::<Vec3>() / stance.len() as f32;
        cycle.mid +=
            (place.dot(walker.forward) - speed * (strike + lift) * 0.5) * 0.5;
        cycle.side += place.dot(outward) * 0.5;
        for (sum, (pitch, _)) in curve.stance_pitch.iter_mut().zip(&stance) {
            *sum += pitch * 0.5;
        }
        let stride = speed * period;
        let swing: Vec<_> = samples(lift, strike + period)
            .map(at)
            .map(|(pitch, p)| {
                let d = p - place;
                (pitch, d.dot(walker.forward) / stride, d.y, d.dot(outward))
            })
            .collect();
        let (first, last) = (swing[0], swing[POINTS]);
        for (i, s) in swing.iter().enumerate() {
            let x = i as f32 / POINTS as f32;
            // Départ et arrivée exactement au sol.
            let fix = |v: f32, a: f32, b: f32| (v - a * (1.0 - x) - b * x) * 0.5;
            curve.swing_pitch[i] += s.0 * 0.5;
            curve.ahead[i] += fix(s.1, first.1, last.1 - 1.0);
            curve.lift[i] += fix(s.2, first.2, last.2).max(0.0);
            curve.out[i] += fix(s.3, first.3, last.3);
        }
    }
    cycle.curve = curve;
    Some(cycle)
}

/// Une pose du corps pendant un cycle.
#[derive(Debug, Clone)]
struct Frame {
    pose: LocalPose,
    /// Bassin (repère du modèle).
    pelvis: Vec3,
    /// Hauteur du centre de masse au-dessus du bassin.
    center: f32,
}

/// Cycles posés sur le squelette d'un modèle.
#[derive(Debug, Clone)]
pub struct ModelGait {
    /// Jambes du modèle.
    pub walker: Walker,
    pub(super) walk: Cycle,
    pub(super) run: Cycle,
    walk_frames: Vec<Frame>,
    run_frames: Vec<Frame>,
    stand: Frame,
    /// Hauteur moyenne du bassin en marche et en course.
    heights: [f32; 2],
    /// Pivot de mesure du bassin (repère du modèle → repère de son parent).
    pelvis_parent: Mat4,
}

impl ModelGait {
    /// Prépare les cycles pour `skeleton`.
    ///
    /// # Errors
    /// [`AnimError::Model`] : pas deux jambes, ou des os intercalés entre cuisse, tibia et pied.
    pub fn build(model: &str, skeleton: &Skeleton, sole: Option<Sole>) -> Result<Self, AnimError> {
        let fail = |reason: String| AnimError::Model {
            path: model.to_owned(),
            reason,
        };
        let walker = Walker::of(skeleton, sole).ok_or_else(|| {
            fail(format!(
                "Stride a besoin de deux jambes (cuisse/tibia/pied.G|D ou noms Mixamo) ; os existants : {}",
                skeleton.node_names().join(", ")
            ))
        })?;
        for leg in &walker.legs {
            let [a, b, c] = leg.chain;
            let parent = |i: usize| skeleton.nodes.get(i).and_then(|n| n.parent);
            if parent(b) != Some(a) || parent(c) != Some(b) || parent(a) != Some(walker.pelvis) {
                return Err(fail(format!(
                    "la jambe « {} » a des os entre la hanche, le genou et la cheville : reliez-les directement",
                    skeleton.nodes[a].name
                )));
            }
        }
        let human = human().ok_or_else(|| fail("mouvements humains illisibles".to_owned()))?;
        let map = BoneMap::auto(&human.skeleton, skeleton);
        let masses = MassModel::of(skeleton);
        let frame = |clip: &crate::AnimationClip, t: f32| {
            let pose = LocalPose::sample(skeleton, clip, t, true);
            let globals = pose.globals(skeleton, Mat4::IDENTITY);
            let pelvis = position(&globals[walker.pelvis]);
            Frame {
                pose,
                pelvis,
                center: masses.center(&globals).y - pelvis.y,
            }
        };
        let on_model = |name: &str| {
            let clip = human
                .skeleton
                .clip_index(name)
                .and_then(|i| human.skeleton.clips.get(i));
            clip.map(|c| retarget_clip(&human.skeleton, c, skeleton, &map, 60.0))
                .ok_or_else(|| fail(format!("mouvement humain « {name} » absent")))
        };
        let frames = |name: &str, cycle: &Cycle| -> Result<Vec<Frame>, AnimError> {
            let clip = on_model(name)?;
            Ok((0..POSES)
                .map(|i| {
                    let phase = cycle.start + i as f32 / POSES as f32;
                    frame(&clip, phase.rem_euclid(1.0) * clip.duration)
                })
                .collect())
        };
        let parent = skeleton.nodes[walker.pelvis].parent;
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let mut gait = Self {
            walk_frames: frames("marche", &human.walk)?,
            run_frames: frames("course", &human.run)?,
            stand: frame(&on_model("repos")?, 0.0),
            walk: human.walk.clone(),
            run: human.run.clone(),
            heights: [0.0; 2],
            pelvis_parent: parent
                .and_then(|p| rest.get(p))
                .map_or(Mat4::IDENTITY, Mat4::inverse),
            walker,
        };
        let mean = |f: &[Frame]| f.iter().map(|f| f.pelvis.y).sum::<f32>() / f.len() as f32;
        gait.heights = [mean(&gait.walk_frames), mean(&gait.run_frames)];
        gait.heights[0] += gait.rise();
        // Debout : jambes presque tendues, pieds à plat.
        let legs = &gait.walker.legs;
        gait.stand.pelvis.y += gait
            .reach(&gait.stand, 0, legs[0].ankle)
            .min(gait.reach(&gait.stand, 1, legs[1].ankle));
        Ok(gait)
    }

    /// Ce que le bassin peut monter pour que la jambe `side` soit juste presque tendue, la
    /// cheville en `ankle`.
    fn reach(&self, frame: &Frame, side: usize, ankle: Vec3) -> f32 {
        let to = self.hip(frame, side) - ankle;
        let bones = self.walker.legs[side].bones;
        let long = (bones[0] + bones[1]) * STRAIGHT;
        (long * long - to.with_y(0.0).length_squared()).max(0.0).sqrt() - to.y
    }

    fn hip(&self, frame: &Frame, side: usize) -> Vec3 {
        let turn = self.model_rotation(frame.pose.nodes[self.walker.pelvis].rotation);
        let local = frame.pose.nodes[self.walker.legs[side].chain[0]].translation;
        let scale = self.pelvis_parent.inverse().to_scale_rotation_translation().0
            * frame.pose.nodes[self.walker.pelvis].scale;
        frame.pelvis + turn * (local * scale)
    }

    fn model_rotation(&self, local: Quat) -> Quat {
        rotation(&self.pelvis_parent).inverse() * local
    }

    /// Le squelette de la capture garde les genoux trop pliés en appui (fiche 15, « Limites ») :
    /// le bassin est remonté jusqu'à ce que la jambe d'appui soit presque tendue, une fois par
    /// pas, comme chez une vraie personne.
    fn rise(&self) -> f32 {
        let w = &self.walker;
        let stride = 1.306 * w.size();
        let duty = self.walk.duty;
        let mut rise = f32::INFINITY;
        for (i, frame) in self.walk_frames.iter().enumerate() {
            let phase = i as f32 / POSES as f32;
            for side in 0..2 {
                let p = (phase + 0.5 * side as f32).fract();
                if p >= duty {
                    continue;
                }
                let x = p / duty;
                let leg = &w.legs[side];
                let right = w.forward.cross(Vec3::Y);
                let out = if side == 0 { -right } else { right };
                let ankle = w.forward
                    * (self.walk.mid * w.size() + stride * (duty * 0.5 - p))
                    + out * (self.walk.side * w.size())
                    + rolled(leg, w.forward, self.walk.curve.stance(x));
                rise = rise.min(self.reach(frame, side, ankle));
            }
        }
        // Seul le réglage de la capture est repris : pas plus de 3 % de la jambe.
        rise.clamp(-0.03 * w.leg, 0.03 * w.leg)
    }

    /// Pose du corps (jambes comprises, avant de les poser) et bassin, dans le repère du modèle.
    /// `phase` : 0 à la pose du pied gauche ; `gait` : 0 debout à 1 en marche ou en course ;
    /// `run` : 0 marche, 1 course ; `bounce` : pour la marche, amplitude verticale par rapport à
    /// la capture ; `step` : durée d'un pas (s) et part d'appui, pour la course.
    pub(super) fn body(
        &self,
        phase: f32,
        gait: f32,
        run: f32,
        bounce: f32,
        (step, duty): (f32, f32),
    ) -> (LocalPose, Vec3) {
        let pick = |frames: &[Frame]| {
            let x = phase.rem_euclid(1.0) * POSES as f32;
            let i = x as usize % POSES;
            (i, (i + 1) % POSES, x - x.floor(), frames.len())
        };
        let (i, j, x, _) = pick(&self.walk_frames);
        let sample = |frames: &[Frame]| {
            let (a, b) = (&frames[i], &frames[j]);
            let mut pose = a.pose.clone();
            mix(&mut pose, &b.pose, x);
            (
                pose,
                a.pelvis.lerp(b.pelvis, x),
                a.center + (b.center - a.center) * x,
            )
        };
        let walking = || {
            let (pose, mut pelvis, _) = sample(&self.walk_frames);
            let mean = self.walk_frames.iter().map(|f| f.pelvis.y).sum::<f32>() / POSES as f32;
            pelvis.y = self.heights[0] + (pelvis.y - mean) * bounce;
            (pose, pelvis)
        };
        let running = || {
            let (pose, mut pelvis, center) = sample(&self.run_frames);
            let mean = self.run_frames.iter().map(|f| f.center).sum::<f32>() / POSES as f32;
            // Le centre de masse suit la pesanteur : chute libre en vol, appui en demi-sinus.
            pelvis.y =
                self.heights[1] + ballistic(phase * 2.0, step, duty * 2.0) - (center - mean);
            (pose, pelvis)
        };
        let (mut pose, mut pelvis) = if run <= 0.0 {
            walking()
        } else if run >= 1.0 {
            running()
        } else {
            let (mut pose, pelvis) = walking();
            let (other, to) = running();
            mix(&mut pose, &other, run);
            (pose, pelvis.lerp(to, run))
        };
        if gait < 1.0 {
            mix(&mut pose, &self.stand.pose, 1.0 - gait);
            pelvis = self.stand.pelvis.lerp(pelvis, gait);
        }
        (pose, pelvis)
    }

    /// Range le bassin, donné dans le repère du modèle, dans la pose locale.
    pub(super) fn put_pelvis(&self, pose: &mut LocalPose, at: Vec3, turn: Quat) {
        let node = &mut pose.nodes[self.walker.pelvis];
        let parent = rotation(&self.pelvis_parent);
        node.translation = self.pelvis_parent.transform_point3(at);
        node.rotation = (parent * turn * parent.inverse() * node.rotation).normalize();
    }
}

/// Mélange rapide de deux poses proches : translations et rotations, sans slerp.
fn mix(a: &mut LocalPose, b: &LocalPose, w: f32) {
    for (a, b) in a.nodes.iter_mut().zip(&b.nodes) {
        a.translation = a.translation.lerp(b.translation, w);
        a.rotation = a.rotation.lerp(b.rotation, w);
    }
}

/// Hauteur, autour de sa moyenne, d'un corps qui court : `x` compte les pas depuis une pose,
/// `step` : durée d'un pas (s), `duty` : part du pas où un pied porte. Appui : force en
/// demi-sinus dont la moyenne sur un pas vaut le poids ; vol : chute libre à 9,81 m/s².
fn ballistic(x: f32, step: f32, duty: f32) -> f32 {
    let d = duty.clamp(0.2, 1.0);
    let x = x.rem_euclid(1.0);
    // Temps en pas, hauteur en g × pas². Appui : y'' = (π / 2d) sin(πx/d) − 1 ; vol : y'' = −1.
    // Le corps revient à la même hauteur un pas plus tard : y'(0) = −(1 − d) / 2.
    let air = 1.0 - d;
    let linear = 0.5 * (1.0 - air);
    let leaving = d * linear - d * d * 0.5;
    let height = if x < d {
        x * linear - (d / (2.0 * PI)) * (PI * x / d).sin() - x * x * 0.5
    } else {
        let t = x - d;
        leaving + 0.5 * air * t - 0.5 * t * t
    };
    let mean = d * d * linear * 0.5 - d * d / (PI * PI) - d.powi(3) / 6.0
        + leaving * air
        + air.powi(3) / 12.0;
    (height - mean) * GRAVITY * step * step
}

/// Cycles préparés, par modèle (ressource ECS).
#[derive(Resource, Default)]
pub struct GaitCache(Mutex<HashMap<String, Result<Arc<ModelGait>, AnimError>>>);

impl GaitCache {
    /// Cycles du modèle `model`, préparés une fois puis gardés.
    ///
    /// # Errors
    /// Modèle illisible ou sans jambes reconnues.
    pub fn get(&self, assets: &AnimAssets, model: &str) -> Result<Arc<ModelGait>, AnimError> {
        if let Some(found) = self.0.lock().ok().and_then(|m| m.get(model).cloned()) {
            return found;
        }
        let made = assets.skeleton(model).and_then(|skeleton| {
            ModelGait::build(model, &skeleton, assets.sole(model)).map(Arc::new)
        });
        if let Ok(mut map) = self.0.lock() {
            map.insert(model.to_owned(), made.clone());
        }
        made
    }
}

/// Taille d'un modèle rapportée à la référence.
pub(super) fn size_of(leg: f32) -> f32 {
    (leg / REFERENCE_LEG).max(1e-3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_runner_falls_at_9_81() {
        let (step, duty) = (0.4, 0.62);
        let y = |t: f32| ballistic(t / step, step, duty);
        let h = 0.004;
        let mut sum = 0.0;
        for i in 0..100 {
            let t = i as f32 * step / 100.0;
            let a = (y(t + h) - 2.0 * y(t) + y(t - h)) / (h * h);
            sum += a / 100.0;
            let x = t / step;
            if x > duty + 0.03 && x < 0.97 {
                assert!((a + GRAVITY).abs() < 0.2, "{a} à {x}");
            }
        }
        assert!(sum.abs() < 0.3, "accélération moyenne {sum}");
        assert!((y(0.0) - y(step * 0.9999)).abs() < 1e-3);
        let mean = (0..200).map(|i| y(i as f32 * step / 200.0)).sum::<f32>() / 200.0;
        assert!(mean.abs() < 1e-3, "{mean}");
    }

    #[test]
    fn the_human_cycles_are_read() {
        let h = human().unwrap();
        assert!((h.walk.duty - 0.63).abs() < 0.03, "{}", h.walk.duty);
        assert!((h.run.duty - 0.31).abs() < 0.03, "{}", h.run.duty);
        for c in [&h.walk, &h.run] {
            assert!((c.curve.swing(0.0).ahead).abs() < 1e-3);
            assert!((c.curve.swing(1.0).ahead - 1.0).abs() < 1e-3);
            println!("{:?} mid {} side {}", c.duty, c.mid, c.side);
        }
    }
}

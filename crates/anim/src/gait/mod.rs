//! Analyse de la marche (phase 190) : vitesse, cadence, foulée, appuis, angles, glissement des
//! pieds et force au sol d'un personnage, quelle que soit la source de ses poses (clip,
//! [`crate::Stride`], Allure, graphe, physique).
//!
//! On donne les poses une par une à un [`GaitRecorder`], puis [`GaitRecorder::report`] en tire
//! un [`GaitReport`]. Les définitions sont celles de la fiche
//! `docs/references-calculees/docs/15_marche.md`, pour comparer les mêmes grandeurs :
//!
//! - un pied est en appui quand un point de sa semelle touche le sol sans avancer ;
//! - la force vient du mouvement : `F = m (a + g)` sur le centre de masse des membres
//!   (de Leva), lissée à 6 Hz en marche et 10 Hz en course ; elle est nulle en vol, et
//!   l'impulsion trouvée pendant le vol est rendue aux appuis ;
//! - genou : 0° jambe tendue ; hanche : cuisse par rapport au bassin, flexion positive.

mod filter;
mod legs;
mod trial;
mod watch;

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

pub use legs::{Leg, REFERENCE_LEG, Sole, Walker, sole_of_glb};
pub use trial::{Check, MOST_SLIP, Subject, Trial, TrialResult};
pub(crate) use watch::watch_step;
pub use watch::{GaitProbe, GaitSummary};

use crate::anatomy::BODY_MASS;
use crate::body::position;
use crate::joints::{MassModel, read_joints};
use crate::skeleton::Skeleton;
use filter::{slope, smooth};

/// Pesanteur (m/s²).
pub const GRAVITY: f32 = 9.81;
/// Un point de la semelle touche le sol sous cette hauteur (m, pour la taille de référence).
const TOUCH: f32 = 0.008;
/// Un appui plus court est un effleurement (s).
const SHORTEST: f32 = 0.06;
/// Un pied décollé moins longtemps n'a pas quitté le sol (s).
const FLICKER: f32 = 0.04;
/// L'avant du pied dépasse d'autant le nez d'une marche sans cesser de porter (m, corps de
/// référence).
const OVERHANG: f32 = 0.07;
/// Dépassement d'une articulation signalé (degrés).
const OVER: f32 = 5.0;
/// Un dépassement plus bref est un à-coup (départ, demi-tour), que l'œil ne lit pas (s)…
const BRIEF: f32 = 0.1;
/// … sauf s'il est énorme (degrés).
const BROKEN: f32 = 30.0;

/// Un instant du mouvement.
#[derive(Debug, Clone, Copy)]
struct Sample {
    center: Vec3,
    root: Vec3,
    /// Talon, avant et bout de chaque pied (gauche, droite).
    sole: [[Vec3; 3]; 2],
    /// Hauteur du sol sous chacun de ces points.
    ground: [[f32; 3]; 2],
    /// Points sans sol dessous, mais que le bord d'une marche porte juste derrière.
    edge: [[bool; 3]; 2],
    knee: [f32; 2],
    hip: [f32; 2],
    yaw: f32,
    trunk: f32,
}

/// Un appui.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Footfall {
    /// `gauche` ou `droite` (du personnage).
    pub foot: &'static str,
    /// Pose du pied (s depuis le début de la mesure).
    pub start_s: f32,
    /// Décollage (s) ; absent si le pied porte encore à la fin.
    pub end_s: Option<f32>,
    /// Position du talon à la pose (m, depuis le début de la mesure).
    pub at: [f32; 3],
    /// Distance depuis la pose précédente de l'autre pied (m).
    pub step_m: Option<f32>,
    /// Plus grand déplacement au sol de la partie de la semelle qui porte (cm).
    pub slip_cm: f32,
    #[serde(skip)]
    whole: bool,
}

/// Allure reconnue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GaitKind {
    /// Debout, sans avancer.
    Standing,
    /// Marche : toujours un pied au sol.
    Walking,
    /// Course : un vol entre deux appuis.
    Running,
}

/// Résultat de l'analyse. Moyennes sur les cycles complets ; une valeur absente n'a pas pu être
/// mesurée (pas assez de pas).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GaitReport {
    /// Allure reconnue.
    pub kind: GaitKind,
    /// Durée mesurée (s).
    pub duration_s: f32,
    /// Vitesse horizontale moyenne du centre de masse (m/s).
    pub speed_m_s: f32,
    /// Pas par minute.
    pub cadence_steps_min: Option<f32>,
    /// Longueur de foulée : deux pas (m).
    pub stride_m: Option<f32>,
    /// Part du cycle où un pied donné porte (%).
    pub stance_pct: Option<f32>,
    /// Part du cycle où les deux pieds portent (%).
    pub double_support_pct: Option<f32>,
    /// Durée moyenne d'un vol (s), 0 sans vol.
    pub flight_s: f32,
    /// Plus forte flexion du genou en vol, gauche et droite (degrés).
    pub knee_swing_deg: [f32; 2],
    /// Amplitude de la hanche sur un cycle (degrés).
    pub hip_range_deg: f32,
    /// Inclinaison moyenne du tronc vers l'avant (degrés).
    pub trunk_lean_deg: f32,
    /// Rotation du corps la plus rapide (degrés/s).
    pub turn_rate_deg_s: f32,
    /// Force verticale moyenne sur les cycles complets, en poids du corps.
    pub mean_force_bw: Option<f32>,
    /// Plus grande force verticale, en poids du corps.
    pub peak_force_bw: f32,
    /// Plus grande force verticale (N, corps de [`BODY_MASS`]).
    pub peak_force_n: f32,
    /// Glissement du pied le pire (cm par appui).
    pub worst_slip_cm: f32,
    /// Plus grand enfoncement d'une semelle dans le sol (cm).
    pub sunk_cm: f32,
    /// Montée (+) ou descente (−) du centre de masse entre le début et la fin (m).
    pub climb_m: f32,
    /// Articulation la plus au-delà de sa limite humaine, plus qu'un bref à-coup : os et
    /// dépassement (degrés).
    pub worst_joint: Option<(String, f32)>,
    /// Longueur de jambe du personnage (m).
    pub leg_m: f32,
    /// Appuis, dans l'ordre.
    pub footfalls: Vec<Footfall>,
    /// Ce qui cloche, en clair ; vide si tout va bien.
    pub problems: Vec<String>,
}

/// Enregistre les poses d'un personnage à intervalle régulier.
pub struct GaitRecorder {
    skeleton: Arc<Skeleton>,
    walker: Walker,
    /// Échelle de l'entité.
    scale: f32,
    masses: MassModel,
    dt: f32,
    origin: Option<DVec3>,
    samples: Vec<Sample>,
    capacity: usize,
    worst: Option<(String, f32)>,
    /// Articulations hors limite en ce moment : os, depuis combien de poses, plus grand
    /// dépassement tenu jusqu'ici (degrés).
    strained: HashMap<String, (u32, f32)>,
}

impl GaitRecorder {
    /// Enregistreur d'un squelette ; `None` s'il n'a pas deux jambes reconnues. `dt` : durée
    /// entre deux poses (s).
    #[must_use]
    pub fn new(skeleton: Arc<Skeleton>, sole: Option<Sole>, dt: f32) -> Option<Self> {
        let walker = Walker::of(&skeleton, sole)?;
        let masses = MassModel::of(&skeleton);
        Some(Self {
            skeleton,
            walker,
            scale: 1.0,
            masses,
            dt: dt.max(1e-4),
            origin: None,
            samples: Vec::new(),
            capacity: usize::MAX,
            worst: None,
            strained: HashMap::new(),
        })
    }

    /// Ne garde que les `seconds` dernières secondes.
    #[must_use]
    pub fn keeping(mut self, seconds: f32) -> Self {
        self.capacity = ((seconds / self.dt).ceil() as usize).max(8);
        self
    }

    /// Durée enregistrée (s).
    #[must_use]
    pub fn seconds(&self) -> f32 {
        self.samples.len().saturating_sub(1) as f32 * self.dt
    }

    /// Ajoute une pose : matrices de tous les nœuds, mesurées depuis `origin`, et place du
    /// modèle. `ground` : hauteur du sol sous un point, dans le même repère.
    pub fn push(
        &mut self,
        globals: &[Mat4],
        root: Mat4,
        origin: DVec3,
        ground: &dyn Fn(Vec3) -> f32,
    ) {
        if globals.len() != self.skeleton.nodes.len() {
            return;
        }
        self.scale = root.to_scale_rotation_translation().0.y;
        let start = *self.origin.get_or_insert(origin);
        let shift = (origin - start).as_vec3();
        let w = &self.walker;
        // Le bassin au repos regarde devant : son avant suit celui du modèle.
        let ahead = self.masses.turned(w.pelvis, globals) * w.forward;
        let mut sample = Sample {
            center: self.masses.center(globals) + shift,
            root: position(&root) + shift,
            sole: [[Vec3::ZERO; 3]; 2],
            ground: [[0.0; 3]; 2],
            edge: [[false; 3]; 2],
            knee: [0.0; 2],
            hip: [0.0; 2],
            yaw: ahead.x.atan2(ahead.z).to_degrees(),
            trunk: 0.0,
        };
        let up = self.masses.turned(w.pelvis, globals).inverse();
        for side in 0..2 {
            let [a, b, c] = w.legs[side].chain.map(|i| position(&globals[i]));
            let (thigh, shank) = ((b - a).normalize_or_zero(), (c - b).normalize_or_zero());
            sample.knee[side] = thigh.angle_between(shank).to_degrees();
            let local = up * thigh;
            sample.hip[side] = local.dot(w.forward).atan2(-local.y).to_degrees();
            let sole = w.sole_points(side, globals, self.scale);
            sample.ground[side] = sole.map(|p| ground(p) + shift.y);
            sample.sole[side] = sole.map(|p| p + shift);
            let touch = TOUCH * self.size();
            let back = (sole[0] - sole[1]).with_y(0.0).normalize_or_zero() * OVERHANG * self.size();
            for p in 1..3 {
                let high = sole[p].y;
                sample.edge[side][p] = high + shift.y - sample.ground[side][p] >= touch
                    && (high - ground(sole[p] + back)).abs() < touch;
            }
        }
        if let Some(torso) = w.torso {
            let spine = position(&globals[torso]) - position(&globals[w.pelvis]);
            let flat = ahead.with_y(0.0).normalize_or_zero();
            let rest = self.masses.rest_direction(w.pelvis, torso);
            let tilt = |v: Vec3, f: Vec3| v.dot(f).atan2(v.y);
            sample.trunk = (tilt(spine, flat) - tilt(rest, w.forward)).to_degrees();
        }
        for joint in read_joints(&self.skeleton, globals) {
            let over = joint.excess();
            if over <= OVER {
                self.strained.remove(&joint.bone);
                continue;
            }
            let held = self.strained.entry(joint.bone.clone()).or_default();
            *held = (held.0 + 1, held.1.max(over));
            let (poses, most) = *held;
            if (poses as f32 * self.dt >= BRIEF || most > BROKEN)
                && self.worst.as_ref().is_none_or(|(_, w)| most > *w)
            {
                self.worst = Some((joint.bone, most));
            }
        }
        if self.samples.len() >= self.capacity {
            self.samples.remove(0);
        }
        self.samples.push(sample);
    }

    /// Rapport à la personne de référence, échelle de l'entité comprise.
    fn size(&self) -> f32 {
        self.walker.size() * self.scale
    }

    /// Pieds en appui à chaque instant.
    fn contacts(&self) -> [Vec<bool>; 2] {
        let touch = TOUCH * self.size();
        let n = self.samples.len();
        let speed = self.mean_speed();
        let limit = (speed * 0.3).max(0.2);
        [0, 1].map(|side| {
            let holds = |i: usize| {
                let s = &self.samples[i];
                (0..3).any(|p| {
                    let still = |j: usize| {
                        let d = (self.samples[j].sole[side][p] - s.sole[side][p]).with_y(0.0);
                        d.length() / (self.dt * j.abs_diff(i).max(1) as f32) < limit
                    };
                    (s.sole[side][p].y - s.ground[side][p] < touch || s.edge[side][p])
                        && ((i > 0 && still(i - 1)) || (i + 1 < n && still(i + 1)))
                })
            };
            let mut on: Vec<bool> = (0..n).map(holds).collect();
            fill(&mut on, false, FLICKER / self.dt);
            fill(&mut on, true, SHORTEST / self.dt);
            on
        })
    }

    fn mean_speed(&self) -> f32 {
        match (self.samples.first(), self.samples.last()) {
            (Some(a), Some(b)) if self.samples.len() > 1 => {
                (b.center - a.center).with_y(0.0).length() / self.seconds()
            }
            _ => 0.0,
        }
    }

    /// Appuis d'un pied : (début, fin exclue).
    fn footfalls(&self, contacts: &[Vec<bool>; 2]) -> Vec<Footfall> {
        let n = self.samples.len();
        let origin = self.samples.first().map_or(Vec3::ZERO, |s| s.root);
        let mut all: Vec<(usize, Footfall)> = Vec::new();
        for (side, on) in contacts.iter().enumerate() {
            let mut i = 0;
            while i < n {
                if !on[i] {
                    i += 1;
                    continue;
                }
                let end = (i..n).find(|&j| !on[j]).unwrap_or(n);
                let at = self.samples[i].sole[side][0] - origin;
                all.push((
                    i,
                    Footfall {
                        foot: ["gauche", "droite"][side],
                        start_s: i as f32 * self.dt,
                        end_s: (end < n).then_some(end as f32 * self.dt),
                        at: at.to_array(),
                        step_m: None,
                        slip_cm: self.slip(side, i, end) * 100.0,
                        whole: i > 0,
                    },
                ));
                i = end;
            }
        }
        all.sort_by_key(|(i, f)| (*i, f.foot));
        let mut out: Vec<Footfall> = all.into_iter().map(|(_, f)| f).collect();
        for i in 1..out.len() {
            if out[i].foot != out[i - 1].foot && out[i].whole {
                let d = Vec3::from(out[i].at) - Vec3::from(out[i - 1].at);
                out[i].step_m = Some(d.with_y(0.0).length());
            }
        }
        out
    }

    /// Déplacement au sol de la partie de la semelle qui porte, pendant un appui. Talon et avant
    /// sont suivis chacun tant qu'il touche : un pied qui roule ne glisse pas.
    fn slip(&self, side: usize, from: usize, to: usize) -> f32 {
        let touch = TOUCH * self.size() * 0.4;
        let mut worst = 0.0f32;
        for p in 0..3 {
            let mut start: Option<Vec3> = None;
            for s in &self.samples[from..to] {
                let at = s.sole[side][p];
                if at.y - s.ground[side][p] < touch {
                    let first = *start.get_or_insert(at);
                    worst = worst.max((at - first).with_y(0.0).length());
                } else {
                    start = None;
                }
            }
        }
        worst
    }

    /// Force verticale à chaque instant, en poids du corps.
    fn force(&self, contacts: &[Vec<bool>; 2], runs: bool) -> Vec<f32> {
        let rate = 1.0 / self.dt;
        let mut height: Vec<f32> = self.samples.iter().map(|s| s.center.y).collect();
        smooth(&mut height, rate, if runs { 10.0 } else { 6.0 });
        let speed = slope(&height, self.dt);
        let mut force: Vec<f32> = slope(&speed, self.dt)
            .into_iter()
            .map(|a| 1.0 + a / GRAVITY)
            .collect();
        // En vol le sol ne porte rien ; ce que le filtre y a étalé revient aux appuis voisins.
        let n = force.len();
        let air: Vec<bool> = (0..n).map(|i| !contacts[0][i] && !contacts[1][i]).collect();
        let mut i = 0;
        while i < n {
            if !air[i] {
                i += 1;
                continue;
            }
            let end = (i..n).find(|&j| !air[j]).unwrap_or(n);
            let lost: f32 = force[i..end].iter().sum();
            force[i..end].fill(0.0);
            let before = (0..i).rev().take_while(|&j| !air[j]).count();
            let after = (end..n).take_while(|&j| !air[j]).count();
            for (from, len) in [(i - before, before), (end, after)] {
                if len > 1 {
                    // En demi-sinus, comme l'appui lui-même.
                    let shape =
                        |k: usize| (std::f32::consts::PI * (k as f32 + 0.5) / len as f32).sin();
                    let total: f32 = (0..len).map(shape).sum();
                    for k in 0..len {
                        force[from + k] += lost * 0.5 * shape(k) / total;
                    }
                }
            }
            i = end;
        }
        force
    }

    /// Analyse ce qui a été enregistré ; `None` en dessous d'une demi-seconde.
    #[must_use]
    pub fn report(&self) -> Option<GaitReport> {
        let n = self.samples.len();
        if self.seconds() < 0.5 {
            return None;
        }
        let contacts = self.contacts();
        let footfalls = self.footfalls(&contacts);
        let speed = self.mean_speed();
        let flights: Vec<f32> = runs_of(&contacts, false, self.dt);
        let runs = flights.len() >= 2 || (flights.len() == 1 && speed > 1.5 * self.size());
        let kind = if runs {
            GaitKind::Running
        } else if speed < 0.1 && footfalls.iter().filter(|f| f.whole).count() < 3 {
            GaitKind::Standing
        } else {
            GaitKind::Walking
        };
        let force = self.force(&contacts, runs);
        // Fenêtre des cycles complets : de la première à la dernière pose d'un même pied.
        let strikes = |foot: &str| -> Vec<usize> {
            footfalls
                .iter()
                .filter(|f| f.whole && f.foot == foot)
                .map(|f| (f.start_s / self.dt).round() as usize)
                .collect()
        };
        let windows: Vec<(usize, usize, usize)> = ["gauche", "droite"]
            .iter()
            .filter_map(|foot| {
                let s = strikes(foot);
                let (a, b) = (*s.first()?, *s.last()?);
                (s.len() > 1).then_some((a, b, s.len() - 1))
            })
            .collect();
        let mean = |f: &dyn Fn(&(usize, usize, usize)) -> f32| {
            (!windows.is_empty()).then(|| windows.iter().map(f).sum::<f32>() / windows.len() as f32)
        };
        let share = |on: &dyn Fn(usize) -> bool| {
            mean(&|&(a, b, _)| (a..b).filter(|&i| on(i)).count() as f32 / (b - a) as f32 * 100.0)
        };
        let stance = share(&|i| contacts[0][i])
            .zip(share(&|i| contacts[1][i]))
            .map(|(l, r)| (l + r) * 0.5);
        let path = |a: usize, b: usize| {
            (self.samples[b].center - self.samples[a].center)
                .with_y(0.0)
                .length()
        };
        let swing_knee = [0, 1].map(|side| {
            (0..n)
                .filter(|&i| !contacts[side][i])
                .map(|i| self.samples[i].knee[side])
                .fold(0.0, f32::max)
        });
        let (from, to) = windows.first().map_or((0, n - 1), |&(a, b, _)| (a, b));
        let range = |side: usize| {
            let values = self.samples[from..=to].iter().map(|s| s.hip[side]);
            values.clone().fold(f32::MIN, f32::max) - values.fold(f32::MAX, f32::min)
        };
        let sunk = self
            .samples
            .iter()
            .flat_map(|s| (0..6).map(|i| s.ground[i / 3][i % 3] - s.sole[i / 3][i % 3].y))
            .fold(0.0, f32::max);
        let edge = ((0.15 / self.dt) as usize).min(n / 4);
        let peak = force[edge..n - edge].iter().copied().fold(0.0, f32::max);
        let mut report = GaitReport {
            kind,
            duration_s: self.seconds(),
            speed_m_s: mean(&|&(a, b, _)| path(a, b) / ((b - a) as f32 * self.dt)).unwrap_or(speed),
            cadence_steps_min: mean(&|&(a, b, c)| {
                2.0 * c as f32 * 60.0 / ((b - a) as f32 * self.dt)
            }),
            stride_m: mean(&|&(a, b, c)| path(a, b) / c as f32),
            stance_pct: stance,
            double_support_pct: share(&|i| contacts[0][i] && contacts[1][i]),
            flight_s: if flights.is_empty() {
                0.0
            } else {
                flights.iter().sum::<f32>() / flights.len() as f32
            },
            knee_swing_deg: swing_knee,
            hip_range_deg: (range(0) + range(1)) * 0.5,
            trunk_lean_deg: self.samples.iter().map(|s| s.trunk).sum::<f32>() / n as f32,
            turn_rate_deg_s: self.turn_rate(),
            mean_force_bw: mean(&|&(a, b, _)| force[a..b].iter().sum::<f32>() / (b - a) as f32),
            peak_force_bw: peak,
            peak_force_n: peak * BODY_MASS * GRAVITY,
            worst_slip_cm: footfalls.iter().map(|f| f.slip_cm).fold(0.0, f32::max),
            sunk_cm: sunk * 100.0,
            climb_m: self.samples[n - 1].center.y - self.samples[0].center.y,
            worst_joint: self.worst.clone(),
            leg_m: self.walker.leg * self.scale,
            footfalls,
            problems: Vec::new(),
        };
        report.problems = report.judge(self.size());
        Some(report)
    }

    fn turn_rate(&self) -> f32 {
        let mut yaw = 0.0f32;
        let mut turned: Vec<f32> = vec![0.0];
        for w in self.samples.windows(2) {
            yaw += (w[1].yaw - w[0].yaw + 180.0).rem_euclid(360.0) - 180.0;
            turned.push(yaw);
        }
        smooth(&mut turned, 1.0 / self.dt, 6.0);
        slope(&turned, self.dt)
            .into_iter()
            .map(f32::abs)
            .fold(0.0, f32::max)
    }

    /// Vitesse horizontale du centre de masse à chaque instant (m/s), lissée.
    #[must_use]
    pub fn speeds(&self) -> Vec<f32> {
        let rate = 1.0 / self.dt;
        let axis = |f: &dyn Fn(&Sample) -> f32| {
            let mut v: Vec<f32> = self.samples.iter().map(f).collect();
            smooth(&mut v, rate, 6.0);
            slope(&v, self.dt)
        };
        axis(&|s| s.center.x)
            .into_iter()
            .zip(axis(&|s| s.center.z))
            .map(|(x, z)| x.hypot(z))
            .collect()
    }

    /// Force verticale à chaque instant, en poids du corps, et pieds en appui.
    #[must_use]
    pub fn forces(&self) -> Vec<(f32, [bool; 2])> {
        let contacts = self.contacts();
        let runs = runs_of(&contacts, false, self.dt).len() >= 2;
        let force = self.force(&contacts, runs);
        force
            .into_iter()
            .enumerate()
            .map(|(i, f)| (f, [contacts[0][i], contacts[1][i]]))
            .collect()
    }

    /// Hauteur du centre de masse à chaque instant (m).
    #[must_use]
    pub fn heights(&self) -> Vec<f32> {
        self.samples.iter().map(|s| s.center.y).collect()
    }
}

impl GaitReport {
    /// Flexion moyenne des deux genoux en vol (degrés).
    fn knee(&self) -> Option<f32> {
        Some((self.knee_swing_deg[0] + self.knee_swing_deg[1]) * 0.5)
    }
}

/// Remplace les suites de `value` plus courtes que `length`, sauf aux deux bouts.
fn fill(on: &mut [bool], value: bool, length: f32) {
    let n = on.len();
    let mut i = 0;
    while i < n {
        let end = (i..n).find(|&j| on[j] != on[i]).unwrap_or(n);
        if on[i] == value && i > 0 && end < n && ((end - i) as f32) < length {
            on[i..end].fill(!value);
        }
        i = end;
    }
}

/// Durées des suites complètes où les deux pieds sont en l'air (`on` = faux).
fn runs_of(contacts: &[Vec<bool>; 2], on: bool, dt: f32) -> Vec<f32> {
    let n = contacts[0].len();
    let state = |i: usize| contacts[0][i] == on && contacts[1][i] == on;
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let end = (i..n).find(|&j| state(j) != state(i)).unwrap_or(n);
        if state(i) && i > 0 && end < n {
            out.push((end - i) as f32 * dt);
        }
        i = end;
    }
    out
}

impl GaitReport {
    /// Compare à une personne : bornes publiées et mesures de la fiche 15, ramenées à la taille
    /// du personnage (vitesses et durées suivent la racine de la longueur de jambe).
    fn judge(&self, size: f32) -> Vec<String> {
        let mut out = Vec::new();
        let time = size.sqrt();
        if self.worst_slip_cm > 1.0 {
            let foot = self
                .footfalls
                .iter()
                .max_by(|a, b| a.slip_cm.total_cmp(&b.slip_cm));
            out.push(format!(
                "un pied posé glisse de {:.1} cm (pied {}, à {:.2} s) ; 1 cm au plus attendu",
                self.worst_slip_cm,
                foot.map_or("?", |f| f.foot),
                foot.map_or(0.0, |f| f.start_s)
            ));
        }
        if self.sunk_cm > 2.0 {
            out.push(format!(
                "un pied entre de {:.1} cm dans le sol",
                self.sunk_cm
            ));
        }
        if let Some((bone, over)) = &self.worst_joint {
            out.push(format!(
                "l'os « {bone} » dépasse de {over:.0}° la limite d'une articulation humaine"
            ));
        }
        if self.kind == GaitKind::Standing {
            return out;
        }
        if self.footfalls.is_empty() {
            out.push(
                "aucun pied ne se pose : le personnage flotte, ou glisse sans marcher".to_owned(),
            );
            return out;
        }
        let (Some(cadence), Some(stride), Some(stance)) =
            (self.cadence_steps_min, self.stride_m, self.stance_pct)
        else {
            out.push("moins d'un cycle complet mesuré : laissez-le marcher plus longtemps".into());
            return out;
        };
        let wanted = crate::stride::cadence(self.speed_m_s, size);
        if (cadence / wanted - 1.0).abs() > 0.2 && self.climb_m.abs() < 0.2 {
            out.push(format!(
                "{cadence:.0} pas par minute à {:.2} m/s (foulée de {stride:.2} m) ; une personne de cette taille en fait environ {wanted:.0}",
                self.speed_m_s
            ));
        }
        let (low, high) = if self.kind == GaitKind::Running {
            (18.0, 45.0)
        } else {
            (55.0, 78.0)
        };
        if !(low..=high).contains(&stance) {
            out.push(format!(
                "chaque pied porte {stance:.0} % du cycle ; {low:.0} à {high:.0} % attendus"
            ));
        }
        if self.kind == GaitKind::Running && self.flight_s > 0.25 * time {
            out.push(format!(
                "vol de {:.2} s entre deux appuis, trop long",
                self.flight_s
            ));
        }
        let knee = self.knee_swing_deg[0].min(self.knee_swing_deg[1]);
        let least = if self.kind == GaitKind::Running {
            70.0
        } else {
            35.0
        };
        if knee < least {
            out.push(format!(
                "jambe raide : le genou ne plie que de {knee:.0}° en vol, {least:.0}° au moins attendus"
            ));
        }
        if self.mean_force_bw.is_some_and(|f| (f - 1.0).abs() > 0.1) && self.climb_m.abs() < 0.2 {
            out.push(format!(
                "le sol porte en moyenne {:.2} fois le poids au lieu de 1 : le corps ne tombe pas à 9,81 m/s²",
                self.mean_force_bw.unwrap_or(0.0)
            ));
        }
        out
    }
}

/// Analyse un clip seul, sur un sol plat. Un clip sur place est rejoué en boucle pendant
/// quelques cycles, en avançant à la vitesse que donne son pied d'appui ; un clip qui porte son
/// déplacement est joué une fois.
///
/// # Errors
/// Texte lisible si le squelette n'a pas deux jambes ou si le clip est trop court.
pub fn analyse_clip(
    skeleton: &Arc<Skeleton>,
    clip: &crate::AnimationClip,
    sole: Option<Sole>,
) -> Result<GaitReport, String> {
    record_clip(skeleton, clip, sole)?
        .report()
        .ok_or_else(|| format!("le clip « {} » dure moins d'une demi-seconde", clip.name))
}

/// Enregistrement d'un clip joué comme par [`analyse_clip`], à 120 poses par seconde.
///
/// # Errors
/// Texte lisible si le squelette n'a pas deux jambes.
pub fn record_clip(
    skeleton: &Arc<Skeleton>,
    clip: &crate::AnimationClip,
    sole: Option<Sole>,
) -> Result<GaitRecorder, String> {
    const RATE: f32 = 120.0;
    let mut recorder = GaitRecorder::new(skeleton.clone(), sole, 1.0 / RATE).ok_or_else(|| {
        format!(
            "l'analyse de la marche a besoin de deux jambes (cuisse/tibia/pied.G|D ou noms Mixamo) ; os existants : {}",
            skeleton.node_names().join(", ")
        )
    })?;
    let pelvis = recorder.walker.pelvis;
    let at = |t: f32| {
        crate::LocalPose::sample(skeleton, clip, t, false).globals(skeleton, Mat4::IDENTITY)
    };
    let start = position(&at(0.0)[pelvis]);
    let in_place = (1..=8).all(|i| {
        let there = position(&at(clip.duration * i as f32 / 8.0)[pelvis]);
        (there - start).with_y(0.0).length() < 0.25
    });
    let speed = if in_place {
        crate::natural_speed(skeleton, clip).unwrap_or(0.0)
    } else {
        0.0
    };
    let seconds = if in_place {
        (clip.duration * 4.0).max(1.0)
    } else {
        clip.duration
    };
    let forward = recorder.walker.forward;
    for i in 0..=(seconds * RATE) as usize {
        let t = i as f32 / RATE;
        let root = Mat4::from_translation(forward * (speed * t));
        let pose = crate::LocalPose::sample(skeleton, clip, t, in_place).globals(skeleton, root);
        recorder.push(&pose, root, DVec3::ZERO, &|_| 0.0);
    }
    Ok(recorder)
}

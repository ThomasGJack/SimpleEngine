//! Essais de marche (phase 190) : un personnage marche, court, s'arrête, tourne et monte un
//! escalier dans un lieu vide, puis ses mesures sont comparées à la personne de référence
//! (fiche `docs/references-calculees/docs/15_marche.md`), à sa taille.

use std::f32::consts::PI;
use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_physics::momentum;
use serde::{Deserialize, Serialize};

use super::{GaitRecorder, GaitReport, Sole};
use crate::skeleton::{Skeleton, skeleton_from_glb_bytes};
use crate::stride::{HUMAN, ModelGait, Stride, StrideState, stride_pose};

/// Pas de temps du jeu (s) et images entre deux.
const TICK: f32 = 0.05;
const FRAMES: usize = 6;
/// Escalier : hauteur et giron d'une marche, nombre de marches, début et palier (m).
const STEP: (f64, f64) = (0.2, 0.28);
const STEPS: f64 = 8.0;
const FIRST: f64 = 2.0;
const LANDING: f64 = 3.0;
/// Glissement permis par appui (cm).
pub const MOST_SLIP: f32 = 1.0;

/// Un essai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trial {
    /// Ligne droite à 1,11 m/s.
    Walk,
    /// Ligne droite à 2,75 m/s.
    Run,
    /// Course à 2,64 m/s, puis arrêt.
    Stop,
    /// Angle droit pris en marchant.
    Corner,
    /// Huit marches à monter, un palier, huit à descendre.
    Stairs,
}

/// Une grandeur mesurée et ce qui est attendu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// Grandeur, avec son unité.
    pub name: String,
    /// Valeur mesurée.
    pub value: f32,
    /// Plus petite valeur acceptée.
    pub low: f32,
    /// Plus grande valeur acceptée.
    pub high: f32,
    /// Dans la plage.
    pub ok: bool,
}

/// Résultat d'un essai.
#[derive(Debug, Clone, Serialize)]
pub struct TrialResult {
    /// Essai.
    pub trial: Trial,
    /// Grandeurs comparées.
    pub checks: Vec<Check>,
    /// Toutes les mesures.
    pub report: GaitReport,
}

impl TrialResult {
    /// Tout est dans les plages attendues.
    #[must_use]
    pub fn passed(&self) -> bool {
        self.checks.iter().all(|c| c.ok)
    }
}

/// Personnage à l'essai.
#[derive(Clone)]
pub struct Subject {
    /// Squelette du modèle.
    pub skeleton: Arc<Skeleton>,
    /// Cycles préparés du modèle.
    pub gait: Arc<ModelGait>,
    /// Semelle mesurée sur la peau, si elle est connue.
    pub sole: Option<Sole>,
    /// Échelle de l'entité.
    pub scale: f32,
}

/// Place et direction (rad) d'un personnage à chaque instant (s).
pub type Path<'a> = &'a dyn Fn(f32) -> (DVec3, f32);

/// Appelé à chaque image : instant (s), place des os, sol sous le personnage.
pub type Watcher<'a> = &'a mut dyn FnMut(f32, &[Mat4], f32);

impl Subject {
    /// La personne captée dont viennent les cycles du moteur (fiche 15).
    ///
    /// # Errors
    /// Données du moteur illisibles.
    pub fn reference() -> Result<Self, String> {
        let skeleton = Arc::new(skeleton_from_glb_bytes(HUMAN)?);
        let gait = ModelGait::build("humain.glb", &skeleton, None).map_err(|e| e.to_string())?;
        let gait = Arc::new(gait);
        Ok(Self {
            skeleton,
            gait,
            sole: None,
            scale: 1.0,
        })
    }

    /// Rapport de taille à la personne de référence.
    #[must_use]
    pub fn size(&self) -> f32 {
        self.gait.size() * self.scale
    }

    /// Conduit le personnage le long de `path` comme en jeu (place à 20 Hz, 120 images par
    /// seconde) et mesure sa marche entre `from` et `to` secondes. `path` décrit un personnage
    /// qui regarde vers −Z.
    ///
    /// # Panics
    /// Jamais : un modèle qui a des cycles a deux jambes.
    #[must_use]
    pub fn drive(
        &self,
        path: Path<'_>,
        ground: &dyn Fn(f64, f64) -> f64,
        (from, to): (f32, f32),
        watcher: Watcher<'_>,
    ) -> Option<GaitRecorder> {
        // Un modèle Mixamo regarde vers +Z : l'entité fait demi-tour.
        let back = if self.gait.faces_back() { PI } else { 0.0 };
        let place = |t: f32| {
            let (at, yaw) = path(t);
            (at, yaw + back)
        };
        let stride = Stride::default();
        let (mut last, mut last_yaw) = place(0.0);
        let mut state = StrideState::standing(self.gait.clone(), last, last_yaw, self.scale);
        let mut recorder =
            GaitRecorder::new(self.skeleton.clone(), self.sole, TICK / FRAMES as f32)?;
        let below = |p: DVec3| Some(ground(p.x, p.z)).filter(|y| *y <= p.y);
        for tick in 1..=(to / TICK) as usize {
            let (next, yaw) = place(tick as f32 * TICK);
            state.step(&stride, (next, yaw, self.scale), TICK, &below);
            for i in 0..FRAMES {
                let alpha = i as f32 / FRAMES as f32;
                let time = (tick as f32 - 1.0 + alpha) * TICK;
                if time < from {
                    continue;
                }
                let at = last.lerp(next, f64::from(alpha)).as_vec3();
                let root = Mat4::from_scale_rotation_translation(
                    Vec3::splat(self.scale),
                    Quat::from_rotation_y(last_yaw + (yaw - last_yaw) * alpha),
                    at,
                );
                let pose = stride_pose(&state, &self.skeleton, (DVec3::ZERO, root), alpha)
                    .globals(&self.skeleton, root);
                recorder.push(&pose, root, DVec3::ZERO, &|p| {
                    ground(f64::from(p.x), f64::from(p.z)) as f32
                });
                watcher(time, &pose, ground(f64::from(at.x), f64::from(at.z)) as f32);
            }
            (last, last_yaw) = (next, yaw);
        }
        Some(recorder)
    }

    /// Passe un essai. `None` si le modèle n'a pas de jambes.
    #[must_use]
    pub fn run(&self, trial: Trial, watcher: Watcher<'_>) -> Option<TrialResult> {
        self.run_from(trial, 0.0, watcher)
    }

    /// Comme [`Self::run`], l'arrêt, le virage ou l'escalier arrivant `later` secondes plus
    /// tard : le joueur ne choisit pas sur quel pied il les prend.
    #[must_use]
    pub fn run_from(&self, trial: Trial, later: f32, watcher: Watcher<'_>) -> Option<TrialResult> {
        let size = self.size();
        // Même allure ressentie à toutes les tailles : même nombre de Froude.
        let pace = size.sqrt();
        let course = Course::of(trial, pace, later);
        let path = |t: f32| course.at(t);
        let ground: &dyn Fn(f64, f64) -> f64 = if trial == Trial::Stairs {
            &stairs
        } else {
            &|_, _| 0.0
        };
        let recorder = self.drive(&path, ground, (course.from, course.to), watcher)?;
        let report = recorder.report()?;
        let mut checks = Vec::new();
        let mut near = |name: &str, value: Option<f32>, want: f32, tolerance: f32| {
            let value = value.unwrap_or(f32::NAN);
            checks.push(check(name, value, want - tolerance, want + tolerance));
        };
        match trial {
            Trial::Walk => {
                let (v, c, s) = (1.11 * pace, 102.0 / pace, 1.31 * size);
                near("vitesse (m/s)", Some(report.speed_m_s), v, v * 0.03);
                near("cadence (pas/min)", report.cadence_steps_min, c, c * 0.03);
                near("foulée (m)", report.stride_m, s, s * 0.03);
                near("appui (% du cycle)", report.stance_pct, 63.0, 5.0);
                near("double appui (%)", report.double_support_pct, 29.0, 5.0);
                near("genou en vol (°)", report.knee(), 66.0, 6.0);
                near("force moyenne (poids)", report.mean_force_bw, 1.0, 0.03);
            }
            Trial::Run => {
                let (v, c, s) = (2.75 * pace, 149.0 / pace, 2.26 * size);
                near("vitesse (m/s)", Some(report.speed_m_s), v, v * 0.03);
                near("cadence (pas/min)", report.cadence_steps_min, c, c * 0.03);
                near("foulée (m)", report.stride_m, s, s * 0.03);
                near("appui (% du cycle)", report.stance_pct, 31.0, 3.0);
                let air = report.flight_s / pace;
                near("temps en l'air (s)", Some(air * pace), 0.155 * pace, 0.025);
                near(
                    "pic de force (poids)",
                    Some(report.peak_force_bw),
                    2.55,
                    0.45,
                );
                near("genou en vol (°)", report.knee(), 98.0, 8.0);
                near("force moyenne (poids)", report.mean_force_bw, 1.0, 0.03);
            }
            Trial::Stop => {
                let (time, far) = course.stop();
                near("durée de l'arrêt (s)", Some(time), 1.25, 0.0625);
                near("distance de l'arrêt (m)", Some(far), 1.60, 0.08);
            }
            Trial::Corner => {
                let slowest = course.slowest();
                near("allure dans le virage (m/s)", Some(slowest), 0.55, 0.055);
                near("rotation (°/s)", Some(report.turn_rate_deg_s), 110.0, 110.0);
            }
            Trial::Stairs => {
                let (up, down) = course.climbing();
                near("montée (m/s)", Some(up), 0.31 * pace, 0.0155 * pace);
                near("descente (m/s)", Some(down), 0.30 * pace, 0.02 * pace);
                let landing = landing(&recorder, &report);
                near("réception (poids)", landing, 1.57, 0.3);
            }
        }
        checks.push(check(
            "pied qui glisse (cm)",
            report.worst_slip_cm,
            0.0,
            MOST_SLIP,
        ));
        Some(TrialResult {
            trial,
            checks,
            report,
        })
    }

    /// Passe tous les essais.
    #[must_use]
    pub fn run_all(&self) -> Vec<TrialResult> {
        Trial::ALL
            .into_iter()
            .filter_map(|t| self.run(t, &mut |_, _, _| {}))
            .collect()
    }
}

impl Trial {
    /// Tous les essais, dans l'ordre.
    pub const ALL: [Self; 5] = [
        Self::Walk,
        Self::Run,
        Self::Stop,
        Self::Corner,
        Self::Stairs,
    ];

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Walk => "marche",
            Self::Run => "course",
            Self::Stop => "arrêt de course",
            Self::Corner => "virage de 91°",
            Self::Stairs => "escalier",
        }
    }
}

fn check(name: &str, value: f32, low: f32, high: f32) -> Check {
    Check {
        name: name.to_owned(),
        value,
        low,
        high,
        ok: (low - 1e-4..=high + 1e-4).contains(&value),
    }
}

/// Hauteur du sol de l'escalier.
fn stairs(_: f64, z: f64) -> f64 {
    let climbed = |from: f64| ((((-z - from) / STEP.1).floor()) + 1.0).clamp(0.0, STEPS);
    let top = FIRST + STEPS * STEP.1 + LANDING;
    (climbed(FIRST) - climbed(top)) * STEP.0
}

/// Le plus fort de la force à chaque pose de pied de la descente, en moyenne.
fn landing(recorder: &GaitRecorder, report: &GaitReport) -> Option<f32> {
    let forces = recorder.forces();
    let window = (0.2 / recorder.dt) as usize;
    let top = report
        .footfalls
        .iter()
        .map(|f| f.at[1])
        .fold(f32::MIN, f32::max);
    let highest = report.footfalls.iter().rposition(|f| f.at[1] > top - 0.1)?;
    let peaks: Vec<f32> = report.footfalls[highest + 1..]
        .iter()
        .filter(|f| f.at[1] > 0.1)
        .filter_map(|f| {
            let i = (f.start_s / recorder.dt) as usize;
            let seen = forces.get(i..(i + window).min(forces.len()))?;
            Some(seen.iter().map(|f| f.0).fold(0.0, f32::max))
        })
        .collect();
    (!peaks.is_empty()).then(|| peaks.iter().sum::<f32>() / peaks.len() as f32)
}

/// Trajet d'un essai, tenu par les lois du déplacement réaliste.
struct Course {
    places: Vec<(DVec3, f32)>,
    speeds: Vec<f32>,
    from: f32,
    to: f32,
    /// Instant où la touche change (s).
    turn: f32,
}

impl Course {
    fn of(trial: Trial, pace: f32, later: f32) -> Self {
        let (speed, from, turn, to) = match trial {
            Trial::Walk => (1.11, 3.0, 0.0, 9.0),
            Trial::Run => (2.75, 3.0, 0.0, 9.0),
            Trial::Stop => (2.64, 2.0, 3.0 + later, 6.0 + later),
            Trial::Corner => (1.0, 2.0, 3.0 + later, 6.0 + later),
            Trial::Stairs => (1.11, 2.0, 0.0, 26.0 / pace + later),
        };
        // L'arrêt et le virage se jugent aux vitesses de la fiche, quelle que soit la taille.
        let speed = match trial {
            Trial::Stop | Trial::Corner => speed,
            _ => speed * pace,
        };
        let mut heading = Vec3::NEG_Z;
        let mut moving = heading * speed;
        let mut at = DVec3::ZERO;
        if trial == Trial::Stairs {
            // Parti de plus loin, il aborde la première marche sur un autre pied.
            at.z = f64::from(later * speed);
        }
        let mut places = vec![(at, 0.0f32)];
        let mut speeds = vec![speed];
        for tick in 0..(to / TICK) as usize {
            let late = tick as f32 * TICK >= turn - 1e-3;
            let mut target = Vec3::NEG_Z * speed;
            match trial {
                Trial::Stop if late => target = Vec3::ZERO,
                Trial::Corner if late => {
                    target = Quat::from_rotation_y(91f32.to_radians()) * target;
                }
                Trial::Stairs => {
                    let ahead = momentum::LOOK.0 + momentum::LOOK.1;
                    let rise = stairs(0.0, at.z - f64::from(momentum::LOOK.0))
                        - stairs(0.0, at.z + f64::from(momentum::LOOK.1));
                    target *= momentum::on_slope(rise as f32 / ahead);
                }
                _ => {}
            }
            if target != Vec3::ZERO {
                heading = momentum::turn_toward(heading, target, Vec3::Y, moving.length(), TICK);
            }
            let (now, end) = momentum::step(moving, target, heading, TICK);
            moving = end;
            at += (now * TICK).as_dvec3();
            if trial == Trial::Stairs {
                at.y = stairs(0.0, at.z);
            }
            places.push((at, (-heading.x).atan2(-heading.z)));
            speeds.push(end.length());
        }
        Self {
            places,
            speeds,
            from,
            to,
            turn,
        }
    }

    fn at(&self, t: f32) -> (DVec3, f32) {
        let i = (t / TICK).round() as usize;
        self.places[i.min(self.places.len() - 1)]
    }

    /// Durée (s) et distance (m) de l'arrêt, jusqu'à 0,2 m/s.
    fn stop(&self) -> (f32, f32) {
        let start = (self.turn / TICK).round() as usize;
        let mut far = 0.0;
        for i in start + 1..self.places.len() {
            let went = (self.places[i].0 - self.places[i - 1].0).length() as f32;
            if self.speeds[i] <= 0.2 {
                // Au milieu du pas de temps, au moment où la vitesse passe 0,2 m/s.
                let part =
                    (self.speeds[i - 1] - 0.2) / (self.speeds[i - 1] - self.speeds[i]).max(1e-6);
                return (
                    (i - start - 1) as f32 * TICK + part * TICK,
                    far + went * part,
                );
            }
            far += went;
        }
        (f32::NAN, far)
    }

    fn slowest(&self) -> f32 {
        let start = (self.turn / TICK) as usize;
        self.speeds[start..]
            .iter()
            .copied()
            .fold(f32::MAX, f32::min)
    }

    /// Vitesse moyenne dans les marches, en montant puis en descendant (m/s).
    fn climbing(&self) -> (f32, f32) {
        let flight = STEPS * STEP.1;
        let pace = |from: f64| {
            // Les deux premières marches et la dernière servent à changer d'allure.
            let within = |p: &&(DVec3, f32)| {
                let d = -p.0.z - from;
                d > 0.3 * flight && d < 0.8 * flight
            };
            let inside: Vec<_> = self.places.iter().filter(within).collect();
            match (inside.first(), inside.last()) {
                (Some(a), Some(b)) if inside.len() > 1 => {
                    (a.0.z - b.0.z) as f32 / ((inside.len() - 1) as f32 * TICK)
                }
                _ => f32::NAN,
            }
        };
        (pace(FIRST), pace(FIRST + flight + LANDING))
    }
}

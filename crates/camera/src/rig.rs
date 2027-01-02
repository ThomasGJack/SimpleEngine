//! Pose de la caméra : à pied, en véhicule, et pendant un accident.
//!
//! Lacet en degrés, 0 vers −Z, positif vers la gauche (comme `Transform3d::rotation.y`).

use glam::{DVec3, EulerRot, Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::{Camera3d, DriveView, FootView, PlayerCamera, Transform3d, look_rotation};

use crate::CameraOptions;

/// Rayon : (origine, direction unitaire, distance) → distance du premier obstacle.
pub type Sight<'a> = &'a dyn Fn(DVec3, Vec3, f32) -> Option<f32>;

/// Longueur (m) de la voiture pour laquelle les distances sont réglées.
const REFERENCE_LENGTH: f32 = 4.4;
/// Temps pour reprendre sa distance après un obstacle (s).
const RETURN: f32 = 0.35;
/// Temps sans toucher au regard avant qu'il revienne vers la route (s).
const LOOK_REST: f32 = 1.2;
/// Mémoire de la vitesse, pour sentir un choc (s).
const SHOCK_MEMORY: f32 = 0.12;
/// Repos entre deux vues d'accident (s).
const CRASH_REST: f32 = 6.0;
/// Passage de la vue à pied à celle du véhicule (s).
const BLEND: f32 = 0.45;
/// Au-delà de cette distance, un changement de lieu est une coupe (m).
const CUT: f64 = 15.0;
/// Part de la vue d'accident jouée au ralenti ; le reste rattrape.
const SLOW_PART: f32 = 0.72;

/// Ce que la caméra suit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SubjectKind {
    /// À pied : `position` est entre les pieds.
    Foot {
        /// Part de la hauteur debout (1 : debout, 0,6 : accroupi).
        stature: f32,
    },
    /// Dans un véhicule : `position` est son centre.
    Vehicle {
        /// Longueur (m).
        length: f32,
        /// Vitesse maximale (m/s).
        top_speed: f32,
        /// Siège, depuis le centre du véhicule (m).
        seat: Vec3,
    },
}

/// État du joueur à cet instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Subject {
    /// Position affichée.
    pub position: DVec3,
    /// Orientation affichée.
    pub rotation: Quat,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// À pied ou dans un véhicule.
    pub kind: SubjectKind,
}

/// Regard demandé depuis le dernier calcul, en degrés : droite et haut positifs.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Look {
    /// Vers la droite.
    pub right: f32,
    /// Vers le haut.
    pub up: f32,
}

/// Résultat : où est la caméra et ce qu'il faut montrer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraPose {
    /// Œil.
    pub eye: DVec3,
    /// Orientation (degrés), comme `Transform3d::rotation`.
    pub rotation: Vec3,
    /// Champ de vision vertical (degrés).
    pub fov: f32,
    /// Plan proche (m).
    pub near: f32,
    /// Le corps du joueur gêne la vue : ne pas le dessiner.
    pub hide_body: bool,
    /// Le véhicule cache la vue : ne pas le dessiner.
    pub hide_vehicle: bool,
    /// Accident : pose à montrer pour le véhicule, en retard sur la vraie.
    pub shown_vehicle: Option<(DVec3, Quat)>,
}

impl CameraPose {
    /// Composants à poser sur l'entité caméra.
    #[must_use]
    pub fn components(&self, settings: &PlayerCamera) -> (Transform3d, Camera3d) {
        (
            Transform3d {
                rotation: self.rotation,
                ..Transform3d::at(self.eye)
            },
            Camera3d {
                fov: self.fov,
                near: self.near,
                far: sane(settings.far, 4000.0).clamp(10.0, 100_000.0),
                target: None,
            },
        )
    }
}

/// Vue d'accident en cours.
#[derive(Debug, Clone, PartialEq)]
struct Crash {
    elapsed: f32,
    seconds: f32,
    slow: f32,
    eye: DVec3,
    /// Poses vraies depuis le choc : (temps, position, orientation).
    record: Vec<(f32, DVec3, Quat)>,
}

/// Mémoire de la caméra d'un joueur. Rien à enregistrer : elle se reconstruit en une image.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct CameraRig {
    foot: usize,
    drive: usize,
    /// Regard à pied (degrés).
    yaw: f32,
    pitch: f32,
    /// Regard ajouté en véhicule (degrés), et temps depuis le dernier geste.
    side: f32,
    tilt: f32,
    rest: f32,
    /// Sujet du calcul précédent.
    last: Option<Subject>,
    /// Retards (valeur lissée moins valeur vraie).
    lag: Vec3,
    heading: f32,
    heading_lag: f32,
    velocity_lag: Vec3,
    pull: f32,
    /// Distance retirée par les obstacles (m).
    blocked: f32,
    boost: f32,
    trauma: f32,
    time: f32,
    since_crash: f32,
    /// Temps pendant lequel une vitesse perdue n'est pas un choc (s).
    calm: f32,
    crash: Option<Crash>,
    /// Écart à l'ancienne vue, en cours de résorption : position, lacet, tangage, temps restant.
    blend: Option<(Vec3, f32, f32, f32)>,
    shown: Option<(DVec3, Vec3)>,
    /// À pied : point autour duquel le regard tourne.
    center: Option<DVec3>,
}

fn sane(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

/// Angle ramené entre −180 et 180.
#[must_use]
pub fn wrap(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// Direction horizontale d'un lacet.
fn ahead(yaw: f32) -> Vec3 {
    let (s, c) = yaw.to_radians().sin_cos();
    Vec3::new(-s, 0.0, -c)
}

/// Direction d'un lacet et d'un tangage.
fn gaze(yaw: f32, pitch: f32) -> Vec3 {
    let (s, c) = pitch.to_radians().sin_cos();
    ahead(yaw) * c + Vec3::Y * s
}

/// Coefficients du rattrapage pendant `dt` : (part du retard gardée, retard créé par mètre de
/// déplacement). Solution exacte pour une cible qui avance droit : le même mouvement à 30 et à
/// 240 images par seconde.
fn easing(dt: f32, tau: f32) -> (f32, f32) {
    if tau <= 1e-4 {
        return (0.0, 0.0);
    }
    if dt <= 0.0 {
        return (1.0, 1.0);
    }
    let keep = (-dt / tau).exp();
    (keep, (1.0 - keep) * tau / dt)
}

fn follow(lag: f32, moved: f32, dt: f32, tau: f32) -> f32 {
    let (keep, made) = easing(dt, tau);
    lag * keep - moved * made
}

fn follow3(lag: Vec3, moved: Vec3, dt: f32, tau: f32) -> Vec3 {
    let (keep, made) = easing(dt, tau);
    lag * keep - moved * made
}

/// Bruit doux entre −1 et 1, fonction du temps seulement.
fn noise(time: f32, seed: f32) -> f32 {
    ((time * 31.0 + seed * 7.1).sin() + (time * 47.3 + seed * 3.7).sin() * 0.6) / 1.6
}

/// Distance libre de `from` vers `to`, marge comprise : un rayon au centre et quatre autour.
fn reach(from: DVec3, to: Vec3, margin: f32, sight: Sight<'_>) -> f32 {
    let full = to.length();
    if full < 1e-4 {
        return 0.0;
    }
    let dir = to / full;
    let right = dir.any_orthonormal_vector();
    let up = right.cross(dir);
    let mut free = full;
    for offset in [Vec3::ZERO, right, -right, up, -up] {
        let ray = to + offset * margin;
        let length = ray.length();
        if let Some(hit) = sight(from, ray / length, length + margin) {
            free = free.min((hit * full / length - margin).max(0.0));
        }
    }
    free
}

/// Orientation d'un véhicule en angles de `Transform3d` (degrés).
pub(crate) fn angles(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

fn yaw_of(q: Quat) -> f32 {
    let f = q * Vec3::NEG_Z;
    (-f.x).atan2(-f.z).to_degrees()
}

impl CameraRig {
    /// Vue suivante, à pied ou en véhicule selon le sujet. Pendant un accident, y met fin.
    pub fn next_view(&mut self) {
        if self.crash.take().is_some() {
            return;
        }
        match self.last.map(|s| s.kind) {
            Some(SubjectKind::Vehicle { .. }) => self.drive += 1,
            _ => self.foot += 1,
        }
        self.blocked = 0.0;
    }

    /// Choisit une vue en véhicule, si les réglages la permettent.
    pub fn set_drive_view(&mut self, settings: &PlayerCamera, view: DriveView) {
        if let Some(i) = settings.drive_views.iter().position(|v| *v == view) {
            self.drive = i;
        }
    }

    /// Vue à pied en cours.
    #[must_use]
    pub fn foot_view(&self, settings: &PlayerCamera) -> FootView {
        let n = settings.foot_views.len().max(1);
        settings
            .foot_views
            .get(self.foot % n)
            .copied()
            .unwrap_or_default()
    }

    /// Vue en véhicule en cours.
    #[must_use]
    pub fn drive_view(&self, settings: &PlayerCamera) -> DriveView {
        let n = settings.drive_views.len().max(1);
        settings
            .drive_views
            .get(self.drive % n)
            .copied()
            .unwrap_or_default()
    }

    /// Lacet du regard à pied (degrés) : la direction que « avancer » doit prendre.
    #[must_use]
    pub fn yaw(&self) -> f32 {
        self.yaw
    }

    /// Où était le joueur au dernier calcul.
    #[must_use]
    pub fn position(&self) -> Option<DVec3> {
        self.last.map(|s| s.position)
    }

    /// Une vue d'accident est montrée.
    #[must_use]
    pub fn crashing(&self) -> bool {
        self.crash.is_some()
    }

    /// Le joueur va être replacé dans la seconde : sa vitesse perdue n'est pas un accident.
    pub fn expect_respawn(&mut self) {
        self.calm = 1.0;
    }

    /// Oublie les retards : le joueur vient d'être replacé.
    pub fn settle(&mut self) {
        let (foot, drive, time) = (self.foot, self.drive, self.time);
        let (since_crash, calm) = (self.since_crash, self.calm);
        *self = Self {
            foot,
            drive,
            time,
            since_crash,
            calm,
            ..Self::default()
        };
    }

    /// À pied, hors vue d'accident : point autour duquel la caméra tourne, lacet et tangage
    /// (degrés) du dernier calcul.
    #[must_use]
    pub fn turning(&self) -> Option<(DVec3, [f32; 2])> {
        Some((self.center?, [self.yaw, self.pitch]))
    }

    /// Avance de `dt` secondes et rend la pose.
    pub fn step(
        &mut self,
        settings: &PlayerCamera,
        options: &CameraOptions,
        subject: &Subject,
        look: Look,
        dt: f32,
        sight: Sight<'_>,
    ) -> CameraPose {
        let dt = sane(dt, 0.0).clamp(0.0, 0.25);
        let margin = sane(settings.margin, 0.25).clamp(0.02, 2.0);
        let driving = matches!(subject.kind, SubjectKind::Vehicle { .. });
        let was_driving = self
            .last
            .map(|s| matches!(s.kind, SubjectKind::Vehicle { .. }));
        // Replacé ailleurs : une coupe, pas un travelling.
        let speed = subject.velocity.length();
        let jump = f64::from(speed * dt * 3.0) + CUT;
        let far = self
            .last
            .is_some_and(|s| s.position.distance(subject.position) > jump);
        if far {
            self.settle();
        }
        let first = self.last.is_none();
        let changed = !first && was_driving != Some(driving);
        if first || changed {
            let yaw = yaw_of(subject.rotation);
            (self.yaw, self.heading) = (yaw, yaw);
            self.pitch = -8.0;
            (self.side, self.tilt, self.rest) = (0.0, 0.0, LOOK_REST);
            (self.lag, self.heading_lag) = (Vec3::ZERO, 0.0);
            (self.velocity_lag, self.pull, self.blocked) = (Vec3::ZERO, 0.0, 0.0);
            self.crash = None;
        }
        let before = if changed { None } else { self.last };
        self.last = Some(*subject);
        self.time += dt;
        self.since_crash += dt;
        self.calm = (self.calm - dt).max(0.0);
        self.trauma *= (-dt * 2.5).exp();

        let turn = Look {
            right: sane(look.right, 0.0) * options.sensitivity,
            up: sane(look.up, 0.0)
                * options.sensitivity
                * if options.invert_y { -1.0 } else { 1.0 },
        };
        self.center = None;
        let mut pose = match subject.kind {
            SubjectKind::Foot { stature } => {
                self.on_foot(settings, subject, stature, before, turn, dt, margin, sight)
            }
            SubjectKind::Vehicle {
                length,
                top_speed,
                seat,
            } => {
                let car = Car {
                    length: sane(length, REFERENCE_LENGTH),
                    top_speed: sane(top_speed, 50.0).max(1.0),
                    seat,
                };
                self.in_vehicle(
                    settings, options, subject, &car, before, turn, dt, margin, sight,
                )
            }
        };
        if let Some(wanted) = options.vertical_fov()
            && !(driving && self.drive_view(settings) == DriveView::Top)
        {
            // Le choix du joueur remplace le champ de base ; l'élargissement s'y ajoute.
            pose.fov = wanted;
        }
        let boost = if options.reduced_motion {
            0.0
        } else {
            self.boost * sane(settings.speed_fov, 0.0).clamp(0.0, 60.0)
        };
        pose.fov = (pose.fov + boost).clamp(10.0, 130.0);
        if changed && let Some((eye, rotation)) = self.shown {
            let offset = (eye - pose.eye).as_vec3();
            if offset.length() < CUT as f32 && !options.reduced_motion {
                self.blend = Some((
                    offset,
                    wrap(rotation.y - pose.rotation.y),
                    rotation.x - pose.rotation.x,
                    BLEND,
                ));
            }
        }
        self.blend(&mut pose, subject, dt, margin, sight);
        self.shown = Some((pose.eye, pose.rotation));
        self.shaken(settings, options, driving, &mut pose);
        pose
    }

    #[allow(clippy::too_many_arguments)]
    fn on_foot(
        &mut self,
        settings: &PlayerCamera,
        subject: &Subject,
        stature: f32,
        before: Option<Subject>,
        look: Look,
        dt: f32,
        margin: f32,
        sight: Sight<'_>,
    ) -> CameraPose {
        self.boost = 0.0;
        self.yaw = wrap(self.yaw - look.right);
        let [low, high] = settings.pitch_limits();
        self.pitch = (self.pitch + look.up).clamp(low, high);
        let moved = before.map_or(Vec3::ZERO, |b| (subject.position - b.position).as_vec3());
        self.lag = follow3(
            self.lag,
            moved,
            dt,
            sane(settings.smooth, 0.0).clamp(0.0, 2.0),
        )
        .clamp_length_max(1.5);
        let stature = sane(stature, 1.0).clamp(0.2, 1.5);
        let direction = gaze(self.yaw, self.pitch);
        let first_person = self.foot_view(settings) == FootView::FirstPerson;
        if first_person {
            // Collée au corps à l'horizontale ; seules les marches sont adoucies.
            let up = Vec3::Y * (sane(settings.eye_height, 1.66) * stature + self.lag.y);
            let eye = subject.position + up.as_dvec3();
            self.center = Some(eye);
            return CameraPose {
                eye,
                rotation: look_rotation(direction),
                fov: sane(settings.first_person_fov, 62.0),
                near: 0.05,
                hide_body: true,
                hide_vehicle: false,
                shown_vehicle: None,
            };
        }
        let head = subject.position
            + (self.lag + Vec3::Y * sane(settings.height, 1.55) * stature).as_dvec3();
        self.center = Some(head);
        let right = ahead(self.yaw).cross(Vec3::Y);
        let aside = right * sane(settings.shoulder, 0.0).clamp(-3.0, 3.0);
        let pivot = match aside.try_normalize() {
            Some(dir) => head + (dir * reach(head, aside, margin, sight)).as_dvec3(),
            None => head,
        };
        let full = sane(settings.distance, 3.2).clamp(0.0, 200.0);
        let arm = self.arm(pivot, -direction * full, margin, dt, sight);
        CameraPose {
            eye: pivot - (direction * arm).as_dvec3(),
            rotation: look_rotation(direction),
            fov: sane(settings.fov, 58.0),
            near: 0.08,
            hide_body: arm < 0.7,
            hide_vehicle: false,
            shown_vehicle: None,
        }
    }

    /// Longueur libre du bras `to` : se raccourcit aussitôt, se rallonge en douceur.
    fn arm(&mut self, from: DVec3, to: Vec3, margin: f32, dt: f32, sight: Sight<'_>) -> f32 {
        let full = to.length();
        let blocked = full - reach(from, to, margin, sight);
        self.blocked = if blocked >= self.blocked {
            blocked
        } else {
            blocked + (self.blocked - blocked) * (-dt / RETURN).exp()
        };
        (full - self.blocked).max(0.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn in_vehicle(
        &mut self,
        settings: &PlayerCamera,
        options: &CameraOptions,
        subject: &Subject,
        car: &Car,
        before: Option<Subject>,
        look: Look,
        dt: f32,
        margin: f32,
        sight: Sight<'_>,
    ) -> CameraPose {
        let place = subject.position;
        let nose = yaw_of(subject.rotation);
        let forward = ahead(nose);
        let flat = subject.velocity.with_y(0.0);
        let speed = flat.length();
        // Chocs et poussées, d'après le retard de la vitesse.
        let gained = before
            .filter(|_| self.calm <= 0.0)
            .map_or(Vec3::ZERO, |b| subject.velocity - b.velocity);
        self.velocity_lag = follow3(self.velocity_lag, gained, dt, SHOCK_MEMORY);
        let shock = self.velocity_lag.with_y(0.0).length();
        if shock > 2.5 {
            self.trauma = self.trauma.max((shock / 12.0).min(1.0));
        }
        self.pull = follow(self.pull, gained.dot(forward), dt, 0.5);
        let ratio = (speed / car.top_speed).clamp(0.0, 1.0);
        let wanted = ratio * ratio * (3.0 - 2.0 * ratio);
        self.boost = wanted + (self.boost - wanted) * (-dt / 0.3).exp();

        // Regard libre, qui revient vers la route en roulant.
        if look.right != 0.0 || look.up != 0.0 {
            self.rest = 0.0;
            self.side = wrap(self.side - look.right);
            self.tilt = (self.tilt + look.up).clamp(-35.0, 35.0);
        } else {
            self.rest += dt;
            if self.rest > LOOK_REST && speed > 2.0 {
                let keep = (-dt / 0.4).exp();
                self.side *= keep;
                self.tilt *= keep;
            }
        }

        // La caméra regarde un peu là où va la voiture, pas seulement là où pointe son nez.
        let along = flat.dot(forward);
        let slip = if speed > 4.0 && along > 0.0 {
            let drift = wrap((-flat.x).atan2(-flat.z).to_degrees() - nose);
            drift.clamp(-40.0, 40.0) * 0.4 * ((speed - 4.0) / 6.0).min(1.0)
        } else {
            0.0
        };
        let turned = wrap(nose + slip - self.heading);
        self.heading = wrap(self.heading + turned);
        let smooth = sane(settings.drive_smooth, 0.2).clamp(0.0, 2.0);
        self.heading_lag = follow(self.heading_lag, turned, dt, smooth).clamp(-120.0, 120.0);
        let moved = before.map_or(0.0, |b| (place.y - b.position.y) as f32);
        self.lag.y = follow(self.lag.y, moved, dt, 0.1).clamp(-0.6, 0.6);

        let seconds = sane(settings.crash_seconds, 0.0).clamp(0.0, 10.0);
        if seconds > 0.0
            && options.crash
            && !options.reduced_motion
            && self.crash.is_none()
            && (self.since_crash > CRASH_REST || self.time <= self.since_crash)
            && shock > sane(settings.crash_speed, 9.0).max(1.0)
        {
            self.since_crash = 0.0;
            self.crash = Some(Crash {
                elapsed: 0.0,
                seconds,
                slow: sane(settings.crash_slow, 0.3).clamp(0.05, 1.0),
                eye: crash_eye(place, forward, car, margin, sight),
                record: Vec::new(),
            });
        }
        if let Some(pose) = self.crash_pose(subject, dt, settings) {
            return pose;
        }

        let scale = (car.length / REFERENCE_LENGTH).clamp(0.5, 12.0);
        let fov = sane(settings.drive_fov, 58.0);
        let heading = self.heading + self.heading_lag + self.side;
        match self.drive_view(settings) {
            DriveView::Chase => {
                let pull = if options.reduced_motion {
                    0.0
                } else {
                    (-self.pull * 0.12).clamp(-0.5, 0.9)
                };
                let back = sane(settings.drive_distance, 6.2).clamp(0.5, 200.0) * scale + pull;
                let up = sane(settings.drive_height, 2.3).clamp(-50.0, 200.0) * scale;
                let toward = ahead(heading);
                // Pivot au-dessus du toit : la voiture ne cache pas la route.
                let pivot = place + (Vec3::Y * (0.75 * scale + self.lag.y)).as_dvec3();
                let rise = up - 0.75 * scale;
                let mut arm = Vec3::Y * rise - toward * back;
                // Le regard vertical fait monter ou descendre l'œil autour de la voiture.
                let side = toward.cross(Vec3::Y);
                arm = Quat::from_axis_angle(side, self.tilt.to_radians()) * arm;
                let length = self.arm(pivot, arm, margin, dt, sight);
                let eye = pivot + (arm.normalize_or(Vec3::Y) * length).as_dvec3();
                // Repoussée contre la voiture, elle regarde plus haut que son toit.
                let aim = pivot + (toward * 4.0 * scale).as_dvec3();
                CameraPose {
                    eye,
                    rotation: look_rotation((aim - eye).as_vec3()),
                    fov,
                    near: 0.15,
                    hide_body: false,
                    hide_vehicle: false,
                    shown_vehicle: None,
                }
            }
            DriveView::Hood => {
                let at = subject.rotation * Vec3::from(settings.hood);
                let turned = Quat::from_rotation_y(self.side.to_radians())
                    * Quat::from_rotation_x((self.tilt - 0.8).to_radians());
                CameraPose {
                    eye: place + at.as_dvec3(),
                    rotation: angles(subject.rotation * turned),
                    fov,
                    near: 0.1,
                    hide_body: false,
                    hide_vehicle: false,
                    shown_vehicle: None,
                }
            }
            DriveView::Interior => {
                // La tête part à l'opposé de la poussée.
                let push = if options.reduced_motion {
                    Vec3::ZERO
                } else {
                    let local = subject.rotation.inverse() * self.velocity_lag;
                    (local * 0.035).clamp_length_max(0.07)
                };
                let at = car.seat + Vec3::from(settings.driver_eyes) + push;
                let turned = Quat::from_rotation_y(self.side.clamp(-130.0, 130.0).to_radians())
                    * Quat::from_rotation_x((self.tilt - 3.0).to_radians());
                CameraPose {
                    eye: place + (subject.rotation * at).as_dvec3(),
                    rotation: angles(subject.rotation * turned),
                    fov: fov + 4.0,
                    near: 0.05,
                    hide_body: true,
                    hide_vehicle: !settings.cabin,
                    shown_vehicle: None,
                }
            }
            DriveView::Top => {
                let eye = Vec3::new(0.0, 46.0, 14.0) * scale.max(1.0);
                CameraPose {
                    eye: place + eye.as_dvec3(),
                    rotation: look_rotation(ahead(self.heading + self.heading_lag) * 3.0 - eye),
                    fov: 58.0,
                    near: 0.15,
                    hide_body: false,
                    hide_vehicle: false,
                    shown_vehicle: None,
                }
            }
        }
    }

    /// Suite de l'accident : la voiture au ralenti, vue de côté, puis elle rattrape sa vraie
    /// place.
    fn crash_pose(
        &mut self,
        subject: &Subject,
        dt: f32,
        settings: &PlayerCamera,
    ) -> Option<CameraPose> {
        let crash = self.crash.as_mut()?;
        if !crash.record.is_empty() {
            crash.elapsed += dt;
        }
        crash
            .record
            .push((crash.elapsed, subject.position, subject.rotation));
        let part = crash.elapsed / crash.seconds;
        if part >= 1.0 {
            self.crash = None;
            return None;
        }
        let shown = pose_at(&crash.record, warp(part, crash.slow) * crash.seconds)
            .unwrap_or((subject.position, subject.rotation));
        let toward = (shown.0 - crash.eye).as_vec3() + Vec3::Y * 0.2;
        Some(CameraPose {
            eye: crash.eye,
            rotation: look_rotation(toward),
            fov: (sane(settings.drive_fov, 58.0) * 0.8 - part * 4.0).max(20.0),
            near: 0.1,
            hide_body: false,
            hide_vehicle: false,
            shown_vehicle: Some(shown),
        })
    }

    fn blend(
        &mut self,
        pose: &mut CameraPose,
        subject: &Subject,
        dt: f32,
        margin: f32,
        sight: Sight<'_>,
    ) {
        let Some((offset, yaw, pitch, left)) = &mut self.blend else {
            return;
        };
        let x = (*left / BLEND).clamp(0.0, 1.0);
        let part = x * x * (3.0 - 2.0 * x);
        let head = subject.position + DVec3::Y * 1.2;
        let to = (pose.eye - head).as_vec3() + *offset * part;
        // Entre les deux vues, le trajet ne traverse pas un mur non plus.
        let free = reach(head, to, margin, sight);
        pose.eye = head + (to.normalize_or(Vec3::Y) * free).as_dvec3();
        pose.rotation.y += *yaw * part;
        pose.rotation.x += *pitch * part;
        *left -= dt;
        if *left <= 0.0 {
            self.blend = None;
        }
    }

    /// Vibration de vitesse et secousse des chocs.
    fn shaken(
        &self,
        settings: &PlayerCamera,
        options: &CameraOptions,
        driving: bool,
        pose: &mut CameraPose,
    ) {
        let strength = sane(settings.shake, 0.0).clamp(0.0, 1.0) * options.shake;
        if options.reduced_motion || strength <= 0.0 {
            return;
        }
        let speed = if driving && self.drive_view(settings) != DriveView::Top {
            self.boost * 0.3
        } else {
            0.0
        };
        let force = strength * (speed + self.trauma * self.trauma);
        let n = |seed: f32| noise(self.time, seed);
        pose.eye += (Vec3::new(n(1.0), n(2.0), n(3.0)) * force * 0.03).as_dvec3();
        pose.rotation += Vec3::new(n(4.0), n(5.0), n(6.0) * 1.4) * force * 0.9;
    }
}

/// Véhicule suivi, réglages vérifiés.
struct Car {
    length: f32,
    top_speed: f32,
    seat: Vec3,
}

/// Côté de la voiture d'où l'accident se voit le mieux.
fn crash_eye(place: DVec3, forward: Vec3, car: &Car, margin: f32, sight: Sight<'_>) -> DVec3 {
    let from = place + DVec3::Y * 0.6;
    let away = 1.0 + car.length;
    let side = forward.cross(Vec3::Y);
    let mut best = (Vec3::Y * 2.0, -1.0);
    for (across, along) in [(1.0, 0.45), (-1.0, 0.45), (1.0, -0.5), (-1.0, -0.5)] {
        let to = (side * across + forward * along + Vec3::Y * 0.16) * away;
        let free = reach(from, to, margin, sight);
        // Un côté à peine plus libre ne vaut pas de changer.
        if free > best.1 + 0.3 {
            best = (to.normalize_or(Vec3::Y) * free, free);
        }
    }
    from + best.0.as_dvec3()
}

/// Temps montré à la part `part` de l'accident : ralenti, puis rattrapage sans à-coup.
fn warp(part: f32, slow: f32) -> f32 {
    if part <= SLOW_PART {
        return part * slow;
    }
    let x = ((part - SLOW_PART) / (1.0 - SLOW_PART)).min(1.0);
    let from = SLOW_PART * slow;
    // Droite de pente `slow`, plus ce qui manque, ajouté en douceur.
    let straight = from + (1.0 - SLOW_PART) * slow * x;
    straight + (1.0 - slow) * x * x * (3.0 - 2.0 * x)
}

fn pose_at(record: &[(f32, DVec3, Quat)], time: f32) -> Option<(DVec3, Quat)> {
    let next = record.partition_point(|r| r.0 <= time);
    let Some(b) = record.get(next) else {
        return record.last().map(|r| (r.1, r.2));
    };
    let Some(a) = next.checked_sub(1).and_then(|i| record.get(i)) else {
        return Some((b.1, b.2));
    };
    let x = ((time - a.0) / (b.0 - a.0).max(1e-6)).clamp(0.0, 1.0);
    Some((a.1.lerp(b.1, f64::from(x)), a.2.slerp(b.2, x)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const OPEN: Sight<'static> = &|_, _, _| None;

    fn car(position: DVec3, yaw: f32, velocity: Vec3) -> Subject {
        Subject {
            position,
            rotation: Quat::from_rotation_y(yaw.to_radians()),
            velocity,
            kind: SubjectKind::Vehicle {
                length: 4.4,
                top_speed: 60.0,
                seat: Vec3::new(-0.4, -0.35, 0.1),
            },
        }
    }

    fn walker(position: DVec3) -> Subject {
        Subject {
            position,
            rotation: Quat::IDENTITY,
            velocity: Vec3::ZERO,
            kind: SubjectKind::Foot { stature: 1.0 },
        }
    }

    /// Mur infini : le plan z = `z`, solide au-delà.
    fn wall(z: f64) -> impl Fn(DVec3, Vec3, f32) -> Option<f32> {
        move |from, dir, max| {
            let t = (z - from.z) / f64::from(dir.z);
            (dir.z > 0.0 && t >= 0.0 && t <= f64::from(max)).then_some(t as f32)
        }
    }

    #[test]
    fn a_wall_behind_the_player_stops_the_camera() {
        let settings = PlayerCamera::default();
        let options = CameraOptions::default();
        let mut rig = CameraRig::default();
        // Mur à 1 m derrière le joueur, qui regarde vers −Z.
        let hit = wall(1.0);
        let still = walker(DVec3::ZERO);
        for _ in 0..30 {
            let pose = rig.step(&settings, &options, &still, Look::default(), 0.02, &hit);
            assert!(pose.eye.z < 1.0 - 0.2, "{:?}", pose.eye);
        }
        // Le mur parti, le recul revient en douceur, pas d'un coup.
        let near = rig.step(&settings, &options, &still, Look::default(), 0.02, OPEN);
        assert!(near.eye.z < 1.3, "{:?}", near.eye);
        let mut last = near.eye.z;
        for _ in 0..200 {
            let pose = rig.step(&settings, &options, &still, Look::default(), 0.02, OPEN);
            assert!(pose.eye.z >= last - 1e-6 && pose.eye.z - last < 0.2);
            last = pose.eye.z;
        }
        assert!(last > 3.0, "{last}");
    }

    #[test]
    fn a_wall_behind_the_car_stops_the_camera() {
        let hit = wall(3.0);
        let mut rig = CameraRig::default();
        let pose = rig.step(
            &PlayerCamera::default(),
            &CameraOptions::default(),
            &car(DVec3::ZERO, 0.0, Vec3::ZERO),
            Look::default(),
            0.016,
            &hit,
        );
        assert!(pose.eye.z < 2.8 && pose.eye.z > 1.5, "{:?}", pose.eye);
    }

    /// Voiture qui accélère et tourne en rond pendant 4 s.
    fn drive(fps: u32) -> CameraPose {
        let settings = PlayerCamera::default();
        let mut rig = CameraRig::default();
        let options = CameraOptions::default();
        let dt = 1.0 / fps as f32;
        let mut pose = None;
        for i in 0..=fps * 4 {
            let t = i as f32 * dt;
            let (speed, yaw) = (5.0 + 5.0 * t, 25.0 * t);
            // Cercle parcouru : la position exacte ne dépend pas du découpage.
            let at = Vec3::new(-(yaw.to_radians().sin()) * 20.0, 0.0, -t * 10.0);
            let subject = car(at.as_dvec3(), yaw, ahead(yaw) * speed);
            let dt = if i == 0 { 0.0 } else { dt };
            pose = Some(rig.step(&settings, &options, &subject, Look::default(), dt, OPEN));
        }
        pose.unwrap()
    }

    #[test]
    fn the_same_path_whatever_the_frame_rate() {
        let slow = drive(30);
        for fps in [60, 144, 240] {
            let fast = drive(fps);
            let gap = slow.eye.distance(fast.eye);
            assert!(gap < 0.02, "{fps} images/s : écart de {gap} m");
            assert!((slow.fov - fast.fov).abs() < 0.1);
            assert!((slow.rotation - fast.rotation).length() < 0.2);
        }
    }

    #[test]
    fn reduced_motion_removes_every_shake() {
        let settings = PlayerCamera {
            shake: 1.0,
            ..PlayerCamera::default()
        };
        // Même voiture à vitesse constante : sans tremblement, l'image est immobile.
        let sway = |options: &CameraOptions| {
            let mut rig = CameraRig::default();
            let mut most = 0.0f32;
            let mut last: Option<CameraPose> = None;
            for i in 0..200 {
                let z = -f64::from(i) * 0.5;
                let subject = car(DVec3::new(0.0, 0.0, z), 0.0, Vec3::NEG_Z * 50.0);
                let pose = rig.step(&settings, options, &subject, Look::default(), 0.01, OPEN);
                if let Some(l) = last.filter(|_| i > 150) {
                    most = most.max((pose.rotation - l.rotation).length());
                }
                last = Some(pose);
            }
            (most, last.unwrap().fov)
        };
        let (moving, wide) = sway(&CameraOptions::default());
        assert!(moving > 0.01 && wide > 65.0, "{moving} {wide}");
        let calm = CameraOptions {
            reduced_motion: true,
            ..CameraOptions::default()
        };
        let (still, narrow) = sway(&calm);
        assert!(
            still < 1e-3 && (narrow - 58.0).abs() < 0.1,
            "{still} {narrow}"
        );
        let off = CameraOptions {
            shake: 0.0,
            ..CameraOptions::default()
        };
        assert!(sway(&off).0 < 1e-3);
    }

    #[test]
    fn a_crash_slows_the_shown_car_then_catches_up() {
        let settings = PlayerCamera::default();
        let options = CameraOptions::default();
        let mut rig = CameraRig::default();
        let mut x = 0.0f64;
        for _ in 0..60 {
            x -= 0.4;
            let subject = car(DVec3::new(0.0, 0.0, x), 0.0, Vec3::NEG_Z * 25.0);
            let pose = rig.step(&settings, &options, &subject, Look::default(), 0.016, OPEN);
            assert!(pose.shown_vehicle.is_none());
        }
        // Choc : elle repart de travers à 6 m/s.
        let (mut behind, mut frames, mut before) = (0.0f64, 0, x);
        for _ in 0..200 {
            x -= 0.096;
            let subject = car(DVec3::new(0.0, 0.0, x), 0.0, Vec3::NEG_Z * 6.0);
            let pose = rig.step(&settings, &options, &subject, Look::default(), 0.016, OPEN);
            let Some((shown, _)) = pose.shown_vehicle else {
                break;
            };
            assert!(shown.z <= before + 1e-6, "la voiture ne recule jamais");
            before = shown.z;
            behind = behind.max(shown.z - x);
            frames += 1;
        }
        assert!((100..125).contains(&frames), "{frames} images");
        assert!(behind > 4.0, "{behind}");
        assert!((before - x).abs() < 0.4, "rattrapée : {before} pour {x}");
        // Le joueur peut le couper dans ses options.
        let off = CameraOptions {
            crash: false,
            ..options
        };
        let mut rig = CameraRig::default();
        for speed in [25.0, 25.0, 0.0] {
            let subject = car(DVec3::ZERO, 0.0, Vec3::NEG_Z * speed);
            rig.step(&settings, &off, &subject, Look::default(), 0.016, OPEN);
        }
        assert!(!rig.crashing());
    }

    #[test]
    fn views_follow_the_key_and_hide_the_body() {
        let settings = PlayerCamera::default();
        let options = CameraOptions::default();
        let mut rig = CameraRig::default();
        let subject = walker(DVec3::ZERO);
        let step = |rig: &mut CameraRig, look: Look| {
            rig.step(&settings, &options, &subject, look, 0.016, OPEN)
        };
        assert!(!step(&mut rig, Look::default()).hide_body);
        rig.next_view();
        let pose = step(&mut rig, Look::default());
        assert!(pose.hide_body && (pose.eye.y - 1.66).abs() < 1e-3);
        // Regarder à droite : le lacet diminue, et le regard ne passe pas par-dessus la tête.
        let right = step(
            &mut rig,
            Look {
                right: 30.0,
                up: 500.0,
            },
        );
        assert!((right.rotation.y + 30.0).abs() < 0.01 && right.rotation.x <= 70.1);
        rig.next_view();
        assert!(!step(&mut rig, Look::default()).hide_body);
    }

    #[test]
    fn absurd_settings_never_break_the_picture() {
        let settings = PlayerCamera {
            foot_views: Vec::new(),
            drive_views: Vec::new(),
            distance: f32::NAN,
            smooth: f32::INFINITY,
            pitch: [90.0, -90.0],
            drive_distance: -5.0,
            margin: f32::NAN,
            shake: 1e9,
            speed_fov: f32::NAN,
            far: f32::NAN,
            ..PlayerCamera::default()
        };
        let mut rig = CameraRig::default();
        for subject in [walker(DVec3::ZERO), car(DVec3::ONE, 10.0, Vec3::X * 30.0)] {
            for dt in [0.0, 0.016, f32::NAN, 9.0] {
                let pose = rig.step(
                    &settings,
                    &CameraOptions::default(),
                    &subject,
                    Look {
                        right: f32::NAN,
                        up: 1.0,
                    },
                    dt,
                    OPEN,
                );
                let (t, c) = pose.components(&settings);
                assert!(t.position().is_finite() && t.rotation.is_finite());
                assert!(c.fov.is_finite() && c.far > c.near);
            }
        }
    }
}

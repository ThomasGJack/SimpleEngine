//! Interpolation des entités distantes : on affiche le passé récent (≈ 2 ticks) en
//! mélangeant les deux instantanés qui l'encadrent, d'où un mouvement fluide malgré la
//! latence, la gigue et les pertes.

use std::collections::VecDeque;

use se_ecs::{Transform, Transform3d};

use crate::movement::{from_plane, plane_of};
use crate::protocol::POSITION_STEP;

/// Nombre d'échantillons gardés par entité (≈ 1,6 s à 20 Hz).
const MAX_SAMPLES: usize = 32;
/// Écart (ticks) au-delà duquel l'entité est considérée immobile entre deux échantillons :
/// le serveur n'envoie que les changements (delta), et au loin un tick sur deux.
const MAX_GAP_TICKS: f64 = 3.0;

/// État réseau d'une entité : `Transform` du plan (2D, ou projection au sol en 3D) et
/// hauteur (Y en 3D, 0 en 2D).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct NetPose {
    /// Position et rotation dans le plan.
    pub transform: Transform,
    /// Hauteur (m).
    pub height: f32,
    /// Reste perdu par l'arrondi de la position (plan, puis hauteur) loin du centre du monde
    /// (phase 113) ; nul près du centre et en 2D. Voir [`Self::exact`].
    pub fine: glam::Vec3,
}

impl NetPose {
    /// Pose 2D (hauteur nulle).
    #[must_use]
    pub fn flat(transform: Transform) -> Self {
        Self {
            transform,
            ..Self::default()
        }
    }

    /// Pose d'une entité 3D, projetée au sol ([`plane_of`]) sans perdre de précision.
    #[must_use]
    pub fn from_3d(t: &Transform3d) -> Self {
        let (transform, height) = plane_of(t);
        Self {
            transform,
            height,
            fine: glam::Vec3::new(t.fine.x, -t.fine.z, t.fine.y),
        }
    }

    /// Inverse de [`Self::from_3d`] : pose appliquée à `base` ([`from_plane`]).
    #[must_use]
    pub fn on_3d(&self, base: &Transform3d) -> Transform3d {
        let mut out = from_plane(base, &self.transform, self.height);
        out.fine = glam::Vec3::new(self.fine.x, self.fine.z, -self.fine.y);
        out
    }

    /// Position exacte en un vecteur : plan, puis hauteur.
    #[must_use]
    pub fn exact(&self) -> glam::DVec3 {
        se_ecs::join_position(self.point(), self.fine)
    }

    /// Place la pose (plan, puis hauteur) sans perdre de précision.
    pub fn set_exact(&mut self, at: glam::DVec3) {
        let (point, fine) = se_ecs::split_position(at);
        self.transform.translation = point.truncate();
        self.height = point.z;
        self.fine = fine;
    }

    /// Position exacte des pieds dans le monde 3D (Y vers le haut).
    #[must_use]
    pub fn feet(&self) -> glam::DVec3 {
        let p = self.exact();
        glam::DVec3::new(p.x, p.z, -p.y)
    }

    /// Place les pieds dans le monde 3D (Y vers le haut).
    pub fn set_feet(&mut self, feet: glam::DVec3) {
        self.set_exact(glam::DVec3::new(feet.x, -feet.z, feet.y));
    }

    /// Écart de position depuis `other` : plan, puis hauteur.
    #[must_use]
    pub fn since(&self, other: &Self) -> glam::Vec3 {
        (self.exact() - other.exact()).as_vec3()
    }

    /// Position en un vecteur : plan, puis hauteur.
    #[must_use]
    pub fn point(&self) -> glam::Vec3 {
        self.transform.translation.extend(self.height)
    }

    /// Déplace la pose de `by` (plan, puis hauteur).
    pub fn shift(&mut self, by: glam::Vec3) {
        self.set_exact(self.exact() + by.as_dvec3());
    }

    /// Rend la pose exacte `rest` si `self` n'en est que la version arrondie d'un instantané :
    /// un obstacle immobile est alors au même endroit, au bit près, chez le client et au
    /// serveur, et la marche prédite contre lui n'est jamais corrigée.
    #[must_use]
    pub fn settled(self, rest: Option<&Self>) -> Self {
        // Un arrondi vaut un demi-pas ; la marge couvre l'imprécision du calcul.
        const MARGIN: f32 = 0.6;
        let Some(rest) = rest else {
            return self;
        };
        let gap = self.since(rest).abs().max_element();
        // Très loin du centre, l'instantané lui-même est arrondi à la précision d'un `f32`.
        let step = POSITION_STEP.max(self.point().abs().max_element() * f32::EPSILON);
        let turn = self.transform.rotation - rest.transform.rotation;
        let turn = turn.sin().atan2(turn.cos()).abs();
        if gap <= MARGIN * step && turn <= MARGIN * std::f32::consts::TAU / 256.0 {
            *rest
        } else {
            self
        }
    }

    /// Mélange linéaire (rotation par le plus court chemin, comme `Transform::lerp`).
    #[must_use]
    pub fn lerp(&self, next: &Self, alpha: f32) -> Self {
        let mut out = Self {
            transform: self.transform.lerp(&next.transform, alpha),
            height: self.height + (next.height - self.height) * alpha,
            fine: glam::Vec3::ZERO,
        };
        // Loin du centre, l'arrondi d'un `f32` se verrait d'une image à l'autre.
        if out.point().abs().max_element() >= se_ecs::FINE_FROM {
            out.set_exact(self.exact().lerp(next.exact(), f64::from(alpha)));
        }
        out
    }
}

/// Positions reçues d'une entité, indexées par tick serveur.
#[derive(Debug, Clone, Default)]
pub struct InterpolationBuffer {
    samples: VecDeque<(f64, NetPose)>,
}

impl InterpolationBuffer {
    /// Ajoute l'état au tick `tick` (ignoré s'il est plus ancien que le dernier reçu).
    pub fn push(&mut self, tick: f64, transform: Transform) {
        self.push_pose_after(tick, NetPose::flat(transform), None, None);
    }

    /// Comme [`InterpolationBuffer::push`], avec la hauteur (3D).
    pub fn push_pose(&mut self, tick: f64, pose: NetPose) {
        self.push_pose_after(tick, pose, None, None);
    }

    /// [`InterpolationBuffer::push_pose_after`] pour une pose 2D.
    pub fn push_after(
        &mut self,
        tick: f64,
        transform: Transform,
        seen_without: Option<f64>,
        shown: Option<f64>,
    ) {
        self.push_pose_after(tick, NetPose::flat(transform), seen_without, shown);
    }

    /// Ajoute une pose pour un serveur qui n'envoie que les
    /// changements (delta) : une entité immobile ne reçoit plus d'échantillon, puis repart.
    ///
    /// - `shown` : tick affiché à l'écran juste avant. S'il a dépassé le dernier
    ///   échantillon, l'entité y est affichée immobile : le mouvement repart de là, sans saut.
    /// - `seen_without` : tick du dernier instantané reçu (sans cette entité). Après un long
    ///   silence (> `MAX_GAP_TICKS`), elle était immobile jusque-là ; sans ce point,
    ///   l'interpolation étalerait le nouveau mouvement sur toute la durée d'immobilité. Si
    ///   des paquets ont été perdus entre-temps, ce tick est ancien et la vitesse est gardée.
    pub fn push_pose_after(
        &mut self,
        tick: f64,
        transform: NetPose,
        seen_without: Option<f64>,
        shown: Option<f64>,
    ) {
        let Some(&(last_tick, last)) = self.samples.back() else {
            self.samples.push_back((tick, transform));
            return;
        };
        if last_tick >= tick {
            return;
        }
        let mut hold = shown.filter(|&t| t > last_tick && t < tick);
        if let Some(seen) = seen_without
            && tick - last_tick > MAX_GAP_TICKS
            && seen > last_tick.max(hold.unwrap_or(last_tick))
            && seen < tick
        {
            hold = Some(seen);
        }
        if let Some(hold) = hold {
            self.samples.push_back((hold, last));
        }
        self.samples.push_back((tick, transform));
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    /// État à afficher au tick (fractionnaire) `render_tick`.
    ///
    /// Avant le premier échantillon : le premier ; après le dernier : le dernier (pas
    /// d'extrapolation, un arrêt est plus agréable qu'un saut en arrière).
    #[must_use]
    pub fn sample(&self, render_tick: f64) -> Option<Transform> {
        self.sample_pose(render_tick).map(|p| p.transform)
    }

    /// Comme [`InterpolationBuffer::sample`], avec la hauteur.
    #[must_use]
    pub fn sample_pose(&self, render_tick: f64) -> Option<NetPose> {
        let (first_tick, first) = self.samples.front()?;
        if render_tick <= *first_tick {
            return Some(*first);
        }
        for pair in self.samples.iter().zip(self.samples.iter().skip(1)) {
            let ((t0, a), (t1, b)) = pair;
            if render_tick <= *t1 {
                let alpha = ((render_tick - t0) / (t1 - t0)) as f32;
                return Some(a.lerp(b, alpha));
            }
        }
        self.samples.back().map(|(_, t)| *t)
    }

    /// Dernier tick reçu.
    #[must_use]
    pub fn latest_tick(&self) -> Option<f64> {
        self.samples.back().map(|(t, _)| *t)
    }

    /// Nombre d'échantillons.
    #[must_use]
    pub fn len(&self) -> usize {
        self.samples.len()
    }

    /// `true` si aucun échantillon.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

/// Estimation du tick serveur courant, lissée pour absorber la gigue.
#[derive(Debug, Clone, Default)]
pub struct ServerClock {
    estimate: Option<f64>,
}

impl ServerClock {
    /// Écart (ticks) au-delà duquel l'horloge est recalée d'un coup.
    const SNAP_TICKS: f64 = 10.0;

    /// Fait avancer l'horloge de `ticks` (temps réel écoulé × fréquence).
    pub fn advance(&mut self, ticks: f64) {
        if let Some(estimate) = &mut self.estimate {
            *estimate += ticks;
        }
    }

    /// Un instantané du tick `tick` vient d'arriver.
    pub fn observe(&mut self, tick: f64) {
        match &mut self.estimate {
            Some(estimate) if (tick - *estimate).abs() < Self::SNAP_TICKS => {
                // Correction douce : les instantanés en avance tirent l'horloge un peu
                // plus vite que ceux en retard ne la freinent (on suit le plus récent).
                let error = tick - *estimate;
                let gain = if error > 0.0 { 0.1 } else { 0.02 };
                *estimate += error * gain;
            }
            _ => self.estimate = Some(tick),
        }
    }

    /// Tick serveur estimé, `None` avant le premier instantané.
    #[must_use]
    pub fn now(&self) -> Option<f64> {
        self.estimate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_between_ticks() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        buffer.push(11.0, Transform::from_xy(1.0, 0.0));
        buffer.push(10.5, Transform::from_xy(9.0, 9.0)); // en retard : ignoré
        let mid = buffer.sample(10.25).unwrap();
        assert!((mid.translation.x - 0.25).abs() < 1e-5);
        assert_eq!(buffer.sample(5.0).unwrap().translation.x, 0.0);
        assert_eq!(buffer.sample(50.0).unwrap().translation.x, 1.0);
        assert_eq!(buffer.len(), 2);
    }

    #[test]
    fn long_gap_means_the_entity_was_still() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        // Instantané du tick 29 reçu sans l'entité : immobile jusqu'au tick 29.
        buffer.push_after(30.0, Transform::from_xy(1.0, 0.0), Some(29.0), Some(27.0));
        assert_eq!(buffer.sample(20.0).unwrap().translation.x, 0.0);
        assert!((buffer.sample(29.5).unwrap().translation.x - 0.5).abs() < 1e-5);
    }

    #[test]
    fn lost_packets_keep_the_speed() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(10.0, Transform::from_xy(0.0, 0.0));
        // Ticks 11 à 14 perdus : le dernier instantané vu est celui du tick 10.
        buffer.push_after(15.0, Transform::from_xy(5.0, 0.0), Some(10.0), Some(8.0));
        assert!((buffer.sample(12.5).unwrap().translation.x - 2.5).abs() < 1e-5);
    }

    #[test]
    fn restart_after_stop_has_no_jump() {
        let mut buffer = InterpolationBuffer::default();
        buffer.push(14.0, Transform::from_xy(0.0, 0.0));
        // L'écran montre le tick 15.5 (immobile en 0) quand arrive le tick 17.
        buffer.push_after(17.0, Transform::from_xy(1.5, 0.0), Some(16.0), Some(15.5));
        assert_eq!(buffer.sample(15.5).unwrap().translation.x, 0.0);
        assert!((buffer.sample(16.25).unwrap().translation.x - 0.75).abs() < 1e-5);
    }

    #[test]
    fn clock_snaps_then_smooths() {
        let mut clock = ServerClock::default();
        assert!(clock.now().is_none());
        clock.observe(100.0);
        clock.advance(1.0);
        clock.observe(101.5);
        let now = clock.now().unwrap();
        assert!(now > 101.0 && now < 101.5, "{now}");
        clock.observe(500.0);
        assert_eq!(clock.now().unwrap(), 500.0);
    }
}

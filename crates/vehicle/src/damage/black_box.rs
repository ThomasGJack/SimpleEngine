//! Boîte noire : ce qu'une voiture a mesuré de ses chocs (phase 187).
//!
//! Le serveur la remplit à chaque choc et l'envoie à tous. L'éditeur, le MCP et Luau la lisent ;
//! l'affichage s'en sert pour plier la tôle au bon rythme, même au ralenti. Les filtres sont
//! ceux des essais de choc : CFC 60 pour les pics, CFC 18 pour la durée (SAE J211).

use glam::Vec3;
use se_ecs::component::Component;
use serde::{Deserialize, Serialize};

use super::crush::STEP;
use super::{Crash, Told};
use crate::physics::GRAVITY;

/// Chocs gardés par véhicule.
pub const MAX_SHOCKS: usize = 4;
/// Écart entre deux points des courbes (ms).
pub const CURVE_STEP_MS: f32 = 2.0;
/// Points d'une courbe, au plus.
const MOST_POINTS: usize = 80;
/// Changement de vitesse (m/s) sous lequel un choc n'est pas noté.
const NOTED: f32 = 2.0;
/// Seuil de fin de l'impulsion : cette part du pic (Locey 2012).
const ENDED: f32 = 0.05;

/// Un choc, mesuré.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Shock {
    /// Heure du premier contact, en ticks : 12,4 est entre la fin du 12e pas et celle du 13e.
    pub tick: f64,
    /// L'obstacle ne bouge pas et ne plie pas : mur, poteau.
    pub fixed: bool,
    /// Vers où la tôle a été poussée, dans le repère du véhicule.
    pub push: Vec3,
    /// Vitesse d'approche (km/h).
    pub speed_kmh: f32,
    /// Changement de vitesse, rebond compris (km/h).
    pub change_kmh: f32,
    /// Décélération la plus forte (g, CFC 60).
    pub peak_g: f32,
    /// Moment du pic (ms après le contact).
    pub peak_ms: f32,
    /// Durée de l'impulsion (ms, CFC 18, seuil à 5 % du pic).
    pub pulse_ms: f32,
    /// Moment où la voiture n'avance plus vers l'obstacle (ms).
    pub stop_ms: f32,
    /// Vitesse de rebond sur vitesse d'approche.
    pub rebound: f32,
    /// Force la plus forte (kN, CFC 60).
    pub force_kn: f32,
    /// Enfoncement le plus grand, puis ce qui reste (cm).
    pub depth_cm: [f32; 2],
    /// Énergie de mouvement perdue (kJ), par les deux véhicules s'ils sont deux.
    pub lost_kj: f32,
    /// Part de sa tôle (kJ).
    pub sheet_kj: f32,
    /// Part du frottement (kJ).
    pub rub_kj: f32,
    /// Énergie emportée par les pièces arrachées (kJ).
    pub parts_kj: f32,
    /// Décélération (g, CFC 60), un point toutes les [`CURVE_STEP_MS`].
    pub decel_g: Vec<f32>,
    /// Enfoncement (cm), aux mêmes instants.
    pub crush_cm: Vec<f32>,
}

/// Derniers chocs d'un véhicule, du plus ancien au plus récent. Absent : aucun.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BlackBox {
    /// Chocs, [`MAX_SHOCKS`] au plus ; le plus violent n'est jamais oublié.
    pub shocks: Vec<Shock>,
}

/// Filtre des essais de choc (SAE J211, classe `class`), sans retard : passé dans un sens puis
/// dans l'autre.
#[must_use]
pub fn cfc(signal: &[f32], step: f32, class: f32) -> Vec<f32> {
    let wd = std::f64::consts::TAU * f64::from(class) * 2.0775;
    let wa = (wd * f64::from(step) / 2.0).tan();
    let root = std::f64::consts::SQRT_2 * wa;
    let whole = 1.0 + root + wa * wa;
    let a = wa * wa / whole;
    let (b1, b2) = (
        -2.0 * (wa * wa - 1.0) / whole,
        (-1.0 + root - wa * wa) / whole,
    );
    // Du silence de chaque côté : le filtre s'y pose.
    let rest = (0.05 / step) as usize;
    let mut x = vec![0.0f64; signal.len() + 2 * rest];
    for (to, v) in x[rest..].iter_mut().zip(signal) {
        *to = f64::from(*v);
    }
    for _ in 0..2 {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        for v in &mut x {
            let y = a * (*v + 2.0 * x1 + x2) + b1 * y1 + b2 * y2;
            (x2, x1) = (x1, *v);
            (y2, y1) = (y1, y);
            *v = y;
        }
        x.reverse();
    }
    x[rest..rest + signal.len()]
        .iter()
        .map(|v| *v as f32)
        .collect()
}

fn round(v: f32, parts: f32) -> f32 {
    (v * parts).round() / parts
}

/// Valeur la plus haute et son rang.
fn peak(of: &[f32]) -> (usize, f32) {
    (of.iter().copied().enumerate()).fold((0, 0.0), |m, v| if v.1 > m.1 { v } else { m })
}

impl Shock {
    /// Mesure `crash`, arrivé pendant le pas `tick` de `dt` secondes. `None` : trop léger.
    #[must_use]
    pub fn of(crash: &Crash, tick: u64, dt: f32) -> Option<Self> {
        let told = crash.told.as_ref()?;
        let Told { pulse, .. } = told;
        if crash.jolt < NOTED || pulse.force.is_empty() {
            return None;
        }
        // Après la séparation, le filtre a besoin de voir la force nulle.
        let mut decel: Vec<f32> = (pulse.force.iter())
            .map(|f| f / told.mass / GRAVITY)
            .collect();
        decel.resize(decel.len() + (0.04 / STEP) as usize, 0.0);
        let sharp = cfc(&decel, STEP, 60.0);
        let smooth = cfc(&decel, STEP, 18.0);
        let ms = |rank: usize| round(rank as f32 * STEP * 1000.0, 10.0);
        let (at, peak_g) = peak(&sharp);
        let (top, high) = peak(&smooth);
        let end = (smooth[top..].iter()).position(|v| *v < ENDED * high);
        let taken = pulse.taken[told.sheet];
        let crush = &pulse.depth[told.sheet];
        let every = (CURVE_STEP_MS / 1000.0 / STEP).round() as usize;
        let last = crush.last().copied().unwrap_or(0.0);
        let points = sharp.len().div_ceil(every).min(MOST_POINTS);
        let kj = |j: f32| round(j / 1000.0, 100.0);
        Some(Self {
            tick: tick as f64 + 1.0 - f64::from(round(told.late / dt.max(1e-6), 1000.0)),
            fixed: pulse.taken[1].most <= 0.0,
            push: (crash.push * 1000.0).round() / 1000.0,
            speed_kmh: round(crash.closing * 3.6, 100.0),
            change_kmh: round(crash.jolt * 3.6, 100.0),
            peak_g: round(peak_g, 100.0),
            peak_ms: ms(at),
            pulse_ms: ms(top + end.unwrap_or(smooth.len() - top)),
            stop_ms: round(pulse.stop * 1000.0, 10.0),
            rebound: round(crate::impact::restitution(crash.closing), 1000.0),
            force_kn: round(peak_g * told.mass * GRAVITY / 1000.0, 10.0),
            depth_cm: [taken.most, told.depth].map(|d| round(d * 100.0, 10.0)),
            lost_kj: kj(told.lost),
            sheet_kj: kj(taken.energy),
            rub_kj: kj(told.rub),
            parts_kj: 0.0,
            decel_g: (0..points)
                .map(|i| round(sharp[i * every].max(0.0), 10.0))
                .collect(),
            crush_cm: (0..points)
                .map(|i| round(crush.get(i * every).copied().unwrap_or(last) * 100.0, 10.0))
                .collect(),
        })
    }

    /// Enfoncement (m) `after` secondes après le contact : il monte, puis la tôle se détend
    /// jusqu'à ce qui reste.
    #[must_use]
    pub fn crush_at(&self, after: f64) -> f32 {
        let left = self.depth_cm[1] / 100.0;
        if after <= 0.0 {
            return 0.0;
        }
        let rank = after * 1000.0 / f64::from(CURVE_STEP_MS);
        let i = rank as usize;
        let (Some(a), Some(b)) = (self.crush_cm.get(i), self.crush_cm.get(i + 1)) else {
            return left;
        };
        let now = (a + (b - a) * (rank - i as f64) as f32) / 100.0;
        // Libre de l'obstacle, la tôle finit de se détendre avant la fin de la courbe.
        let stop = f64::from(self.stop_ms) / 1000.0;
        let end = self.length();
        let t = ((after - stop) / (end - stop).max(1e-3)).clamp(0.0, 1.0) as f32;
        now + (left - now) * t * t * (3.0 - 2.0 * t)
    }

    /// Secondes écoulées depuis le contact, à l'heure `instant` (s) d'un jeu au pas de `dt`.
    #[must_use]
    pub fn since(&self, instant: f64, dt: f32) -> f64 {
        instant - self.tick * f64::from(dt)
    }

    /// Décalage (m) à ajouter à la place affichée de la voiture `after` secondes après le
    /// contact, vers l'obstacle.
    ///
    /// Le serveur règle un choc en un seul pas ; l'image, elle, montre une centaine de
    /// millisecondes de tôle qui s'écrase. Le décalage garde le nez contre l'obstacle pendant
    /// ce temps, puis s'efface.
    #[must_use]
    pub fn lag(&self, after: f64, dt: f32) -> f32 {
        /// Temps (s) pour rejoindre la place du serveur après le choc.
        const REJOIN: f64 = 0.3;
        let dt = f64::from(dt);
        let end = self.length();
        // Entre le contact et la fin du pas qui le contient.
        let late = (self.tick.ceil() - self.tick) * dt;
        let before = dt - late;
        if after <= -before || after >= end + REJOIN {
            return 0.0;
        }
        let left = f64::from(self.depth_cm[1]) / 100.0;
        let crush = f64::from(self.crush_at(after));
        if !self.fixed {
            // Deux tôles : chacune recule de ce qu'elle n'a pas encore perdu.
            let ramp = (1.0 + after / before.max(1e-6)).clamp(0.0, 1.0);
            return (ramp * (crush - left)) as f32;
        }
        let speed = f64::from(self.speed_kmh) / 3.6;
        let back = speed * f64::from(self.rebound);
        // Place montrée : d'un pas à l'autre en ligne droite, puis le rebond.
        let shown = if after <= late {
            let start = -speed * before;
            start + (left - start) * (after + before) / dt
        } else {
            left - back * (after - late)
        };
        let real = if after < 0.0 {
            speed * after
        } else {
            crush - back * (after - end).max(0.0)
        };
        let fade = 1.0 - ((after - end) / REJOIN).clamp(0.0, 1.0);
        ((real - shown) * fade * fade * (3.0 - 2.0 * fade)) as f32
    }

    /// Durée des courbes (s).
    #[must_use]
    pub fn length(&self) -> f64 {
        self.crush_cm.len().saturating_sub(1) as f64 * f64::from(CURVE_STEP_MS) / 1000.0
    }
}

impl BlackBox {
    /// Ajoute un choc ; le plus ancien part, sauf s'il est le plus violent.
    pub fn note(&mut self, shock: Shock) {
        self.shocks.push(shock);
        if self.shocks.len() > MAX_SHOCKS {
            let worst = (self.shocks.iter())
                .map(|s| s.change_kmh)
                .fold(0.0, f32::max);
            let old = usize::from(self.shocks[0].change_kmh >= worst);
            self.shocks.remove(old);
        }
    }

    /// Choc le plus violent.
    #[must_use]
    pub fn worst(&self) -> Option<&Shock> {
        (self.shocks.iter()).max_by(|a, b| a.change_kmh.total_cmp(&b.change_kmh))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une sinusoïde bien plus lente que la classe passe, une bien plus rapide s'efface : le
    /// filtre CFC 60 coupe à 100 Hz.
    #[test]
    fn the_filter_keeps_slow_waves_and_drops_fast_ones() {
        let wave = |hz: f32| -> f32 {
            let x: Vec<f32> = (0..5000)
                .map(|i| (i as f32 * STEP * hz * std::f32::consts::TAU).sin())
                .collect();
            let y = cfc(&x, STEP, 60.0);
            y[1000..4000].iter().fold(0.0, |m, v| m.max(v.abs()))
        };
        assert!((wave(20.0) - 1.0).abs() < 0.02, "{}", wave(20.0));
        assert!((0.65..0.76).contains(&wave(100.0)), "{}", wave(100.0));
        assert!(wave(600.0) < 0.02, "{}", wave(600.0));
    }

    fn wall(tick: f64) -> Shock {
        // Montée en 70 ms jusqu'à 58 cm, puis la courbe reste là, comme celle d'un vrai choc.
        let crush_cm = (0..=64)
            .map(|i| 58.0 * (i as f32 / 35.0).min(1.0))
            .collect();
        Shock {
            tick,
            fixed: true,
            speed_kmh: 50.0,
            rebound: 0.13,
            stop_ms: 70.0,
            depth_cm: [58.0, 39.0],
            crush_cm,
            ..Shock::default()
        }
    }

    /// Sans le décalage, la place affichée saute : en une image, la voiture est arrêtée avec
    /// 39 cm de tôle déjà perdus. Avec lui, elle avance, s'arrête et repart sans saut, et rien
    /// ne bouge avant ni longtemps après.
    #[test]
    fn the_shown_car_moves_without_a_jump() {
        for tick in [12.0, 12.05, 12.4, 12.99] {
            let s = wall(tick);
            let dt = 0.05;
            let late = (s.tick.ceil() - s.tick) * 0.05;
            let speed = 50.0 / 3.6;
            let shown = |t: f64| {
                let start = -speed * (0.05 - late);
                if t <= late - 0.05 {
                    speed * t
                } else if t <= late {
                    start + (0.39 - start) * (t + 0.05 - late) / 0.05
                } else {
                    0.39 - 0.13 * speed * (t - late)
                }
            };
            let place = |t: f64| shown(t) + f64::from(s.lag(t, dt));
            let mut last = place(-0.2);
            for i in -199..600 {
                let t = f64::from(i) * 1e-3;
                let now = place(t);
                assert!(
                    (now - last).abs() < 0.021,
                    "{tick}, {t} s : {last} puis {now}"
                );
                last = now;
            }
            let nose = place(0.03) - f64::from(s.crush_at(0.03));
            assert!(nose.abs() < 1e-3, "le nez quitte le mur : {nose}");
            assert_eq!(s.lag(-0.06, dt), 0.0);
            assert_eq!(s.lag(0.9, dt), 0.0);
        }
    }

    #[test]
    fn the_worst_shock_is_never_forgotten() {
        let mut b = BlackBox::default();
        for change_kmh in [50.0, 9.0, 8.0, 12.0, 11.0, 10.0, 9.0] {
            b.note(Shock {
                change_kmh,
                ..Shock::default()
            });
        }
        let kept: Vec<f32> = b.shocks.iter().map(|s| s.change_kmh).collect();
        assert_eq!(kept, [50.0, 11.0, 10.0, 9.0]);
        assert_eq!(b.worst().unwrap().change_kmh, 50.0);
    }
}

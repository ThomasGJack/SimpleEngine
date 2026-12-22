//! Éclairs et tonnerre : tirés de l'état du ciel, donc au même instant et au même endroit pour
//! tous les joueurs.

use glam::{DVec2, Vec3};
use se_ecs::LivingSky;

use crate::air::speed_of_sound;
use crate::clouds::{Updrafts, hash, presence};

/// Un éclair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strike {
    /// Horloge du ciel à son départ (s).
    pub at: f64,
    /// Lieu (X, Z) en m.
    pub position: DVec2,
    /// Altitude de son départ (m).
    pub height: f32,
    /// `true` : il touche le sol ; sinon il reste dans le nuage.
    pub ground: bool,
    /// Force, 1 pour un éclair courant.
    pub power: f32,
    /// Phénomène qui l'a produit.
    pub system: u32,
    /// Graine de sa forme.
    pub seed: u32,
}

/// Tranches de temps par éclair attendu : au plus un éclair par tranche.
const SLOTS: f64 = 4.0;

/// Éclairs partis entre `from` et `to` (horloge du ciel, s), du plus ancien au plus récent.
#[must_use]
pub fn strikes(sky: &LivingSky, updrafts: &Updrafts, from: f64, to: f64) -> Vec<Strike> {
    let mut out = Vec::new();
    for system in &sky.systems {
        if system.lightning <= 0.0 || to <= system.born {
            continue;
        }
        let slot = 60.0 / (f64::from(system.lightning) * SLOTS);
        let from = from.max(system.born);
        let first = ((from - system.born) / slot).floor() as i64;
        let last = ((to - system.born) / slot).floor() as i64;
        // Sans borne, un long saut dans le temps en ferait des milliers.
        for i in first.max(last - 2000)..=last {
            let of = |k: u64| {
                hash([
                    u64::from(sky.seed) << 32 | u64::from(system.id),
                    i as u64,
                    k,
                    11,
                ])
            };
            let at = system.born + (i as f64 + f64::from(of(1))) * slot;
            let then = LivingSky {
                clock: at,
                systems: Vec::new(),
                ..sky.clone()
            };
            let present = f64::from(presence(&then, system));
            if at < from || at >= to || f64::from(of(0)) * SLOTS >= present {
                continue;
            }
            // Le phénomène a pu avancer depuis.
            let mut place = DVec2::from(sky.position_of(system));
            if let Some(v) = system.velocity {
                place -= DVec2::new(f64::from(v[0]), f64::from(v[1])) * (sky.clock - at);
            }
            let r = f64::from(system.radius) * f64::from(of(2)).sqrt() * 0.8;
            let ground = of(4) < 0.3;
            out.push(Strike {
                at,
                position: place + DVec2::from_angle(std::f64::consts::TAU * f64::from(of(3))) * r,
                height: updrafts.base + (3000.0 + 2500.0 * of(5)),
                ground,
                power: 0.5 + 1.5 * of(6) * of(6),
                system: system.id,
                seed: (of(7) * 16_777_216.0) as u32,
            });
        }
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

impl Strike {
    /// Point de l'éclair le plus proche de `ear` : c'est de là que vient d'abord le tonnerre.
    #[must_use]
    pub fn nearest_point(&self, ear: Vec3) -> Vec3 {
        let low = if self.ground { 0.0 } else { self.height };
        Vec3::new(
            self.position.x as f32,
            ear.y.clamp(low, self.height),
            self.position.y as f32,
        )
    }

    /// Temps (s) que met le tonnerre à atteindre `ear` dans un air à `celsius`.
    #[must_use]
    pub fn thunder_delay(&self, ear: Vec3, celsius: f32) -> f32 {
        self.nearest_point(ear).distance(ear) / speed_of_sound(celsius)
    }

    /// Lumière (0 à 1) `seconds` après son départ : trois ou quatre décharges de quelques
    /// millisecondes, espacées d'environ 50 ms.
    #[must_use]
    pub fn flash(&self, seconds: f32) -> f32 {
        if !(0.0..0.6).contains(&seconds) {
            return 0.0;
        }
        let strokes = 2 + self.seed % 3;
        (0..strokes)
            .map(|i| {
                let start = 0.055 * i as f32 * (1.0 + 0.1 * (self.seed % 7) as f32);
                let t = seconds - start;
                if t < 0.0 {
                    0.0
                } else {
                    (-t / 0.035).exp() * if i == 0 { 1.0 } else { 0.6 }
                }
            })
            .sum::<f32>()
            .min(1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clouds::air_of;
    use se_ecs::{WeatherSystem, WeatherSystemKind};

    #[test]
    fn storms_strike_at_the_asked_rate_and_everyone_sees_it() {
        let mut sky = LivingSky::default();
        sky.add(WeatherSystem {
            life: 0.0,
            velocity: Some([10.0, 0.0]),
            ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, 0.0])
        });
        sky.clock = 4200.0;
        let up = Updrafts::new(&air_of(&sky));
        let hour = strikes(&sky, &up, 600.0, 4200.0);
        let rate = hour.len() as f32 / 60.0;
        assert!((3.0..5.0).contains(&rate), "{rate} éclairs par minute");
        // Regardés par morceaux, puis plus tard : les mêmes, au même endroit.
        let mut parts = strikes(&sky, &up, 600.0, 2000.3);
        parts.extend(strikes(&sky, &up, 2000.3, 4200.0));
        assert_eq!(parts.len(), hour.len());
        sky.clock += 30.0;
        let later = strikes(&sky, &up, 600.0, 4200.0);
        assert_eq!(later.len(), hour.len());
        for (a, b) in hour.iter().zip(&later) {
            assert!(a.at == b.at && a.position.distance(b.position) < 0.01);
        }
    }

    #[test]
    fn thunder_from_one_kilometre_comes_three_seconds_later() {
        let strike = Strike {
            at: 0.0,
            position: DVec2::new(1000.0, 0.0),
            height: 4000.0,
            ground: true,
            power: 1.0,
            system: 1,
            seed: 5,
        };
        let delay = strike.thunder_delay(Vec3::new(0.0, 1.7, 0.0), 20.0);
        assert!((delay - 3.0).abs() < 0.2, "{delay} s");
        assert!(strike.flash(0.0) > 0.9 && strike.flash(0.7) == 0.0 && strike.flash(-0.1) == 0.0);
    }
}

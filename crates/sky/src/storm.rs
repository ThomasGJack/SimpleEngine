//! Éclairs et tonnerre : tirés de l'état du ciel, donc au même instant et au même endroit pour
//! tous les joueurs.

use glam::{DVec2, Vec3};
use se_ecs::LivingSky;

use crate::air::speed_of_sound;
use crate::clouds::{Updrafts, hash, presence};

/// Courant médian (kA) de la première décharge d'un éclair négatif au sol.
pub const MEDIAN_KILOAMPS: f32 = 30.0;
/// Écart médian (s) entre deux décharges, et étalement de son logarithme.
const GAP: (f32, f32) = (0.06, 0.6);
/// Étalement du logarithme du courant (CIGRE : 0,48 à 0,61 selon les relevés).
const CURRENT_SPREAD: f32 = 0.6;
/// Part des éclairs qui ont au moins 1, 2, 3… décharges : un sur cinq n'en a qu'une, la moitié
/// en ont trois ou plus, quelques-uns plus de dix.
const AT_LEAST: [f32; 12] = [
    1.0, 0.8, 0.61, 0.43, 0.30, 0.21, 0.14, 0.10, 0.07, 0.045, 0.03, 0.015,
];
/// Extinction (s) de la lumière d'une décharge, et du courant qui dure parfois après elle.
const FADE: f32 = 0.025;
const GLOW: f32 = 0.09;

/// Une décharge d'un éclair.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stroke {
    /// Temps (s) depuis la première.
    pub after: f32,
    /// Courant (kA).
    pub kiloamps: f32,
    /// Le courant continue après elle : le canal reste allumé.
    pub lasting: bool,
}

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
    /// Force : courant de la première décharge rapporté au courant médian.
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
        for i in first.max(last.saturating_sub(2000))..=last {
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
            // Tirage normal (Box et Muller), puis loi log-normale du courant.
            let normal =
                (-2.0 * of(6).max(1e-7).ln()).sqrt() * (std::f32::consts::TAU * of(8)).cos();
            out.push(Strike {
                at,
                position: place + DVec2::from_angle(std::f64::consts::TAU * f64::from(of(3))) * r,
                height: updrafts.base + (3000.0 + 2500.0 * of(5)),
                ground,
                power: (CURRENT_SPREAD * normal).exp().clamp(0.1, 6.0),
                system: system.id,
                seed: (of(7) * 16_777_216.0) as u32,
            });
        }
    }
    out.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

impl Strike {
    /// Point de l'éclair le plus proche de `ear`, branches comprises : c'est de là que vient
    /// d'abord le tonnerre.
    #[must_use]
    pub fn nearest_point(&self, ear: Vec3) -> Vec3 {
        self.channel()
            .into_iter()
            .min_by(|a, b| a.distance_squared(ear).total_cmp(&b.distance_squared(ear)))
            .unwrap_or(ear)
    }

    /// Temps (s) que met le tonnerre à atteindre `ear` dans un air à `celsius`.
    #[must_use]
    pub fn thunder_delay(&self, ear: Vec3, celsius: f32) -> f32 {
        self.nearest_point(ear).distance(ear) / speed_of_sound(celsius)
    }

    /// Décharges de l'éclair, de la première à la dernière.
    #[must_use]
    pub fn strokes(&self) -> Vec<Stroke> {
        let of = |i: usize, k: u64| hash([u64::from(self.seed), i as u64, k, 41]);
        let normal = |i: usize, k: u64| {
            (-2.0 * of(i, k).max(1e-7).ln()).sqrt() * (std::f32::consts::TAU * of(i, k + 1)).cos()
        };
        let chance = of(0, 0);
        let count = AT_LEAST.iter().filter(|p| **p > chance).count().max(1);
        let first = MEDIAN_KILOAMPS * self.power;
        let mut after = 0.0;
        (0..count)
            .map(|i| {
                if i > 0 {
                    after += GAP.0 * (GAP.1 * normal(i, 1)).exp().clamp(0.1, 8.0);
                }
                Stroke {
                    after,
                    // Les suivantes portent en général deux à trois fois moins.
                    kiloamps: if i == 0 {
                        first
                    } else {
                        0.4 * first * (0.4 * normal(i, 3)).exp()
                    },
                    lasting: of(i, 5) < 0.3,
                }
            })
            .collect()
    }

    /// Durée (s) après laquelle on ne voit plus rien.
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.strokes().last().map_or(0.0, |s| s.after) + 5.0 * GLOW
    }

    /// Lumière (0 à 1) `seconds` après son départ : chaque décharge éclate puis s'éteint en
    /// quelques centièmes de seconde, ce qui fait trembler la lumière.
    #[must_use]
    pub fn flash(&self, seconds: f32) -> f32 {
        if seconds < 0.0 || seconds > LONGEST_FLASH {
            return 0.0;
        }
        let first = (MEDIAN_KILOAMPS * self.power).max(1e-3);
        self.strokes()
            .iter()
            .filter(|s| seconds >= s.after)
            .map(|s| {
                let t = seconds - s.after;
                let bright = (s.kiloamps / first).min(1.5).sqrt();
                let glow = if s.lasting {
                    0.2 * (-t / GLOW).exp()
                } else {
                    0.0
                };
                bright * (0.8 * (-t / FADE).exp() + glow)
            })
            .sum::<f32>()
            .min(1.0)
    }
}

/// Temps (s) après lequel plus aucun éclair ne se voit.
pub const LONGEST_FLASH: f32 = 2.0;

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
        assert!(strike.flash(0.0) > 0.79 && strike.flash(2.1) == 0.0 && strike.flash(-0.1) == 0.0);
    }

    #[test]
    fn strokes_follow_the_measured_medians() {
        let mut sky = LivingSky::default();
        sky.add(WeatherSystem {
            life: 0.0,
            lightning: 60.0,
            velocity: Some([0.0, 0.0]),
            ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, 0.0])
        });
        sky.clock = 7200.0;
        let up = Updrafts::new(&air_of(&sky));
        let all: Vec<Strike> = (3..18)
            .flat_map(|i| strikes(&sky, &up, f64::from(i) * 400.0, f64::from(i + 1) * 400.0))
            .collect();
        assert!(all.len() > 3000, "{}", all.len());
        let median = |mut v: Vec<f32>| {
            v.sort_unstable_by(f32::total_cmp);
            v[v.len() / 2]
        };
        let strokes: Vec<Vec<Stroke>> = all.iter().map(Strike::strokes).collect();
        let count = median(strokes.iter().map(|s| s.len() as f32).collect());
        assert!((3.0..=5.0).contains(&count), "{count} décharges");
        let gaps = (strokes.iter())
            .flat_map(|s| s.windows(2).map(|w| w[1].after - w[0].after))
            .collect();
        let gap = median(gaps);
        assert!((gap / 0.06 - 1.0).abs() < 0.1, "{gap} s");
        // Durée des éclairs à plusieurs décharges : une seule n'a pas de durée à mesurer.
        let several = strokes.iter().filter(|s| s.len() > 1);
        let whole = median(several.map(|s| s[s.len() - 1].after).collect());
        assert!((whole / 0.2 - 1.0).abs() < 0.2, "{whole} s");
        let current = median(strokes.iter().map(|s| s[0].kiloamps).collect());
        assert!((current / 30.0 - 1.0).abs() < 0.1, "{current} kA");
    }
}

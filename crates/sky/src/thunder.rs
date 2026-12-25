//! Tonnerre : chaque morceau de l'éclair chauffe l'air d'un coup et lance une onde de choc. Les
//! morceaux proches s'entendent d'abord, les lointains ensuite : c'est ce qui fait le claquement
//! puis le roulement (Few, 1969). Rien n'est enregistré, tout se calcule depuis la forme de
//! l'éclair, l'oreille et la température.

use glam::Vec3;

use crate::air::speed_of_sound;
use crate::clouds::hash;
use crate::storm::Strike;

/// Échantillons par seconde du son calculé.
pub const THUNDER_RATE: u32 = 16_000;
/// Au-delà (m), l'atmosphère courbe le son vers le haut et on n'entend plus rien.
pub const HEARD_WITHIN: f32 = 20_000.0;
/// Longueur d'un morceau d'éclair (m).
const PIECE: f32 = 25.0;
/// Durée du roulement gardée (s).
const LONGEST: f32 = 18.0;

/// Son d'un éclair, tel qu'entendu en un lieu.
#[derive(Debug, Clone, PartialEq)]
pub struct Thunder {
    /// Temps (s) entre l'éclair et le premier son.
    pub delay: f32,
    /// Son mono à [`THUNDER_RATE`], entre -1 et 1 ; commence avec le premier bruit.
    pub samples: Vec<f32>,
}

impl Strike {
    /// Points du canal : la descente vers le sol, puis des branches couchées dans le nuage.
    pub(crate) fn channel(&self) -> Vec<Vec3> {
        let roll = |i: usize, k: u64| hash([u64::from(self.seed), i as u64, k, 23]) - 0.5;
        let foot = Vec3::new(self.position.x as f32, 0.0, self.position.y as f32);
        let mut out = Vec::new();
        if self.ground {
            let mut lean = Vec3::ZERO;
            for i in 0..(self.height / PIECE) as usize {
                // Il zigzague autour de la verticale sans s'en éloigner.
                lean = lean * 0.8 + Vec3::new(roll(i, 1), 0.0, roll(i, 2)) * 30.0;
                out.push(foot + lean + Vec3::Y * (i as f32 * PIECE));
            }
        }
        let start = foot + Vec3::Y * self.height;
        for branch in 0..3 {
            let turn = std::f32::consts::TAU * (hash([u64::from(self.seed), branch, 3, 29]));
            let mut way = Vec3::new(turn.cos(), 0.0, turn.sin());
            let mut at = start;
            let pieces = 40 + (80.0 * hash([u64::from(self.seed), branch, 4, 29])) as usize;
            for i in 0..pieces {
                let k = 10 + 10 * branch;
                way = (way + Vec3::new(roll(i, k), 0.4 * roll(i, k + 1), roll(i, k + 2)) * 0.8)
                    .normalize_or_zero();
                at += way * PIECE;
                out.push(at);
            }
        }
        out
    }

    /// Tonnerre entendu en `ear` dans un air à `celsius` ; `None` s'il est trop loin.
    #[must_use]
    pub fn thunder(&self, ear: Vec3, celsius: f32) -> Option<Thunder> {
        let sound = speed_of_sound(celsius);
        let rate = THUNDER_RATE as f32;
        let channel = self.channel();
        let near = channel
            .iter()
            .map(|p| p.distance(ear))
            .fold(f32::INFINITY, f32::min)
            .max(1.0);
        if near > HEARD_WITHIN {
            return None;
        }
        let far = channel.iter().map(|p| p.distance(ear)).fold(0.0, f32::max);
        let span = ((far - near) / sound).min(LONGEST) + 0.2;
        let mut samples = vec![0.0f32; (span * rate) as usize];
        for (i, pair) in channel.windows(2).enumerate() {
            let along = pair[1] - pair[0];
            let toward = ear - pair[0];
            let d = toward.length().max(10.0);
            // Un morceau vu de côté pousse l'air vers l'oreille, vu dans l'axe presque pas.
            let side = along
                .normalize_or_zero()
                .cross(toward / d)
                .length()
                .max(0.15);
            // Onde en N : 5 ms près de l'éclair ; elle s'allonge en route et faiblit d'autant,
            // à énergie égale : au loin, il ne reste que le grave.
            let stretch = (1.0 + d / 800.0).powf(0.75);
            let length = 0.005 * stretch;
            let force = 0.8 / stretch.sqrt()
                * self.power.sqrt()
                * side
                * (600.0 / d).min(6.0)
                * (0.5 + hash([u64::from(self.seed), i as u64, 5, 31]));
            let first = ((d - near) / sound * rate) as usize;
            let count = (length * rate).max(2.0) as usize;
            for k in 0..count {
                if let Some(s) = samples.get_mut(first + k) {
                    *s += force * (1.0 - 2.0 * k as f32 / count as f32);
                }
            }
        }
        // Les décharges suivantes reprennent le même canal : le même son, plus faible, plus tard.
        let strokes = self.strokes();
        let first = strokes.first().map_or(1.0, |s| s.kiloamps.max(1e-3));
        let last = strokes.last().map_or(0.0, |s| s.after);
        let one = samples.clone();
        samples.resize(one.len() + (last * rate) as usize, 0.0);
        for stroke in strokes.iter().skip(1) {
            let force = (stroke.kiloamps / first).min(1.5).sqrt();
            let from = (stroke.after * rate) as usize;
            for (s, o) in samples.iter_mut().skip(from).zip(&one) {
                *s += force * o;
            }
        }
        // Une oreille, comme un haut-parleur, sature en douceur.
        for s in &mut samples {
            *s = s.tanh();
        }
        Some(Thunder {
            delay: near / sound,
            samples,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec2;

    fn strike(x: f64) -> Strike {
        Strike {
            at: 0.0,
            position: DVec2::new(x, 0.0),
            height: 5000.0,
            ground: true,
            power: 1.0,
            system: 1,
            seed: 77,
        }
    }

    fn loudness(s: &[f32]) -> f32 {
        (s.iter().map(|v| v * v).sum::<f32>() / s.len().max(1) as f32).sqrt()
    }

    #[test]
    fn near_thunder_cracks_and_far_thunder_rumbles() {
        let ear = Vec3::new(0.0, 1.7, 0.0);
        let near = strike(1000.0).thunder(ear, 20.0).unwrap();
        // À 1 km : 3 s de retard, à 0,2 s près (critère de la phase).
        assert!((near.delay - 3.0).abs() < 0.2, "{} s", near.delay);
        // Le son commence bien au début, et dure des secondes.
        assert!(near.samples[0].abs() > 0.01);
        assert!(near.samples.len() > 5 * THUNDER_RATE as usize);
        let far = strike(8000.0).thunder(ear, 20.0).unwrap();
        let second = THUNDER_RATE as usize;
        assert!(loudness(&near.samples[..second]) > 3.0 * loudness(&far.samples[..second]));
        assert!(
            near.samples
                .iter()
                .chain(&far.samples)
                .all(|s| s.abs() <= 1.0)
        );
        assert!(strike(30_000.0).thunder(ear, 20.0).is_none());
    }
}

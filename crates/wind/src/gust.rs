//! Rafales : somme d'ondes de turbulence figées, emportées par le vent moyen (Taylor, 1938).
//!
//! Chaque onde a une vitesse perpendiculaire à sa direction, donc l'air n'est ni créé ni
//! détruit. Les amplitudes suivent la loi de Kolmogorov (énergie en puissance 2/3 de la
//! longueur d'onde) sous l'échelle des grandes rafales. Le calcul n'utilise que des additions
//! et des multiplications : même résultat sur toutes les machines.

use std::sync::OnceLock;

use glam::Vec3;
use se_ecs::Environment;

/// Nombre d'ondes.
pub(crate) const WAVES: usize = 16;
/// Longueur d'onde qui porte le plus d'énergie (m), dans les 100 premiers mètres.
const PEAK: f32 = 150.0;
/// Plus petite rafale représentée (m).
const SMALLEST: f32 = 6.0;
/// Part de la turbulence en travers et à la verticale (Eurocode 1, ESDU 85020).
const ACROSS: f32 = 0.75;
const UPWARD: f32 = 0.5;

struct Spectrum {
    /// Vecteurs d'onde en tours par mètre.
    wave: [Vec3; WAVES],
    /// Direction × amplitude ; variance 1 dans chaque direction, en gros.
    push: [Vec3; WAVES],
    phase: [f32; WAVES],
}

fn random(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    x = x.wrapping_mul(0xc2b2_ae35);
    x ^= x >> 16;
    (x >> 8) as f32 / 16_777_216.0
}

/// Cosinus de `turns` tours, à 0,1 % près.
#[inline]
pub(crate) fn cos_turns(turns: f32) -> f32 {
    // Partie fractionnaire centrée, sans appel de bibliothèque (vectorisable).
    let t = turns + 0.25;
    let t = t - (t + if t >= 0.0 { 0.5 } else { -0.5 }) as i32 as f32;
    let y = 8.0 * t - 16.0 * t * t.abs();
    0.225 * (y * y.abs() - y) + y
}

fn spectrum() -> &'static Spectrum {
    static SPECTRUM: OnceLock<Spectrum> = OnceLock::new();
    SPECTRUM.get_or_init(|| {
        let mut wave = [Vec3::ZERO; WAVES];
        let mut push = [Vec3::ZERO; WAVES];
        let mut phase = [0.0; WAVES];
        let mut energy = 0.0;
        for i in 0..WAVES {
            let n = i as u32 * 7;
            // Longueurs d'onde réparties régulièrement en logarithme.
            let mut length = Environment::GUST_PERIOD / 3.0;
            let ratio = length / SMALLEST;
            length /= ratio.powf(i as f32 / (WAVES - 1) as f32);
            let turn = random(n);
            let up = (random(n + 1) - 0.5) * 0.8;
            let flat = (1.0 - up * up).sqrt();
            // Nombre entier de tours par période : les rafales bouclent sans couture.
            let whole =
                |x: f32| (x * Environment::GUST_PERIOD / length).round() / Environment::GUST_PERIOD;
            let k = Vec3::new(
                whole(cos_turns(turn) * flat),
                up / length,
                whole(cos_turns(turn - 0.25) * flat),
            );
            let free = Vec3::new(random(n + 2), random(n + 3), random(n + 4)) - 0.5;
            let side = free.reject_from(k).normalize_or(Vec3::X);
            let amplitude = (length / PEAK).min(1.0).powf(1.0 / 3.0);
            energy += amplitude * amplitude / 2.0;
            wave[i] = k;
            push[i] = side * amplitude;
            phase[i] = random(n + 5);
        }
        // Une direction reçoit en moyenne le tiers de l'énergie.
        let scale = (3.0 / energy).sqrt();
        for p in &mut push {
            *p *= scale;
        }
        Spectrum { wave, push, phase }
    })
}

/// Rafales d'un instant.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Gusts {
    push: [Vec3; WAVES],
    phase: [f32; WAVES],
    calm: bool,
}

impl Gusts {
    /// Rafales d'écart type `sigma` (m/s) dans le sens du vent `along` (unitaire), après un
    /// chemin `drift`.
    pub(crate) fn new(sigma: f32, along: Vec3, drift: [f32; 2]) -> Self {
        let s = spectrum();
        let across = Vec3::new(-along.z, 0.0, along.x);
        let mut push = [Vec3::ZERO; WAVES];
        let mut phase = [0.0; WAVES];
        for i in 0..WAVES {
            let p = s.push[i] * sigma;
            push[i] =
                along * p.dot(along) + across * (p.dot(across) * ACROSS) + Vec3::Y * (p.y * UPWARD);
            let moved = s.wave[i].x * drift[0] + s.wave[i].z * drift[1];
            phase[i] = (s.phase[i] - moved).fract();
        }
        Self {
            push,
            phase,
            calm: sigma <= 0.0,
        }
    }

    /// Écart au vent moyen en `p` (m/s).
    pub(crate) fn at(&self, p: Vec3) -> Vec3 {
        if self.calm {
            return Vec3::ZERO;
        }
        let waves = &spectrum().wave;
        let mut c = [0.0f32; WAVES];
        for i in 0..WAVES {
            c[i] = cos_turns(waves[i].dot(p) + self.phase[i]);
        }
        let mut sum = Vec3::ZERO;
        for i in 0..WAVES {
            sum += self.push[i] * c[i];
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fast_cosine_is_close() {
        for i in -4000..4000 {
            let t = i as f32 * 0.0137;
            let exact = (f64::from(t) * std::f64::consts::TAU).cos() as f32;
            assert!((cos_turns(t) - exact).abs() < 2e-3, "{t}");
        }
    }

    #[test]
    fn gusts_have_the_asked_strength_and_travel_with_the_wind() {
        let gusts = Gusts::new(2.0, Vec3::X, [0.0; 2]);
        let (mut mean, mut square, mut n) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        for i in 0..60 {
            for j in 0..60 {
                let g = gusts.at(Vec3::new(
                    i as f32 * 17.0,
                    10.0 + (i * j % 90) as f32,
                    j as f32 * 17.0,
                ));
                mean += g;
                square += g * g;
                n += 1.0;
            }
        }
        let sigma = (square / n).to_array().map(f32::sqrt);
        assert!((mean / n).length() < 0.4, "{}", mean / n);
        assert!((1.4..2.6).contains(&sigma[0]), "{sigma:?}");
        assert!(sigma[1] < sigma[0] && sigma[2] < sigma[0], "{sigma:?}");
        // 30 m plus loin, la même rafale après 30 m de vent.
        let later = Gusts::new(2.0, Vec3::X, [30.0, 0.0]);
        let p = Vec3::new(12.0, 3.0, -8.0);
        assert!(gusts.at(p).distance(later.at(p + Vec3::X * 30.0)) < 1e-2);
        // Une période plus loin, le motif recommence.
        let lap = p + Vec3::X * Environment::GUST_PERIOD;
        assert!(gusts.at(p).distance(gusts.at(lap)) < 2e-2);
    }
}

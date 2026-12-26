//! Bruit procédural maison, déterministe par graine : bruit de gradient 2D, fbm, « ridged »,
//! distorsion de domaine (domain warp).
//!
//! Aucune dépendance : un hachage entier donne le gradient de chaque nœud de la grille, la
//! même graine donne donc toujours le même terrain sur une même plateforme.

use glam::Vec2;

/// Hachage entier rapide (avalanche) de deux coordonnées et d'une graine.
#[must_use]
pub fn hash2(x: i32, y: i32, seed: u32) -> u32 {
    let mut h = seed
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add((x as u32).wrapping_mul(0x85EB_CA6B))
        .wrapping_add((y as u32).wrapping_mul(0xC2B2_AE35));
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    h
}

/// Nombre pseudo-aléatoire dans [0, 1) tiré d'un hachage.
#[must_use]
pub fn hash_unit(x: i32, y: i32, seed: u32) -> f32 {
    (hash2(x, y, seed) >> 8) as f32 / (1u32 << 24) as f32
}

fn gradient(ix: i32, iy: i32, seed: u32) -> Vec2 {
    // 16 directions régulières : pas de biais d'axe.
    let a = (hash2(ix, iy, seed) & 15) as f32 * (std::f32::consts::TAU / 16.0);
    Vec2::new(crate::exact::cos(a), crate::exact::sin(a))
}

fn fade(t: f32) -> f32 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

/// Bruit de gradient (type Perlin) en `p`, valeur dans environ [-1, 1].
#[must_use]
pub fn gradient_noise(p: Vec2, seed: u32) -> f32 {
    let i = p.floor();
    let f = p - i;
    let (ix, iy) = (i.x as i32, i.y as i32);
    let dot = |dx: i32, dy: i32| {
        gradient(ix + dx, iy + dy, seed).dot(f - Vec2::new(dx as f32, dy as f32))
    };
    let (u, v) = (fade(f.x), fade(f.y));
    let a = dot(0, 0) + u * (dot(1, 0) - dot(0, 0));
    let b = dot(0, 1) + u * (dot(1, 1) - dot(0, 1));
    (a + v * (b - a)) * std::f32::consts::SQRT_2
}

/// Paramètres d'un bruit fractal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fbm {
    /// Graine.
    pub seed: u32,
    /// Nombre d'octaves (1 à 12).
    pub octaves: u32,
    /// Fréquence de base, en cycles par mètre (ex. 1/500).
    pub frequency: f32,
    /// Multiplicateur de fréquence entre octaves (≈ 2).
    pub lacunarity: f32,
    /// Multiplicateur d'amplitude entre octaves (≈ 0,5).
    pub gain: f32,
}

impl Fbm {
    /// Bruit fractal classique, valeur dans environ [-1, 1].
    #[must_use]
    pub fn sample(&self, p: Vec2) -> f32 {
        let mut sum = 0.0;
        let mut amp = 1.0;
        let mut norm = 0.0;
        let mut freq = self.frequency;
        for o in 0..self.octaves.clamp(1, 12) {
            sum += amp * gradient_noise(p * freq, self.seed.wrapping_add(o * 7919));
            norm += amp;
            amp *= self.gain;
            freq *= self.lacunarity;
        }
        sum / norm
    }

    /// Bruit « ridged » (crêtes vives des montagnes), valeur dans [0, 1].
    #[must_use]
    pub fn ridged(&self, p: Vec2) -> f32 {
        let mut sum = 0.0;
        let mut amp = 1.0;
        let mut norm = 0.0;
        let mut freq = self.frequency;
        let mut weight = 1.0;
        for o in 0..self.octaves.clamp(1, 12) {
            let n = 1.0 - gradient_noise(p * freq, self.seed.wrapping_add(o * 104_729)).abs();
            let n = n * n * weight;
            weight = n.clamp(0.0, 1.0);
            sum += amp * n;
            norm += amp;
            amp *= self.gain;
            freq *= self.lacunarity;
        }
        (sum / norm).clamp(0.0, 1.0)
    }

    /// Distorsion de domaine : `p` déplacé par deux bruits de `strength` mètres au plus.
    #[must_use]
    pub fn warp(&self, p: Vec2, strength: f32) -> Vec2 {
        let a = Self {
            seed: self.seed ^ 0xA5A5_5A5A,
            ..*self
        };
        let b = Self {
            seed: self.seed ^ 0x5A5A_A5A5,
            ..*self
        };
        p + Vec2::new(a.sample(p), b.sample(p + Vec2::splat(17.3))) * strength
    }
}

/// Petit générateur pseudo-aléatoire déterministe (xorshift), pour l'érosion.
#[derive(Debug, Clone)]
pub struct Rng(u64);

impl Rng {
    /// Générateur initialisé par `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Entier suivant.
    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// Réel suivant dans [0, 1).
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_deterministic_and_bounded() {
        let f = Fbm {
            seed: 7,
            octaves: 5,
            frequency: 0.01,
            lacunarity: 2.0,
            gain: 0.5,
        };
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        for i in 0..2000 {
            let p = Vec2::new(i as f32 * 3.7, i as f32 * -1.3);
            let v = f.sample(p);
            assert_eq!(v, f.sample(p));
            min = min.min(v);
            max = max.max(v);
            let r = f.ridged(p);
            assert!((0.0..=1.0).contains(&r));
        }
        assert!(min > -1.2 && max < 1.2 && max - min > 0.5, "{min} {max}");
        let g = Fbm { seed: 8, ..f };
        assert_ne!(
            f.sample(Vec2::new(12.5, 3.25)),
            g.sample(Vec2::new(12.5, 3.25))
        );
    }

    #[test]
    fn rng_is_deterministic() {
        let mut a = Rng::new(3);
        let mut b = Rng::new(3);
        for _ in 0..100 {
            let x = a.next_f32();
            assert_eq!(x, b.next_f32());
            assert!((0.0..1.0).contains(&x));
        }
    }
}

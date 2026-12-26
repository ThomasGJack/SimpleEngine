//! Érosion simple : thermique (éboulement des pentes trop raides) et hydraulique légère
//! (gouttes qui ravinent et déposent), déterministes par graine.

use glam::Vec2;
use serde::{Deserialize, Serialize};

use crate::Heightmap;
use crate::noise::Rng;

/// Réglages d'érosion d'une recette.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ErosionSettings {
    /// Passes d'érosion thermique (0 = aucune).
    pub thermal_iterations: u32,
    /// Angle de talus (degrés) au-delà duquel la matière glisse.
    pub talus_angle: f32,
    /// Gouttes de pluie par km² (0 = pas d'érosion hydraulique).
    pub droplets_per_km2: u32,
}

impl Default for ErosionSettings {
    fn default() -> Self {
        Self {
            thermal_iterations: 8,
            talus_angle: 42.0,
            droplets_per_km2: 12_000,
        }
    }
}

/// Érosion thermique : là où la pente dépasse `talus_angle`, une partie de l'excès descend
/// vers les voisins plus bas. Double tampon : le résultat ne dépend pas de l'ordre.
pub fn thermal(map: &mut Heightmap, iterations: u32, talus_angle: f32) {
    let (cols, rows) = (map.cols(), map.rows());
    let talus = crate::exact::tan(talus_angle.to_radians()) * map.spacing();
    let mut delta = vec![0.0f32; cols * rows];
    for _ in 0..iterations {
        delta.fill(0.0);
        {
            let data = map.data();
            for j in 0..rows {
                for i in 0..cols {
                    let idx = j * cols + i;
                    let h = data[idx];
                    let mut excess_total = 0.0;
                    let mut moves = [(0usize, 0.0f32); 4];
                    let mut count = 0;
                    for (di, dj) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                        let (ni, nj) = (i as isize + di, j as isize + dj);
                        if ni < 0 || nj < 0 || ni >= cols as isize || nj >= rows as isize {
                            continue;
                        }
                        let n = nj as usize * cols + ni as usize;
                        let diff = h - data[n];
                        if diff > talus {
                            moves[count] = (n, diff - talus);
                            excess_total += diff - talus;
                            count += 1;
                        }
                    }
                    if count == 0 {
                        continue;
                    }
                    let moved = excess_total * 0.25;
                    delta[idx] -= moved;
                    for &(n, e) in &moves[..count] {
                        delta[n] += moved * e / excess_total;
                    }
                }
            }
        }
        for (h, d) in map.data_mut().iter_mut().zip(&delta) {
            *h += d;
        }
    }
}

/// Érosion hydraulique légère : `droplets` gouttes suivent la pente, arrachent de la matière
/// quand elles accélèrent et la déposent quand elles ralentissent.
pub fn hydraulic(map: &mut Heightmap, droplets: u32, seed: u64) {
    let (cols, rows) = (map.cols(), map.rows());
    if cols < 4 || rows < 4 {
        return;
    }
    let mut rng = Rng::new(seed);
    let spacing = map.spacing();
    let inertia = 0.3;
    let capacity_k = 6.0;
    let erode_k = 0.25;
    let deposit_k = 0.2;
    let evaporate = 0.02;
    let gravity = 9.0;
    let max_steps = 48;
    // Hauteur et gradient en coordonnées de grille.
    let sample = |data: &[f32], g: Vec2| -> (f32, Vec2) {
        let (i, j) = (g.x.floor() as usize, g.y.floor() as usize);
        let (fx, fz) = (g.x - i as f32, g.y - j as f32);
        let idx = j * cols + i;
        let (a, b, c, d) = (
            data[idx],
            data[idx + 1],
            data[idx + cols],
            data[idx + cols + 1],
        );
        let h =
            a * (1.0 - fx) * (1.0 - fz) + b * fx * (1.0 - fz) + c * (1.0 - fx) * fz + d * fx * fz;
        let gx = (b - a) * (1.0 - fz) + (d - c) * fz;
        let gz = (c - a) * (1.0 - fx) + (d - b) * fx;
        (h, Vec2::new(gx, gz))
    };
    for _ in 0..droplets {
        let mut pos = Vec2::new(
            rng.next_f32() * (cols - 2) as f32,
            rng.next_f32() * (rows - 2) as f32,
        );
        let mut dir = Vec2::ZERO;
        let mut speed = 1.0f32;
        let mut water = 1.0f32;
        let mut sediment = 0.0f32;
        for _ in 0..max_steps {
            let (h, grad) = sample(map.data(), pos);
            dir = dir * inertia - grad * (1.0 - inertia);
            if dir.length_squared() < 1e-10 {
                break;
            }
            dir = dir.normalize();
            let next = pos + dir;
            if next.x < 0.0
                || next.y < 0.0
                || next.x >= (cols - 1) as f32 - 0.001
                || next.y >= (rows - 1) as f32 - 0.001
            {
                break;
            }
            let (nh, _) = sample(map.data(), next);
            let dh = nh - h;
            let capacity = (-dh / spacing).max(0.01) * speed * water * capacity_k;
            let (i, j) = (pos.x.floor() as usize, pos.y.floor() as usize);
            let (fx, fz) = (pos.x - i as f32, pos.y - j as f32);
            let idx = j * cols + i;
            let weights = [
                (idx, (1.0 - fx) * (1.0 - fz)),
                (idx + 1, fx * (1.0 - fz)),
                (idx + cols, (1.0 - fx) * fz),
                (idx + cols + 1, fx * fz),
            ];
            let data = map.data_mut();
            if sediment > capacity || dh > 0.0 {
                // Dépôt (en montée : on comble le creux sans dépasser).
                let amount = if dh > 0.0 {
                    dh.min(sediment)
                } else {
                    (sediment - capacity) * deposit_k
                };
                sediment -= amount;
                for (k, w) in weights {
                    data[k] += amount * w;
                }
            } else {
                let amount = ((capacity - sediment) * erode_k)
                    .min(-dh)
                    .min(spacing * 0.5);
                sediment += amount;
                for (k, w) in weights {
                    data[k] -= amount * w;
                }
            }
            speed = (speed * speed + dh.abs() * gravity / spacing)
                .sqrt()
                .min(20.0);
            water *= 1.0 - evaporate;
            pos = next;
        }
    }
}

/// Applique les réglages d'érosion à toute la carte.
pub fn erode(map: &mut Heightmap, settings: &ErosionSettings, seed: u64) {
    if settings.droplets_per_km2 > 0 {
        let size = map.size();
        let km2 = (size.x * size.y / 1.0e6).max(0.0);
        let droplets = (km2 * settings.droplets_per_km2 as f32) as u32;
        hydraulic(map, droplets.min(2_000_000), seed);
    }
    thermal(map, settings.thermal_iterations, settings.talus_angle);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thermal_softens_cliffs_and_keeps_mass() {
        let mut m = Heightmap::flat(Vec2::splat(40.0), 1.0, Vec2::ZERO, 0.0).unwrap();
        m.set(20, 20, 50.0);
        let before: f32 = m.data().iter().sum();
        thermal(&mut m, 30, 40.0);
        let after: f32 = m.data().iter().sum();
        assert!((before - after).abs() < 1e-2, "{before} {after}");
        assert!(m.get(20, 20) < 30.0);
    }

    #[test]
    fn hydraulic_is_deterministic() {
        let mut a = Heightmap::flat(Vec2::splat(100.0), 1.0, Vec2::ZERO, 0.0).unwrap();
        for j in 0..a.rows() {
            for i in 0..a.cols() {
                a.set(i, j, (i as f32 * 0.4).sin() * 3.0 + j as f32 * 0.5);
            }
        }
        let mut b = a.clone();
        let orig = a.clone();
        hydraulic(&mut a, 3000, 9);
        hydraulic(&mut b, 3000, 9);
        assert_eq!(a, b);
        assert_ne!(a, orig);
    }
}

//! Ce que le temps fait à un relief de roche : les bancs durs se dressent, les tendres reculent,
//! aucune face ne dépasse la pente que sa roche tient, et ce qui tombe s'entasse au pied.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use glam::{Vec2, Vec3};

use super::Subsoil;
use crate::Heightmap;
use crate::river::drain::around;

/// Ce qui est tombé et ce qui s'est entassé.
#[derive(Debug, Clone, Default)]
pub struct Fallen {
    /// Épaisseur d'éboulis (m) par échantillon.
    pub scree: Vec<f32>,
    /// Roche arrachée (m³).
    pub dug: f64,
    /// Restée en éboulis (m³).
    pub laid: f64,
}

fn smooth(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Raideur d'un banc rapportée à celle du versant : les tendres font les replats.
fn stiffness(subsoil: &Subsoil) -> Vec<f32> {
    subsoil
        .beds
        .iter()
        .map(|b| b.rock.stand().clamp(0.5, 4.0))
        .collect()
}

/// Taille les versants en gradins : à l'intérieur de la pile, un banc dur occupe peu de chemin et
/// beaucoup de hauteur, un tendre l'inverse. Les limites de la pile ne bougent pas : la vallée
/// garde sa forme. `strength` va de 0 à 1.
pub fn terrace(map: &mut Heightmap, subsoil: &Subsoil, strength: f32) {
    if subsoil.beds.len() < 2 || strength <= 0.0 {
        return;
    }
    let stiff = stiffness(subsoil);
    // Chemin (en part du total) où commence chaque banc.
    let walk: Vec<f32> = subsoil
        .beds
        .iter()
        .zip(&stiff)
        .map(|(b, s)| b.thickness / s)
        .collect();
    let total: f32 = walk.iter().sum();
    let pile = subsoil.height();
    let climb = |up: f32| {
        let turns = (up / pile).floor();
        let mut left = (up / pile - turns) * total;
        let mut done = 0.0;
        for (bed, w) in subsoil.beds.iter().zip(&walk) {
            if left < *w {
                return turns * pile + done + bed.thickness * left / w;
            }
            left -= w;
            done += bed.thickness;
        }
        (turns + 1.0) * pile
    };
    let old = map.clone();
    for j in 0..map.rows() {
        for i in 0..map.cols() {
            let p = old.sample_pos(i, j);
            let share = strength * smooth(9.0, 24.0, old.slope_at(p.x, p.y));
            if share <= 0.0 {
                continue;
            }
            let h = old.get(i as isize, j as isize);
            let rise = subsoil.rise(p);
            let new = climb(h - rise) + rise;
            map.set(i, j, h + (new - h) * share);
        }
    }
}

/// Hauteur atteinte en montant de `far` mètres depuis `from`, chaque banc à la pente qu'il tient.
fn ascend(subsoil: &Subsoil, rise: f32, from: f32, far: f32) -> f32 {
    let mut h = from;
    let mut left = far;
    for _ in 0..16 {
        let (k, inside) = subsoil.bed_at(h - rise);
        let bed = &subsoil.beds[k];
        let stand = bed.rock.stand();
        let room = (bed.thickness * (1.0 - inside)).max(1e-3);
        if room >= left * stand {
            return h + left * stand;
        }
        h += room;
        left -= room / stand;
    }
    h + left
}

/// Clé de tri d'une hauteur.
fn rank(h: f32) -> i32 {
    let bits = h.to_bits() as i32;
    bits ^ (((bits >> 31) as u32) >> 1) as i32
}

/// Abat tout ce que la roche ne tient pas. Renvoie la roche tombée
/// de chaque échantillon (m).
pub fn collapse(map: &mut Heightmap, subsoil: &Subsoil) -> Vec<f32> {
    let (cols, rows, cell) = (map.cols(), map.rows(), map.spacing());
    let rises: Vec<f32> = (0..cols * rows)
        .map(|at| subsoil.rise(map.sample_pos(at % cols, at / cols)))
        .collect();
    let old = map.data().to_vec();
    let z = map.data_mut();
    // Du plus bas au plus haut : chaque point ne monte pas plus vite que sa roche depuis ses
    // voisins. Un seul passage suffit (plus court chemin).
    let mut wait: BinaryHeap<Reverse<(i32, u32)>> = BinaryHeap::new();
    for at in 0..z.len() {
        // Seuls les points qui bornent un voisin comptent.
        let bounds = around(at, cols, rows)
            .any(|(n, far)| z[n] > z[at] && z[n] > ascend(subsoil, rises[n], z[at], far * cell));
        if bounds {
            wait.push(Reverse((rank(z[at]), at as u32)));
        }
    }
    while let Some(Reverse((key, at))) = wait.pop() {
        let at = at as usize;
        if rank(z[at]) != key {
            continue;
        }
        for (n, far) in around(at, cols, rows) {
            if z[n] <= z[at] {
                continue;
            }
            let most = ascend(subsoil, rises[n], z[at], far * cell);
            if most < z[n] - 1e-3 {
                z[n] = most;
                wait.push(Reverse((rank(most), n as u32)));
            }
        }
    }
    old.iter().zip(map.data()).map(|(a, b)| a - b).collect()
}

/// Fournées d'éboulis : assez pour que le tas monte peu à peu, comme un vrai.
const ROUNDS: usize = 16;
/// Morceaux rangés en même temps.
const SORTED: usize = 16;

/// Entasse au pied des faces la roche tombée (`fallen`, en m), à la pente de repos de ses blocs.
/// `part` : ce qui n'a pas encore été emporté par l'eau et le temps. `floor` : au-dessous, la mer
/// a tout pris.
#[must_use]
pub fn pile(
    map: &mut Heightmap,
    subsoil: &Subsoil,
    fallen: &[f32],
    part: f32,
    floor: f32,
) -> Fallen {
    let (cols, rows, cell) = (map.cols(), map.rows(), map.spacing());
    let count = cols * rows;
    let area = f64::from(cell) * f64::from(cell);
    let mut out = Fallen {
        scree: vec![0.0; count],
        dug: fallen.iter().map(|h| f64::from(*h)).sum::<f64>() * area,
        laid: 0.0,
    };
    // Entre les blocs, un tiers de vide.
    let each: Vec<f32> = (fallen.iter())
        .map(|h| h * part * 1.33 / ROUNDS as f32)
        .collect();
    let rest: Vec<f32> = (0..count)
        .map(|at| {
            let p = map.sample_pos(at % cols, at / cols);
            subsoil.rock_at(Vec3::new(p.x, map.data()[at], p.y)).scree()
        })
        .collect();
    let mut order: Vec<u64> = vec![0; count];
    let mut load = vec![0.0f32; count];
    for _ in 0..ROUNDS {
        for (load, more) in load.iter_mut().zip(&each) {
            *load += more;
        }
        let z = map.data_mut();
        // Du plus haut au plus bas ; à égalité, le rang départage.
        let heights = &*z;
        let run = count.div_ceil(SORTED).max(1);
        let mut runs: Vec<&mut [u64]> = order.chunks_mut(run).collect();
        se_core::par_for_each_mut(&mut runs, 1, |k, run_of| {
            for (n, key) in run_of.iter_mut().enumerate() {
                let at = k * run + n;
                *key = u64::from(!(rank(heights[at]) as u32 ^ 1 << 31)) << 32 | at as u64;
            }
            run_of.sort_unstable();
        });
        // Le tri de Rust reconnaît les morceaux déjà rangés : il ne fait plus que les réunir.
        order.sort();
        for key in &order {
            let at = *key as u32 as usize;
            let here = load[at];
            if here <= 1e-5 {
                continue;
            }
            load[at] = 0.0;
            let (mut to, mut steep, mut far) = (at, 0.0f32, cell);
            for (n, stride) in around(at, cols, rows) {
                let s = (z[at] - z[n]) / (stride * cell);
                if s > steep {
                    (to, steep, far) = (n, s, stride * cell);
                }
            }
            // Ce qui tient ici avant que le tas ne soit trop raide.
            let room = ((rest[at] - steep) * far).clamp(0.0, here);
            z[at] += room;
            out.scree[at] += room;
            out.laid += f64::from(room) * area;
            if to != at && z[to] > floor {
                load[to] += here - room;
            }
        }
    }
    out
}

/// Émousse les crêtes : le granite s'écaille en surface et s'arrondit. `reach` en échantillons.
pub fn round_off(map: &mut Heightmap, passes: usize, weight: impl Fn(Vec2) -> f32) {
    let (cols, rows) = (map.cols(), map.rows());
    let weights: Vec<f32> = (0..cols * rows)
        .map(|at| weight(map.sample_pos(at % cols, at / cols)).clamp(0.0, 1.0))
        .collect();
    for _ in 0..passes {
        let old = map.data().to_vec();
        let z = map.data_mut();
        for j in 1..rows - 1 {
            for i in 1..cols - 1 {
                let at = j * cols + i;
                let mean = (old[at - 1] + old[at + 1] + old[at - cols] + old[at + cols]) * 0.25;
                // Les bosses s'usent, les creux restent.
                z[at] += (mean - old[at]).min(0.0) * 0.8 * weights[at];
            }
        }
    }
}

/// Étale les falaises plus raides que la grille ne sait en dessiner : en biais, une marche nette
/// d'un point à l'autre fait un escalier, que la lumière montre en cannelures. Trois cases de
/// large suffisent, et une paroi de 100 m garde plus de 80°.
pub fn ease_steps(map: &mut Heightmap) {
    let (cols, rows, cell) = (map.cols(), map.rows(), map.spacing());
    let old = map.data().to_vec();
    // Montée d'un point à ses voisins, puis la plus forte autour : tout le pas s'étale ensemble.
    let climb: Vec<f32> = (0..cols * rows)
        .map(|at| {
            let (i, j) = (at % cols, at / cols);
            let right = if i + 1 < cols { old[at + 1] } else { old[at] };
            let below = if j + 1 < rows {
                old[at + cols]
            } else {
                old[at]
            };
            (right - old[at]).abs().max((below - old[at]).abs()) / cell
        })
        .collect();
    let blurred = {
        let tap = [1.0, 4.0, 6.0, 4.0, 1.0];
        let pass = |from: &[f32], along: bool| -> Vec<f32> {
            (0..cols * rows)
                .map(|at| {
                    let (i, j) = (at % cols, at / cols);
                    let mut sum = 0.0;
                    for (k, part) in tap.iter().enumerate() {
                        let (a, b) = if along {
                            ((i + k).saturating_sub(2).min(cols - 1), j)
                        } else {
                            (i, (j + k).saturating_sub(2).min(rows - 1))
                        };
                        sum += part * from[b * cols + a];
                    }
                    sum / 16.0
                })
                .collect()
        };
        pass(&pass(&old, true), false)
    };
    let z = map.data_mut();
    for j in 0..rows {
        for i in 0..cols {
            let (left, top) = (i.saturating_sub(1), j.saturating_sub(1));
            let mut steep = 0.0f32;
            for b in top..(j + 2).min(rows) {
                for a in left..(i + 2).min(cols) {
                    steep = steep.max(climb[b * cols + a]);
                }
            }
            let at = j * cols + i;
            z[at] += (blurred[at] - old[at]) * smooth(2.0, 4.0, steep);
        }
    }
}

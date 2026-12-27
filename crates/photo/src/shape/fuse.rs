//! Réunit l'enveloppe et les profondeurs en une seule forme pleine.

use glam::Vec3;
use rayon::prelude::*;

use super::grid::Grid;
use super::stereo::Depths;
use super::view::View;
use super::{cavity, hull, stereo};
use crate::PhotoError;
use crate::geom::{Bvh, Surface, depth_map};

/// Largeur de la bande où une profondeur compte, en pas de grille.
const BAND: f32 = 4.0;

/// Passes : photos réduites de combien (puissance de 2), (tours, tirages au départ), profondeur
/// fouillée (part de l'objet). La troisième, très réduite, voit assez large pour mesurer une
/// surface unie entre deux motifs.
const PASSES: [(usize, (usize, usize), f32); 4] = [
    (1, (6, 12), 1.0),
    (1, (4, 4), 0.25),
    (2, (6, 4), 0.12),
    (0, (4, 0), 0.06),
];

/// Forme mesurée : la surface et, par sommet, combien de photos l'ont mesurée.
#[derive(Debug, Clone)]
pub struct Shape {
    /// Surface fermée.
    pub surface: Surface,
    /// Mesures par sommet : 0 veut dire « deviné » (seule l'enveloppe est connue).
    pub seen: Vec<f32>,
    /// Épaisseur de paroi d'un récipient dont le creux a été prolongé.
    pub wall: Option<f32>,
}

/// Photos à une résolution, et leurs profondeurs.
type Layer<'a> = (&'a [View], &'a [Depths]);

/// Distance moyenne donnée par les profondeurs, et son poids.
fn blend(layers: &[Layer<'_>], p: Vec3, band: f32) -> (f32, f32) {
    let mut votes: Vec<(f32, f32)> = Vec::with_capacity(layers[0].0.len());
    for j in 0..layers[0].0.len() {
        // La mesure la plus fine ; là où l'image est trop unie pour elle, la plus large.
        let Some((d, i, z, v)) = layers.iter().find_map(|(views, depths)| {
            let (v, d) = (&views[j], &depths[j]);
            let (px, z) = v.project(p)?;
            if !v.holds(px, 1.0) {
                return None;
            }
            let i = px.y as usize * v.w + px.x as usize;
            (d.z[i] > 0.0).then_some((d, i, z, v))
        }) else {
            continue;
        };
        let far = d.z[i];
        // Distance au plan mesuré plutôt que le long du rayon : exacte aussi de biais.
        let n = d.normal[i];
        let ray = p - v.eye;
        let slant = (-n.dot(ray.normalize_or_zero())).clamp(0.0, 1.0);
        let gap = (far - z) * slant.max(0.2);
        if gap < -band {
            continue;
        }
        votes.push((gap.min(band), slant * slant + 0.05));
    }
    let weight: f32 = votes.iter().map(|v| v.1).sum();
    if votes.is_empty() {
        return (0.0, 0.0);
    }
    // Médiane pesée, puis moyenne de ceux qui s'accordent avec elle : une photo qui se trompe
    // seule ne laisse pas de lame flottante.
    votes.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
    let mut run = 0.0;
    let mid = votes
        .iter()
        .find(|v| {
            run += v.1;
            run >= 0.5 * weight
        })
        .map_or(0.0, |v| v.0);
    let (sum, near) = votes
        .iter()
        .filter(|v| (v.0 - mid).abs() < 0.6 * band)
        .fold((0.0, 0.0), |a, v| (a.0 + v.0 * v.1, a.1 + v.1));
    (sum / near, weight)
}

fn fuse(layers: &[Layer<'_>], shell: &Grid, thin: &[bool]) -> (Grid, Vec<f32>) {
    let band = BAND * shell.step;
    let both: Vec<(f32, f32)> = shell
        .v
        .par_iter()
        .enumerate()
        .with_min_len(1024)
        .map(|(i, h)| {
            // Une partie mince : sa silhouette la mesure mieux que des carreaux plus larges qu'elle.
            if *h > band || thin[i] {
                return (*h, if thin[i] { 1.0 } else { 0.0 });
            }
            let (d, w) = blend(layers, shell.at(i), band);
            // Peu de mesures : l'enveloppe garde son mot à dire.
            let k = (w / 0.6).min(1.0);
            let mixed = d * k + h.clamp(-band, band) * (1.0 - k);
            (h.max(mixed), w)
        })
        .collect();
    let (v, w) = both.into_iter().unzip();
    (Grid { v, ..shell.clone() }, w)
}

/// Lisse un champ, surtout là où rien n'a été mesuré.
fn calm(g: &mut Grid, w: &[f32], band: f32, rounds: usize) {
    let [nx, ny, nz] = g.n;
    for _ in 0..rounds {
        let old = g.v.clone();
        g.v.par_iter_mut()
            .enumerate()
            .with_min_len(4096)
            .for_each(|(i, v)| {
                let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
                if old[i].abs() > band
                    || x == 0
                    || y == 0
                    || x + 1 == nx
                    || y + 1 == ny
                    || z + 1 == nz
                {
                    return;
                }
                let low = if z == 0 { i } else { i - nx * ny };
                let c = |j: usize| old[j].clamp(-band, band);
                let mean =
                    (c(i - 1) + c(i + 1) + c(i - nx) + c(i + nx) + c(low) + c(i + nx * ny)) / 6.0;
                let k = 0.5 / (1.0 + w[i]);
                *v = old[i] + (mean - old[i]) * k;
            });
    }
}

/// Mesure la forme : enveloppe, profondeurs, réunion, plusieurs fois. La première, sur des photos deux
/// fois plus petites, cherche partout dans l'enveloppe ; les suivantes affinent autour.
/// `hollow` : l'objet est un récipient, ses creux ouverts vont jusqu'au fond.
///
/// # Errors
/// [`PhotoError::Photo`] si les silhouettes ne se recoupent pas.
pub fn build(
    views: &[View],
    cells: usize,
    hollow: bool,
    tick: &mut dyn FnMut(f32) -> bool,
) -> Result<Shape, PhotoError> {
    let shell = hull::hull(views, cells).ok_or_else(|| {
        PhotoError::Photo(
            "les silhouettes ne se recoupent pas : l'objet a bougé entre les photos, ou il sort du \
             cadre"
                .into(),
        )
    })?;
    let (lo, hi) = shell.inside().unwrap_or((Vec3::ZERO, Vec3::ONE));
    let aim = (lo + hi) * 0.5;
    let reach = (hi - lo).length();
    let thin = hull::thin(&shell, 5);
    let mut shape = shell.surface();
    let mut out = (shell.clone(), vec![0f32; shell.v.len()]);
    let small: Vec<View> = views.iter().map(View::half).collect();
    let tiny: Vec<View> = small.iter().map(View::half).collect();
    let sizes = [views, &small, &tiny];
    // Profondeurs par taille de photo, de la plus fine à la plus réduite.
    let mut known: [Vec<Depths>; 3] = [const { Vec::new() }; 3];
    for pass in 0..PASSES.len() {
        let (size, rounds, back) = PASSES[pass];
        let views = sizes[size];
        let bvh = Bvh::new(&shape);
        let normals = shape.normals();
        let maps: Vec<Vec<f32>> = views.iter().map(|v| depth_map(&bvh, &v.camera)).collect();
        let back = back * reach;
        let first = |i: usize, k: usize| {
            let v = &views[i];
            let z = maps[i][k];
            if !z.is_finite() || v.mask[k] < 0.5 {
                return None;
            }
            let px = glam::Vec2::new((k % v.w) as f32 + 0.5, (k / v.w) as f32 + 0.5);
            let dir = (v.lift(px, z) - v.eye).normalize_or_zero();
            let hit = bvh.cast(v.eye, dir, f32::INFINITY)?;
            let f = shape.faces[hit.face as usize].map(|i| normals[i as usize]);
            let n = (f[0] * (1.0 - hit.uv[0] - hit.uv[1]) + f[1] * hit.uv[0] + f[2] * hit.uv[1])
                .normalize_or(-dir);
            // Jamais tout à fait par la tranche.
            let n = if n.dot(dir) > -0.3 {
                (n - dir * 0.6).normalize_or(-dir)
            } else {
                n
            };
            let front = if pass == 0 { 0.03 * reach } else { back };
            Some((z, z - front, z + back, n))
        };
        let mut go =
            |v: f32| tick([v * 0.25, 0.25 + v * 0.13, 0.38 + v * 0.05, 0.43 + v * 0.57][pass]);
        known[size] =
            stereo::measure(views, aim, &first, rounds, &mut go).ok_or(PhotoError::Cancelled)?;
        let layers: Vec<Layer<'_>> = (0..3)
            .filter(|i| !known[*i].is_empty())
            .map(|i| (sizes[i], known[i].as_slice()))
            .collect();
        out = fuse(&layers, &shell, &thin);
        calm(&mut out.0, &out.1, BAND * shell.step, 6);
        out.0 = hull::mend(out.0, &shell);
        shape = out.0.surface();
    }
    let wall = if hollow {
        let wall = cavity::hollow(&mut out.0, &shell, &out.1);
        if wall.is_some() {
            calm(&mut out.0, &out.1, BAND * shell.step, 4);
            out.0 = hull::biggest(out.0);
            shape = out.0.surface();
        }
        wall
    } else {
        None
    };
    let weights = Grid { v: out.1, ..shell };
    let seen = shape
        .points
        .iter()
        .map(|p| weights.sample(*p, 0.0))
        .collect();
    Ok(Shape {
        surface: shape,
        seen,
        wall,
    })
}

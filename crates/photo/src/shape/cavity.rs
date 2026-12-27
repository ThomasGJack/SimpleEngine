//! Creux d'un récipient : le fond d'un pot n'est vu par aucune photo, mais son bord a montré
//! l'épaisseur de la paroi. Le creux se prolonge jusqu'au fond, à cette épaisseur.

use rayon::prelude::*;

use super::grid::Grid;

/// Distance, en pas, de chaque nœud au plus proche nœud où `on` est vrai.
pub(crate) fn distance(n: [usize; 3], on: impl Fn(usize) -> bool + Sync) -> Vec<f32> {
    let far = (n[0] + n[1] + n[2]).pow(2) as f32;
    let [nx, ny, nz] = n;
    let mut d: Vec<f32> = (0..nx * ny * nz)
        .into_par_iter()
        .map(|i| if on(i) { 0.0 } else { far })
        .collect();
    let line = |f: &mut [f32], v: &mut Vec<usize>, z: &mut Vec<f32>, g: &mut Vec<f32>| {
        g.clear();
        g.extend_from_slice(f);
        v.clear();
        z.clear();
        v.push(0);
        z.push(f32::NEG_INFINITY);
        for q in 1..g.len() {
            loop {
                let p = v[v.len() - 1];
                let s = ((g[q] + (q * q) as f32) - (g[p] + (p * p) as f32)) / (2 * (q - p)) as f32;
                if s <= z[z.len() - 1] && v.len() > 1 {
                    v.pop();
                    z.pop();
                    continue;
                }
                v.push(q);
                z.push(s);
                break;
            }
        }
        let mut k = 0;
        for (q, out) in f.iter_mut().enumerate() {
            while k + 1 < v.len() && z[k + 1] < q as f32 {
                k += 1;
            }
            let t = q as f32 - v[k] as f32;
            *out = t * t + g[v[k]];
        }
    };
    let fresh = || (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    d.par_chunks_mut(nx * ny)
        .for_each_init(fresh, |(v, z, g, col), layer| {
            for row in layer.chunks_exact_mut(nx) {
                line(row, v, z, g);
            }
            for x in 0..nx {
                col.clear();
                col.extend((0..ny).map(|y| layer[y * nx + x]));
                line(col, v, z, g);
                for y in 0..ny {
                    layer[y * nx + x] = col[y];
                }
            }
        });
    let columns: Vec<Vec<f32>> = (0..nx * ny)
        .into_par_iter()
        .map_init(fresh, |(v, z, g, _), i| {
            let mut col: Vec<f32> = (0..nz).map(|k| d[k * nx * ny + i]).collect();
            line(&mut col, v, z, g);
            col
        })
        .collect();
    d.par_chunks_mut(nx * ny)
        .enumerate()
        .for_each(|(k, layer)| {
            for (v, col) in layer.iter_mut().zip(&columns) {
                *v = col[k].sqrt();
            }
        });
    d
}

/// Prolonge les creux ouverts de `solid` (forme mesurée) dans la matière que rien n'a mesurée.
/// `shell` : l'enveloppe ; `weight` : le poids des mesures par nœud. Rend l'épaisseur de paroi
/// retenue, ou `None` si la forme n'a pas de creux ouvert.
pub fn hollow(solid: &mut Grid, shell: &Grid, weight: &[f32]) -> Option<f32> {
    let (lo, hi) = shell.inside()?;
    let step = solid.step;
    let size = (hi - lo).max_element() / step;
    let [nx, ny, nz] = solid.n;
    let deep = 0.07 * size;
    let to_solid = distance(solid.n, |i| solid.v[i] < 0.0);
    let skin = |i: usize| shell.v[i] < 0.0 && shell.v[i] > -1.2 * step;
    // Le couvercle : là où l'enveloppe est loin au-dessus de toute matière, et tout ce qui, à
    // côté, regarde vers le haut comme lui (des restes jamais mesurés y montent parfois).
    let open_top = |i: usize| skin(i) && to_solid[i] > 0.5 * deep;
    let sure = (0..shell.v.len())
        .into_par_iter()
        .filter(|&i| open_top(i))
        .count();
    let all = (0..shell.v.len())
        .into_par_iter()
        .filter(|&i| skin(i))
        .count();
    // Un pot plein de recoins mal mesurés montre encore 1,7 % de couvercle, une chaussure 0,3 %.
    if sure * 100 < all {
        return None;
    }
    let to_lid = distance(solid.n, open_top);
    let up = |i: usize| {
        let (x, y) = (i % nx, i / nx % ny);
        let n = nx * ny;
        if x == 0 || y == 0 || x + 1 == nx || y + 1 == ny || i < n || i + n >= shell.v.len() {
            return 0.0;
        }
        let d = |a: usize, b: usize| shell.v[a] - shell.v[b];
        glam::Vec3::new(d(i + 1, i - 1), d(i + nx, i - nx), d(i + n, i - n))
            .normalize_or_zero()
            .z
    };
    let wall = distance(solid.n, |i| {
        skin(i) && to_lid[i] > 0.0 && !(to_lid[i] < 3.0 * deep && up(i) > 0.55)
    });
    // Peau de la forme mesurée du côté extérieur.
    let near = |i: usize, f: &dyn Fn(usize) -> bool| {
        let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
        (x > 0 && f(i - 1))
            || (x + 1 < nx && f(i + 1))
            || (y > 0 && f(i - nx))
            || (y + 1 < ny && f(i + nx))
            || (z > 0 && f(i - nx * ny))
            || (z + 1 < nz && f(i + nx * ny))
    };
    let edge = |i: usize| solid.v[i] < 0.0 && near(i, &|j| solid.v[j] >= 0.0);
    let floor = |i: usize| i < nx * ny && solid.v[i] < 0.0;
    // Épaisseur : distance entre la paroi intérieure mesurée et la peau de l'enveloppe.
    let mut thick: Vec<f32> = (0..solid.v.len())
        .into_par_iter()
        .filter(|&i| weight[i] > 1.0 && wall[i] > 2.0 && wall[i] < deep && edge(i))
        .map(|i| wall[i])
        .collect();
    let t = if thick.len() < 50 {
        0.03 * size
    } else {
        let k = thick.len() * 2 / 5;
        *thick.select_nth_unstable_by(k, f32::total_cmp).1
    };
    let t = t.clamp(2.5, deep);
    let outer = distance(solid.n, |i| floor(i) || (edge(i) && wall[i] < 0.6 * deep));
    // De proche en proche depuis le vide du creux, dans la matière jamais mesurée.
    let mut open: Vec<bool> = (0..solid.v.len())
        .map(|i| solid.v[i] >= 0.0 && shell.v[i] < -step)
        .collect();
    let mut stack: Vec<usize> = (0..open.len()).filter(|&i| open[i]).collect();
    let mut dug = Vec::new();
    while let Some(i) = stack.pop() {
        let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
        for (ok, j) in [
            (x > 0, i.wrapping_sub(1)),
            (x + 1 < nx, i + 1),
            (y > 0, i.wrapping_sub(nx)),
            (y + 1 < ny, i + nx),
            (z > 0, i.wrapping_sub(nx * ny)),
            (z + 1 < nz, i + nx * ny),
        ] {
            if ok && !open[j] && solid.v[j] < 0.0 && weight[j] < 1.5 && outer[j] > t - 1.0 {
                open[j] = true;
                dug.push(j);
                stack.push(j);
            }
        }
    }
    for i in dug {
        solid.v[i] = solid.v[i].max((outer[i] - t) * step);
    }
    // Rien ne flotte au-dessus d'un creux ouvert : ces éclats jamais mesurés sont des erreurs.
    let layer = nx * ny;
    for column in 0..layer {
        let mut empty = 0.0;
        for i in (column..open.len()).step_by(layer) {
            if open[i] {
                empty += 1.0;
            } else if solid.v[i] < 0.0 && weight[i] >= 1.5 {
                empty = 0.0;
            } else if solid.v[i] < 0.0 && empty > 2.0 * deep {
                solid.v[i] = step;
            }
        }
    }
    Some(t * step)
}

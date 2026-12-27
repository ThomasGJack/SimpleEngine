//! Enveloppe des silhouettes : tout ce qu'aucune photo ne montre vide.

use glam::Vec3;
use rayon::prelude::*;

use super::cavity::distance;
use super::grid::Grid;
use super::view::{View, sample};

/// Distance signée à l'enveloppe en un point : négative dedans. `size` : taille de l'objet, pour
/// reconnaître un trou de détourage dans les photos de `torn`. `None` si trop peu de photos se
/// prononcent.
fn depth(views: &[View], torn: &[bool], p: Vec3, size: f32) -> Option<f32> {
    let (top, second, who) = votes(views, p)?;
    // Une seule photo contre toutes les autres, et nettement : c'est son détourage qui a un trou.
    Some(if torn[who] && top > second + 0.06 * size {
        second.max(-0.01 * size)
    } else {
        top
    })
}

/// Les deux avis les plus « dehors » sur un point, et la photo qui donne le premier.
fn votes(views: &[View], p: Vec3) -> Option<(f32, f32, usize)> {
    let (mut top, mut second, mut who, mut said, mut seen) = (f32::MIN, f32::MIN, 0, 0, 0);
    for (i, v) in views.iter().enumerate() {
        let Some((px, z)) = v.project(p) else {
            continue;
        };
        if !v.holds(px, 1.0) {
            continue;
        }
        seen += 1;
        let d = sample(&v.edge, v.w, v.h, px);
        if d.is_nan() {
            continue;
        }
        said += 1;
        // Un tiers de pixel de jeu : l'erreur de place des photos rognerait sinon les parties fines.
        let d = (d - 0.35) * z / v.focal;
        if d > top {
            (second, top, who) = (top, d, i);
        } else if d > second {
            second = d;
        }
    }
    if said < 2 || (top < 0.0 && said * 4 < seen) {
        return None;
    }
    Some((top, second, who))
}

/// Photos dont le détourage a un trou : ce qu'elles sont seules à retirer manque à la silhouette
/// d'au moins deux autres. (Retirer un coin de l'enveloppe que rien ne montre est normal.)
fn torn(views: &[View], (lo, hi): (Vec3, Vec3), step: f32, size: f32) -> Vec<bool> {
    let n = ((hi - lo) / step).ceil().as_uvec3() + 1;
    let all: Vec<(Vec3, usize)> = (0..(n.x * n.y * n.z))
        .into_par_iter()
        .filter_map(|i| {
            let at = glam::UVec3::new(i % n.x, i / n.x % n.y, i / (n.x * n.y));
            let p = lo + at.as_vec3() * step;
            let (top, second, who) = votes(views, p)?;
            if top < step {
                Some((p, usize::MAX))
            } else {
                (second < 0.0 && top > second + 0.06 * size).then_some((p, who))
            }
        })
        .collect();
    let missing: Vec<Vec<usize>> = views
        .par_iter()
        .enumerate()
        .map(|(j, v)| {
            // Par pixel : 0 vide, 1 couvert, sinon 2 + la photo qui l'a retiré.
            let mut map = vec![0usize; v.w * v.h];
            for (p, who) in &all {
                let Some((px, z)) = v.project(*p) else {
                    continue;
                };
                let r = 0.6 * step * v.focal / z + 1.0;
                let (a, b) = ((px - r).max(glam::Vec2::ZERO), px + r);
                let (left, right) = (a.x as usize, (b.x.max(0.0) as usize).min(v.w));
                // Entièrement hors de l'image, à droite comme à gauche.
                if left >= right {
                    continue;
                }
                for y in a.y as usize..(b.y.max(0.0) as usize).min(v.h) {
                    for m in &mut map[y * v.w..][left..right] {
                        *m = if *who == usize::MAX {
                            1
                        } else if *m == 0 {
                            who + 2
                        } else {
                            *m
                        };
                    }
                }
            }
            let mut lost = vec![0usize; views.len()];
            let mut area = 0usize;
            for (m, edge) in map.iter().zip(&v.edge) {
                if *edge < -2.0 {
                    area += 1;
                    if *m > 1 && *m - 2 != j {
                        lost[*m - 2] += 1;
                    }
                }
            }
            lost.iter().map(|l| usize::from(l * 250 > area)).collect()
        })
        .collect();
    (0..views.len())
        .map(|i| missing.iter().map(|m| m[i]).sum::<usize>() >= 2)
        .collect()
}

/// Enveloppe sur une grille d'au plus `cells` nœuds.
#[must_use]
pub fn hull(views: &[View], cells: usize) -> Option<Grid> {
    // Distance de prise de vue = 1 : l'objet tient dans ce cube.
    let (mut lo, mut hi) = (Vec3::new(-0.75, -0.75, 0.0), Vec3::new(0.75, 0.75, 1.1));
    let mut size = 0.5;
    let mut holes = vec![true; views.len()];
    for step in [0.02, 0.008] {
        // Gonflée d'un pas : une partie plus fine que la grille ne doit pas passer entre les mailles.
        let g = Grid::fill(lo, hi, step, |p| {
            depth(views, &holes, p, size).unwrap_or(1.0) - step
        });
        let g = biggest(g);
        let (a, b) = g.inside()?;
        size = (b - a).max_element().max(step);
        (lo, hi) = (a - step, b + step);
        lo.z = 0.0;
    }
    holes = torn(
        views,
        (lo, hi),
        ((hi - lo).max_element() / 90.0).max(1e-4),
        size,
    );
    let step = ((hi - lo).element_product() / cells as f32)
        .cbrt()
        .max((hi - lo).max_element() / 400.0);
    let g = Grid::fill(lo, hi, step, |p| {
        depth(views, &holes, p, size).unwrap_or(step * 4.0)
    });
    Some(biggest(g))
}

/// Nœuds minces : ceux sans aucun point profond de la matière à moins de `reach` pas (tige,
/// ficelle, bord).
#[must_use]
pub fn thin(g: &Grid, reach: usize) -> Vec<bool> {
    let [nx, ny, nz] = g.n;
    let mut near = vec![0u8; g.v.len()];
    let mut front: Vec<usize> = (0..g.v.len()).filter(|&i| g.v[i] < -3.0 * g.step).collect();
    for &i in &front {
        near[i] = 1;
    }
    for _ in 0..reach {
        let mut next = Vec::new();
        for i in front {
            let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
            for (ok, j) in [
                (x > 0, i.wrapping_sub(1)),
                (x + 1 < nx, i + 1),
                (y > 0, i.wrapping_sub(nx)),
                (y + 1 < ny, i + nx),
                (z > 0, i.wrapping_sub(nx * ny)),
                (z + 1 < nz, i + nx * ny),
            ] {
                if ok && near[j] == 0 && g.v[j] < g.step {
                    near[j] = 1;
                    next.push(j);
                }
            }
        }
        front = next;
    }
    near.into_iter().map(|n| n == 0).collect()
}

/// Ne garde que le plus gros morceau ; ce qui le frôle à moins d'un pas en fait partie.
#[must_use]
pub fn biggest(g: Grid) -> Grid {
    keep(g, None)
}

/// Comme [`biggest`], mais un morceau détaché qui remplit bien l'enveloppe autour de lui (la boule
/// au bout d'une tige) reste, et l'enveloppe refait sa tige.
#[must_use]
pub fn mend(g: Grid, shell: &Grid) -> Grid {
    keep(g, Some(shell))
}

fn keep(mut g: Grid, shell: Option<&Grid>) -> Grid {
    let (of, count) = label(&g);
    let Some(best) = (0..count.len()).max_by_key(|i| (count[*i], std::cmp::Reverse(*i))) else {
        return g;
    };
    if let Some(shell) = shell {
        let real: Vec<bool> = (0..count.len())
            .map(|c| {
                if c == best || count[c] * 1000 < count[best] {
                    return false;
                }
                let me = distance(g.n, |i| of[i] == c as u32 + 1 && g.v[i] < 0.0);
                let (mut kept, mut cut) = (0usize, 0usize);
                for (i, d) in me.iter().enumerate() {
                    if *d < 4.0 && shell.v[i] < 0.0 {
                        if g.v[i] < 0.0 { kept += 1 } else { cut += 1 }
                    }
                }
                cut * 2 < kept
            })
            .collect();
        if real.contains(&true) {
            let near = distance(g.n, |i| {
                of[i] > 0 && real[of[i] as usize - 1] && g.v[i] < 0.0
            });
            for (i, v) in g.v.iter_mut().enumerate() {
                if near[i] < 12.0 {
                    *v = v.min(shell.v[i]);
                }
            }
            return keep(g, None);
        }
    }
    // Un gros morceau posé sur la table à côté fait partie de l'objet : un service, une paire.
    let floor = ((3.0 * g.step - g.low.z) / g.step).max(0.0) as usize;
    let mut kept: Vec<bool> = vec![false; count.len()];
    for of in &of[..((floor + 1) * g.n[0] * g.n[1]).min(of.len())] {
        if *of > 0 {
            let c = *of as usize - 1;
            kept[c] = count[c] * 150 > count[best];
        }
    }
    kept[best] = true;
    let step = g.step;
    for (v, of) in g.v.iter_mut().zip(&of) {
        if *v < 0.0 && (*of == 0 || !kept[*of as usize - 1]) {
            *v = step;
        }
    }
    g
}

/// Morceau de chaque nœud (0 : dehors), et matière de chacun.
fn label(g: &Grid) -> (Vec<u32>, Vec<usize>) {
    let [nx, ny, nz] = g.n;
    let slack = 0.6 * g.step;
    let mut of = vec![0u32; g.v.len()];
    let mut size = Vec::new();
    let mut stack = Vec::new();
    for s in 0..g.v.len() {
        if g.v[s] >= slack || of[s] != 0 {
            continue;
        }
        let id = size.len() as u32 + 1;
        of[s] = id;
        stack.push(s);
        let mut count = 0;
        while let Some(i) = stack.pop() {
            count += usize::from(g.v[i] < 0.0);
            let (x, y, z) = (i % nx, i / nx % ny, i / (nx * ny));
            for (ok, j) in [
                (x > 0, i.wrapping_sub(1)),
                (x + 1 < nx, i + 1),
                (y > 0, i.wrapping_sub(nx)),
                (y + 1 < ny, i + nx),
                (z > 0, i.wrapping_sub(nx * ny)),
                (z + 1 < nz, i + nx * ny),
            ] {
                if ok && g.v[j] < slack && of[j] == 0 {
                    of[j] = id;
                    stack.push(j);
                }
            }
        }
        size.push(count);
    }
    (of, size)
}

//! La table sous l'objet : son plan donne la verticale, et ce qui est posé dessus (feuille A4,
//! pièce de monnaie) donne l'échelle.

use std::f64::consts::{PI, SQRT_2};

use glam::{DMat3, DVec2, DVec3, Vec3};
use rayon::prelude::*;

use super::layout::Layout;
use super::solve::Dice;
use crate::geom::convex_hull;
use crate::{PhotoError, Picture};

/// Ce qui donne la taille réelle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Yardstick {
    /// Feuille A4 posée à plat à côté de l'objet.
    Sheet,
    /// Pièce de monnaie posée à plat : son diamètre, en mètres.
    Coin(f64),
}

/// Diamètre des pièces courantes, en mètres (Banque centrale européenne ; US Mint ; Royal Mint).
pub const COINS: [(&str, f64); 12] = [
    ("2 euros", 0.025_75),
    ("1 euro", 0.023_25),
    ("50 centimes", 0.024_25),
    ("20 centimes", 0.022_25),
    ("10 centimes", 0.019_75),
    ("5 centimes", 0.021_25),
    ("2 centimes", 0.018_75),
    ("1 centime", 0.016_25),
    ("quarter", 0.024_26),
    ("1 pound", 0.023_43),
    ("2 pounds", 0.028_4),
    ("2 francs suisses", 0.027_4),
];

/// Un repère de taille retrouvé sur la table.
#[derive(Debug, Clone, Copy)]
pub struct Found {
    /// Mètres par unité de la séance.
    pub scale: f64,
    /// Centre, dans le plan de la table.
    pub at: DVec2,
    /// Demi-côtés du rectangle qui l'entoure, dans le plan de la table.
    pub sides: [DVec2; 2],
}

impl Found {
    /// Le point `p` de la table est-il sous le repère, à un petit bord près ?
    #[must_use]
    pub fn covers(&self, p: DVec2) -> bool {
        let d = p - self.at;
        self.sides.iter().all(|s| d.dot(*s).abs() < 1.04 * s.length_squared())
    }
}

/// Pose la séance sur la table : plan `z = 0`, Z vers le haut, origine sous l'objet visé.
/// Rend l'écart des points au plan, en part de la distance de prise de vue.
pub fn settle(layout: &mut Layout) -> Result<f64, PhotoError> {
    let eyes: Vec<DVec3> = layout.cameras.iter().flatten().map(|c| c.center()).collect();
    let axes: Vec<DVec3> = layout.cameras.iter().flatten().map(|c| c.rot.row(2)).collect();
    // Point que les appareils visent.
    let (mut m, mut v) = (DMat3::ZERO, DVec3::ZERO);
    for (o, d) in eyes.iter().zip(&axes) {
        let p = DMat3::IDENTITY - DMat3::from_cols(*d * d.x, *d * d.y, *d * d.z);
        m += p;
        v += p * *o;
    }
    let aim = m.inverse() * v;
    let mut far: Vec<f64> = eyes.iter().map(|e| e.distance(aim)).collect();
    far.sort_by(f64::total_cmp);
    let far = far[far.len() / 2];
    if !(far.is_finite() && far > 0.0) {
        return Err(PhotoError::Photo("les photos ne visent pas un même objet".into()));
    }
    let near: Vec<DVec3> =
        layout.points.iter().map(|p| p.at).filter(|p| p.distance(aim) < 2.5 * far).collect();
    let band = 0.004 * far;
    let mut dice = Dice::new(11);
    let mut best = (0f64, DVec3::Z, 0f64);
    for _ in 0..3000 {
        if near.len() < 20 {
            break;
        }
        let [a, b, c] = dice.pick::<3>(near.len()).map(|i| near[i]);
        let Some(mut n) = (b - a).cross(c - a).try_normalize() else { continue };
        let above = eyes.iter().filter(|e| (**e - a).dot(n) > 0.0).count();
        if above * 2 < eyes.len() {
            n = -n;
        }
        // Tous les appareils du même côté, et presque rien sous la table.
        if eyes.iter().any(|e| (*e - a).dot(n) < 0.02 * far) {
            continue;
        }
        let (mut on, mut under) = (0f64, 0f64);
        for p in &near {
            let h = (*p - a).dot(n);
            if h.abs() < band {
                on += 1.0;
            } else if h < -2.0 * band {
                under += 1.0;
            }
        }
        let score = on - 2.0 * under;
        if score > best.0 {
            best = (score, n, n.dot(a));
        }
    }
    if best.0 < 20.0 {
        return Err(PhotoError::Photo(
            "la table sous l'objet n'a pas été reconnue : posez l'objet à plat sur un support qui a \
             du motif (journal, nappe, bois veiné) et laissez-en voir un peu autour"
                .into(),
        ));
    }
    let (mut n, mut d) = (best.1, best.2);
    for _ in 0..5 {
        let on: Vec<DVec3> =
            near.iter().filter(|p| (p.dot(n) - d).abs() < band).copied().collect();
        let mid = on.iter().sum::<DVec3>() / on.len().max(1) as f64;
        let mut c = nalgebra::Matrix3::<f64>::zeros();
        for p in &on {
            let q = nalgebra::Vector3::from((*p - mid).to_array());
            c += q * q.transpose();
        }
        let e = c.symmetric_eigen();
        let k = e.eigenvalues.imin();
        let m = DVec3::new(e.eigenvectors[(0, k)], e.eigenvectors[(1, k)], e.eigenvectors[(2, k)]);
        n = if m.dot(n) < 0.0 { -m } else { m };
        d = mid.dot(n);
    }
    let (sum, count) = near
        .iter()
        .map(|p| p.dot(n) - d)
        .filter(|h| h.abs() < band)
        .fold((0.0, 0usize), |a, h| (a.0 + h * h, a.1 + 1));
    let spread = (sum / count.max(1) as f64).sqrt() / far;
    let x = n.any_orthonormal_vector();
    let rot = DMat3::from_cols(x, n.cross(x), n).transpose();
    let base = aim - n * (aim.dot(n) - d);
    // Distance de prise de vue ramenée à 1 : tous les seuils qui suivent en dépendent.
    layout.transform(rot, -(rot * base) / far, 1.0 / far);
    Ok(spread)
}

/// Vue de dessus de la table, moyenne des photos : côté en texels et demi-largeur.
#[must_use]
pub fn from_above(pictures: &[Picture], layout: &Layout, half: f64, side: usize) -> Vec<Vec3> {
    (0..side * side)
        .into_par_iter()
        .with_min_len(256)
        .map(|i| {
            let p = |v: usize| ((v as f64 + 0.5) / side as f64 * 2.0 - 1.0) * half;
            let at = DVec3::new(p(i % side), p(i / side), 0.0);
            let mut seen: [Vec<f32>; 3] = [const { Vec::new() }; 3];
            for (c, photo) in layout.cameras.iter().zip(pictures) {
                let Some(q) = c.and_then(|c| c.project(at)) else { continue };
                let [w, h] = photo.size.map(f64::from);
                if q.x > 1.0 && q.y > 1.0 && q.x < w - 1.0 && q.y < h - 1.0 {
                    let v = photo.sample(q.x as f32, q.y as f32);
                    for (s, v) in seen.iter_mut().zip(v.to_array()) {
                        s.push(v);
                    }
                }
            }
            if seen[0].len() < 2 {
                return Vec3::splat(-1.0);
            }
            // Médiane : l'objet, qui ne tombe pas au même endroit d'une photo à l'autre, s'efface.
            Vec3::from_array(seen.map(|mut s| {
                let mid = s.len() / 2;
                *s.select_nth_unstable_by(mid, f32::total_cmp).1
            }))
        })
        .collect()
}

/// Taches d'une image binaire (4-connexes) : pixels de chacune.
fn blobs(on: &[bool], side: usize) -> Vec<Vec<u32>> {
    let mut seen = vec![false; on.len()];
    let mut out = Vec::new();
    for s in 0..on.len() {
        if !on[s] || seen[s] {
            continue;
        }
        seen[s] = true;
        let mut all = vec![s as u32];
        let mut k = 0;
        while k < all.len() {
            let i = all[k] as usize;
            k += 1;
            let (x, y) = (i % side, i / side);
            let mut push = |j: usize| {
                if on[j] && !seen[j] {
                    seen[j] = true;
                    all.push(j as u32);
                }
            };
            if x > 0 {
                push(i - 1);
            }
            if x + 1 < side {
                push(i + 1);
            }
            if y > 0 {
                push(i - side);
            }
            if y + 1 < side {
                push(i + side);
            }
        }
        out.push(all);
    }
    out
}

/// Plus petit rectangle autour de points : ses deux demi-côtés, son centre.
fn rectangle(points: &[DVec2]) -> Option<([DVec2; 2], DVec2)> {
    let hull = convex_hull(points);
    let mut best: Option<(f64, [DVec2; 2], DVec2)> = None;
    for i in 0..hull.len() {
        let Some(x) = (hull[(i + 1) % hull.len()] - hull[i]).try_normalize() else { continue };
        let y = x.perp();
        let (mut lo, mut hi) = (DVec2::MAX, DVec2::MIN);
        for p in &hull {
            let q = DVec2::new(p.dot(x), p.dot(y));
            (lo, hi) = (lo.min(q), hi.max(q));
        }
        let s = hi - lo;
        if best.is_none_or(|b| s.x * s.y < b.0) {
            let mid = (lo + hi) * 0.5;
            let sides = [x * s.x * 0.5, y * s.y * 0.5];
            best = Some((s.x * s.y, sides, x * mid.x + y * mid.y));
        }
    }
    best.map(|b| (b.1, b.2))
}

/// Cherche le repère sur la table et rend l'échelle.
#[must_use]
pub fn measure(pictures: &[Picture], layout: &Layout, what: Yardstick) -> Option<Found> {
    let half = 1.3;
    let side = 1400usize;
    let texel = 2.0 * half / side as f64;
    let view = from_above(pictures, layout, half, side);
    let gray: Vec<f32> = view.iter().map(|c| c.element_sum() / 3.0).collect();
    let mut levels: Vec<f32> = gray.iter().copied().filter(|v| *v >= 0.0).collect();
    if levels.len() < 1000 {
        return None;
    }
    levels.sort_by(f32::total_cmp);
    let low = levels[levels.len() / 50];
    let high = levels[levels.len() - 1 - levels.len() / 500];
    let mut best: Option<(f64, Found)> = None;
    let mut cuts: Vec<f32> = (1..16).map(|i| low + (high - low) * i as f32 / 16.0).collect();
    let mut k = 0;
    while k < cuts.len() {
        // Dernier tour : le seuil à mi-chemin entre le repère et ce qui l'entoure.
        let last = k == 15;
        for light in [true, false] {
            let on: Vec<bool> = gray.iter().map(|v| *v >= 0.0 && (*v > cuts[k]) == light).collect();
            for blob in blobs(&on, side) {
                if blob.len() < 300 || blob.len() > side * side / 3 {
                    continue;
                }
                let Some((gap, found)) = judge(&blob, side, texel, half, what) else { continue };
                let same = best.as_ref().is_some_and(|b| b.1.covers(found.at));
                if gap < 0.25 && best.as_ref().is_none_or(|b| gap < b.0 || (last && same)) {
                    if !last {
                        cuts.truncate(15);
                        cuts.push(halfway(&gray, side, &on, &blob));
                    }
                    best = Some((gap, found));
                }
            }
        }
        k += 1;
    }
    best.map(|b| b.1)
}

/// Gris à mi-chemin entre l'intérieur d'une tache et ses abords.
fn halfway(gray: &[f32], side: usize, on: &[bool], blob: &[u32]) -> f32 {
    let mut inner: Vec<f32> = blob.iter().map(|i| gray[*i as usize]).collect();
    let mut outer = Vec::new();
    for i in blob {
        let (x, y) = (*i as usize % side, *i as usize / side);
        for (dx, dy) in [(-6i64, 0i64), (6, 0), (0, -6), (0, 6)] {
            let (u, v) = (x as i64 + dx, y as i64 + dy);
            if (0..side as i64).contains(&u) && (0..side as i64).contains(&v) {
                let j = v as usize * side + u as usize;
                if !on[j] && gray[j] >= 0.0 {
                    outer.push(gray[j]);
                }
            }
        }
    }
    let mid = |v: &mut Vec<f32>| {
        let k = v.len() / 2;
        if v.is_empty() { 0.0 } else { *v.select_nth_unstable_by(k, f32::total_cmp).1 }
    };
    (mid(&mut inner) + mid(&mut outer)) * 0.5
}

/// Ressemblance d'une tache au repère cherché (0 : parfaite), et l'échelle qu'elle donnerait.
fn judge(
    blob: &[u32],
    side: usize,
    texel: f64,
    half: f64,
    what: Yardstick,
) -> Option<(f64, Found)> {
    let points: Vec<DVec2> = blob
        .iter()
        .flat_map(|i| {
            let p = DVec2::new((*i as usize % side) as f64, (*i as usize / side) as f64);
            [DVec2::ZERO, DVec2::X, DVec2::Y, DVec2::ONE].map(|d| p + d)
        })
        .collect();
    let (sides, mid) = rectangle(&points)?;
    let (a, b) = (2.0 * sides[0].length(), 2.0 * sides[1].length());
    let (long, short) = (a.max(b), a.min(b));
    let hull = convex_hull(&points);
    let area = 0.5
        * (0..hull.len()).map(|i| hull[i].perp_dot(hull[(i + 1) % hull.len()])).sum::<f64>();
    let full = blob.len() as f64 / area;
    // Le contour passe par le bord extérieur des texels : sans trou, les compter est plus juste.
    let true_area = if full > 0.95 { blob.len() as f64 } else { area };
    let (gap, size) = match what {
        Yardstick::Sheet => {
            let ratio = (long / short / SQRT_2 - 1.0).abs();
            let square = area / (long * short);
            let gap = ratio * 4.0 + (1.0 - square) * 2.0 + (1.0 - full);
            (gap, (true_area / SQRT_2).sqrt() / 0.21)
        }
        Yardstick::Coin(wide) => {
            let round = area / (PI * long * short / 4.0);
            let gap = (long / short - 1.0) * 3.0 + (round - 1.0).abs() * 6.0 + (1.0 - full);
            (gap, (true_area * 4.0 / PI).sqrt() / wide)
        }
    };
    Some((
        gap,
        Found {
            scale: 1.0 / (size * texel),
            at: mid * texel - DVec2::splat(half),
            sides: sides.map(|s| s * texel),
        },
    ))
}

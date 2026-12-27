//! La feuille A4 sur une seule photo : la séparer de l'objet, et en tirer la taille réelle.

use glam::{DVec2, DVec3};

use crate::Picture;
use crate::geom::{Camera, convex_hull};

/// Côtés d'une feuille A4, en mètres.
const A4: [f64; 2] = [0.210, 0.297];

/// Morceaux détourés d'un seul tenant : numéro de chaque pixel (0 : fond) et leurs aires.
fn pieces(mask: &[u8], w: usize) -> (Vec<u32>, Vec<usize>) {
    let mut label = vec![0u32; mask.len()];
    let mut areas = vec![0];
    let mut heap = Vec::new();
    for start in 0..mask.len() {
        if mask[start] <= 127 || label[start] != 0 {
            continue;
        }
        let id = areas.len() as u32;
        let mut area = 0;
        label[start] = id;
        heap.push(start);
        while let Some(i) = heap.pop() {
            area += 1;
            let x = i % w;
            let near = [
                (x > 0).then(|| i - 1),
                (x + 1 < w).then(|| i + 1),
                i.checked_sub(w),
                (i + w < mask.len()).then(|| i + w),
            ];
            for j in near.into_iter().flatten() {
                if mask[j] > 127 && label[j] == 0 {
                    label[j] = id;
                    heap.push(j);
                }
            }
        }
        areas.push(area);
    }
    (label, areas)
}

fn area(p: &[DVec2]) -> f64 {
    (0..p.len())
        .map(|i| p[i].perp_dot(p[(i + 1) % p.len()]))
        .sum::<f64>()
        .abs()
        * 0.5
}

/// Réduit un contour convexe à ses quatre coins, en prolongeant les côtés voisins de celui qu'on
/// retire : une coupe d'angle disparaît sans rogner la feuille.
fn corners(mut hull: Vec<DVec2>) -> Option<[DVec2; 4]> {
    while hull.len() > 4 {
        let n = hull.len();
        let (mut best, mut cost) = (None, f64::INFINITY);
        for i in 0..n {
            let (a, b, c, d) = (
                hull[(i + n - 1) % n],
                hull[i],
                hull[(i + 1) % n],
                hull[(i + 2) % n],
            );
            let (u, v) = (b - a, c - d);
            let det = u.perp_dot(v);
            if det.abs() < 1e-9 {
                continue;
            }
            let t = (c - b).perp_dot(v) / det;
            let p = b + u * t;
            let grown = (b - c).perp_dot(p - c).abs() * 0.5;
            if t >= 0.0 && (p - c).dot(c - d) >= -1e-9 && grown < cost {
                (best, cost) = (Some((i, p)), grown);
            }
        }
        let (i, p) = best?;
        hull[i] = p;
        hull.remove((i + 1) % n);
    }
    hull.try_into().ok()
}

/// Coins de la feuille : une plage claire et sans couleur, à quatre côtés droits, entière sur la
/// photo. L'objet peut en cacher un bout, pas un coin.
fn sheet(p: &Picture, mask: &[u8]) -> Option<([DVec2; 4], Vec<u8>)> {
    let (w, h) = (p.size[0] as usize, p.size[1] as usize);
    let light: Vec<u8> = p
        .data
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| {
            let (low, high) = (c.iter().min(), c.iter().max());
            // Une ampoule jaunit le papier, sans le colorer franchement.
            match (low, high) {
                (Some(l), Some(h)) if f32::from(*l) > 0.75 * f32::from(*h) => *h,
                _ => 0,
            }
        })
        .collect();
    let mut count = [0usize; 256];
    for c in p.data.as_chunks::<3>().0 {
        count[usize::from(*c.iter().max().unwrap_or(&0))] += 1;
    }
    let mut left = w * h / 200;
    let peak = (0..256).rev().find(|v| {
        left = left.saturating_sub(count[*v]);
        left == 0
    })?;
    if peak < 110 {
        return None;
    }
    let bright: Vec<u8> = light
        .iter()
        .map(|v| {
            if usize::from(*v) * 100 > peak * 60 {
                255
            } else {
                0
            }
        })
        .collect();
    let (label, areas) = pieces(&bright, w);
    let mut order: Vec<usize> = (1..areas.len())
        .filter(|i| areas[*i] > w * h / 200)
        .collect();
    order.sort_by_key(|i| std::cmp::Reverse(areas[*i]));
    order.into_iter().take(4).find_map(|id| {
        let mut points = Vec::new();
        for y in 0..h {
            let row = &label[y * w..(y + 1) * w];
            let own = |v: &u32| *v as usize == id;
            let (Some(a), Some(b)) = (row.iter().position(own), row.iter().rposition(own)) else {
                continue;
            };
            // Coupée par le bord de la photo, ses vrais coins sont ailleurs.
            if a == 0 || b + 1 == w || y == 0 || y + 1 == h {
                return None;
            }
            for x in [a, b + 1] {
                points.push(DVec2::new(x as f64, y as f64));
                points.push(DVec2::new(x as f64, y as f64 + 1.0));
            }
        }
        let four = corners(convex_hull(&points))?;
        let inside = |x: usize, y: usize| {
            let q = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
            let side = |i: usize| (four[(i + 1) % 4] - four[i]).perp_dot(q - four[i]) > 0.0;
            (0..4).all(side) || (0..4).all(|i| !side(i))
        };
        let (mut own, mut hidden) = (0usize, 0usize);
        for i in 0..w * h {
            if label[i] as usize == id {
                own += 1;
            } else if mask[i] > 127 && inside(i % w, i / w) {
                hidden += 1;
            }
        }
        let whole = area(&four);
        ((own + hidden) as f64 > 0.95 * whole && own as f64 > 0.6 * whole).then(|| {
            (
                four,
                label
                    .iter()
                    .map(|l| if *l as usize == id { 255 } else { 0 })
                    .collect(),
            )
        })
    })
}

/// Ne garde que l'objet dans un détourage : la feuille et les petits morceaux à part s'en vont.
/// Rend aussi les coins de la feuille, s'il y en a une.
#[must_use]
pub fn alone(p: &Picture, mask: &[u8]) -> (Vec<u8>, Option<[DVec2; 4]>) {
    let total = |m: &[u8]| m.iter().filter(|v| **v > 127).count();
    let mut mask = mask.to_vec();
    let mut found = None;
    if let Some((four, paper)) = sheet(p, &mask) {
        let rest: Vec<u8> = mask
            .iter()
            .zip(&paper)
            .map(|(m, s)| if *s > 0 { 0 } else { *m })
            .collect();
        // Seul sur la photo, un livre blanc est l'objet, pas la feuille.
        if total(&rest) > mask.len() / 500 {
            (mask, found) = (rest, Some(four));
        }
    }
    let (label, areas) = pieces(&mask, p.size[0] as usize);
    let best = areas.iter().copied().max().unwrap_or(0);
    // Les morceaux proches en taille sont aussi l'objet : une chaise coupée par un barreau. Le
    // liseré que laisse la feuille, lui, s'en va.
    for (m, l) in mask.iter_mut().zip(&label) {
        if *m > 127 && areas[*l as usize] * 12 < best {
            *m = 0;
        }
    }
    (mask, found)
}

/// Plan de la table vu par l'appareil, en mètres : normale et distance (`n · p = d`).
fn table(corners: &[DVec2; 4], camera: &Camera) -> Option<(DVec3, f64)> {
    let rays = corners.map(|c| camera.undistort(c));
    let mut best: Option<(f64, DVec3, f64)> = None;
    for turn in 0..2 {
        let [a, b] = [A4[turn] * 0.5, A4[1 - turn] * 0.5];
        let flat = [[-a, -b], [a, -b], [a, b], [-a, b]];
        // Homographie de la feuille vers la photo.
        let mut m = nalgebra::SMatrix::<f64, 8, 8>::zeros();
        let mut r = nalgebra::SVector::<f64, 8>::zeros();
        for (i, (f, q)) in flat.iter().zip(&rays).enumerate() {
            for (k, v) in [q.x, q.y].into_iter().enumerate() {
                let row = 2 * i + k;
                (m[(row, 3 * k)], m[(row, 3 * k + 1)], m[(row, 3 * k + 2)]) = (f[0], f[1], 1.0);
                (m[(row, 6)], m[(row, 7)]) = (-f[0] * v, -f[1] * v);
                r[row] = v;
            }
        }
        let Some(h) = m.lu().solve(&r) else { continue };
        let (h1, h2) = (DVec3::new(h[0], h[3], h[6]), DVec3::new(h[1], h[4], h[7]));
        let h3 = DVec3::new(h[2], h[5], 1.0);
        let (l1, l2) = (h1.length(), h2.length());
        // Les deux côtés d'une vraie feuille sont droits et à la même échelle.
        let wrong = h1.dot(h2).abs() / (l1 * l2) + (l1 / l2).ln().abs();
        let k = 2.0 / (l1 + l2);
        let n = h1.cross(h2).normalize();
        if best.is_none_or(|b| wrong < b.0) {
            best = Some((wrong, n, n.dot(h3 * k)));
        }
    }
    best.filter(|b| b.0 < 0.35).map(|b| (b.1, b.2))
}

/// Mètres par unité de `camera`, dont le repère a son objet posé en `foot`.
#[must_use]
pub(crate) fn scale(corners: &[DVec2; 4], camera: &Camera, foot: DVec3) -> Option<f64> {
    let (n, d) = table(corners, camera)?;
    let p = camera.to_view(foot);
    let k = d / n.dot(p);
    (k.is_finite() && k > 0.0).then_some(k)
}

/// Appareil dont l'image est bien droite ; sert aux essais.
#[cfg(test)]
fn plain(focal: f64) -> Camera {
    Camera::look_at(DVec3::new(0.3, -0.9, 0.7), DVec3::ZERO, focal, [1200, 900])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_gives_the_scale_of_one_photo() {
        let camera = plain(1000.0);
        let c = [[0.1, 0.0], [0.31, 0.0], [0.31, 0.297], [0.1, 0.297]]
            .map(|[x, y]| camera.project(DVec3::new(x, y, 0.0)).unwrap());
        // Une forme devinée trois fois trop petite, vue par le même appareil rapproché d'autant.
        let mut near = camera;
        near.t /= 3.0;
        let k = scale(&c, &near, DVec3::ZERO).unwrap();
        assert!((k - 3.0).abs() < 1e-6, "{k}");
        // Les coins se retrouvent sur un contour en escalier dont un angle manque.
        let mut hull: Vec<DVec2> = c.to_vec();
        let (a, b, d) = (hull[0], hull[1], hull[3]);
        hull.splice(0..1, [a.lerp(d, 0.04), a.lerp(b, 0.05)]);
        let found = corners(hull).unwrap();
        for p in c {
            assert!(found.iter().any(|q| q.distance(p) < 1e-6), "{found:?}");
        }
    }
}

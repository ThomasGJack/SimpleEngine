//! La feuille A4 sur une seule photo : la séparer de l'objet, et en tirer la taille réelle.

use glam::{DVec2, DVec3, Vec3};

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
    (0..p.len()).map(|i| p[i].perp_dot(p[(i + 1) % p.len()])).sum::<f64>().abs() * 0.5
}

/// Réduit un contour convexe à ses quatre coins, en prolongeant les côtés voisins de celui qu'on
/// retire : une coupe d'angle disparaît sans rogner la feuille.
fn corners(mut hull: Vec<DVec2>) -> Option<[DVec2; 4]> {
    while hull.len() > 4 {
        let n = hull.len();
        let (mut best, mut cost) = (None, f64::INFINITY);
        for i in 0..n {
            let (a, b, c, d) = (hull[(i + n - 1) % n], hull[i], hull[(i + 1) % n], hull[(i + 2) % n]);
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

/// La feuille est claire, sans couleur, et à quatre côtés droits.
fn sheet(p: &Picture, label: &[u32], id: u32) -> Option<[DVec2; 4]> {
    let w = p.size[0] as usize;
    let mut points = Vec::new();
    let mut sum = Vec3::ZERO;
    let mut count = 0usize;
    for y in 0..p.size[1] as usize {
        let row = &label[y * w..(y + 1) * w];
        let (Some(a), Some(b)) = (row.iter().position(|v| *v == id), row.iter().rposition(|v| *v == id))
        else {
            continue;
        };
        for x in [a, b + 1] {
            points.push(DVec2::new(x as f64, y as f64));
            points.push(DVec2::new(x as f64, y as f64 + 1.0));
        }
        for x in (a..=b).filter(|x| row[*x] == id) {
            let c = &p.data[(y * w + x) * 3..][..3];
            sum += Vec3::new(f32::from(c[0]), f32::from(c[1]), f32::from(c[2]));
            count += 1;
        }
    }
    let mean = sum / count.max(1) as f32;
    // Une ampoule jaunit le papier, sans le colorer franchement.
    if mean.max_element() < 110.0 || mean.min_element() < 0.6 * mean.max_element() {
        return None;
    }
    let four = corners(convex_hull(&points))?;
    let full = count as f64 / area(&four).max(1.0);
    (full > 0.94).then_some(four)
}

/// Ne garde que l'objet dans un détourage : la feuille et les petits morceaux à part s'en vont.
/// Rend aussi les coins de la feuille, s'il y en a une.
#[must_use]
pub fn alone(p: &Picture, mask: &[u8]) -> (Vec<u8>, Option<[DVec2; 4]>) {
    let (label, areas) = pieces(mask, p.size[0] as usize);
    let small = mask.len() / 500;
    let mut found = None;
    let mut best = (0, 0);
    let big = areas.iter().filter(|a| **a > small).count();
    for (id, a) in areas.iter().enumerate().skip(1).filter(|(_, a)| **a > small) {
        // Seul sur la photo, un livre blanc est l'objet, pas la feuille.
        if big > 1 && found.is_none() {
            found = sheet(p, &label, id as u32);
            if found.is_some() {
                continue;
            }
        }
        if *a > best.1 {
            best = (id, *a);
        }
    }
    if best.1 == 0 {
        return (mask.to_vec(), None);
    }
    let keep = best.0 as u32;
    let mut only: Vec<u8> = mask.iter().zip(&label).map(|(m, l)| if *l == keep { *m } else { 0 }).collect();
    // Les morceaux proches en taille sont aussi l'objet (chaise coupée par un barreau), sauf la feuille.
    if found.is_none() {
        for (o, (m, l)) in only.iter_mut().zip(mask.iter().zip(&label)) {
            if areas[*l as usize] * 20 > best.1 {
                *o = *m;
            }
        }
    }
    (only, found)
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

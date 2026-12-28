//! La feuille A4 sur une seule photo : la séparer de l'objet, et en tirer la taille réelle.

use glam::{DMat3, DVec2, DVec3};

use crate::Picture;
use crate::geom::Camera;
use crate::shape::bundle::{Sight, adjust};
use crate::shape::solve::Dice;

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

/// Les quatre droites qui bordent `points` (le tour de la feuille, sans ce que l'objet en cache),
/// et leurs quatre coins dans l'ordre. Un coin caché ou hors de la photo se retrouve ainsi.
fn corners(points: &[DVec2]) -> Option<[DVec2; 4]> {
    let mut rest = points.to_vec();
    let mut dice = Dice::new(4);
    let mid = points.iter().sum::<DVec2>() / points.len().max(1) as f64;
    let mut lines: Vec<(DVec2, f64)> = Vec::new();
    while lines.len() < 4 {
        if rest.len() < 30 {
            return None;
        }
        let mut best = (0, DVec2::X, 0.0);
        for _ in 0..500 {
            let [a, b] = dice.pick::<2>(rest.len()).map(|i| rest[i]);
            if a.distance(b) < 12.0 {
                continue;
            }
            let mut n = (b - a).perp().normalize();
            if n.dot(a - mid) < 0.0 {
                n = -n;
            }
            let d = n.dot(a);
            let on = rest.iter().filter(|p| (n.dot(**p) - d).abs() < 1.2);
            let count = on.count();
            // Une ligne à l'intérieur de la feuille (une ombre) a du papier des deux côtés.
            if count > best.0
                && points.iter().filter(|p| n.dot(**p) - d > 2.5).count() * 50 < points.len()
            {
                best = (count, n, d);
            }
        }
        if best.0 < 25 {
            return None;
        }
        let (_, mut n, mut d) = best;
        for _ in 0..3 {
            let on: Vec<DVec2> = rest
                .iter()
                .copied()
                .filter(|p| (n.dot(*p) - d).abs() < 1.5)
                .collect();
            let c = on.iter().sum::<DVec2>() / on.len().max(1) as f64;
            let (mut xx, mut xy, mut yy) = (0.0, 0.0, 0.0);
            for p in &on {
                let q = *p - c;
                (xx, xy, yy) = (xx + q.x * q.x, xy + q.x * q.y, yy + q.y * q.y);
            }
            let along = DVec2::from_angle(0.5 * (2.0 * xy).atan2(xx - yy));
            n = along.perp() * along.perp().dot(n).signum();
            d = n.dot(c);
        }
        rest.retain(|p| (n.dot(*p) - d).abs() > 3.0);
        lines.push((n, d));
    }
    lines.sort_by(|a, b| a.0.to_angle().total_cmp(&b.0.to_angle()));
    let mut out = [DVec2::ZERO; 4];
    for (i, o) in out.iter_mut().enumerate() {
        let ((a, p), (b, q)) = (lines[i], lines[(i + 1) % 4]);
        let det = a.perp_dot(b);
        if det < 0.1 {
            return None;
        }
        *o = DVec2::new(p * b.y - q * a.y, q * a.x - p * b.x) / det;
    }
    Some(out)
}

/// Coins de la feuille : une plage claire et sans couleur, à quatre côtés droits, sur la
/// photo ou presque. L'objet peut en cacher un bout.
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
        // Le tour de la feuille, sauf le bord de la photo et celui que fait l'objet.
        let object = |x: usize, y: usize| {
            (y.saturating_sub(3)..(y + 4).min(h)).any(|v| {
                (x.saturating_sub(3)..(x + 4).min(w))
                    .any(|u| mask[v * w + u] > 127 && label[v * w + u] as usize != id)
            })
        };
        let mut points = Vec::new();
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                if label[y * w + x] as usize != id {
                    continue;
                }
                let at = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
                for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                    let (u, v) = ((x as f64 + dx) as usize, (y as f64 + dy) as usize);
                    if label[v * w + u] as usize != id && !object(x, y) {
                        points.push(at + DVec2::new(dx, dy) * 0.5);
                    }
                }
            }
        }
        let four = corners(&points)?;
        let inside = |x: usize, y: usize| {
            let q = DVec2::new(x as f64 + 0.5, y as f64 + 0.5);
            (0..4).all(|i| (four[(i + 1) % 4] - four[i]).perp_dot(q - four[i]) > 0.0)
        };
        let (mut own, mut hidden, mut all) = (0usize, 0usize, 0usize);
        for i in 0..w * h {
            let inn = inside(i % w, i / w);
            all += usize::from(inn);
            if label[i] as usize == id {
                own += 1;
            } else if inn && mask[i] > 127 {
                hidden += 1;
            }
        }
        let whole = area(&four);
        ((own + hidden) as f64 > 0.93 * all as f64 && own as f64 > 0.35 * whole).then(|| {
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

/// Appareil retrouvé par la feuille : en mètres, table en `z = 0`, Z vers le haut. `None` si les
/// quatre coins ne sont pas ceux d'une feuille A4.
#[must_use]
pub fn ground(corners: &[DVec2; 4], focal: f64, size: [u32; 2]) -> Option<Camera> {
    let blank = Camera {
        rot: DMat3::IDENTITY,
        t: DVec3::ZERO,
        focal,
        k: [0.0; 2],
        size,
    };
    let rays = corners.map(|c| blank.undistort(c));
    let mut best: Option<(f64, Camera)> = None;
    for turn in 0..2 {
        let [a, b] = [A4[turn] * 0.5, A4[1 - turn] * 0.5];
        for flat in [
            [[-a, -b], [a, -b], [a, b], [-a, b]],
            [[-a, b], [a, b], [a, -b], [-a, -b]],
        ] {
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
            let k = 2.0 / (h1.length() + h2.length());
            let x = h1.normalize_or(DVec3::X);
            let y = (h2 - x * x.dot(h2)).normalize_or(DVec3::Y);
            let rot = DMat3::from_cols(x, y, x.cross(y));
            let mut one = [Camera {
                rot,
                t: h3 * k,
                ..blank
            }];
            // Vue de dessous, la table cacherait la feuille : c'est l'autre sens de lecture.
            if one[0].center().z <= 0.0 {
                continue;
            }
            let mut points = flat.map(|[x, y]| DVec3::new(x, y, 0.0)).to_vec();
            let sights: Vec<Sight> = corners
                .iter()
                .enumerate()
                .map(|(i, at)| Sight {
                    camera: 0,
                    point: i as u32,
                    at: *at,
                })
                .collect();
            adjust(&mut one, &mut points, &sights, false, false, 1e3, 30);
            let wrong = points
                .iter()
                .zip(corners)
                .map(|(p, c)| one[0].project(*p).map_or(f64::MAX, |q| q.distance(*c)))
                .fold(0.0, f64::max);
            if best.is_none_or(|b| wrong < b.0) {
                best = Some((wrong, one[0]));
            }
        }
    }
    // Plus de 1,2 % de la largeur de la photo : ce n'est plus un défaut de l'objectif.
    best.filter(|b| b.0 < 0.012 * f64::from(size[0]))
        .map(|b| b.1)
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
    fn sheet_gives_the_camera_of_one_photo() {
        let camera = plain(1000.0);
        let c = [[0.1, 0.0], [0.31, 0.0], [0.31, 0.297], [0.1, 0.297]]
            .map(|[x, y]| camera.project(DVec3::new(x, y, 0.0)).unwrap());
        // Le tour de la feuille, en pixels entiers, dont l'objet cache un coin et un bout de bord.
        let mut edge = Vec::new();
        for i in 0..4 {
            let (a, b) = (c[i], c[(i + 1) % 4]);
            let n = a.distance(b) as usize;
            edge.extend(
                (0..n)
                    .map(|k| a.lerp(b, k as f64 / n as f64).round())
                    .filter(|p| p.distance(c[0]) > 60.0),
            );
        }
        let found = corners(&edge).unwrap();
        for p in c {
            assert!(found.iter().any(|q| q.distance(p) < 1.5), "{found:?} {c:?}");
        }
        let seen = ground(&found, camera.focal, camera.size).unwrap();
        // Même hauteur au-dessus de la table, même distance à la feuille.
        let real = camera.center();
        assert!((seen.center().z - real.z).abs() < 0.01, "{}", seen.center());
        let mid = DVec3::new(0.205, 0.1485, 0.0);
        assert!((seen.center().length() - real.distance(mid)).abs() < 0.01);
        // Une bande trois fois plus longue que large n'est pas une feuille.
        let square = [[0.0, 0.0], [0.6, 0.0], [0.6, 0.2], [0.0, 0.2]]
            .map(|[x, y]| camera.project(DVec3::new(x, y, 0.0)).unwrap());
        assert!(ground(&square, camera.focal, camera.size).is_none());
    }
}

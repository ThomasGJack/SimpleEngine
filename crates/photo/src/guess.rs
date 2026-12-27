//! Une seule photo : la forme entière est devinée par TripoSR, puis recalée sur la photo.

use glam::{DMat3, DVec3, Vec2, Vec3};
use rayon::prelude::*;

use crate::chain::{Level, Object, Order, Scale, factor, levels, stand, usual};
use crate::geom::{Bvh, Camera, Surface, depth_map};
use crate::nets::{Guesser, RADIUS, SURFACE, Triplane};
use crate::nn::Compute;
use crate::seat::{crate_like, seat, sight, stretch};
use crate::shape::grid::Grid;
use crate::shape::ground::Yardstick;
use crate::shape::hull::biggest;
use crate::shape::view::View;
use crate::sheet::{alone, ground};
use crate::skin::decimate::decimate;
use crate::skin::paint::Paint;
use crate::skin::unwrap::unwrap;
use crate::{PhotoError, Picture, WORK_SIZE, to_linear};

/// Côté de l'image du réseau, et part qu'y occupe l'objet.
const SIDE: u32 = 512;
const FULL: f32 = 0.85;

/// Boîte du détourage : coin et taille, en pixels.
fn frame(mask: &[u8], w: usize) -> Option<(Vec2, Vec2)> {
    let mut b: Option<(Vec2, Vec2)> = None;
    for (i, _) in mask.iter().enumerate().filter(|(_, m)| **m > 127) {
        let p = Vec2::new((i % w) as f32, (i / w) as f32);
        b = Some(b.map_or((p, p + 1.0), |(l, h)| (l.min(p), h.max(p + 1.0))));
    }
    b.map(|(l, h)| (l, h - l))
}

/// L'objet seul sur fond gris, comme le réseau l'attend.
fn cutout(p: &Picture, mask: &[u8], at: Vec2, span: f32) -> Vec<f32> {
    let mut image = Picture::planes(&p.crop(at.to_array(), [span; 2], [SIDE; 2]));
    let m = Picture {
        size: p.size,
        data: mask.iter().flat_map(|m| [*m; 3]).collect(),
        focal: None,
    };
    let m = m.crop(at.to_array(), [span; 2], [SIDE; 2]);
    let n = (SIDE * SIDE) as usize;
    for (i, v) in image.iter_mut().enumerate() {
        let k = i % n;
        let q =
            at + Vec2::new((k as u32 % SIDE) as f32, (k as u32 / SIDE) as f32) * span / SIDE as f32;
        // Hors de la photo, il n'y a pas d'objet.
        let inside = q.cmpge(Vec2::ZERO).all() && q.x < p.size[0] as f32 && q.y < p.size[1] as f32;
        let a = if inside {
            f32::from(m[k * 3]) / 255.0
        } else {
            0.0
        };
        *v = *v * a + 0.5 * (1.0 - a);
    }
    image
}

/// Surface de la densité devinée, sur une grille de `n` pas.
fn surface(t: &Triplane, n: usize) -> Surface {
    let value = |points: &[[f32; 3]]| -> Vec<f32> {
        // Le logarithme varie presque droit au passage de la surface.
        t.query(points)
            .iter()
            .map(|v| SURFACE.ln() - v[0].max(1e-6).ln())
            .collect()
    };
    let low = Vec3::splat(-RADIUS);
    let step = 2.0 * RADIUS / n as f32;
    let grid = |step: f32, n: usize| Grid {
        low,
        step,
        n: [n + 1; 3],
        v: Vec::new(),
    };
    let mut coarse = grid(step * 4.0, n / 4);
    let all: Vec<[f32; 3]> = (0..coarse.n[0].pow(3))
        .map(|i| coarse.at(i).to_array())
        .collect();
    coarse.v = value(&all);
    let mut fine = grid(step, n);
    fine.v = (0..fine.n[0].pow(3))
        .into_par_iter()
        .with_min_len(4096)
        .map(|i| coarse.sample(fine.at(i).min(-low - step * 0.01), 4.0))
        .collect();
    // Seules les cellules proches de la surface méritent le calcul fin.
    let m = coarse.n[0];
    let near: Vec<bool> = (0..m * m * m)
        .into_par_iter()
        .map(|i| {
            let (x, y, z) = (i % m, i / m % m, i / (m * m));
            let (mut any_in, mut any_out) = (false, false);
            for c in z.saturating_sub(1)..=(z + 2).min(m - 1) {
                for b in y.saturating_sub(1)..=(y + 2).min(m - 1) {
                    for a in x.saturating_sub(1)..=(x + 2).min(m - 1) {
                        // Un peu large : une partie fine peut passer entre les nœuds.
                        let v = coarse.v[(c * m + b) * m + a];
                        any_in |= v < 1.0;
                        any_out |= v > 0.0;
                    }
                }
            }
            any_in && any_out
        })
        .collect();
    let k = fine.n[0];
    let picks: Vec<usize> = (0..k * k * k)
        .into_par_iter()
        .with_min_len(4096)
        .filter(|i| near[(i / (k * k) / 4 * m + i / k % k / 4) * m + i % k / 4])
        .collect();
    let points: Vec<[f32; 3]> = picks.iter().map(|i| fine.at(*i).to_array()).collect();
    for (i, v) in picks.iter().zip(value(&points)) {
        fine.v[*i] = v;
    }
    // En pas de grille, pour le tri des morceaux.
    for v in &mut fine.v {
        *v = v.clamp(-4.0, 4.0) * step;
    }
    biggest(fine).surface()
}

/// De combien l'appareil plongeait, en radians. Le réseau rend l'objet dans le repère de
/// l'appareil : penché. Un objet posé touche la table en des points éloignés les uns des autres ;
/// on cherche l'angle où sa base est la plus large.
fn plunge(s: &Surface) -> f64 {
    let reach = s.bounds().map_or(1.0, |(a, b)| (b - a).max_element());
    let score = |deg: i32| {
        let r = f64::from(deg).to_radians();
        let turn = level(r);
        let p: Vec<Vec3> = s.points.iter().map(|p| turn * *p).collect();
        let low = p.iter().map(|p| p.z).fold(f32::MAX, f32::min);
        let foot: Vec<glam::DVec2> = p
            .iter()
            .filter(|p| p.z < low + 0.025 * reach)
            .map(|p| p.truncate().as_dvec2())
            .collect();
        let hull = crate::geom::convex_hull(&foot);
        let area: f64 = (0..hull.len())
            .map(|i| hull[i].perp_dot(hull[(i + 1) % hull.len()]))
            .sum::<f64>()
            * 0.5;
        // On photographie le plus souvent un objet posé d'un peu haut : 20 à 25 degrés.
        area * (-((f64::from(deg) - 22.0) / 28.0).powi(2)).exp()
    };
    (-5..=70)
        .into_par_iter()
        .map(|d| (score(d), d))
        .max_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)))
        .map_or(0.0, |v| f64::from(v.1).to_radians())
}

/// Du repère de l'appareil à celui de la table.
fn level(up: f64) -> glam::Mat3 {
    glam::Mat3::from_rotation_y(-up as f32)
}

/// Appareil au bout de l'axe X, relevé de `up`, penché de `roll`, à la distance `far` ; `pan` le
/// décale dans l'image (part de sa largeur).
fn eye(p: [f64; 5], focal: f64, size: [u32; 2]) -> Camera {
    let [up, roll, far, x, y] = p;
    let at = DVec3::new(up.cos(), 0.0, up.sin()) * far;
    let mut c = Camera::look_at(at, DVec3::ZERO, focal, size);
    c.rot = DMat3::from_rotation_z(roll) * c.rot;
    c.t = DMat3::from_rotation_z(roll) * c.t;
    c.t += DVec3::new(x, y, 0.0) * far * f64::from(size[0]) / focal;
    c
}

/// Recouvrement de deux silhouettes : intersection sur réunion.
fn overlap(bvh: &Bvh, c: &Camera, mask: &[bool]) -> f64 {
    let map = depth_map(bvh, c);
    let (mut both, mut any) = (0usize, 0usize);
    for (d, m) in map.iter().zip(mask) {
        both += usize::from(d.is_finite() && *m);
        any += usize::from(d.is_finite() || *m);
    }
    both as f64 / any.max(1) as f64
}

/// Cherche l'appareil dont la silhouette ressemble le plus au détourage.
fn fit(s: &Surface, p: &Picture, mask: &[u8], focal: f64, up: f64) -> (Camera, f64) {
    let small = 120.0 / f64::from(p.size[0].max(p.size[1]));
    let size = p
        .size
        .map(|v| ((f64::from(v) * small).round() as u32).max(16));
    let (w, h) = (p.size[0] as usize, p.size[1] as usize);
    let on: Vec<bool> = (0..(size[0] * size[1]) as usize)
        .map(|i| {
            let (x, y) = (i % size[0] as usize, i / size[0] as usize);
            let at = |v: usize, n: u32, full: usize| {
                (((v as f64 + 0.5) / f64::from(n) * full as f64) as usize).min(full - 1)
            };
            mask[at(y, size[1], h) * w + at(x, size[0], w)] > 127
        })
        .collect();
    let bvh = Bvh::new(s);
    let f = focal * small;
    let (at, span) = frame(mask, w).unwrap_or((Vec2::ZERO, Vec2::splat(w as f32)));
    let mid = (at + span * 0.5).as_dvec2() / p.size.map(f64::from)[0]
        - glam::DVec2::new(0.5, 0.5 * h as f64 / w as f64);
    let reach = s
        .bounds()
        .map_or(1.0, |(a, b)| f64::from((b - a).max_element()));
    // Distance où l'objet a la taille du détourage.
    let far = reach * focal / f64::from(span.max_element());
    let mut best = ([0.0; 5], 0.0);
    for up in [up - 0.08, up, up + 0.08] {
        let p = [up, 0.0, far, mid.x, mid.y];
        let v = overlap(&bvh, &eye(p, f, size), &on);
        if v > best.1 {
            best = (p, v);
        }
    }
    // Descente par coordonnées, pas de plus en plus petits.
    let mut step = [0.08, 0.04, 0.06 * far, 0.03, 0.03];
    for _ in 0..7 {
        for _ in 0..2 {
            for k in 0..5 {
                for s in [step[k], -step[k]] {
                    let mut p = best.0;
                    p[k] += s;
                    let v = overlap(&bvh, &eye(p, f, size), &on);
                    if v > best.1 {
                        best = (p, v);
                    }
                }
            }
        }
        step = step.map(|s| s * 0.6);
    }
    (eye(best.0, focal, p.size), best.1)
}

/// Devine l'objet entier d'après une photo.
///
/// # Errors
/// [`PhotoError`] si l'objet n'est pas détouré, si aucune mesure n'est donnée, ou si la carte
/// graphique lâche.
pub fn guessed<C: Compute>(
    c: &C,
    net: &Guesser<'_>,
    picture: &Picture,
    mask: &[u8],
    order: &Order,
    tick: &mut dyn FnMut(&str, f32) -> bool,
) -> Result<Object, PhotoError> {
    let (mask, sheet) = alone(picture, mask);
    let mask = &mask[..];
    let long = f64::from(picture.size[0].max(picture.size[1]));
    // Sans indication de l'appareil : grand-angle de téléphone.
    let focal = picture.focal.unwrap_or(0.8 * long);
    // La table et la distance, en mètres, quand une feuille A4 s'y lit.
    let table = sheet.and_then(|c| ground(&c, focal, picture.size));
    match order.scale {
        Scale::Beside(Yardstick::Coin(_)) => {
            return Err(PhotoError::Request(
                "avec une seule photo, une pièce est trop petite pour être sûre : posez une \
                 feuille A4 à côté, ou donnez une mesure (« il fait 80 cm de haut »)"
                    .into(),
            ));
        }
        Scale::Beside(Yardstick::Sheet) if table.is_none() => {
            return Err(PhotoError::Photo(
                "la feuille A4 n'a pas été reconnue : posez-la à plat à côté de l'objet, sur un \
                 fond plus sombre, ses quatre bords visibles ; ou donnez une mesure (« il fait \
                 80 cm de haut »)"
                    .into(),
            ));
        }
        _ => {}
    }
    let w = picture.size[0] as usize;
    let (at, span) = frame(mask, w)
        .filter(|(_, s)| s.min_element() >= 32.0)
        .ok_or_else(|| {
            PhotoError::Photo(
                "aucun objet net sur la photo : cadrez-le en entier, sur un fond simple, et \
                 approchez-vous"
                    .into(),
            )
        })?;
    let square = span.max_element() / FULL;
    let corner = at + span * 0.5 - square * 0.5;
    let image = cutout(picture, mask, corner, square);
    let t = net.read(c, &image, &mut |v| {
        if tick("forme devinée", v * 0.7) {
            Ok(())
        } else {
            Err(PhotoError::Cancelled)
        }
    })?;
    let mut fine = surface(&t, 224);
    if fine.faces.len() < 100 {
        return Err(PhotoError::Photo(
            "aucune forme n'a pu être devinée : essayez une photo plus nette, de trois quarts"
                .into(),
        ));
    }
    if !tick("recalage sur la photo", 0.75) {
        return Err(PhotoError::Cancelled);
    }
    let tilt = |s: &Surface, turn: glam::Mat3| Surface {
        points: s.points.iter().map(|p| turn * *p).collect(),
        faces: s.faces.clone(),
    };
    let guess = plunge(&fine);
    // Sur une table connue, l'angle de prise de vue l'est aussi.
    let seated = table.and_then(|camera| {
        let (up, _) = sight(&camera, mask)?;
        [up, guess]
            .into_iter()
            .filter_map(|up| {
                let turn = level(up);
                let (m, like) = seat(&tilt(&fine, turn), &camera, mask)?;
                Some((m * glam::Affine3A::from_mat3(turn), camera, like))
            })
            .max_by(|a, b| a.2.total_cmp(&b.2))
    });
    // Un carton se mesure mieux par ses arêtes que par la forme devinée, toujours un peu molle.
    let boxed = seated.and_then(|(_, camera, like)| {
        let (to, better) = crate_like(&camera, mask)?;
        if better < 0.96 || better < like + 0.005 {
            return None;
        }
        let (up, _) = sight(&camera, mask)?;
        let turn = level(up);
        let m = stretch(&tilt(&fine, turn), &camera, mask, &to)?;
        Some((m * glam::Affine3A::from_mat3(turn), camera, better))
    });
    let seated = boxed.or(seated);
    let (place, camera, like) = seated.unwrap_or_else(|| {
        let turn = level(guess);
        let (camera, like) = fit(&tilt(&fine, turn), picture, mask, focal, guess);
        (glam::Affine3A::from_mat3(turn), camera, like)
    });
    for p in &mut fine.points {
        *p = place.transform_point3(*p);
    }
    let back = place.inverse();
    let mut low = decimate(&fine, order.triangles);
    let (uv, _) = unwrap(&low, order.texture);
    let mut paint = Paint::blank(&low, &uv, order.texture);
    let scale = (0.5 * f64::from(WORK_SIZE) / long).min(1.0);
    let view = View::new(picture, mask, &camera, scale);
    paint.project(&low, &[(picture, camera, &view)]);
    let invented = 1.0 - paint.share();
    paint.unlight(&low, None);
    // Le reste prend les couleurs du réseau, accordées à celles de la photo.
    let picks: Vec<usize> = (0..paint.color.len())
        .filter(|i| paint.face[*i] > 0)
        .collect();
    // La surface allégée s'écarte un peu de la vraie : moyenne autour, pour ne pas lire de
    // couleurs dans le vide.
    let deep = [-0.012, 0.0, 0.012];
    let points: Vec<[f32; 3]> = picks
        .iter()
        .flat_map(|i| {
            let (p, n) = (paint.place[*i], paint.normal[*i]);
            let (q, n) = (back.transform_point3(p), back.transform_vector3(n));
            deep.map(|d| (q + n.normalize_or_zero() * d).to_array())
        })
        .collect();
    let made: Vec<Vec3> = t
        .query(&points)
        .as_chunks::<3>()
        .0
        .iter()
        .map(|v| {
            // Chaque lecture pèse selon la matière qui s'y trouve.
            let (mut sum, mut all) = (Vec3::ZERO, 1e-6f32);
            for v in v {
                let k = v[0].min(2.0 * SURFACE);
                sum += Vec3::new(to_linear(v[1]), to_linear(v[2]), to_linear(v[3])) * k;
                all += k;
            }
            sum / all
        })
        .collect();
    let (mut a, mut b) = (Vec3::splat(1e-4), Vec3::splat(1e-4));
    for (i, m) in picks.iter().zip(&made) {
        let k = paint.seen[*i];
        a += paint.color[*i] * k;
        b += *m * k;
    }
    let tint = (a / b).clamp(Vec3::splat(0.5), Vec3::splat(2.0));
    for (i, m) in picks.iter().zip(&made) {
        let k = (paint.seen[*i] * 4.0).min(1.0);
        paint.color[*i] = (*m * tint).lerp(paint.color[*i], k);
        paint.seen[*i] = 1.0;
    }
    paint.fill();
    if !tick("niveaux de détail", 0.95) {
        return Err(PhotoError::Cancelled);
    }
    let raw = fine
        .size()
        .ok_or_else(|| PhotoError::Photo("forme vide".into()))?;
    let k = match order.scale {
        // L'objet est déjà en mètres sur la table.
        Scale::Beside(_) | Scale::Usual(_) if seated.is_some() => 1.0,
        scale => factor(scale, &raw),
    };
    let shift = stand(&mut fine, k);
    for p in &mut low.points {
        *p = (*p - shift) * k as f32;
    }
    for p in &mut paint.place {
        *p = (*p - shift) * k as f32;
    }
    let mut camera = camera;
    camera.t = (camera.t + camera.rot * shift.as_dvec3()) * k;
    let mut notes = vec![format!(
        "une seule photo : {:.0} % de la surface est inventée, et un côté peu visible peut se \
         tromper d'un tiers ; dix photos ou plus mesureraient l'objet",
        invented * 100.0
    )];
    if let (None, Scale::Usual(v)) = (seated, order.scale) {
        notes.push(usual(v));
    }
    if like < 0.8 {
        notes.push(format!(
            "la forme devinée ne recouvre la photo qu'à {:.0} % : prenez une photo de trois \
             quarts, l'objet entier et seul",
            like * 100.0
        ));
    }
    let size = fine
        .size()
        .ok_or_else(|| PhotoError::Photo("forme vide".into()))?;
    let volume = fine.volume();
    let levels = levels(
        Level {
            surface: low,
            uv,
            paint,
        },
        order.lods,
    );
    tick("terminé", 1.0);
    Ok(Object {
        levels,
        size,
        volume,
        invented,
        wall: None,
        cameras: vec![Some(camera)],
        notes,
    })
}

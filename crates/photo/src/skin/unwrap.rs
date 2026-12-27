//! Déplie une surface : des morceaux presque plats, rangés dans un carré.

use std::collections::HashMap;

use glam::{DVec2, Vec2, Vec3};

use crate::geom::{Surface, convex_hull};

/// Bord entre deux morceaux, en texels.
pub const GAP: f32 = 3.0;

/// Coordonnées de texture de chaque triangle (0 à 1, `v` vers le bas) pour une texture carrée de
/// `side` texels, et le morceau de chaque triangle.
#[must_use]
pub fn unwrap(s: &Surface, side: usize) -> (Vec<[Vec2; 3]>, Vec<u32>) {
    let n = s.faces.len();
    let cross: Vec<Vec3> = (0..n)
        .map(|f| {
            let [a, b, c] = s.corners(f);
            (b - a).cross(c - a)
        })
        .collect();
    let mut edge: HashMap<(u32, u32), u32> = HashMap::with_capacity(n * 3);
    for (f, t) in s.faces.iter().enumerate() {
        for k in 0..3 {
            edge.insert((t[k], t[(k + 1) % 3]), f as u32);
        }
    }
    let near = |f: usize| {
        let t = s.faces[f];
        (0..3)
            .map(move |k| (t[(k + 1) % 3], t[k]))
            .filter_map(|e| edge.get(&e))
    };
    let mut chart = vec![u32::MAX; n];
    let mut seeds: Vec<usize> = (0..n).collect();
    seeds.sort_by(|a, b| {
        cross[*b]
            .length_squared()
            .total_cmp(&cross[*a].length_squared())
            .then(a.cmp(b))
    });
    // Deux tours : des morceaux bien plats, puis les miettes rejoignent un voisin plus penché.
    let mut mean: Vec<Vec3> = Vec::new();
    for seed in seeds {
        if chart[seed] != u32::MAX {
            continue;
        }
        let id = mean.len() as u32;
        let mut sum = cross[seed];
        chart[seed] = id;
        let mut front = std::collections::VecDeque::from([seed]);
        while let Some(f) = front.pop_front() {
            for &g in near(f) {
                let g = g as usize;
                if chart[g] == u32::MAX
                    && cross[g].dot(sum) >= 0.72 * cross[g].length() * sum.length()
                {
                    chart[g] = id;
                    sum += cross[g];
                    front.push_back(g);
                }
            }
        }
        mean.push(sum);
    }
    for _ in 0..3 {
        let mut count = vec![0u32; mean.len()];
        chart.iter().for_each(|c| count[*c as usize] += 1);
        for f in 0..n {
            if count[chart[f] as usize] > 6 {
                continue;
            }
            let better = near(f)
                .map(|g| chart[*g as usize])
                .filter(|c| count[*c as usize] > 6)
                .map(|c| (cross[f].dot(mean[c as usize].normalize_or_zero()), c))
                .max_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((d, c)) = better
                && d > 0.35 * cross[f].length()
            {
                chart[f] = c;
            }
        }
    }
    // Chaque morceau à plat, tourné pour tenir dans le plus petit rectangle.
    let mut flat: Vec<[Vec2; 3]> = vec![[Vec2::ZERO; 3]; n];
    let mut members: Vec<Vec<usize>> = vec![Vec::new(); mean.len()];
    for (f, c) in chart.iter().enumerate() {
        members[*c as usize].push(f);
    }
    let mut boxes: Vec<(usize, Vec2, Vec2)> = Vec::new();
    for (c, members) in members.iter().enumerate() {
        if members.is_empty() {
            continue;
        }
        let z = mean[c].try_normalize().unwrap_or(Vec3::Z);
        let x = z.any_orthonormal_vector();
        let y = z.cross(x);
        let at = |f: usize| s.corners(f).map(|p| Vec2::new(p.dot(x), p.dot(y)));
        let all: Vec<DVec2> = members
            .iter()
            .flat_map(|f| at(*f))
            .map(Vec2::as_dvec2)
            .collect();
        let hull = convex_hull(&all);
        let mut best = (f64::MAX, DVec2::X);
        for i in 0..hull.len() {
            let Some(u) = (hull[(i + 1) % hull.len()] - hull[i]).try_normalize() else {
                continue;
            };
            let (mut lo, mut hi) = (DVec2::MAX, DVec2::MIN);
            for p in &hull {
                let q = DVec2::new(p.dot(u), p.dot(u.perp()));
                (lo, hi) = (lo.min(q), hi.max(q));
            }
            let d = hi - lo;
            if d.x * d.y < best.0 {
                best = (d.x * d.y, if d.x >= d.y { u } else { -u.perp() });
            }
        }
        let u = best.1.as_vec2();
        let (mut lo, mut hi) = (Vec2::MAX, Vec2::MIN);
        for &f in members {
            // `v` vers le bas : un miroir, pour garder le sens des triangles vu de face.
            flat[f] = at(f).map(|p| Vec2::new(p.dot(u), -p.dot(u.perp())));
            for p in flat[f] {
                (lo, hi) = (lo.min(p), hi.max(p));
            }
        }
        boxes.push((c, lo, hi - lo));
    }
    boxes.sort_by(|a, b| b.2.y.total_cmp(&a.2.y).then(a.0.cmp(&b.0)));
    // Étagères, à la plus grande échelle qui tient.
    let wide = side as f32;
    let pack = |k: f32| -> Option<Vec<Vec2>> {
        let mut out = Vec::with_capacity(boxes.len());
        let (mut x, mut y, mut tall) = (GAP, GAP, 0f32);
        for (_, _, d) in &boxes {
            let d = *d * k;
            if x + d.x + GAP > wide {
                (x, y, tall) = (GAP, y + tall + GAP, 0.0);
            }
            if x + d.x + GAP > wide || y + d.y + GAP > wide {
                return None;
            }
            out.push(Vec2::new(x, y));
            x += d.x + GAP;
            tall = tall.max(d.y);
        }
        Some(out)
    };
    let area: f32 = boxes.iter().map(|b| b.2.x * b.2.y).sum();
    let mut lo = 0.0;
    let mut hi = wide / area.sqrt().max(1e-12) * 1.1;
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        if pack(mid).is_some() {
            lo = mid
        } else {
            hi = mid
        }
    }
    let places = pack(lo).unwrap_or_else(|| vec![Vec2::splat(GAP); boxes.len()]);
    for ((c, low, _), at) in boxes.iter().zip(places) {
        for &f in &members[*c] {
            flat[f] = flat[f].map(|p| ((p - *low) * lo + at) / wide);
        }
    }
    (flat, chart)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn charts_do_not_overlap_and_fill_the_square() {
        let s = crate::geom::tests::block(Vec3::new(0.4, 0.3, 0.2), 0.3);
        let (uv, _) = unwrap(&s, 256);
        let mut used = vec![0u8; 256 * 256];
        for t in &uv {
            crate::skin::paint::raster(t.map(|p| p * 256.0), 256, |i, _| used[i] += 1);
        }
        assert!(used.iter().all(|u| *u <= 1));
        let share = used.iter().filter(|u| **u > 0).count() as f32 / used.len() as f32;
        assert!(share > 0.5, "{share}");
    }
}

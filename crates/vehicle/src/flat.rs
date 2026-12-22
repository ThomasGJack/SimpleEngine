//! Contours convexes vus de dessus : (x, z), dans l'ordre du tour. Servent aux chocs entre
//! véhicules et contre le décor des courses.

use glam::Vec2;

/// Contour convexe de `points`, sans point aligné.
#[must_use]
pub fn convex(points: &[Vec2]) -> Vec<Vec2> {
    let mut all: Vec<Vec2> = points.iter().copied().filter(|p| p.is_finite()).collect();
    all.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
    all.dedup();
    if all.len() < 3 {
        return all;
    }
    let half = |points: &mut dyn Iterator<Item = Vec2>| {
        let mut line: Vec<Vec2> = Vec::new();
        for p in points {
            while let [.., a, b] = line[..]
                && (b - a).perp_dot(p - b) <= 0.0
            {
                line.pop();
            }
            line.push(p);
        }
        line.pop();
        line
    };
    let mut out = half(&mut all.iter().copied());
    out.extend(half(&mut all.iter().rev().copied()));
    out
}

/// Aire (m²) d'un contour.
#[must_use]
pub fn area(shape: &[Vec2]) -> f32 {
    edges(shape).map(|(a, b)| a.perp_dot(b)).sum::<f32>().abs() * 0.5
}

fn edges(shape: &[Vec2]) -> impl Iterator<Item = (Vec2, Vec2)> + '_ {
    let next = shape.iter().cycle().skip(1);
    shape.iter().copied().zip(next.copied())
}

/// Étendue de `shape` le long de `axis`.
fn span(shape: &[Vec2], axis: Vec2) -> (f32, f32) {
    shape
        .iter()
        .map(|p| p.dot(axis))
        .fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)))
}

/// Normales des côtés, unitaires, celles des côtés vides exceptées.
fn normals(shape: &[Vec2]) -> impl Iterator<Item = Vec2> + '_ {
    edges(shape).filter_map(|(a, b)| (b - a).perp().try_normalize())
}

/// Vide entre deux contours disjoints : sa direction, de `a` vers `b` ou l'inverse, et une largeur
/// qu'il a au moins. `None` s'ils se touchent. `hint` est essayée d'abord : d'un instant à
/// l'autre, la même direction les sépare encore.
#[must_use]
pub fn apart(a: &[Vec2], b: &[Vec2], hint: Vec2) -> Option<(Vec2, f32)> {
    let hint = hint.try_normalize().into_iter();
    hint.chain(normals(a)).chain(normals(b)).find_map(|axis| {
        let ((a0, a1), (b0, b1)) = (span(a, axis), span(b, axis));
        let gap = (b0 - a1).max(a0 - b1);
        (gap >= 0.0).then_some((axis, gap))
    })
}

/// Recouvrement de deux contours : normale de `a` vers `b`, profondeur. `None` s'ils sont
/// disjoints.
#[must_use]
pub fn overlap(a: &[Vec2], b: &[Vec2]) -> Option<(Vec2, f32)> {
    let mut best: Option<(Vec2, f32)> = None;
    for axis in normals(a).chain(normals(b)) {
        let ((a0, a1), (b0, b1)) = (span(a, axis), span(b, axis));
        let (ahead, behind) = (a1 - b0, b1 - a0);
        let depth = ahead.min(behind);
        if depth <= 0.0 {
            return None;
        }
        if best.is_none_or(|(_, d)| depth < d) {
            best = Some((if ahead <= behind { axis } else { -axis }, depth));
        }
    }
    best
}

/// Milieu de la surface commune à deux contours qui se recouvrent.
#[must_use]
pub fn common(a: &[Vec2], b: &[Vec2]) -> Vec2 {
    let mut shape = a.to_vec();
    let turn = edges(b).map(|(p, q)| p.perp_dot(q)).sum::<f32>().signum();
    for (from, to) in edges(b) {
        let Some(axis) = (to - from).try_normalize() else {
            continue;
        };
        let out = |p: Vec2| -axis.perp_dot(p - from) * turn;
        let mut kept = Vec::with_capacity(shape.len() + 1);
        for (p, q) in edges(&shape) {
            let (dp, dq) = (out(p), out(q));
            if dp <= 0.0 {
                kept.push(p);
            }
            if (dp > 0.0) != (dq > 0.0) {
                kept.push(p + (q - p) * (dp / (dp - dq)));
            }
        }
        if kept.is_empty() {
            break;
        }
        shape = kept;
    }
    // Milieu de la boîte des sommets : deux sommets presque confondus ne comptent pas double.
    let (lo, hi) = shape
        .iter()
        .fold((Vec2::MAX, Vec2::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
    if area(&shape) < 1e-6 {
        return (lo + hi) * 0.5;
    }
    let mut sum = Vec2::ZERO;
    let mut whole = 0.0;
    let origin = shape.first().copied().unwrap_or_default();
    for (p, q) in edges(&shape) {
        let (p, q) = (p - origin, q - origin);
        let part = p.perp_dot(q);
        sum += (p + q) * part;
        whole += part;
    }
    origin + sum / (3.0 * whole)
}

/// Chemin qui sort un disque de `shape`, zéro s'il ne la touche pas.
#[must_use]
pub fn push_disc(shape: &[Vec2], center: Vec2, radius: f32) -> Vec2 {
    let mut nearest: Option<(Vec2, f32)> = None;
    let mut outside = false;
    let turn = edges(shape)
        .map(|(p, q)| p.perp_dot(q))
        .sum::<f32>()
        .signum();
    for (a, b) in edges(shape) {
        let side = b - a;
        let length = side.length_squared();
        if length <= 0.0 {
            continue;
        }
        outside |= side.perp_dot(center - a) * turn < 0.0;
        let on = a + side * ((center - a).dot(side) / length).clamp(0.0, 1.0);
        let gap = on.distance_squared(center);
        if nearest.is_none_or(|(_, d)| gap < d) {
            nearest = Some((on, gap));
        }
    }
    let Some((on, gap)) = nearest else {
        return Vec2::ZERO;
    };
    let gap = gap.sqrt();
    if outside {
        if gap >= radius {
            return Vec2::ZERO;
        }
        (center - on).normalize_or(Vec2::X) * (radius - gap)
    } else {
        (on - center).normalize_or(Vec2::X) * (radius + gap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f32, y: f32, half: f32) -> Vec<Vec2> {
        [
            (-1.0, -1.0),
            (1.0, -1.0),
            (1.0, 1.0),
            (-1.0, 1.0),
            (0.0, 0.0),
        ]
        .map(|(a, b)| Vec2::new(x + a * half, y + b * half))
        .to_vec()
    }

    #[test]
    fn outlines_meet_where_they_touch() {
        let a = convex(&square(0.0, 0.0, 1.0));
        assert_eq!(a.len(), 4);
        assert!((area(&a) - 4.0).abs() < 1e-5);
        let b = convex(&square(1.8, 0.5, 1.0));
        let (n, depth) = overlap(&a, &b).unwrap();
        assert!((n - Vec2::X).length() < 1e-5 && (depth - 0.2).abs() < 1e-5);
        assert!((common(&a, &b) - Vec2::new(0.9, 0.25)).length() < 1e-5);
        assert!(overlap(&a, &convex(&square(2.1, 0.0, 1.0))).is_none());
        // Dans l'autre sens du tour, même réponse.
        let back: Vec<Vec2> = b.iter().rev().copied().collect();
        assert!((common(&a, &back) - Vec2::new(0.9, 0.25)).length() < 1e-5);
    }

    #[test]
    fn a_disc_leaves_an_outline_by_the_shortest_way() {
        let a = convex(&square(0.0, 0.0, 1.0));
        assert_eq!(push_disc(&a, Vec2::new(1.6, 0.0), 0.5), Vec2::ZERO);
        let out = push_disc(&a, Vec2::new(1.3, 0.2), 0.5);
        assert!((out - Vec2::new(0.2, 0.0)).length() < 1e-5, "{out}");
        let out = push_disc(&a, Vec2::new(0.8, 0.0), 0.5);
        assert!((out - Vec2::new(0.7, 0.0)).length() < 1e-5, "{out}");
    }
}

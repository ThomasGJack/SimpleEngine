//! Armatures du béton armé, pour l'affichage : des barres en long, coupées avec les morceaux, qui
//! dépassent des cassures. Le calcul de structure ne connaît que leur section totale.

use glam::Vec3;

use crate::components::Rubble;
use crate::geometry::Convex;
use crate::pattern::Pattern;

/// Entraxe le plus grand entre deux barres (m) : au-delà, le béton fissure entre elles.
const SPACING: f32 = 0.2;
/// Enrobage (m) : béton entre une barre et le bord.
const COVER: f32 = 0.035;
/// Longueur visible hors d'une cassure (m), au moins et au plus.
const BARE: (f32, f32) = (0.06, 0.3);

/// Barre dans un morceau : une ligne brisée, dans le repère de la forme de l'objet entier.
#[derive(Debug, Clone, PartialEq)]
pub struct Rod {
    /// Points de l'axe.
    pub path: Vec<Vec3>,
    /// Rayon (m).
    pub radius: f32,
}

/// Barres de chaque morceau d'un objet brisé ; vide sans armatures.
#[must_use]
pub fn rods(rubble: &Rubble, pattern: &Pattern) -> Vec<Vec<Rod>> {
    if rubble.rebar <= 0.0 {
        return Vec::new();
    }
    let half = pattern.half;
    let long = (0..3).fold(0, |k, i| if half[i] > half[k] { i } else { k });
    let (seats, radius) = layout(half, long, rubble.rebar);
    let axis = Vec3::AXES[long];
    pattern
        .shards
        .iter()
        .enumerate()
        .map(|(i, shard)| {
            seats
                .iter()
                .enumerate()
                .filter_map(|(j, seat)| {
                    let (low, high) = inside(&shard.shape, *seat - shard.center, axis)?;
                    let at = |t: f32| *seat + axis * t;
                    let mut path = vec![at(low), at(high)];
                    // La position de la forme sur l'axe : `seat` est au milieu de la barre.
                    let end = half[long] - COVER;
                    let bare = |way: f32, t: f32| {
                        let seed = rubble.seed ^ ((i as u32) << 12) ^ ((j as u32) << 1);
                        let seed = seed ^ u32::from(way > 0.0);
                        ((t * way) < end - 0.02).then(|| twisted(at(t), axis * way, seed))
                    };
                    if let Some(tip) = bare(1.0, high) {
                        path.extend(tip);
                    }
                    if let Some(tip) = bare(-1.0, low) {
                        path.splice(0..0, tip.into_iter().rev());
                    }
                    (high - low > 0.01).then_some(Rod { path, radius })
                })
                .collect()
        })
        .collect()
}

/// Place des barres dans la section, et leur rayon.
fn layout(half: Vec3, long: usize, share: f32) -> (Vec<Vec3>, f32) {
    let (u, v) = ((long + 1) % 3, (long + 2) % 3);
    let edge = |k: usize| (half[k] - COVER).max(0.5 * half[k]);
    let row = |k: usize| {
        let n = ((2.0 * edge(k) / SPACING).ceil() as usize + 1).clamp(2, 60);
        (0..n)
            .map(move |i| edge(k) * (2.0 * i as f32 / (n - 1) as f32 - 1.0))
            .collect::<Vec<f32>>()
    };
    let mut seats = Vec::new();
    let mut put = |a: f32, b: f32| {
        let mut p = Vec3::ZERO;
        p[u] = a;
        p[v] = b;
        seats.push(p);
    };
    let (thin, wide) = if half[u] < half[v] { (u, v) } else { (v, u) };
    if half[wide] > 3.0 * half[thin] {
        // Une dalle, un mur : une seule nappe, au milieu.
        for w in row(wide) {
            if wide == u { put(w, 0.0) } else { put(0.0, w) }
        }
    } else {
        // Un poteau, une poutre : des barres sur le pourtour.
        let (across, up) = (row(u), row(v));
        for (i, a) in across.iter().enumerate() {
            for (j, b) in up.iter().enumerate() {
                let rim = i == 0 || j == 0 || i + 1 == across.len() || j + 1 == up.len();
                if rim {
                    put(*a, *b);
                }
            }
        }
    }
    let area = share * 4.0 * half[u] * half[v];
    let radius = (area / (seats.len().max(1) as f32 * std::f32::consts::PI)).sqrt();
    (seats, radius.clamp(0.003, 0.025))
}

/// Partie d'une droite dans un solide convexe, `from` relatif à son centre.
fn inside(solid: &Convex, from: Vec3, axis: Vec3) -> Option<(f32, f32)> {
    let (mut low, mut high) = (f32::MIN, f32::MAX);
    for face in &solid.faces {
        let n = face.normal().normalize_or_zero();
        let Some(p) = face.points.first() else {
            continue;
        };
        if n == Vec3::ZERO {
            continue;
        }
        let (gap, slope) = (n.dot(*p - from), n.dot(axis));
        if slope.abs() < 1e-6 {
            if gap < 0.0 {
                return None;
            }
        } else if slope > 0.0 {
            high = high.min(gap / slope);
        } else {
            low = low.max(gap / slope);
        }
    }
    (low < high && low > f32::MIN && high < f32::MAX).then_some((low, high))
}

/// Bout de barre arraché : il sort droit, puis part de travers.
fn twisted(from: Vec3, way: Vec3, seed: u32) -> [Vec3; 3] {
    let pick = |k: u32| {
        let mut h = seed.wrapping_add(k).wrapping_mul(0x9E37_79B1);
        h = (h ^ (h >> 15)).wrapping_mul(0x85EB_CA77);
        (h ^ (h >> 13)) as f32 / u32::MAX as f32
    };
    let side = way.any_orthonormal_vector();
    let side = glam::Quat::from_axis_angle(way, pick(1) * std::f32::consts::TAU) * side;
    let length = BARE.0 + (BARE.1 - BARE.0) * pick(2);
    let lean = 0.6 * pick(3);
    let first = from + way * (0.35 * length);
    let second = first + (way + side * (0.5 * lean)).normalize() * (0.35 * length);
    let third = second + (way + side * lean).normalize() * (0.3 * length);
    [first, second, third]
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use se_physics::ColliderShape3d;

    fn broken(half: Vec3, rebar: f32) -> (Rubble, Pattern) {
        let rubble: Rubble = serde_json::from_value(serde_json::json!({
            "shape": ColliderShape3d::Box { half_extents: half },
            "pieces": 12, "origin": [0, 0, 0], "seed": 4, "anchors": "none",
            "strength": 1, "density": 2400, "friction": 0.6, "rebar": rebar
        }))
        .unwrap();
        let pattern = Pattern::new(&rubble);
        (rubble, pattern)
    }

    #[test]
    fn a_post_has_the_steel_it_was_given_and_bars_stick_out_of_the_breaks() {
        let half = Vec3::new(0.15, 1.4, 0.15);
        let (rubble, pattern) = broken(half, 0.02);
        let rods = rods(&rubble, &pattern);
        assert_eq!(rods.len(), pattern.shards.len());
        let steel: f32 = rods
            .iter()
            .flatten()
            .map(|r| r.radius * r.radius * std::f32::consts::PI)
            .next()
            .unwrap();
        let (seats, _) = layout(half, 1, 0.02);
        let area = 4.0 * half.x * half.z;
        assert!((steel * seats.len() as f32 / area - 0.02).abs() < 0.001);
        // Rien ne sort des deux bouts du poteau ; il en sort des morceaux.
        let points = || rods.iter().flatten().flat_map(|r| &r.path);
        assert!(points().all(|p| p.y.abs() < half.y + 0.001));
        assert!(rods.iter().flatten().any(|r| r.path.len() > 2));
    }

    #[test]
    fn plain_concrete_has_no_bar_and_a_slab_one_layer() {
        let (rubble, pattern) = broken(Vec3::new(2.5, 0.1, 2.0), 0.0);
        assert!(rods(&rubble, &pattern).is_empty());
        let (seats, radius) = layout(Vec3::new(2.5, 0.1, 2.0), 0, 0.004);
        assert!(seats.iter().all(|p| p.y == 0.0) && seats.len() > 15);
        assert!((0.003..0.01).contains(&radius));
    }
}

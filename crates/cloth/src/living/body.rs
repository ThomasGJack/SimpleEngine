//! Corps que touche un tissu : ses vrais triangles, avec de quoi retrouver le plus proche sans
//! les parcourir tous.

use glam::Vec3;

use super::shape::{Links, rings};

/// Écart entre deux points de repère sur la peau (m).
const SEED_GAP: f32 = 0.025;
/// Plus long côté d'un triangle (m) : au-delà, un repère serait trop loin de son bord.
const LONGEST: f32 = 0.05;

/// Forme de la peau, sans sa pose.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Body {
    /// Sommets.
    pub count: usize,
    /// Triangles, face visible dehors.
    pub faces: Vec<[u32; 3]>,
    /// Triangle → triangles qui le touchent, lui compris.
    pub rings: Links,
    /// Sommets repères, répartis sur la peau, et un de leurs triangles.
    pub seeds: Vec<[u32; 2]>,
    /// Triangle au bord d'un trou de la peau.
    pub open: Vec<bool>,
    /// Pose de repos.
    pub rest: Vec<Vec3>,
    /// Sommets ajoutés au milieu de deux sommets de la peau d'origine.
    pub middles: Vec<[u32; 2]>,
}

impl Body {
    /// Peau de triangles `faces`, dans sa pose de repos `rest`. Les sommets confondus restent
    /// distincts ; un grand triangle est partagé, et ses nouveaux sommets sont dans `middles`.
    #[must_use]
    pub fn new(rest: &[Vec3], faces: &[[u32; 3]]) -> Self {
        let mut points = rest.to_vec();
        let mut middles: Vec<[u32; 2]> = Vec::new();
        let mut known = std::collections::HashMap::new();
        let mut open: Vec<[u32; 3]> = faces
            .iter()
            .filter(|f| {
                f.iter().all(|i| (*i as usize) < rest.len())
                    && f[0] != f[1]
                    && f[1] != f[2]
                    && f[0] != f[2]
            })
            .copied()
            .collect();
        open.reverse();
        let mut done = Vec::new();
        while let Some([a, b, c]) = open.pop() {
            let side = |p: u32, q: u32| points[p as usize].distance(points[q as usize]);
            let (ab, bc, ca) = (side(a, b), side(b, c), side(c, a));
            let longest = ab.max(bc).max(ca);
            if longest <= LONGEST {
                done.push([a, b, c]);
                continue;
            }
            // Coupe le plus long côté : les voisins, coupés au même endroit, restent joints.
            let (p, q, r) = if longest <= ab {
                (a, b, c)
            } else if longest <= bc {
                (b, c, a)
            } else {
                (c, a, b)
            };
            let middle = *known.entry((p.min(q), p.max(q))).or_insert_with(|| {
                points.push((points[p as usize] + points[q as usize]) * 0.5);
                middles.push([p, q]);
                (points.len() - 1) as u32
            });
            open.extend([[p, middle, r], [middle, q, r]]);
        }
        let weld = welded(&points);
        let faces: Vec<[u32; 3]> = done
            .into_iter()
            .filter(|f| {
                let [a, b, c] = f.map(|i| weld[i as usize]);
                a != b && b != c && a != c
            })
            .collect();
        let count = points.len();
        let mut pairs = Vec::new();
        for (k, face) in faces.iter().enumerate() {
            pairs.extend(face.map(|i| (weld[i as usize], k as u32)));
        }
        let around = Links::new(count, &pairs);
        let joined: Vec<[u32; 3]> = faces.iter().map(|f| f.map(|i| weld[i as usize])).collect();
        let rings = rings(&joined, &around);
        let mut pairs: Vec<(u32, u32)> = joined
            .iter()
            .flat_map(|f| [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])])
            .flat_map(|(a, b)| [(a, b), (b, a)])
            .collect();
        pairs.sort_unstable();
        let shared = |a: u32, b: u32| {
            pairs.partition_point(|p| *p <= (a, b)) - pairs.partition_point(|p| *p < (a, b))
        };
        let open = joined
            .iter()
            .map(|f| (0..3).any(|k| shared(f[k], f[(k + 1) % 3]) < 2))
            .collect();
        let mut taken: std::collections::HashMap<[i32; 3], Vec<Vec3>> =
            std::collections::HashMap::new();
        let mut seeds = Vec::new();
        for (i, p) in points.iter().enumerate() {
            let Some(face) = around.of(i).first() else {
                continue;
            };
            let cell = (*p / SEED_GAP).floor().as_ivec3();
            let near = (-1..=1).any(|x| {
                (-1..=1).any(|y| {
                    (-1..=1).any(|z| {
                        taken
                            .get(&[cell.x + x, cell.y + y, cell.z + z])
                            .is_some_and(|l| l.iter().any(|q| q.distance(*p) < SEED_GAP))
                    })
                })
            });
            if !near {
                taken.entry(cell.to_array()).or_default().push(*p);
                seeds.push([i as u32, *face]);
            }
        }
        Self {
            count,
            faces,
            rings,
            seeds,
            open,
            rest: points,
            middles,
        }
    }

    /// Ajoute à `points` les sommets du milieu.
    pub fn complete(&self, points: &mut Vec<Vec3>) {
        for [a, b] in &self.middles {
            points.push((points[*a as usize] + points[*b as usize]) * 0.5);
        }
    }

    /// Normales lissées de la peau dans la pose `points` ; les coutures d'image sont ignorées.
    #[must_use]
    pub fn normals(&self, points: &[Vec3]) -> Vec<Vec3> {
        let weld = welded(points);
        let mut sum = vec![Vec3::ZERO; points.len()];
        for f in &self.faces {
            let [a, b, c] = f.map(|i| points[i as usize]);
            let n = (b - a).cross(c - a);
            for (k, i) in f.iter().enumerate() {
                let (p, q, r) = ([a, b, c][k], [b, c, a][k], [c, a, b][k]);
                sum[weld[*i as usize] as usize] +=
                    n.normalize_or_zero() * (q - p).angle_between(r - p);
            }
        }
        weld.iter()
            .map(|w| sum[*w as usize].normalize_or(Vec3::Y))
            .collect()
    }

    /// Triangle le plus proche de `p`, en les parcourant tous.
    #[must_use]
    pub fn closest(&self, points: &[Vec3], p: Vec3) -> u32 {
        let mut best = (f32::MAX, 0);
        for (k, f) in self.faces.iter().enumerate() {
            let away = nearest(p, f.map(|i| points[i as usize]))
                .0
                .distance_squared(p);
            if away < best.0 {
                best = (away, k as u32);
            }
        }
        best.1
    }
}

/// Premier sommet confondu avec chacun.
fn welded(points: &[Vec3]) -> Vec<u32> {
    let mut known = std::collections::HashMap::new();
    points
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let key = (*p * 2e4).round().as_ivec3().to_array();
            *known.entry(key).or_insert(i as u32)
        })
        .collect()
}

/// Point du triangle le plus proche de `p` et ses coordonnées barycentriques (Ericson, 2005).
#[must_use]
pub fn nearest(p: Vec3, [a, b, c]: [Vec3; 3]) -> (Vec3, Vec3) {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    let at = |v: f32, w: f32| (a + ab * v + ac * w, Vec3::new(1.0 - v - w, v, w));
    if d1 <= 0.0 && d2 <= 0.0 {
        return at(0.0, 0.0);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return at(1.0, 0.0);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return at(d1 / (d1 - d3).max(1e-20), 0.0);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return at(0.0, 1.0);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return at(0.0, d2 / (d2 - d6).max(1e-20));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6)).max(1e-20);
        return at(1.0 - w, w);
    }
    let sum = (va + vb + vc).max(1e-30);
    at(vb / sum, vc / sum)
}

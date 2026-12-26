//! Corps que touche un tissu : ses vrais triangles, avec de quoi retrouver le plus proche sans
//! les parcourir tous.

use glam::{Mat4, Vec3};
use se_render::SkinVertex;

use super::shape::{Links, across, rings};

/// Écart entre deux points de repère sur la peau (m).
const SEED_GAP: f32 = 0.025;
/// Plus long côté d'un triangle (m) : au-delà, un repère serait trop loin de son bord.
const LONGEST: f32 = 0.05;

/// Épaisseur (m) sous laquelle un morceau du modèle en cache un autre.
const HIDDEN: f32 = 0.06;
/// Distance (m) sous laquelle un autre morceau prolonge la peau.
const BESIDE: f32 = 0.03;

/// Forme de la peau, sans sa pose.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Body {
    /// Sommets.
    pub count: usize,
    /// Triangles, face visible dehors.
    pub faces: Vec<[u32; 3]>,
    /// Triangle → triangles qui le touchent, lui compris.
    pub rings: Links,
    /// Pour chaque triangle, celui d'en face de chaque coin, par-delà l'arête (lui-même au bord).
    pub across: Vec<[u32; 3]>,
    /// Sommets repères, répartis sur la peau, et un de leurs triangles.
    pub seeds: Vec<[u32; 2]>,
    /// Triangle au bord d'un trou de la peau.
    pub open: Vec<bool>,
    /// Pose de repos.
    pub rest: Vec<Vec3>,
    /// Normale au repos.
    pub rest_normals: Vec<Vec3>,
    /// Os de chaque sommet.
    pub skin: Vec<SkinVertex>,
}

/// Mélange de plusieurs influences, réduit aux quatre os les plus forts.
fn blend(parts: &[(SkinVertex, f32)]) -> SkinVertex {
    let mut all: Vec<(u32, f32)> = Vec::new();
    for (skin, share) in parts {
        for (joint, weight) in skin.joints.iter().zip(skin.weights) {
            match all.iter_mut().find(|(j, _)| j == joint) {
                Some((_, w)) => *w += weight * share,
                None => all.push((*joint, weight * share)),
            }
        }
    }
    all.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    all.resize(4, (0, 0.0));
    let sum: f32 = all.iter().map(|a| a.1).sum::<f32>().max(1e-9);
    SkinVertex {
        joints: [0, 1, 2, 3].map(|k| all[k].0),
        weights: [0, 1, 2, 3].map(|k| all[k].1 / sum),
    }
}

/// Matrice qui mène un sommet du repos à la pose `bones`.
#[must_use]
pub fn bone_of(skin: &SkinVertex, bones: &[Mat4]) -> Mat4 {
    let mut m = Mat4::ZERO;
    for (joint, weight) in skin.joints.iter().zip(skin.weights) {
        if weight > 0.0 {
            m += bones
                .get(*joint as usize)
                .copied()
                .unwrap_or(Mat4::IDENTITY)
                * weight;
        }
    }
    m
}

impl Body {
    /// Peau de triangles `faces`, dans sa pose de repos `rest`, que mènent les os de `skin`. Les
    /// sommets confondus restent distincts ; un grand triangle est partagé.
    #[must_use]
    pub fn new(rest: &[Vec3], faces: &[[u32; 3]], skin: &[SkinVertex]) -> Self {
        let mut points = rest.to_vec();
        let mut skin = skin.to_vec();
        skin.resize(
            rest.len(),
            SkinVertex {
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            },
        );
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
                skin.push(blend(&[(skin[p as usize], 0.5), (skin[q as usize], 0.5)]));
                (points.len() - 1) as u32
            });
            open.extend([[p, middle, r], [middle, q, r]]);
        }
        let weld = welded(&points);
        let (done, joined) = outer(&points, &weld, done);
        let (faces, beside): (Vec<[u32; 3]>, Vec<bool>) = (done.into_iter().zip(joined))
            .filter(|(f, _)| {
                let [a, b, c] = f.map(|i| weld[i as usize]);
                a != b && b != c && a != c
            })
            .unzip();
        let count = points.len();
        let mut pairs = Vec::new();
        for (k, face) in faces.iter().enumerate() {
            pairs.extend(face.map(|i| (weld[i as usize], k as u32)));
        }
        let around = Links::new(count, &pairs);
        let joined: Vec<[u32; 3]> = faces.iter().map(|f| f.map(|i| weld[i as usize])).collect();
        let rings = rings(&joined, &around);
        let across = across(&joined, &rings);
        let mut pairs: Vec<(u32, u32)> = joined
            .iter()
            .flat_map(|f| [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])])
            .flat_map(|(a, b)| [(a, b), (b, a)])
            .collect();
        pairs.sort_unstable();
        let shared = |a: u32, b: u32| {
            pairs.partition_point(|p| *p <= (a, b)) - pairs.partition_point(|p| *p < (a, b))
        };
        let open = (joined.iter().zip(&beside))
            .map(|(f, beside)| !beside && (0..3).any(|k| shared(f[k], f[(k + 1) % 3]) < 2))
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
        let rest_normals = smooth(&points, &faces);
        Self {
            rest_normals,
            skin,
            count,
            faces,
            rings,
            across,
            seeds,
            open,
            rest: points,
        }
    }

    /// Peau et normales dans la pose `bones`.
    #[must_use]
    pub fn posed(&self, bones: &[Mat4]) -> (Vec<Vec3>, Vec<Vec3>) {
        self.skin
            .iter()
            .zip(self.rest.iter().zip(&self.rest_normals))
            .map(|(skin, (p, n))| {
                let m = bone_of(skin, bones);
                (
                    m.transform_point3(*p),
                    m.transform_vector3(*n).normalize_or(Vec3::Y),
                )
            })
            .unzip()
    }

    /// Os qu'un point `p` posé près de la peau au repos partage avec elle.
    #[must_use]
    pub fn lend(&self, p: Vec3) -> SkinVertex {
        self.lend_in(&self.rest, p)
    }

    /// Même chose quand la peau est en `points`.
    #[must_use]
    pub fn lend_in(&self, points: &[Vec3], p: Vec3) -> SkinVertex {
        let Some(face) = self.faces.get(self.closest(points, p) as usize) else {
            return SkinVertex {
                joints: [0; 4],
                weights: [1.0, 0.0, 0.0, 0.0],
            };
        };
        let ids = face.map(|i| i as usize);
        let bary = nearest(p, ids.map(|i| points[i])).1.to_array();
        blend(&[0, 1, 2].map(|k| (self.skin[ids[k]], bary[k])))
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

/// Morceau du modèle auquel appartient chaque triangle.
pub(super) fn groups(points: &[Vec3], faces: &[[u32; 3]]) -> Vec<u32> {
    joined_groups(&welded(points), faces)
}

fn joined_groups(weld: &[u32], faces: &[[u32; 3]]) -> Vec<u32> {
    fn top(group: &mut [u32], mut i: u32) -> u32 {
        while group[i as usize] != i {
            group[i as usize] = group[group[i as usize] as usize];
            i = group[i as usize];
        }
        i
    }
    let mut group: Vec<u32> = (0..weld.len() as u32).collect();
    for f in faces {
        let a = top(&mut group, weld[f[0] as usize]);
        for i in &f[1..] {
            let b = top(&mut group, weld[*i as usize]);
            group[b as usize] = a;
        }
    }
    faces
        .iter()
        .map(|f| top(&mut group, weld[f[0] as usize]))
        .collect()
}

/// Retire les triangles cachés sous un autre morceau du modèle : la peau sous un short, le haut
/// d'un bras dans l'épaule. Le tissu ne touche que ce qui se voit. Dit aussi quels triangles
/// restants ont un autre morceau tout près : la peau continue là, même au bord de l'un.
fn outer(points: &[Vec3], weld: &[u32], faces: Vec<[u32; 3]>) -> (Vec<[u32; 3]>, Vec<bool>) {
    let groups = joined_groups(weld, &faces);
    if groups.windows(2).all(|g| g[0] == g[1]) {
        let alone = vec![false; faces.len()];
        return (faces, alone);
    }
    let corners = |f: &[u32; 3]| f.map(|i| points[i as usize]);
    let cell = |p: Vec3| (p / HIDDEN).floor().as_ivec3();
    let mut near: std::collections::HashMap<[i32; 3], Vec<u32>> = std::collections::HashMap::new();
    for (k, f) in faces.iter().enumerate() {
        let [a, b, c] = corners(f);
        near.entry(cell((a + b + c) / 3.0).to_array())
            .or_default()
            .push(k as u32);
    }
    let beside = |k: usize| {
        let [a, b, c] = corners(&faces[k]);
        let p = (a + b + c) / 3.0;
        let at = cell(p);
        let mut best = (HIDDEN * HIDDEN, 1.0);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let list = near.get(&[at.x + x, at.y + y, at.z + z]);
                    for &other in list.into_iter().flatten() {
                        if groups[other as usize] == groups[k] {
                            continue;
                        }
                        let [u, v, w] = corners(&faces[other as usize]);
                        let close = nearest(p, [u, v, w]).0;
                        let away = close.distance_squared(p);
                        if away < best.0 {
                            best = (away, (p - close).dot((v - u).cross(w - u)));
                        }
                    }
                }
            }
        }
        best
    };
    (0..faces.len())
        .map(|k| (faces[k], beside(k)))
        .filter(|(_, (_, height))| *height >= 0.0)
        .map(|(f, (away, _))| (f, away < BESIDE * BESIDE))
        .unzip()
}

/// Normales lissées ; les coutures d'image sont ignorées.
pub(super) fn smooth(points: &[Vec3], faces: &[[u32; 3]]) -> Vec<Vec3> {
    let weld = welded(points);
    let mut sum = vec![Vec3::ZERO; points.len()];
    for f in faces {
        let [a, b, c] = f.map(|i| points[i as usize]);
        let n = (b - a).cross(c - a).normalize_or_zero();
        for (k, i) in f.iter().enumerate() {
            let (p, q, r) = ([a, b, c][k], [b, c, a][k], [c, a, b][k]);
            sum[weld[*i as usize] as usize] += n * (q - p).angle_between(r - p);
        }
    }
    weld.iter()
        .map(|w| sum[*w as usize].normalize_or(Vec3::Y))
        .collect()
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

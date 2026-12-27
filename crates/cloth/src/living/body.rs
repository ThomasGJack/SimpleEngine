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
/// Largeur (m) de la pente qui monte vers le bord d'un morceau posé sur la peau.
const SLOPE: f32 = 0.04;
/// Part d'un coin sous laquelle un point est sur l'arête d'en face.
pub(super) const RIM: f32 = 1e-4;
/// Bit de [`Body::open`] : un autre morceau du modèle continue la peau.
pub(super) const JOINED: u32 = 8;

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
    /// Arêtes de chaque triangle au bord d'un trou de la peau : le bit `k` est celle d'en face du
    /// coin `k`. Le bit [`JOINED`] dit qu'un autre morceau du modèle continue la peau ici.
    pub open: Vec<u32>,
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
        lean(&mut points, &weld, &joined);
        let open = (rims(&joined).into_iter().zip(&beside))
            .map(|(open, beside)| if *beside { JOINED } else { open })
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

    /// Le point de coordonnées `bary` du triangle `face` est-il au bord d'un trou ? Au-delà, il n'y
    /// a pas de peau.
    #[must_use]
    pub fn at_rim(&self, face: u32, bary: Vec3) -> bool {
        on_rim(self.open[face as usize], bary)
    }

    /// Un autre morceau du modèle continue-t-il la peau au triangle `face` ?
    #[must_use]
    pub fn joined(&self, face: u32) -> bool {
        self.open[face as usize] & JOINED != 0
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

/// Fait monter la peau jusqu'au bord du morceau qui la recouvre : posé sur la marche d'un ourlet,
/// le tissu fait une pente et ne se plie pas dans l'angle.
fn lean(points: &mut [Vec3], weld: &[u32], joined: &[[u32; 3]]) {
    let mut part = vec![u32::MAX; points.len()];
    for (f, group) in joined.iter().zip(joined_groups(weld, joined)) {
        for i in f {
            part[*i as usize] = group;
        }
    }
    let mut edges = Vec::new();
    for (f, open) in joined.iter().zip(rims(joined)) {
        for k in (0..3).filter(|k| open >> k & 1 == 1) {
            edges.push([f[(k + 1) % 3], f[(k + 2) % 3]]);
        }
    }
    if edges.is_empty() {
        return;
    }
    let normals = smooth(points, joined);
    let mut lifts = vec![Vec3::ZERO; points.len()];
    for i in (0..points.len()).filter(|i| part[*i] != u32::MAX) {
        let (p, n) = (points[i], normals[i]);
        let mut most = 0.0f32;
        for [a, b] in &edges {
            if part[*a as usize] == part[i] || normals[*a as usize].dot(n) < 0.5 {
                continue;
            }
            let (a, b) = (points[*a as usize] - p, points[*b as usize] - p);
            let (flat_a, flat_b) = (a - n * a.dot(n), b - n * b.dot(n));
            let along = flat_b - flat_a;
            let t = (-flat_a.dot(along) / along.length_squared().max(1e-12)).clamp(0.0, 1.0);
            let up = a.lerp(b, t).dot(n);
            let far = (flat_a + along * t).length();
            if (0.0..BESIDE).contains(&up) && far < SLOPE {
                most = most.max(up * (1.0 - far / SLOPE));
            }
        }
        lifts[i] = n * most;
    }
    for (p, i) in points.iter_mut().zip(weld) {
        *p += lifts[*i as usize];
    }
}

/// Arêtes de chaque triangle qu'aucun autre ne partage : le bit `k` est celle d'en face du coin
/// `k`.
fn rims(faces: &[[u32; 3]]) -> Vec<u32> {
    let edge = |f: &[u32; 3], k: usize| {
        let (a, b) = (f[(k + 1) % 3], f[(k + 2) % 3]);
        (a.min(b), a.max(b))
    };
    let mut edges: Vec<_> = (faces.iter())
        .flat_map(|f| (0..3).map(move |k| edge(f, k)))
        .collect();
    edges.sort_unstable();
    let shared = |e| edges.partition_point(|p| *p <= e) - edges.partition_point(|p| *p < e);
    let bit = |f: &[u32; 3], k: usize| u32::from(shared(edge(f, k)) < 2) << k;
    faces
        .iter()
        .map(|f| bit(f, 0) | bit(f, 1) | bit(f, 2))
        .collect()
}

/// Le point de coordonnées `bary` d'un triangle est-il sur l'une de ses arêtes `open` ?
fn on_rim(open: u32, bary: Vec3) -> bool {
    (0..3).any(|k| open >> k & 1 == 1 && bary[k] <= RIM)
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
    let open = rims(&(faces.iter().map(|f| f.map(|i| weld[i as usize]))).collect::<Vec<_>>());
    let normals = smooth(points, &faces);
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
        let out = (b - a).cross(c - a);
        let mut best = (HIDDEN * HIDDEN, 1.0, false);
        for x in -1..=1 {
            for y in -1..=1 {
                for z in -1..=1 {
                    let list = near.get(&[at.x + x, at.y + y, at.z + z]);
                    for &other in list.into_iter().flatten() {
                        if groups[other as usize] == groups[k] {
                            continue;
                        }
                        let [u, v, w] = corners(&faces[other as usize]);
                        let (close, bary) = nearest(p, [u, v, w]);
                        let away = close.distance_squared(p);
                        if away < best.0 {
                            // Sous l'ourlet d'un short ou au bout d'un poignet, la peau se voit.
                            let past = on_rim(open[other as usize], bary);
                            let facing = (v - u).cross(w - u);
                            // Sur une arête, la normale d'une seule face se tromperait de côté.
                            let normal: Vec3 = (0..3)
                                .map(|c| normals[faces[other as usize][c] as usize] * bary[c])
                                .sum();
                            let height = if past { 1.0 } else { (p - close).dot(normal) };
                            // Un poignet près de la hanche ne la continue pas : il lui fait face.
                            best = (away, height, facing.dot(out) > 0.0);
                        }
                    }
                }
            }
        }
        best
    };
    (0..faces.len())
        .map(|k| (faces[k], beside(k)))
        .filter(|(_, (_, height, _))| *height >= 0.0)
        .map(|(f, (away, _, along))| (f, along && away < BESIDE * BESIDE))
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
pub(super) fn welded(points: &[Vec3]) -> Vec<u32> {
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

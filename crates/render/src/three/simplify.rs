//! Phase 92 — Tamis 2 : simplification des maillages par contraction d'arêtes (métrique
//! d'erreur quadrique de Garland et Heckbert) et chaîne de niveaux de détail d'un modèle.
//!
//! Un sommet est retiré en le contractant sur un voisin ; le coût d'une contraction est la
//! somme des distances au carré du point gardé aux plans des triangles d'origine des deux
//! sommets. Les sommets sur une couture (même position, normales ou UV différentes) et sur un
//! bord ouvert ne sont jamais retirés : la silhouette et le placage des textures restent en
//! place. Les contractions qui retourneraient un triangle sont refusées.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use glam::{DVec3, Vec3};

use super::model::{MeshData, ModelData};

/// Un niveau de détail d'un modèle : ses maillages simplifiés et l'erreur géométrique
/// (en mètres, dans le repère du modèle) commise par rapport au modèle complet.
#[derive(Debug, Clone, PartialEq)]
pub struct LodLevel {
    /// Maillages simplifiés (même matériaux que le modèle).
    pub meshes: Vec<MeshData>,
    /// Écart maximal estimé avec le modèle complet, en mètres.
    pub error: f32,
}

/// Réglages de la génération des niveaux de détail.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodBuild {
    /// Nombre maximal de niveaux simplifiés (en plus du modèle complet).
    pub max_levels: usize,
    /// Part des triangles gardée d'un niveau au suivant (0,5 = moitié).
    pub ratio: f32,
    /// Un modèle de moins de triangles que ce seuil n'a pas de niveaux simplifiés.
    pub min_triangles: usize,
}

impl Default for LodBuild {
    fn default() -> Self {
        Self {
            max_levels: 4,
            ratio: 0.5,
            min_triangles: 96,
        }
    }
}

/// Génère les niveaux de détail de `model` (vide si le modèle est animé, a des blend shapes
/// ou est déjà très simple). Un modèle livré avec ses niveaux garde les siens. Chaque niveau part du précédent ; la génération s'arrête quand
/// un niveau ne retire presque plus rien.
#[must_use]
pub fn build_lods(model: &ModelData, build: LodBuild) -> Vec<LodLevel> {
    if !model.lods.is_empty() {
        return model.lods.clone();
    }
    let animated = model
        .meshes
        .iter()
        .any(|m| !m.skin.is_empty() || !m.morph_targets.is_empty());
    if animated || model.triangle_count() < build.min_triangles {
        return Vec::new();
    }
    let mut levels: Vec<LodLevel> = Vec::new();
    let mut current: Vec<MeshData> = model.meshes.clone();
    let mut error = 0.0_f32;
    let mut triangles = model.triangle_count();
    for _ in 0..build.max_levels {
        let mut next = Vec::with_capacity(current.len());
        let mut level_error = 0.0_f32;
        for mesh in &current {
            let target = ((mesh.indices.len() / 3) as f32 * build.ratio) as usize;
            let (simplified, e) = simplify_mesh(mesh, target, f32::INFINITY);
            level_error = level_error.max(e);
            if !simplified.indices.is_empty() {
                next.push(simplified);
            }
        }
        let count: usize = next.iter().map(|m| m.indices.len() / 3).sum();
        // Moins de 15 % de triangles en moins : les coutures bloquent, on s'arrête.
        if next.is_empty() || count as f32 > triangles as f32 * 0.85 {
            break;
        }
        error += level_error;
        levels.push(LodLevel {
            meshes: next.clone(),
            error,
        });
        triangles = count;
        current = next;
        if triangles < 16 {
            break;
        }
    }
    levels
}

/// Quadrique symétrique 4×4 (10 coefficients) : somme de plans `ax + by + cz + d = 0`.
#[derive(Debug, Clone, Copy, Default)]
struct Quadric([f64; 10]);

impl Quadric {
    fn plane(n: DVec3, d: f64) -> Self {
        let (a, b, c) = (n.x, n.y, n.z);
        Self([
            a * a,
            a * b,
            a * c,
            a * d,
            b * b,
            b * c,
            b * d,
            c * c,
            c * d,
            d * d,
        ])
    }

    fn add(&mut self, o: &Self) {
        for (x, y) in self.0.iter_mut().zip(o.0) {
            *x += y;
        }
    }

    fn sum(&self, o: &Self) -> Self {
        let mut s = *self;
        s.add(o);
        s
    }

    /// Somme des distances au carré de `p` aux plans.
    fn error(&self, p: DVec3) -> f64 {
        let q = &self.0;
        let (x, y, z) = (p.x, p.y, p.z);
        let e = q[0] * x * x
            + 2.0 * q[1] * x * y
            + 2.0 * q[2] * x * z
            + 2.0 * q[3] * x
            + q[4] * y * y
            + 2.0 * q[5] * y * z
            + 2.0 * q[6] * y
            + q[7] * z * z
            + 2.0 * q[8] * z
            + q[9];
        e.max(0.0)
    }
}

/// Contraction candidate : retirer `from` en le fusionnant sur `to`.
#[derive(Debug, Clone, Copy)]
struct Candidate {
    cost: f64,
    from: u32,
    to: u32,
    stamp: u32,
}

impl PartialEq for Candidate {
    fn eq(&self, other: &Self) -> bool {
        self.cost == other.cost
    }
}

impl Eq for Candidate {}

impl PartialOrd for Candidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Candidate {
    // Tas min : le coût le plus faible sort en premier.
    fn cmp(&self, other: &Self) -> Ordering {
        other.cost.total_cmp(&self.cost)
    }
}

/// Simplifie `mesh` jusqu'à `target` triangles au plus, sans dépasser `max_error` mètres
/// d'écart. Renvoie le maillage et l'écart estimé (racine du plus grand coût accepté).
#[must_use]
pub fn simplify_mesh(mesh: &MeshData, target: usize, max_error: f32) -> (MeshData, f32) {
    let tri_count = mesh.indices.len() / 3;
    if tri_count <= target.max(1) || !mesh.skin.is_empty() || !mesh.morph_targets.is_empty() {
        return (mesh.clone(), 0.0);
    }
    // Sommets soudés par position : les attributs (normale, UV) restent par « coin ».
    let mut weld: HashMap<[u32; 3], u32> = HashMap::new();
    let mut positions: Vec<DVec3> = Vec::new();
    let pos_of: Vec<u32> = mesh
        .vertices
        .iter()
        .map(|v| {
            // `+ 0.0` : -0 et +0 sont la même position.
            let key = v.position.map(|x| (x + 0.0).to_bits());
            *weld.entry(key).or_insert_with(|| {
                positions.push(Vec3::from(v.position).as_dvec3());
                (positions.len() - 1) as u32
            })
        })
        .collect();
    let n = positions.len();
    // Nombre de coins distincts par position : plus d'un = couture, sommet bloqué.
    let mut corner: Vec<u32> = vec![u32::MAX; n];
    let mut locked = vec![false; n];
    for (attr, &p) in pos_of.iter().enumerate() {
        let c = &mut corner[p as usize];
        if *c == u32::MAX {
            *c = attr as u32;
        } else if mesh.vertices[*c as usize] != mesh.vertices[attr] {
            locked[p as usize] = true;
        }
    }
    let mut tris: Vec<[u32; 3]> = mesh
        .indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| [t[0], t[1], t[2]])
        .filter(|t| t.iter().all(|&i| (i as usize) < pos_of.len()))
        // Triangles dégénérés (deux coins au même endroit) : retirés d'emblée.
        .filter(|t| {
            let [a, b, c] = t.map(|i| pos_of[i as usize]);
            a != b && b != c && a != c
        })
        .collect();
    let pos = |a: u32| pos_of[a as usize];
    // Bords ouverts : arêtes (par position) d'un seul triangle.
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    for t in &tris {
        for k in 0..3 {
            let (a, b) = (pos(t[k]), pos(t[(k + 1) % 3]));
            *edges.entry((a.min(b), a.max(b))).or_default() += 1;
        }
    }
    for (&(a, b), &count) in &edges {
        if count == 1 {
            locked[a as usize] = true;
            locked[b as usize] = true;
        }
    }
    // Quadriques et triangles autour de chaque position.
    let mut quadrics = vec![Quadric::default(); n];
    let mut around: Vec<Vec<u32>> = vec![Vec::new(); n];
    for (ti, t) in tris.iter().enumerate() {
        let [a, b, c] = t.map(|i| positions[pos(i) as usize]);
        let normal = (b - a).cross(c - a);
        let len = normal.length();
        if len > 1e-12 {
            let nn = normal / len;
            let q = Quadric::plane(nn, -nn.dot(a));
            for &i in t {
                quadrics[pos(i) as usize].add(&q);
            }
        }
        for &i in t {
            around[pos(i) as usize].push(ti as u32);
        }
    }
    let mut alive = vec![true; tris.len()];
    let mut stamp = vec![0_u32; n];
    let mut removed = vec![false; n];
    let mut heap = BinaryHeap::new();
    let push_edges = |v: u32,
                      heap: &mut BinaryHeap<Candidate>,
                      tris: &[[u32; 3]],
                      alive: &[bool],
                      around: &[Vec<u32>],
                      quadrics: &[Quadric],
                      locked: &[bool],
                      stamp: &[u32]| {
        for &ti in &around[v as usize] {
            if !alive[ti as usize] {
                continue;
            }
            for &corner in &tris[ti as usize] {
                let w = pos_of[corner as usize];
                if w == v {
                    continue;
                }
                let q = quadrics[v as usize].sum(&quadrics[w as usize]);
                for (from, to) in [(v, w), (w, v)] {
                    if locked[from as usize] {
                        continue;
                    }
                    heap.push(Candidate {
                        cost: q.error(positions[to as usize]),
                        from,
                        to,
                        stamp: stamp[from as usize] ^ (stamp[to as usize] << 16),
                    });
                }
            }
        }
    };
    for v in 0..n as u32 {
        push_edges(
            v, &mut heap, &tris, &alive, &around, &quadrics, &locked, &stamp,
        );
    }
    let max_cost = f64::from(max_error) * f64::from(max_error);
    let mut live = tris.len();
    let mut worst = 0.0_f64;
    while live > target {
        let Some(c) = heap.pop() else {
            break;
        };
        let (u, v) = (c.from as usize, c.to as usize);
        if removed[u] || removed[v] || c.stamp != (stamp[u] ^ (stamp[v] << 16)) {
            continue;
        }
        if c.cost > max_cost {
            break;
        }
        // Coin de `v` à utiliser à la place de celui de `u` : unique parmi les triangles
        // communs (sinon contraction le long d'une couture, refusée).
        let mut shared_corner = None;
        let mut ambiguous = false;
        let mut adjacent = false;
        for &ti in &around[u] {
            if !alive[ti as usize] {
                continue;
            }
            let t = tris[ti as usize];
            if let Some(&cv) = t.iter().find(|&&i| pos_of[i as usize] as usize == v) {
                adjacent = true;
                match shared_corner {
                    None => shared_corner = Some(cv),
                    Some(prev) if mesh.vertices[prev as usize] != mesh.vertices[cv as usize] => {
                        ambiguous = true;
                    }
                    Some(_) => {}
                }
            }
        }
        let Some(new_corner) = shared_corner.filter(|_| adjacent && !ambiguous) else {
            continue;
        };
        // Condition de lien : les voisins communs de `u` et `v` sont exactement les
        // troisièmes sommets de leurs triangles communs (sinon la surface se replierait).
        let ring = |x: usize| {
            let mut r: Vec<u32> = around[x]
                .iter()
                .filter(|&&ti| alive[ti as usize])
                .flat_map(|&ti| tris[ti as usize].map(|i| pos_of[i as usize]))
                .filter(|&w| w as usize != x)
                .collect();
            r.sort_unstable();
            r.dedup();
            r
        };
        let (ru, rv) = (ring(u), ring(v));
        let common = ru.iter().filter(|w| rv.binary_search(w).is_ok()).count();
        let shared = around[u]
            .iter()
            .filter(|&&ti| {
                alive[ti as usize]
                    && tris[ti as usize]
                        .iter()
                        .any(|&i| pos_of[i as usize] as usize == v)
            })
            .count();
        if common != shared {
            continue;
        }
        // Refus si un triangle restant se retourne ou devient une aiguille.
        let target_pos = positions[v];
        let mut flips = false;
        for &ti in &around[u] {
            if !alive[ti as usize] {
                continue;
            }
            let t = tris[ti as usize];
            if t.iter().any(|&i| pos_of[i as usize] as usize == v) {
                continue;
            }
            let p = t.map(|i| positions[pos_of[i as usize] as usize]);
            let q = t.map(|i| {
                if pos_of[i as usize] as usize == u {
                    target_pos
                } else {
                    positions[pos_of[i as usize] as usize]
                }
            });
            let before = (p[1] - p[0]).cross(p[2] - p[0]);
            let after = (q[1] - q[0]).cross(q[2] - q[0]);
            let (lb, la) = (before.length(), after.length());
            if la < 1e-12 || lb < 1e-12 || before.dot(after) < 0.2 * lb * la {
                flips = true;
                break;
            }
        }
        if flips {
            continue;
        }
        // Contraction.
        let moved: Vec<u32> = around[u].clone();
        for &ti in &moved {
            let t = &mut tris[ti as usize];
            if !alive[ti as usize] {
                continue;
            }
            if t.iter().any(|&i| pos_of[i as usize] as usize == v) {
                alive[ti as usize] = false;
                live -= 1;
                continue;
            }
            for i in t.iter_mut() {
                if pos_of[*i as usize] as usize == u {
                    *i = new_corner;
                }
            }
            around[v].push(ti);
        }
        around[u].clear();
        removed[u] = true;
        let qu = quadrics[u];
        quadrics[v].add(&qu);
        stamp[v] = stamp[v].wrapping_add(1);
        worst = worst.max(c.cost);
        around[v].retain(|&ti| alive[ti as usize]);
        push_edges(
            v as u32, &mut heap, &tris, &alive, &around, &quadrics, &locked, &stamp,
        );
    }
    // Maillage compacté : seuls les coins encore utilisés.
    let mut remap = vec![u32::MAX; mesh.vertices.len()];
    let mut out = MeshData {
        name: mesh.name.clone(),
        vertices: Vec::new(),
        indices: Vec::with_capacity(live * 3),
        material: mesh.material,
        skin: Vec::new(),
        morph_targets: Vec::new(),
        detail: Vec::new(),
    };
    for (ti, t) in tris.iter().enumerate() {
        if !alive[ti] {
            continue;
        }
        for &i in t {
            let r = &mut remap[i as usize];
            if *r == u32::MAX {
                *r = out.vertices.len() as u32;
                out.vertices.push(mesh.vertices[i as usize]);
                if let Some(d) = mesh.detail.get(i as usize) {
                    out.detail.push(*d);
                }
            }
            out.indices.push(*r);
        }
    }
    (out, worst.sqrt() as f32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::model::Vertex3d;

    /// Sphère UV lisse (sans couture de normales), `rings` × `segments`.
    fn sphere(rings: u32, segments: u32) -> MeshData {
        let mut vertices = Vec::new();
        for r in 0..=rings {
            let theta = std::f32::consts::PI * r as f32 / rings as f32;
            for s in 0..segments {
                let phi = std::f32::consts::TAU * s as f32 / segments as f32;
                let n = match r {
                    0 => Vec3::Y,
                    r if r == rings => Vec3::NEG_Y,
                    _ => Vec3::new(
                        theta.sin() * phi.cos(),
                        theta.cos(),
                        theta.sin() * phi.sin(),
                    ),
                };
                vertices.push(Vertex3d {
                    position: n.to_array(),
                    normal: n.to_array(),
                    uv: [0.0, 0.0],
                });
            }
        }
        let mut indices = Vec::new();
        for r in 0..rings {
            for s in 0..segments {
                let a = r * segments + s;
                let b = r * segments + (s + 1) % segments;
                let c = a + segments;
                let d = b + segments;
                indices.extend([a, c, b, b, c, d]);
            }
        }
        MeshData {
            name: "sphère".into(),
            vertices,
            indices,
            material: 0,
            skin: Vec::new(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        }
    }

    #[test]
    fn sphere_halves_and_stays_round() {
        let mesh = sphere(24, 48);
        let before = mesh.indices.len() / 3;
        let (out, error) = simplify_mesh(&mesh, before / 4, f32::INFINITY);
        let after = out.indices.len() / 3;
        assert!(after <= before / 4 + 2, "{after} triangles sur {before}");
        assert!(after > before / 8, "trop simplifié : {after}");
        assert!(error < 0.2, "erreur {error}");
        // Tous les sommets restent sur la sphère (rayon 1) à l'erreur près.
        for v in &out.vertices {
            let r = Vec3::from(v.position).length();
            assert!((r - 1.0).abs() < 0.01, "rayon {r}");
        }
        // Le volume reste fermé : chaque arête est partagée par deux triangles.
        let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
        for t in out.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let a = out.vertices[t[k] as usize].position.map(f32::to_bits);
                let b = out.vertices[t[(k + 1) % 3] as usize]
                    .position
                    .map(f32::to_bits);
                let (a, b) = (
                    a[0] ^ a[1].rotate_left(11) ^ a[2].rotate_left(22),
                    b[0] ^ b[1].rotate_left(11) ^ b[2].rotate_left(22),
                );
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let bad: Vec<u32> = edges.values().copied().filter(|&c| c != 2).collect();
        assert!(
            bad.is_empty(),
            "maillage ouvert : {} arêtes sur {} : {:?}",
            bad.len(),
            edges.len(),
            &bad[..bad.len().min(10)]
        );
    }

    #[test]
    fn seams_and_borders_are_kept() {
        // Un cube a une couture à chaque coin : rien ne bouge.
        let cube = ModelData::cube(1.0, [1.0; 4]);
        let mesh = &cube.meshes[0];
        let (out, error) = simplify_mesh(mesh, 2, f32::INFINITY);
        assert_eq!(out.indices.len(), mesh.indices.len());
        assert_eq!(error, 0.0);
        // Un plan subdivisé garde ses quatre coins et son contour.
        let mut plane = sphere(1, 4);
        plane.indices.clear();
        let mut vertices = Vec::new();
        for z in 0..=8 {
            for x in 0..=8 {
                vertices.push(Vertex3d {
                    position: [x as f32, 0.0, z as f32],
                    normal: [0.0, 1.0, 0.0],
                    uv: [0.0, 0.0],
                });
            }
        }
        for z in 0..8 {
            for x in 0..8 {
                let a = z * 9 + x;
                plane
                    .indices
                    .extend([a, a + 9, a + 1, a + 1, a + 9, a + 10]);
            }
        }
        plane.vertices = vertices;
        let (out, error) = simplify_mesh(&plane, 8, f32::INFINITY);
        assert!(out.indices.len() / 3 < 128, "plan non simplifié");
        assert!(error < 1e-4, "un plan reste plan : {error}");
        let border = out
            .vertices
            .iter()
            .filter(|v| v.position[0] == 0.0 || v.position[0] == 8.0)
            .count();
        assert!(
            border >= 18,
            "contour perdu : {border} sommets sur les bords x"
        );
    }

    #[test]
    fn model_gets_a_chain_with_growing_error() {
        let mut model = ModelData::cube(1.0, [1.0; 4]);
        model.meshes = vec![sphere(32, 64)];
        let levels = build_lods(&model, LodBuild::default());
        assert!(levels.len() >= 3, "{} niveaux", levels.len());
        let mut last = model.triangle_count();
        let mut last_error = 0.0;
        for level in &levels {
            let count: usize = level.meshes.iter().map(|m| m.indices.len() / 3).sum();
            assert!(count < last);
            assert!(level.error >= last_error);
            last = count;
            last_error = level.error;
        }
        // Le cube seul est trop simple pour avoir des niveaux.
        assert!(build_lods(&ModelData::cube(1.0, [1.0; 4]), LodBuild::default()).is_empty());
    }
}

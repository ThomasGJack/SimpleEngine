//! Surface d'un objet : triangles rangés dans un arbre de boîtes, distance et rayons.
//!
//! La distance n'a pas de signe : elle marche donc aussi sur une feuille sans épaisseur, un
//! verre ouvert ou un modèle troué. La main ne traverse pas parce qu'elle avance toujours de
//! moins que la distance mesurée.

use std::sync::atomic::AtomicU32;
use std::sync::atomic::Ordering::Relaxed;

use glam::{Mat4, Vec3};

/// Triangles d'une feuille de l'arbre au plus.
const LEAF: usize = 4;

#[derive(Debug, Clone, Copy)]
struct Node {
    low: Vec3,
    high: Vec3,
    /// Premier triangle, ou premier des deux enfants.
    first: u32,
    /// Triangles de la feuille ; 0 pour un nœud à deux enfants.
    count: u32,
}

/// Point d'une surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// Distance.
    pub distance: f32,
    /// Point de la surface.
    pub at: Vec3,
    /// Triangle.
    pub triangle: usize,
}

/// Surface d'un objet, en mètres.
#[derive(Debug, Clone, Default)]
pub struct Mesh {
    triangles: Vec<[Vec3; 3]>,
    nodes: Vec<Node>,
    field: Field,
}

/// Distances à la surface aux nœuds d'une grille, calculées à la première lecture. Loin de
/// l'objet, elles suffisent ; près de lui, seule la distance exacte compte.
#[derive(Debug, Default)]
struct Field {
    low: Vec3,
    /// Nœuds par mètre.
    per_meter: f32,
    size: [u32; 3],
    /// Distance (m), en bits ; [`UNKNOWN`] : pas encore calculée.
    nodes: Vec<AtomicU32>,
}

const UNKNOWN: u32 = u32::MAX;
/// Écart entre deux nœuds de la grille au moins (m).
const PITCH: f32 = 0.004;
/// Nœuds de la grille au plus, à peu près.
const NODES: f32 = 60_000.0;
/// Marge autour de l'objet (m) : les doigts en approche y passent.
const MARGIN: f32 = 0.05;
/// Au-delà de cette distance (m), la grille répond.
const FAR: f32 = 0.018;
/// Plus grande distance rangée dans la grille (m).
const MOST: f32 = 0.08;

impl Clone for Field {
    fn clone(&self) -> Self {
        let nodes = self.nodes.iter();
        Self {
            nodes: nodes.map(|n| n.load(Relaxed).into()).collect(),
            ..*self
        }
    }
}

impl Field {
    fn new(low: Vec3, high: Vec3) -> Self {
        let (low, high) = (low - MARGIN, high + MARGIN);
        let edge = high - low;
        let per_meter = (NODES / edge.element_product()).cbrt().min(1.0 / PITCH);
        let size = (edge * per_meter).ceil().as_uvec3() + 2;
        let count = size.x as usize * size.y as usize * size.z as usize;
        // Trop lâche, elle ne dirait plus rien de juste.
        let count = if per_meter > 50.0 { count } else { 0 };
        Self {
            low,
            per_meter,
            size: size.to_array(),
            nodes: (0..count).map(|_| UNKNOWN.into()).collect(),
        }
    }
}

impl Mesh {
    /// Range des triangles.
    ///
    /// # Errors
    /// Aucun triangle utilisable.
    pub fn new(triangles: impl IntoIterator<Item = [Vec3; 3]>) -> Result<Self, String> {
        let mut kept: Vec<[Vec3; 3]> = triangles
            .into_iter()
            .filter(|t| t.iter().all(|p| p.is_finite()) && area(t) > 1e-12)
            .collect();
        if kept.is_empty() {
            return Err("objet sans triangle : rien à saisir".to_owned());
        }
        let mut nodes = Vec::with_capacity(kept.len());
        nodes.push(Node {
            low: Vec3::ZERO,
            high: Vec3::ZERO,
            first: 0,
            count: 0,
        });
        let count = kept.len();
        build(&mut kept, &mut nodes, 0, 0, count);
        Ok(Self {
            field: Field::new(nodes[0].low, nodes[0].high),
            triangles: kept,
            nodes,
        })
    }

    /// Triangles d'un `.glb`, mis à l'échelle `scale`.
    ///
    /// # Errors
    /// Fichier illisible ou sans triangle.
    pub fn from_glb(bytes: &[u8], scale: Vec3) -> Result<Self, String> {
        let gltf = gltf::Gltf::from_slice(bytes).map_err(|e| format!("modèle illisible : {e}"))?;
        let blob = gltf.blob.as_deref().unwrap_or_default();
        let mut out = Vec::new();
        let scene = gltf.default_scene().or_else(|| gltf.scenes().next());
        let mut stack: Vec<(gltf::Node<'_>, Mat4)> = scene
            .iter()
            .flat_map(gltf::Scene::nodes)
            .map(|n| (n, Mat4::from_scale(scale)))
            .collect();
        while let Some((node, above)) = stack.pop() {
            let place = above * Mat4::from_cols_array_2d(&node.transform().matrix());
            for primitive in node.mesh().iter().flat_map(gltf::Mesh::primitives) {
                if primitive.mode() != gltf::mesh::Mode::Triangles {
                    continue;
                }
                let reader = primitive.reader(|b| (b.index() == 0).then_some(blob));
                let Some(points) = reader.read_positions() else {
                    continue;
                };
                let points: Vec<Vec3> = points
                    .map(|p| place.transform_point3(Vec3::from(p)))
                    .collect();
                let order: Vec<u32> = reader.read_indices().map_or_else(
                    || (0..points.len() as u32).collect(),
                    |i| i.into_u32().collect(),
                );
                let at = |i: u32| points.get(i as usize).copied().unwrap_or(Vec3::NAN);
                out.extend(order.as_chunks::<3>().0.iter().map(|t| t.map(at)));
            }
            stack.extend(node.children().map(|c| (c, place)));
        }
        Self::new(out)
    }

    /// Volume (m³). Une surface ouverte donne celui de ses parois, en gros.
    #[must_use]
    pub fn volume(&self) -> f32 {
        let (low, high) = self.bounds();
        let center = low.midpoint(high);
        let sum: f32 = self
            .triangles
            .iter()
            .map(|t| {
                let [a, b, c] = t.map(|p| p - center);
                a.dot(b.cross(c)) / 6.0
            })
            .sum();
        sum.abs()
    }

    /// Triangles, dans l'ordre de l'arbre.
    #[must_use]
    pub fn triangles(&self) -> &[[Vec3; 3]] {
        &self.triangles
    }

    /// Coins de la boîte englobante.
    #[must_use]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.nodes
            .first()
            .map_or((Vec3::ZERO, Vec3::ZERO), |n| (n.low, n.high))
    }

    /// Normale d'un triangle, dans le sens de ses sommets.
    #[must_use]
    pub fn normal(&self, triangle: usize) -> Vec3 {
        let [a, b, c] = self.triangles[triangle];
        (b - a).cross(c - a).normalize_or(Vec3::Y)
    }

    /// Point le plus proche de `p`, à moins de `within`.
    #[must_use]
    pub fn closest(&self, p: Vec3, within: f32) -> Option<Hit> {
        let mut best = within * within;
        let mut found = None;
        let mut stack = [0u32; 64];
        let mut size = 1;
        while size > 0 {
            size -= 1;
            let node = self.nodes[stack[size] as usize];
            // À deux centièmes près : sur une boule, tous les triangles se valent.
            if box_distance(&node, p) * 1.04 >= best {
                continue;
            }
            if node.count > 0 {
                for i in node.first..node.first + node.count {
                    let q = nearest(p, &self.triangles[i as usize]);
                    let d = q.distance_squared(p);
                    if d < best {
                        best = d;
                        found = Some((q, i as usize));
                    }
                }
                continue;
            }
            let (a, b) = (node.first, node.first + 1);
            let near = box_distance(&self.nodes[a as usize], p)
                <= box_distance(&self.nodes[b as usize], p);
            let (near, far) = if near { (a, b) } else { (b, a) };
            if size + 2 <= stack.len() {
                stack[size] = far;
                stack[size + 1] = near;
                size += 2;
            }
        }
        found.map(|(at, triangle)| Hit {
            distance: best.sqrt(),
            at,
            triangle,
        })
    }

    /// Distance de `p` à la boîte englobante, 0 dedans.
    #[must_use]
    pub fn around(&self, p: Vec3) -> f32 {
        self.nodes
            .first()
            .map_or(0.0, |n| box_distance(n, p).sqrt())
    }

    /// Distance de `p` à la surface, `within` au plus.
    #[must_use]
    pub fn distance(&self, p: Vec3, within: f32) -> f32 {
        self.closest(p, within).map_or(within, |h| h.distance)
    }

    /// Distance de `p` à la surface, lue dans la grille : `None` hors d'elle.
    fn roughly(&self, p: Vec3) -> Option<f32> {
        let field = &self.field;
        let at = (p - field.low) * field.per_meter;
        if at.min_element() < 0.0 {
            return None;
        }
        let cell = at.as_uvec3();
        let [w, h, d] = field.size;
        if cell.x + 1 >= w || cell.y + 1 >= h || cell.z + 1 >= d {
            return None;
        }
        let part = at - cell.as_vec3();
        let mut sum = 0.0;
        for i in 0..8u32 {
            let step = glam::UVec3::new(i & 1, (i >> 1) & 1, i >> 2);
            let node = cell + step;
            let known = field
                .nodes
                .get(((node.z * h + node.y) * w + node.x) as usize)?;
            let mut bits = known.load(Relaxed);
            if bits == UNKNOWN {
                // Deux fils qui le calculent ensemble trouvent la même valeur.
                let at = field.low + node.as_vec3() / field.per_meter;
                bits = self.distance(at, MOST).to_bits();
                known.store(bits, Relaxed);
            }
            let side = Vec3::select(step.cmpeq(glam::UVec3::ONE), part, 1.0 - part);
            sum += f32::from_bits(bits) * side.element_product();
        }
        Some(sum)
    }

    /// Distance de `p` à la surface pour une main qui avance : exacte à moins de deux
    /// centimètres, approchée au-delà (quelques dixièmes de millimètre).
    #[must_use]
    pub fn clearance(&self, p: Vec3, within: f32) -> f32 {
        match self.roughly(p) {
            Some(far) if far > FAR => far.min(within),
            Some(near) => self.distance(p, within.min(near + 2.0 / self.field.per_meter)),
            None => self.distance(p, within),
        }
    }

    /// Premier triangle touché depuis `from` vers `dir` (unitaire), entre `after` et `before`.
    #[must_use]
    pub fn ray(&self, from: Vec3, dir: Vec3, after: f32, before: f32) -> Option<Hit> {
        let mut best = before;
        let mut found = None;
        let inverse = dir.recip();
        let mut stack = [0u32; 64];
        let mut size = 1;
        while size > 0 {
            size -= 1;
            let node = self.nodes[stack[size] as usize];
            let (a, b) = ((node.low - from) * inverse, (node.high - from) * inverse);
            let enter = a.min(b).max_element().max(0.0);
            if enter > a.max(b).min_element() + 1e-6 || enter > best {
                continue;
            }
            if node.count > 0 {
                for i in node.first..node.first + node.count {
                    if let Some(t) = cross(from, dir, &self.triangles[i as usize])
                        && t > after
                        && t < best
                    {
                        best = t;
                        found = Some(i as usize);
                    }
                }
            } else if size + 2 <= stack.len() {
                stack[size] = node.first;
                stack[size + 1] = node.first + 1;
                size += 2;
            }
        }
        found.map(|triangle| Hit {
            distance: best,
            at: from + dir * best,
            triangle,
        })
    }

    /// `true` si `p` est à l'intérieur d'une surface fermée (vote de trois rayons).
    #[must_use]
    pub fn inside(&self, p: Vec3) -> bool {
        let dirs = [
            Vec3::new(0.577, 0.613, 0.539),
            Vec3::new(-0.741, 0.331, 0.584),
            Vec3::new(0.213, -0.871, -0.443),
        ];
        let votes = dirs
            .iter()
            .filter(|d| {
                let dir = d.normalize();
                let (mut at, mut count) = (0.0, 0);
                while let Some(hit) = self.ray(p, dir, at, 1e3) {
                    at = hit.distance + 1e-6;
                    count += 1;
                    if count > 200 {
                        break;
                    }
                }
                count % 2 == 1
            })
            .count();
        votes >= 2
    }
}

fn area(t: &[Vec3; 3]) -> f32 {
    (t[1] - t[0]).cross(t[2] - t[0]).length() * 0.5
}

fn build(
    triangles: &mut [[Vec3; 3]],
    nodes: &mut Vec<Node>,
    node: usize,
    first: usize,
    count: usize,
) {
    let own = &mut triangles[first..first + count];
    let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    for p in own.iter().flatten() {
        low = low.min(*p);
        high = high.max(*p);
    }
    nodes[node] = Node {
        low,
        high,
        first: first as u32,
        count: count as u32,
    };
    if count <= LEAF {
        return;
    }
    let size = high - low;
    let axis = if size.x >= size.y && size.x >= size.z {
        0
    } else if size.y >= size.z {
        1
    } else {
        2
    };
    let key = |t: &[Vec3; 3]| t[0][axis] + t[1][axis] + t[2][axis];
    let half = count / 2;
    own.select_nth_unstable_by(half, |a, b| key(a).total_cmp(&key(b)));
    let children = nodes.len();
    nodes.extend([nodes[node]; 2]);
    nodes[node].first = children as u32;
    nodes[node].count = 0;
    build(triangles, nodes, children, first, half);
    build(triangles, nodes, children + 1, first + half, count - half);
}

fn box_distance(n: &Node, p: Vec3) -> f32 {
    p.clamp(n.low, n.high).distance_squared(p)
}

/// Point d'un triangle le plus proche de `p` (Ericson, « Real-Time Collision Detection »).
fn nearest(p: Vec3, [a, b, c]: &[Vec3; 3]) -> Vec3 {
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return *a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return *b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return *c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 >= d3 && d5 >= d6 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let sum = va + vb + vc;
    a + ab * (vb / sum) + ac * (vc / sum)
}

/// Rayon et triangle, des deux côtés (Möller et Trumbore).
fn cross(from: Vec3, dir: Vec3, [a, b, c]: &[Vec3; 3]) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let p = dir.cross(ac);
    let det = ab.dot(p);
    if det.abs() < 1e-14 {
        return None;
    }
    let s = from - a;
    let u = s.dot(p) / det;
    let q = s.cross(ab);
    let v = dir.dot(q) / det;
    let edge = -1e-6;
    (u >= edge && v >= edge && u + v <= 1.0 - edge).then(|| ac.dot(q) / det)
}

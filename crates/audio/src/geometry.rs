//! Géométrie du son (phase 129) : boîtes orientées et arbre de boîtes englobantes, pour savoir
//! vite quels murs un trajet traverse.

use glam::{Quat, Vec3};

use crate::acoustics::Aabb;

/// Plus loin (m), une position vient d'un calcul raté : les distances n'y veulent plus rien dire.
const FARTHEST: f32 = 1e7;

/// `true` si `p` est un endroit ou une taille avec lesquels on peut calculer.
pub(crate) fn is_usable(p: Vec3) -> bool {
    p.abs().cmplt(Vec3::splat(FARTHEST)).all()
}

/// Boîte orientée (centre, demi-tailles, rotation).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    /// Centre (m).
    pub center: Vec3,
    /// Demi-tailles (m).
    pub half: Vec3,
    /// Orientation.
    pub rotation: Quat,
}

/// Passage d'un rayon dans une boîte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Span {
    /// Entrée et sortie, en part du segment (0 = départ, 1 = arrivée).
    pub enter: f32,
    pub exit: f32,
    /// Normale de la face d'entrée ; nulle si le départ est dedans.
    pub normal: Vec3,
}

impl Block {
    /// Boîte de taille totale `size`.
    #[must_use]
    pub fn new(center: Vec3, size: Vec3, rotation: Quat) -> Self {
        Self {
            center,
            half: size.abs() * 0.5,
            rotation,
        }
    }

    /// `true` si le son peut la rencontrer : place, taille et orientation lisibles.
    pub(crate) fn is_usable(&self) -> bool {
        is_usable(self.center) && is_usable(self.half) && self.rotation.is_finite()
    }

    /// Boîte alignée qui l'entoure.
    #[must_use]
    pub fn bounds(&self) -> Aabb {
        let m = glam::Mat3::from_quat(self.rotation);
        let half = m.x_axis.abs() * self.half.x
            + m.y_axis.abs() * self.half.y
            + m.z_axis.abs() * self.half.z;
        Aabb {
            center: self.center,
            half,
        }
    }

    fn local(&self, p: Vec3) -> Vec3 {
        self.rotation.inverse() * (p - self.center)
    }

    /// `true` si `p` est dedans (bords inclus).
    #[must_use]
    pub fn contains(&self, p: Vec3) -> bool {
        self.local(p).abs().cmple(self.half).all()
    }

    /// Épaisseur : la plus petite des trois tailles (m).
    #[must_use]
    pub fn thickness(&self) -> f32 {
        self.half.min_element() * 2.0
    }

    /// Passage du segment `a → b` (méthode des dalles) ; `None` s'il n'y touche pas.
    pub(crate) fn span(&self, a: Vec3, b: Vec3) -> Option<Span> {
        let inverse = self.rotation.inverse();
        let from = inverse * (a - self.center);
        let dir = inverse * (b - a);
        let (mut enter, mut exit) = (0.0_f32, 1.0_f32);
        let mut normal = Vec3::ZERO;
        for axis in 0..3 {
            let (o, d, h) = (from[axis], dir[axis], self.half[axis]);
            if d.abs() < 1e-7 {
                if o.abs() > h {
                    return None;
                }
                continue;
            }
            let (near, far) = ((-h * d.signum() - o) / d, (h * d.signum() - o) / d);
            if near > enter {
                enter = near;
                normal = Vec3::ZERO;
                normal[axis] = -d.signum();
            }
            exit = exit.min(far);
            if enter > exit {
                return None;
            }
        }
        Some(Span {
            enter,
            exit,
            normal: self.rotation * normal,
        })
    }

    /// Les 12 arêtes : milieu, demi-longueur orientée, et direction qui s'écarte des deux faces.
    pub(crate) fn edges(&self) -> impl Iterator<Item = Edge> + '_ {
        (0..12_u32).map(|i| {
            let axis = (i / 4) as usize;
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut middle = Vec3::ZERO;
            middle[u] = if i & 1 == 0 { 1.0 } else { -1.0 };
            middle[v] = if i & 2 == 0 { 1.0 } else { -1.0 };
            let mut along = Vec3::ZERO;
            along[axis] = self.half[axis];
            Edge {
                index: i,
                middle: self.center + self.rotation * (middle * self.half),
                along: self.rotation * along,
                outward: self.rotation * middle,
            }
        })
    }

    /// Les 6 faces : centre, normale, et les deux demi-côtés.
    pub(crate) fn faces(&self) -> impl Iterator<Item = Face> + '_ {
        (0..6_u32).map(|i| {
            let axis = (i / 2) as usize;
            let sign = if i & 1 == 0 { 1.0 } else { -1.0 };
            let unit = |a: usize, k: f32| {
                let mut v = Vec3::ZERO;
                v[a] = k;
                self.rotation * v
            };
            let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
            Face {
                index: i,
                center: self.center + unit(axis, sign * self.half[axis]),
                normal: unit(axis, sign),
                sides: [(unit(u, 1.0), self.half[u]), (unit(v, 1.0), self.half[v])],
            }
        })
    }
}

/// Une arête de boîte.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Edge {
    pub index: u32,
    pub middle: Vec3,
    /// Du milieu à un bout.
    pub along: Vec3,
    /// Vers l'extérieur des deux faces.
    pub outward: Vec3,
}

/// Une face de boîte.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Face {
    pub index: u32,
    pub center: Vec3,
    pub normal: Vec3,
    pub sides: [(Vec3, f32); 2],
}

/// Arbre de boîtes englobantes.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Tree {
    nodes: Vec<Node>,
    items: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Node {
    low: Vec3,
    high: Vec3,
    /// Feuille : premier élément et nombre. Branche : `count` nul, `start` = enfant droit
    /// (le gauche suit le nœud).
    start: u32,
    count: u32,
}

const LEAF: usize = 4;

impl Tree {
    pub(crate) fn build(bounds: &[Aabb]) -> Self {
        let mut tree = Self {
            nodes: Vec::new(),
            #[allow(clippy::cast_possible_truncation)]
            items: (0..bounds.len() as u32).collect(),
        };
        if !bounds.is_empty() {
            let count = bounds.len();
            tree.split(bounds, 0, count);
        }
        tree
    }

    #[allow(clippy::cast_possible_truncation)]
    fn split(&mut self, bounds: &[Aabb], start: usize, end: usize) {
        let (mut low, mut high) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        let (mut near, mut far) = (Vec3::INFINITY, Vec3::NEG_INFINITY);
        for i in &self.items[start..end] {
            let b = &bounds[*i as usize];
            low = low.min(b.center - b.half);
            high = high.max(b.center + b.half);
            near = near.min(b.center);
            far = far.max(b.center);
        }
        let at = self.nodes.len();
        self.nodes.push(Node {
            low,
            high,
            start: start as u32,
            count: (end - start) as u32,
        });
        if end - start <= LEAF {
            return;
        }
        let spread = far - near;
        let axis = if spread.x >= spread.y && spread.x >= spread.z {
            0
        } else if spread.y >= spread.z {
            1
        } else {
            2
        };
        let middle = start.midpoint(end);
        self.items[start..end].select_nth_unstable_by(middle - start, |a, b| {
            bounds[*a as usize].center[axis]
                .total_cmp(&bounds[*b as usize].center[axis])
                .then(a.cmp(b))
        });
        self.split(bounds, start, middle);
        let right = self.nodes.len() as u32;
        self.split(bounds, middle, end);
        self.nodes[at].count = 0;
        self.nodes[at].start = right;
    }

    /// Appelle `visit` pour chaque élément d'une boîte que `keep` accepte ; `visit` renvoie
    /// `false` pour arrêter.
    fn walk(&self, mut keep: impl FnMut(Vec3, Vec3) -> bool, mut visit: impl FnMut(usize) -> bool) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0_u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let at = stack[top];
            let node = &self.nodes[at as usize];
            if !keep(node.low, node.high) {
                continue;
            }
            if node.count > 0 {
                let from = node.start as usize;
                for i in &self.items[from..from + node.count as usize] {
                    if !visit(*i as usize) {
                        return;
                    }
                }
            } else if top + 2 <= stack.len() {
                stack[top] = node.start;
                stack[top + 1] = at + 1;
                top += 2;
            }
        }
    }

    /// Éléments dont la boîte englobante touche le segment `a → b`.
    pub(crate) fn along(&self, a: Vec3, b: Vec3, visit: impl FnMut(usize) -> bool) {
        let dir = b - a;
        let inverse = Vec3::from_array(dir.to_array().map(|d| {
            if d.abs() < 1e-9 {
                1e9_f32.copysign(d)
            } else {
                1.0 / d
            }
        }));
        self.walk(
            |low, high| {
                let (t0, t1) = ((low - a) * inverse, (high - a) * inverse);
                let enter = t0.min(t1).max_element().max(0.0);
                let exit = t0.max(t1).min_element().min(1.0);
                enter <= exit + 1e-6
            },
            visit,
        );
    }

    /// Éléments dont la boîte englobante touche la sphère.
    pub(crate) fn around(&self, center: Vec3, radius: f32, visit: impl FnMut(usize) -> bool) {
        self.walk(
            |low, high| center.clamp(low, high).distance_squared(center) <= radius * radius,
            visit,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turned_wall_is_crossed_where_it_stands() {
        let wall = Block::new(
            Vec3::ZERO,
            Vec3::new(6.0, 3.0, 0.2),
            Quat::from_rotation_y(std::f32::consts::FRAC_PI_4),
        );
        // Perpendiculaire au mur tourné : 0,2 m d'épaisseur.
        let n = wall.rotation * Vec3::Z;
        let s = wall.span(-n, n).unwrap();
        assert!(((s.exit - s.enter) * 2.0 - 0.2).abs() < 1e-4);
        assert!((s.normal + n).length() < 1e-4, "{:?}", s.normal);
        // La boîte alignée qui l'entoure serait touchée, pas le mur.
        let (a, b) = (Vec3::new(1.8, 0.0, 1.8), Vec3::new(1.9, 0.0, 1.9));
        assert!(wall.bounds().contains(a) && wall.span(a, b).is_none());
    }

    #[test]
    fn the_tree_finds_the_same_walls_as_a_full_scan() {
        let blocks: Vec<Block> = (0..300)
            .map(|i| {
                let f = i as f32;
                Block::new(
                    Vec3::new((f * 7.3) % 90.0, (f * 1.7) % 6.0, (f * 3.1) % 80.0),
                    Vec3::new(1.0 + f % 5.0, 2.0, 0.3),
                    Quat::from_rotation_y(f),
                )
            })
            .collect();
        let bounds: Vec<Aabb> = blocks.iter().map(Block::bounds).collect();
        let tree = Tree::build(&bounds);
        for i in 0..200 {
            let f = i as f32;
            let a = Vec3::new((f * 5.1) % 90.0, 1.5, (f * 11.3) % 80.0);
            let b = Vec3::new((f * 13.7) % 90.0, 1.0 + (f * 0.3) % 3.0, (f * 2.9) % 80.0);
            let mut found: Vec<usize> = Vec::new();
            tree.along(a, b, |k| {
                if blocks[k].span(a, b).is_some() {
                    found.push(k);
                }
                true
            });
            found.sort_unstable();
            let want: Vec<usize> = (0..blocks.len())
                .filter(|k| blocks[*k].span(a, b).is_some())
                .collect();
            assert_eq!(found, want);
        }
    }
}

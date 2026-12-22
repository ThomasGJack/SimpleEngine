//! Éléments d'une structure : boîtes découpées en cellules, et surfaces par où elles se
//! touchent.

use std::sync::Arc;

use glam::{DMat3, DVec3};

use super::law::{Law, Section};

/// Deux éléments plus proches que cela se touchent (m).
pub const TOUCH: f64 = 0.02;
/// Longueur visée d'une cellule (m).
const CELL: f64 = 1.5;
/// En dessous, une surface de contact ne porte rien (m²).
const MIN_AREA: f64 = 1e-5;

/// Boîte orientée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block3 {
    /// Centre (monde).
    pub center: DVec3,
    /// Axes en colonnes.
    pub turn: DMat3,
    /// Demi-tailles.
    pub half: DVec3,
}

impl Block3 {
    /// Demi-étendue de la boîte dans la direction `n`.
    #[must_use]
    pub fn reach(&self, n: DVec3) -> f64 {
        (0..3)
            .map(|k| self.half[k] * self.turn.col(k).dot(n).abs())
            .sum()
    }

    /// Rayon de la sphère englobante.
    #[must_use]
    pub fn radius(&self) -> f64 {
        self.half.length()
    }

    /// Point du monde dans le repère de la boîte.
    #[must_use]
    pub fn local(&self, p: DVec3) -> DVec3 {
        self.turn.transpose() * (p - self.center)
    }
}

/// Plan par où deux boîtes se touchent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Plane {
    /// Normale, de la première boîte vers la seconde.
    pub normal: DVec3,
    /// Axes du plan.
    pub axes: [DVec3; 2],
    /// Cote du plan le long de la normale.
    pub offset: f64,
    /// Recouvrement des deux boîtes (m), 0 si elles ne font que se toucher.
    pub depth: f64,
}

/// Surface de contact, ramenée au rectangle de mêmes moments.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// Centre.
    pub center: DVec3,
    /// Côtés le long des axes du plan (m).
    pub size: [f64; 2],
}

/// Plan de contact de `a` vers `b`, si elles se touchent.
#[must_use]
pub fn plane_between(a: &Block3, b: &Block3) -> Option<Plane> {
    let d = b.center - a.center;
    if d.length() > a.radius() + b.radius() + TOUCH {
        return None;
    }
    let mut best: Option<(f64, Plane)> = None;
    for owner in [a, b] {
        for k in 0..3 {
            let axis = owner.turn.col(k);
            let normal = if axis.dot(d) < 0.0 { -axis } else { axis };
            let (ra, rb) = (a.reach(normal), b.reach(normal));
            let gap = normal.dot(d) - ra - rb;
            if gap > TOUCH {
                return None;
            }
            if best.as_ref().is_none_or(|(g, _)| gap > *g + 1e-9) {
                let plane = Plane {
                    normal,
                    axes: [owner.turn.col((k + 1) % 3), owner.turn.col((k + 2) % 3)],
                    // Au milieu du jeu ou du recouvrement.
                    offset: normal.dot(a.center) + ra + 0.5 * gap,
                    depth: (-gap).max(0.0),
                };
                best = Some((gap, plane));
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Contour de la face de `b` tournée vers le plan, dans les axes du plan.
fn face(b: &Block3, plane: &Plane, side: f64) -> [[f64; 2]; 4] {
    let toward = plane.normal * side;
    let k = (0..3)
        .max_by(|i, j| {
            let f = |k: usize| b.turn.col(k).dot(toward).abs();
            f(*i).total_cmp(&f(*j)).then(j.cmp(i))
        })
        .unwrap_or(0);
    let axis = b.turn.col(k);
    let out = if axis.dot(toward) < 0.0 { -axis } else { axis };
    let middle = b.center + out * b.half[k];
    let (p, q) = (
        b.turn.col((k + 1) % 3) * b.half[(k + 1) % 3],
        b.turn.col((k + 2) % 3) * b.half[(k + 2) % 3],
    );
    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(s, t)| {
        let c = middle + p * s + q * t;
        [c.dot(plane.axes[0]), c.dot(plane.axes[1])]
    })
}

fn signed_area(p: &[[f64; 2]]) -> f64 {
    (0..p.len())
        .map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            0.5 * (a[0] * b[1] - a[1] * b[0])
        })
        .sum()
}

/// Partie de `subject` dans le polygone convexe `clip`.
fn clip(subject: &[[f64; 2]], by: &[[f64; 2]; 4]) -> Vec<[f64; 2]> {
    let sign = signed_area(by).signum();
    let mut out = subject.to_vec();
    for i in 0..4 {
        let (a, b) = (by[i], by[(i + 1) % 4]);
        let inside =
            |p: [f64; 2]| sign * ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]));
        let input = std::mem::take(&mut out);
        for j in 0..input.len() {
            let (p, q) = (input[j], input[(j + 1) % input.len()]);
            let (dp, dq) = (inside(p), inside(q));
            if dp >= 0.0 {
                out.push(p);
            }
            if dp * dq < 0.0 {
                let t = dp / (dp - dq);
                out.push([p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]);
            }
        }
        if out.len() < 3 {
            return Vec::new();
        }
    }
    out
}

/// Surface commune à `a` et `b` sur `plane` ; `None` si l'une des deux n'arrive pas au plan.
#[must_use]
pub fn contact(a: &Block3, b: &Block3, plane: &Plane) -> Option<Contact> {
    let reach = |block: &Block3, side: f64| {
        (side * (plane.offset - block.center.dot(plane.normal)) - block.reach(plane.normal)).abs()
    };
    let slack = TOUCH + 0.25 * a.half.min_element().min(b.half.min_element()) + 0.5 * plane.depth;
    if reach(a, 1.0) > slack || reach(b, -1.0) > slack {
        return None;
    }
    let poly = clip(&face(a, plane, 1.0), &face(b, plane, -1.0));
    if poly.len() < 3 {
        return None;
    }
    let o = poly[0];
    let (mut area, mut first, mut second) = (0.0, [0.0; 2], [0.0; 2]);
    for w in poly[1..].windows(2) {
        let (p, q) = (
            [w[0][0] - o[0], w[0][1] - o[1]],
            [w[1][0] - o[0], w[1][1] - o[1]],
        );
        let s = 0.5 * (p[0] * q[1] - p[1] * q[0]);
        area += s;
        for k in 0..2 {
            first[k] += s * (p[k] + q[k]) / 3.0;
            second[k] += s * (p[k] * p[k] + p[k] * q[k] + q[k] * q[k]) / 6.0;
        }
    }
    if area.abs() < MIN_AREA {
        return None;
    }
    let c = [first[0] / area, first[1] / area];
    let size = [0, 1].map(|k| (12.0 * (second[k] / area - c[k] * c[k]).max(0.0)).sqrt());
    if size[0].min(size[1]) < 1e-3 {
        return None;
    }
    Some(Contact {
        center: plane.normal * plane.offset
            + plane.axes[0] * (o[0] + c[0])
            + plane.axes[1] * (o[1] + c[1]),
        size,
    })
}

/// Élément porteur : poutre, poteau, dalle ou mur.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    /// Boîte.
    pub block: Block3,
    /// Matière.
    pub law: Arc<Law>,
    /// Épaisseur des parois d'un profil creux (m).
    pub shell: Option<f64>,
    /// Armatures en long, en part de la section.
    pub rebar: f64,
    /// Part d'armatures qui passe dans ses liaisons avec les autres éléments.
    pub tie: f64,
    /// Résistance des joints de mortier (Pa).
    pub joint: Option<f64>,
    /// Simplement posé sur ses voisins.
    pub resting: bool,
    /// Part de la résistance réelle.
    pub strength: f64,
    /// Charge répartie sur l'élément (kg).
    pub load: f64,
    /// Part de chaque cellule encore en place ; vide : entier.
    pub share: Vec<f64>,
}

impl Part {
    /// Cellules le long de chaque axe.
    #[must_use]
    pub fn grid(&self) -> [usize; 3] {
        let size = self.block.half * 2.0;
        let thin = size.min_element();
        let long = size.max_element();
        [0, 1, 2].map(|k| {
            // Un tube plat (lisse de glissière) garde une section entière : coupé dans sa
            // hauteur, il compterait comme de l'acier plein.
            let tube = self.shell.is_some() && size[k] * 2.5 <= long;
            if tube || size[k] < 2.5 * thin {
                return 1;
            }
            // Un nombre pair : un joint tombe au milieu, là où une poutre casse.
            let n = (size[k] / CELL).ceil().clamp(2.0, 8.0) as usize;
            n + n % 2
        })
    }

    /// Axe des fibres du bois, et de la longueur d'une barre.
    #[must_use]
    pub fn long_axis(&self) -> usize {
        let h = self.block.half;
        if h.x >= h.y && h.x >= h.z {
            0
        } else if h.y >= h.z {
            1
        } else {
            2
        }
    }

    /// Nombre de cellules.
    #[must_use]
    pub fn cells(&self) -> usize {
        self.grid().iter().product()
    }

    /// Cellule `index` : rang selon x, puis y, puis z.
    #[must_use]
    pub fn cell(&self, index: usize) -> Block3 {
        let g = self.grid();
        let at = [index % g[0], index / g[0] % g[1], index / (g[0] * g[1])];
        let mut half = self.block.half;
        let mut local = DVec3::ZERO;
        for k in 0..3 {
            half[k] /= g[k] as f64;
            local[k] = (2 * at[k] + 1) as f64 * half[k] - self.block.half[k];
        }
        Block3 {
            center: self.block.center + self.block.turn * local,
            turn: self.block.turn,
            half,
        }
    }

    /// Cellule qui contient le point `p` (monde), ou la plus proche.
    #[must_use]
    pub fn cell_at(&self, p: DVec3) -> usize {
        let g = self.grid();
        let local = self.block.local(p);
        let mut at = [0; 3];
        for k in 0..3 {
            let t = (local[k] / self.block.half[k].max(1e-9) + 1.0) * 0.5 * g[k] as f64;
            at[k] = (t.max(0.0) as usize).min(g[k] - 1);
        }
        at[0] + g[0] * (at[1] + g[1] * at[2])
    }

    /// Voisine de `index` le long de `axis`.
    #[must_use]
    pub fn next(&self, index: usize, axis: usize) -> Option<usize> {
        let g = self.grid();
        let stride = [1, g[0], g[0] * g[1]][axis];
        let at = index / stride % g[axis];
        (at + 1 < g[axis]).then_some(index + stride)
    }

    /// Part encore en place de la cellule `index`.
    #[must_use]
    pub fn share_of(&self, index: usize) -> f64 {
        self.share.get(index).copied().unwrap_or(1.0)
    }

    /// Section coupée perpendiculairement à `axis`, pour une cellule, dans l'ordre des axes
    /// suivants.
    #[must_use]
    pub fn section(&self, axis: usize) -> Section {
        let g = self.grid();
        let side = |k: usize| 2.0 * self.block.half[k] / g[k] as f64;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        Section {
            u: side(u),
            v: side(v),
            wall: self.shell.filter(|_| g[u] * g[v] == 1),
        }
    }

    /// Volume de matière (m³).
    #[must_use]
    pub fn volume(&self) -> f64 {
        let size = self.block.half * 2.0;
        let full = size.x * size.y * size.z;
        match self.shell {
            Some(t) if self.grid().iter().filter(|n| **n > 1).count() <= 1 => {
                let axis = self.long_axis();
                self.section_whole(axis, t).area() * size[axis]
            }
            Some(t) => {
                let inner = (size - DVec3::splat(2.0 * t)).max(DVec3::ZERO);
                full - inner.x * inner.y * inner.z
            }
            None => full,
        }
    }

    fn section_whole(&self, axis: usize, wall: f64) -> Section {
        Section {
            u: 2.0 * self.block.half[(axis + 1) % 3],
            v: 2.0 * self.block.half[(axis + 2) % 3],
            wall: Some(wall),
        }
    }

    /// Masse propre (kg).
    #[must_use]
    pub fn mass(&self) -> f64 {
        self.volume() * self.law.density
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_flat_tube_is_not_solid_steel() {
        let law = Law::of(se_matter::Library::builtin().unwrap(), "steel").unwrap();
        let rail = Part {
            block: block([0.0; 3], [1.55, 0.15, 0.04]),
            law: Arc::new(law),
            shell: Some(0.003),
            rebar: 0.0,
            tie: 0.0,
            joint: None,
            resting: false,
            strength: 1.0,
            load: 0.0,
            share: Vec::new(),
        };
        let section = rail.section(rail.long_axis());
        // Périmètre moyen × épaisseur : 2 × (0,297 + 0,077) × 0,003.
        assert!((section.area() - 0.002_244).abs() < 1e-5, "{section:?}");
        assert!((section.area() * 3.1 - rail.volume()).abs() < 1e-5);
    }

    fn block(c: [f64; 3], h: [f64; 3]) -> Block3 {
        Block3 {
            center: c.into(),
            turn: DMat3::IDENTITY,
            half: h.into(),
        }
    }

    #[test]
    fn a_beam_on_a_post_touches_by_the_post_section() {
        let post = block([0.0, 1.5, 0.0], [0.2, 1.5, 0.2]);
        let beam = block([2.0, 3.25, 0.0], [2.2, 0.25, 0.15]);
        let plane = plane_between(&post, &beam).unwrap();
        assert!((plane.normal - DVec3::Y).length() < 1e-9);
        let c = contact(&post, &beam, &plane).unwrap();
        assert!(
            (c.center - DVec3::new(0.0, 3.0, 0.0)).length() < 1e-9,
            "{c:?}"
        );
        let mut size = c.size;
        size.sort_by(f64::total_cmp);
        assert!(
            (size[0] - 0.3).abs() < 1e-9 && (size[1] - 0.4).abs() < 1e-9,
            "{c:?}"
        );
        // Trop loin, puis à côté.
        assert!(plane_between(&post, &block([2.0, 3.4, 0.0], [2.2, 0.25, 0.15])).is_none());
        assert!(plane_between(&post, &block([3.0, 3.25, 0.0], [1.0, 0.25, 0.15])).is_none());
    }

    #[test]
    fn a_turned_beam_keeps_its_contact_area() {
        let a = block([0.0; 3], [1.0, 0.5, 1.0]);
        let mut b = block([0.0, 1.0, 0.0], [0.5, 0.5, 0.5]);
        b.turn = DMat3::from_rotation_y(0.6);
        let plane = plane_between(&a, &b).unwrap();
        let c = contact(&a, &b, &plane).unwrap();
        assert!((c.size[0] * c.size[1] - 1.0).abs() < 1e-9, "{c:?}");
    }
}

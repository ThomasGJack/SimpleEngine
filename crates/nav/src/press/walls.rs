//! Murs vus par la foule serrée : les vrais bords des obstacles et des solides du décor, et non
//! les cases du navmesh, car une porte de 80 cm se joue au centimètre.

use std::collections::BTreeMap;

use glam::{DVec2, Vec2, Vec3};

use super::body::{Shape, Touch};
use crate::levels::NavSolid;
use crate::{Footprint, ObstacleShape};

/// Côté d'une case (m).
const CELL: f32 = 2.0;
/// Rayon d'action autour d'une personne : au-delà, un mur ne la touche pas pendant le tick.
const REACH: f32 = 1.1;

/// Un obstacle debout, vu de dessus.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Wall {
    center: Vec2,
    /// Axe local X.
    axis: Vec2,
    /// Demi-tailles ; un disque a un arrondi et des demi-tailles nulles.
    half: Vec2,
    round: f32,
    low: f32,
    high: f32,
    /// Solide penché (rampe, gradin incliné) : sa hauteur change d'un point à l'autre.
    slanted: Option<NavSolid>,
}

/// Tous les murs, rangés par case.
#[derive(Debug, Default)]
pub(crate) struct Walls {
    walls: Vec<Wall>,
    cells: BTreeMap<(i32, i32), Vec<u32>>,
    step: f32,
    tall: f32,
}

impl Walls {
    /// Relit les obstacles et les solides, autour de `origin`.
    pub(crate) fn new(
        obstacles: impl Iterator<Item = Footprint>,
        solids: impl Iterator<Item = NavSolid>,
        origin: DVec2,
        step: f32,
        tall: f32,
    ) -> Self {
        let local = |c: Vec2| (c.as_dvec2() - origin).as_vec2();
        let mut walls: Vec<Wall> = obstacles
            .map(|f| {
                let (s, c) = f.yaw.sin_cos();
                let (half, round) = match f.shape {
                    ObstacleShape::Box { half_extents } => (Vec2::from(half_extents), 0.0),
                    ObstacleShape::Circle { radius } => (Vec2::ZERO, radius),
                };
                let [low, high] = f.vertical.unwrap_or([f32::NEG_INFINITY, f32::INFINITY]);
                Wall {
                    center: local(f.center),
                    axis: Vec2::new(c, -s),
                    half,
                    round,
                    low,
                    high,
                    slanted: None,
                }
            })
            .collect();
        walls.extend(solids.map(|s| {
            let (min, max) = s.aabb();
            let center = local(Vec2::new(s.center.x, s.center.z));
            let up = s.rotation * Vec3::Y;
            let x = s.rotation * Vec3::X;
            let upright = up.y.abs() > 0.9999;
            let flat = Vec2::new(x.x, x.z).normalize_or(Vec2::X);
            // Penché : l'emprise au sol, avec les hauteurs lues sur le solide.
            let (axis, half) = if upright {
                (flat, Vec2::new(s.half.x, s.half.z))
            } else {
                let z = flat.perp();
                let reach = |d: Vec2| {
                    (0..3)
                        .map(|k| {
                            let a = s.rotation * Vec3::AXES[k];
                            (a.x * d.x + a.z * d.y).abs() * s.half[k]
                        })
                        .sum::<f32>()
                };
                (flat, Vec2::new(reach(flat), reach(z)))
            };
            Wall {
                center,
                axis,
                half,
                round: 0.0,
                low: min.y,
                high: max.y,
                slanted: (!upright).then(|| NavSolid {
                    center: Vec3::new(center.x, s.center.y, center.y),
                    ..s
                }),
            }
        }));
        Self::index(walls, step, tall)
    }

    /// Murs sans hauteur (tests) : centre et demi-tailles.
    #[cfg(test)]
    pub(crate) fn boxes(all: &[(Vec2, Vec2)]) -> Self {
        Self::new(
            all.iter().map(|(c, h)| Footprint::rect(*c, *h)),
            std::iter::empty(),
            DVec2::ZERO,
            0.4,
            1.8,
        )
    }

    fn index(walls: Vec<Wall>, step: f32, tall: f32) -> Self {
        let mut cells: BTreeMap<(i32, i32), Vec<u32>> = BTreeMap::new();
        for (i, w) in walls.iter().enumerate() {
            let y = w.axis.perp();
            let ext = w.axis.abs() * w.half.x + y.abs() * w.half.y + Vec2::splat(w.round + REACH);
            let low = ((w.center - ext) / CELL).floor();
            let high = ((w.center + ext) / CELL).floor();
            for z in low.y as i32..=high.y as i32 {
                for x in low.x as i32..=high.x as i32 {
                    cells.entry((x, z)).or_default().push(i as u32);
                }
            }
        }
        Self {
            walls,
            cells,
            step,
            tall,
        }
    }

    fn near(&self, p: Vec2) -> impl Iterator<Item = &Wall> {
        let key = ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
        self.cells
            .get(&key)
            .into_iter()
            .flatten()
            .map(|i| &self.walls[*i as usize])
    }

    /// Hauteur des pieds : `y` est lissé d'une marche à l'autre, donc jusqu'à une demi-marche trop
    /// bas ; la marche sous les pieds, elle, est exacte.
    fn foot(&self, p: Vec2, y: f32) -> f32 {
        let under = self.near(p).filter(|w| w.slanted.is_none());
        under
            .filter(|w| w.high > y && w.high <= y + self.step && w.distance(p).0 <= 0.0)
            .fold(y, |a, w| a.max(w.high))
    }

    /// Ce mur gêne-t-il quelqu'un debout à la hauteur `y`, au point `at` de son bord ?
    fn stands(&self, w: &Wall, at: Vec2, y: f32) -> bool {
        let (low, high) = match &w.slanted {
            // Un peu à l'intérieur : le bord exact peut tomber à côté.
            Some(s) => match s.column(at + (w.center - at).clamp_length_max(0.02)) {
                Some((low, high, _)) => (low, high),
                None => return false,
            },
            None => (w.low, w.high),
        };
        high > y + self.step && low < y + self.tall
    }

    /// Appelle `f` pour chaque appui d'un mur sur `body`.
    pub(crate) fn touch(&self, body: &Shape, mut f: impl FnMut(Touch)) {
        let y = self.foot(body.pos, body.y);
        for w in self.near(body.pos) {
            for t in w.against(body) {
                if let Some((t, at)) = t
                    && self.stands(w, at, y)
                {
                    f(t);
                }
            }
        }
    }

    /// Distance au mur le plus proche et direction pour s'en éloigner, à moins de `reach`.
    pub(crate) fn nearest(&self, p: Vec2, y: f32, reach: f32) -> Option<(f32, Vec2)> {
        let y = self.foot(p, y);
        let mut best: Option<(f32, Vec2)> = None;
        for w in self.near(p) {
            let (d, n) = w.distance(p);
            if d < best.map_or(reach, |b| b.0) && self.stands(w, p - n * d, y) {
                best = Some((d, n));
            }
        }
        best
    }

    /// Le segment `a → b` ne rencontre aucun mur plus haut que les yeux : l'un voit l'autre.
    pub(crate) fn sees(&self, a: Vec2, b: Vec2, eyes: f32) -> bool {
        let d = b - a;
        let steps = (d.length() / CELL).ceil().max(1.0) as i32 * 2;
        let mut last = u32::MAX;
        for k in 0..=steps {
            let p = a + d * (k as f32 / steps as f32);
            let key = ((p.x / CELL).floor() as i32, (p.y / CELL).floor() as i32);
            for &i in self.cells.get(&key).into_iter().flatten() {
                if i == last {
                    continue;
                }
                last = i;
                let w = &self.walls[i as usize];
                if w.low < eyes && w.high > eyes && w.crossed(a, b) {
                    return false;
                }
            }
        }
        true
    }

    /// Enfoncement le plus profond (m) de `body` dans un mur.
    pub(crate) fn depth(&self, body: &Shape) -> f32 {
        let mut worst = 0.0_f32;
        self.touch(body, |t| worst = worst.max(t.depth));
        worst
    }

    /// Emprises au sol, pour les plans : coins de chaque mur plus haut que `y + step`.
    pub(crate) fn outlines(&self, y: f32) -> impl Iterator<Item = ([Vec2; 4], f32)> + '_ {
        self.walls
            .iter()
            .filter(move |w| w.high > y + self.step && w.low < y + self.tall)
            .map(|w| {
                let (x, z) = (w.axis * w.half.x, w.axis.perp() * w.half.y);
                let c = w.center;
                ([c - x - z, c + x - z, c + x + z, c - x + z], w.round)
            })
    }
}

impl Wall {
    fn local(&self, p: Vec2) -> Vec2 {
        let d = p - self.center;
        Vec2::new(d.dot(self.axis), d.dot(self.axis.perp()))
    }

    fn world(&self, d: Vec2) -> Vec2 {
        self.axis * d.x + self.axis.perp() * d.y
    }

    /// Distance signée de `p` au bord, et direction qui l'en éloigne.
    fn distance(&self, p: Vec2) -> (f32, Vec2) {
        let l = self.local(p);
        let out = l.abs() - self.half;
        let sign = Vec2::new(l.x.signum(), l.y.signum());
        if out.x <= 0.0 && out.y <= 0.0 {
            // Dedans : on sort par le côté le plus proche.
            if self.half == Vec2::ZERO {
                return (-self.round, Vec2::X);
            }
            let n = if out.x > out.y {
                Vec2::new(sign.x, 0.0)
            } else {
                Vec2::new(0.0, sign.y)
            };
            return (out.x.max(out.y) - self.round, self.world(n));
        }
        let d = out.max(Vec2::ZERO) * sign;
        let len = d.length();
        (len - self.round, self.world(d / len))
    }

    /// Appuis de ce mur : un par bout d'épaule, ou un coin entre les deux.
    fn against(&self, body: &Shape) -> [Option<(Touch, Vec2)>; 3] {
        let mut out = [None; 3];
        for (k, side) in [1.0, -1.0].into_iter().enumerate() {
            let p = body.pos + body.arm * side;
            let (d, normal) = self.distance(p);
            if d < body.radius {
                let touch = Touch {
                    normal,
                    depth: body.radius - d,
                    lever: p - normal * body.radius - body.pos,
                };
                out[k] = Some((touch, p - normal * d));
            }
        }
        if self.half != Vec2::ZERO {
            // Coin de mur contre le milieu du corps.
            let len2 = body.arm.length_squared().max(1e-10);
            let mut best = body.radius;
            for (sx, sz) in [(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                let corner = self.center + self.world(self.half * Vec2::new(sx, sz));
                let t = (corner - body.pos).dot(body.arm) / len2;
                if t.abs() >= 1.0 {
                    continue;
                }
                let p = body.pos + body.arm * t;
                let d = p.distance(corner);
                if d < best && d > 1e-5 {
                    best = d;
                    let normal = (p - corner) / d;
                    let touch = Touch {
                        normal,
                        depth: body.radius - d,
                        lever: p - normal * body.radius - body.pos,
                    };
                    out[2] = Some((touch, corner));
                }
            }
        }
        out
    }

    /// Le segment coupe l'emprise.
    fn crossed(&self, a: Vec2, b: Vec2) -> bool {
        if self.half == Vec2::ZERO {
            let d = b - a;
            let t = ((self.center - a).dot(d) / d.length_squared().max(1e-9)).clamp(0.0, 1.0);
            return (a + d * t).distance(self.center) < self.round;
        }
        let (a, b) = (self.local(a), self.local(b));
        let d = b - a;
        let (mut low, mut high) = (0.0_f32, 1.0_f32);
        for k in 0..2 {
            if d[k].abs() < 1e-6 {
                if a[k].abs() > self.half[k] {
                    return false;
                }
                continue;
            }
            let t = (-self.half[k] - a[k]) / d[k];
            let u = (self.half[k] - a[k]) / d[k];
            low = low.max(t.min(u));
            high = high.min(t.max(u));
        }
        low < high
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::body::Body;
    use super::*;

    #[test]
    fn distances_and_corners() {
        let walls = Walls::boxes(&[(Vec2::ZERO, Vec2::new(1.0, 0.5))]);
        let (d, n) = walls.nearest(Vec2::new(0.0, 0.8), 0.0, 1.0).unwrap();
        assert!((d - 0.3).abs() < 1e-5 && n.distance(Vec2::Y) < 1e-5);
        // Un coin contre le ventre, entre les deux épaules.
        let mut b = Body::standing(Vec2::new(1.08, 0.58), 0.0);
        b.yaw = std::f32::consts::FRAC_PI_4;
        assert!(walls.depth(&b.shape()) > 0.0);
        assert!(!walls.sees(Vec2::new(0.0, -3.0), Vec2::new(0.0, 3.0), 1.6));
        assert!(walls.sees(Vec2::new(1.5, -3.0), Vec2::new(1.5, 3.0), 1.6));
    }

    #[test]
    fn a_low_step_is_not_a_wall() {
        let solid =
            |high| NavSolid::from_min_max(Vec3::new(-1.0, 0.0, -1.0), Vec3::new(1.0, high, 1.0));
        let at = |high: f32| {
            let w = Walls::new(
                std::iter::empty(),
                [solid(high)].into_iter(),
                DVec2::ZERO,
                0.4,
                1.8,
            );
            w.nearest(Vec2::new(1.2, 0.0), 0.0, 1.0).is_some()
        };
        assert!(!at(0.2) && at(1.0));
    }
}

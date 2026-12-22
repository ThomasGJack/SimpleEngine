//! Forme d'un élément de métal plié : ses cellules tournent autour de leurs joints, et la
//! matière reste continue de l'une à l'autre.

use glam::{DQuat, DVec3, Vec3};
use se_physics::{ColliderShape3d, ShapePart3d};

use super::model::Building;
use super::shape::Part;

/// Pose d'une cellule après pliage : rotation autour de l'origine du monde, puis translation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    turn: DQuat,
    shift: DVec3,
}

impl Pose {
    const REST: Self = Self {
        turn: DQuat::IDENTITY,
        shift: DVec3::ZERO,
    };

    /// Nouvelle place de `p`.
    #[must_use]
    pub fn apply(&self, p: DVec3) -> DVec3 {
        self.turn * p + self.shift
    }

    /// `self` après une rotation de `bend` autour de `at` (point avant pliage).
    fn then(&self, at: DVec3, bend: DVec3) -> Self {
        let pivot = self.apply(at);
        let turn = DQuat::from_scaled_axis(bend) * self.turn;
        Self {
            turn,
            shift: pivot - turn * at,
        }
    }
}

/// Plus grand pli (rad) des joints de l'élément `p`.
#[must_use]
pub fn largest_bend(building: &Building, p: usize, part: &Part) -> f64 {
    let first = building.first[p];
    let own = first..first + part.cells();
    building
        .links
        .iter()
        .filter(|l| own.contains(&l.a) || l.b.is_some_and(|b| own.contains(&b)))
        .map(|l| l.bend.length())
        .fold(0.0, f64::max)
}

/// Poses des cellules de l'élément `p`, de proche en proche depuis un joint qui tient encore.
#[must_use]
pub fn poses(building: &Building, p: usize, part: &Part) -> Vec<Pose> {
    let first = building.first[p];
    let n = part.cells();
    let own = |c: usize| (first..first + n).contains(&c);
    // Joints avec le reste : la cellule, le point, et le pli vu de l'élément.
    let ends: Vec<(usize, DVec3, DVec3)> = building
        .links
        .iter()
        .filter(|l| !l.broken && !l.inner)
        .filter_map(|l| match l.b {
            Some(b) if own(b) => Some((b - first, l.point, l.bend)),
            _ if own(l.a) => Some((l.a - first, l.point, -l.bend)),
            _ => None,
        })
        .collect();
    let mut out: Vec<Option<Pose>> = vec![None; n];
    let (root, at, bend) = ends
        .first()
        .copied()
        .unwrap_or((0, DVec3::ZERO, DVec3::ZERO));
    out[root] = Some(Pose::REST.then(at, bend));
    let mut order = vec![root];
    let mut depth = vec![0_usize; n];
    let mut k = 0;
    while let Some(&i) = order.get(k) {
        k += 1;
        let Some(pose) = out[i] else { continue };
        for l in building.links.iter().filter(|l| l.inner && !l.broken) {
            let Some(b) = l.b else { continue };
            let (j, bend) = if l.a == first + i && own(b) {
                (b - first, l.bend)
            } else if b == first + i && own(l.a) {
                (l.a - first, -l.bend)
            } else {
                continue;
            };
            if out[j].is_none() {
                out[j] = Some(pose.then(l.point, bend));
                depth[j] = depth[i] + 1;
                order.push(j);
            }
        }
    }
    let mut out: Vec<Pose> = out.into_iter().map(|p| p.unwrap_or(Pose::REST)).collect();
    // L'autre bout tient aussi : la corde le ramène à sa place.
    if let Some((cell, at, _)) = ends.iter().max_by_key(|(c, ..)| depth[*c])
        && depth[*cell] > 0
    {
        let gap = out[*cell].apply(*at) - *at;
        let whole = depth[*cell] as f64;
        for (pose, d) in out.iter_mut().zip(&depth) {
            pose.shift -= gap * (*d as f64 / whole).min(1.0);
        }
    }
    out
}

/// Forme de collision pliée. `local` : du monde au repère de l'entité, à l'échelle.
#[must_use]
pub fn shape(part: &Part, poses: &[Pose], local: &dyn Fn(DVec3) -> Vec3) -> ColliderShape3d {
    let grid = part.grid();
    let stride = [1, grid[0], grid[0] * grid[1]];
    let corner = |index: usize, side: [usize; 3]| {
        let at = [0, 1, 2].map(|k| index / stride[k] % grid[k] + side[k]);
        let mut rest = DVec3::ZERO;
        for k in 0..3 {
            rest[k] = (2.0 * at[k] as f64 / grid[k] as f64 - 1.0) * part.block.half[k];
        }
        let rest = part.block.center + part.block.turn * rest;
        // Moyenne des cellules qui partagent ce coin : pas de fente entre elles.
        let (mut sum, mut count) = (DVec3::ZERO, 0.0);
        for other in 0..8_usize {
            let mut cell = 0;
            let mut inside = true;
            for k in 0..3 {
                let c = (at[k] + (other >> k & 1)).checked_sub(1);
                match c.filter(|c| *c < grid[k]) {
                    Some(c) => cell += c * stride[k],
                    None => inside = false,
                }
            }
            if inside {
                sum += poses[cell].apply(rest);
                count += 1.0;
            }
        }
        local(sum / count)
    };
    let parts: Vec<ShapePart3d> = (0..part.cells())
        .map(|i| {
            let points: Vec<Vec3> = (0..8)
                .map(|c| corner(i, [c & 1, c >> 1 & 1, c >> 2 & 1]))
                .collect();
            ShapePart3d {
                shape: ColliderShape3d::Convex {
                    points: points.into(),
                },
                offset: Vec3::ZERO,
                rotation: Vec3::ZERO,
            }
        })
        .collect();
    ColliderShape3d::Compound {
        parts: parts.into(),
    }
}

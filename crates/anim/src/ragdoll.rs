//! Ragdoll : chaque nœud du squelette devient un point (intégration de Verlet, gravité),
//! relié à son parent et à son grand-parent par des contraintes de distance (le corps garde
//! sa forme), posé sur le sol par [`GroundQuery`]. Ordre fixe, `f32` : déterministe.
//!
//! Déclenché par le composant [`Ragdoll`] (`active: true`, éventuellement une impulsion) ;
//! la pose part de la pose animée du moment.

use bevy_ecs::component::Component;
use glam::{DVec3, Mat3, Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::foot_ik::GroundQuery;
use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

fn yes() -> bool {
    true
}

/// Composant « Ragdoll ».
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ragdoll {
    /// Simulation active (sinon l'animation reprend).
    #[serde(default = "yes")]
    pub active: bool,
    /// Vitesse initiale (m/s) donnée à tous les os au déclenchement.
    #[serde(default)]
    pub impulse: [f32; 3],
    /// Position monde de chaque nœud (calculé).
    #[serde(default)]
    pub points: Vec<[f32; 3]>,
    /// Positions au tick précédent (vitesse implicite de Verlet, calculé).
    #[serde(default)]
    pub previous: Vec<[f32; 3]>,
    /// Point du monde d'où sont mesurées ces positions, fixé au déclenchement (calculé).
    #[serde(
        default,
        skip_serializing_if = "crate::active_ragdoll::is_center"
    )]
    pub origin: DVec3,
}

impl Ragdoll {
    /// Ragdoll actif avec une impulsion.
    #[must_use]
    pub fn with_impulse(impulse: [f32; 3]) -> Self {
        Self {
            active: true,
            impulse,
            points: Vec::new(),
            previous: Vec::new(),
            origin: DVec3::ZERO,
        }
    }
}

/// Gravité (m/s²).
const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
/// Itérations de contraintes par tick.
const ITERATIONS: usize = 12;
/// Rayon des points (épaisseur du corps au sol).
const RADIUS: f32 = 0.05;

/// Démarre la simulation depuis la pose monde `globals`.
pub fn start(rag: &mut Ragdoll, globals: &[Mat4], dt: f32) {
    let v = Vec3::from(rag.impulse) * dt;
    rag.points = globals
        .iter()
        .map(|m| m.w_axis.truncate().to_array())
        .collect();
    rag.previous = globals
        .iter()
        .map(|m| (m.w_axis.truncate() - v).to_array())
        .collect();
}

pub(crate) fn constraints(skeleton: &Skeleton) -> Vec<(usize, usize, f32)> {
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let pos = |i: usize| rest.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
    let mut out = Vec::new();
    for (i, node) in skeleton.nodes.iter().enumerate() {
        if let Some(p) = node.parent {
            out.push((i, p, pos(i).distance(pos(p))));
            if let Some(g) = skeleton.nodes.get(p).and_then(|n| n.parent) {
                out.push((i, g, pos(i).distance(pos(g))));
            }
        }
    }
    // Frères (épaules, hanches) : garde la largeur du corps.
    for (i, a) in skeleton.nodes.iter().enumerate() {
        for (j, b) in skeleton.nodes.iter().enumerate().skip(i + 1) {
            if a.parent.is_some() && a.parent == b.parent {
                out.push((i, j, pos(i).distance(pos(j))));
            }
        }
    }
    out
}

/// Un pas de simulation.
pub fn step(rag: &mut Ragdoll, skeleton: &Skeleton, ground: &dyn GroundQuery, dt: f32) {
    let n = skeleton.nodes.len();
    if rag.points.len() != n || rag.previous.len() != n {
        return;
    }
    let mut p: Vec<Vec3> = rag.points.iter().map(|x| Vec3::from(*x)).collect();
    let prev: Vec<Vec3> = rag.previous.iter().map(|x| Vec3::from(*x)).collect();
    let mut next = p.clone();
    for i in 0..n {
        next[i] = p[i] + (p[i] - prev[i]) * 0.99 + GRAVITY * dt * dt;
    }
    let links = constraints(skeleton);
    for _ in 0..ITERATIONS {
        for &(a, b, len) in &links {
            let d = next[b] - next[a];
            let dist = d.length();
            if dist < 1e-6 {
                continue;
            }
            let fix = d * (0.5 * (dist - len) / dist);
            next[a] += fix;
            next[b] -= fix;
        }
        for (i, q) in next.iter_mut().enumerate() {
            if let Some(g) = ground.ground_height(q.x, q.z, q.y + 1.0) {
                let floor = g + RADIUS;
                if q.y < floor {
                    q.y = floor;
                    // Frottement : la vitesse horizontale au sol diminue.
                    let v = *q - p[i];
                    p[i] += Vec3::new(v.x, 0.0, v.z) * 0.3;
                }
            }
        }
    }
    rag.previous = p.iter().map(|x| x.to_array()).collect();
    rag.points = next.iter().map(|x| x.to_array()).collect();
}

fn frame(u: Vec3, v: Vec3) -> Option<Quat> {
    let x = u.try_normalize()?;
    let z = u.cross(v).try_normalize()?;
    let y = z.cross(x);
    Some(Quat::from_mat3(&Mat3::from_cols(x, y, z)).normalize())
}

/// Matrices monde des nœuds d'après les points (rotation déduite des directions des os).
#[must_use]
pub fn globals(rag: &Ragdoll, skeleton: &Skeleton, root: Mat4) -> Option<Vec<Mat4>> {
    globals_from_points(&rag.points, skeleton, root)
}

/// Matrices monde des nœuds d'après des points (un par nœud) : rotations déduites des
/// directions des os (partagé avec le ragdoll actif).
#[must_use]
pub fn globals_from_points(
    points: &[[f32; 3]],
    skeleton: &Skeleton,
    root: Mat4,
) -> Option<Vec<Mat4>> {
    let n = skeleton.nodes.len();
    if points.len() != n {
        return None;
    }
    let rest = LocalPose::rest(skeleton);
    let rest_g = rest.globals(skeleton, root);
    let pos = |i: usize| Vec3::from(points[i]);
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); n];
    for (i, node) in skeleton.nodes.iter().enumerate() {
        if let Some(p) = node.parent.filter(|p| *p < n) {
            children[p].push(i);
        }
    }
    let mut out: Vec<Mat4> = Vec::with_capacity(n);
    for i in 0..n {
        let (scale, rest_rot, rest_pos) = rest_g[i].to_scale_rotation_translation();
        let rest_child = |c: usize| rest_g[c].w_axis.truncate() - rest_pos;
        let rot = match children[i].as_slice() {
            [c1, c2, ..] => frame(pos(*c1) - pos(i), pos(*c2) - pos(i))
                .zip(frame(rest_child(*c1), rest_child(*c2)))
                .map(|(now, then)| now * then.inverse() * rest_rot),
            [c] => {
                let (now, then) = (pos(*c) - pos(i), rest_child(*c));
                now.try_normalize()
                    .zip(then.try_normalize())
                    .map(|(a, b)| Quat::from_rotation_arc(b, a) * rest_rot)
            }
            [] => None,
        };
        let rot = rot.unwrap_or_else(|| {
            let parent = skeleton.nodes[i].parent.and_then(|p| out.get(p)).copied();
            parent.map_or(rest_rot, |m| {
                m.to_scale_rotation_translation().1 * rest.nodes[i].rotation
            })
        });
        out.push(Mat4::from_scale_rotation_translation(
            scale,
            rot.normalize(),
            pos(i),
        ));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::foot_ik::FlatGround;
    use crate::pose::tests::chain;

    fn run() -> Ragdoll {
        let s = chain();
        let root = Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0));
        let mut rag = Ragdoll::with_impulse([0.4, 0.0, 1.0]);
        start(&mut rag, &LocalPose::rest(&s).globals(&s, root), 0.05);
        for _ in 0..120 {
            step(&mut rag, &s, &FlatGround(0.0), 0.05);
        }
        rag
    }

    #[test]
    fn falls_to_ground_keeps_lengths_and_is_deterministic() {
        let s = chain();
        let a = run();
        assert_eq!(a, run());
        for p in &a.points {
            assert!(p[1] >= RADIUS - 1e-3 && p[1] < 0.5, "{p:?}");
        }
        let d = Vec3::from(a.points[1]).distance(Vec3::from(a.points[2]));
        assert!((d - 1.0).abs() < 0.05, "{d}");
        let g = globals(&a, &s, Mat4::IDENTITY).unwrap();
        // L'os a pointe vers b.
        let dir = g[1].transform_vector3(Vec3::Y).normalize();
        let expected = (Vec3::from(a.points[2]) - Vec3::from(a.points[1])).normalize();
        assert!((dir - expected).length() < 1e-3, "{dir} {expected}");
    }
}

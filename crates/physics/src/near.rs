//! Solides proches d'une région, pour ce qui se simule à part en les touchant : gouttes d'un
//! liquide. Relevés une fois par tick, puis interrogés des milliers de fois sans repasser par le
//! monde physique.

use glam::{DVec3, Quat, Vec3};
use rapier3d::prelude as rp;
use se_ecs::entity::Entity;

use crate::physics3d::{Physics3d, from_exact, from_q, from_v, pose_at, single, v};
use crate::query3d::{QueryFilter3d, owner};

/// Un solide relevé par [`Physics3d::solids_near`].
#[derive(Clone)]
pub struct NearSolid {
    /// Entité propriétaire.
    pub entity: Entity,
    /// `true` : corps dynamique, qu'une impulsion fait bouger.
    pub dynamic: bool,
    /// `true` : décor immobile.
    pub fixed: bool,
    shape: rp::SharedShape,
    at: DVec3,
    turn: Quat,
    /// Centre de rotation, vitesse et rotation (rad/s).
    pivot: Vec3,
    velocity: Vec3,
    spin: Vec3,
    /// Boîte englobante, à la fin du tick.
    low: Vec3,
    high: Vec3,
}

/// Point de la surface d'un solide le plus proche d'un autre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NearPoint {
    /// Point de la surface.
    pub point: Vec3,
    /// Vers l'extérieur du solide.
    pub normal: Vec3,
    /// Distance signée : négative à l'intérieur.
    pub distance: f32,
}

/// Forme simple d'un solide relevé, dans son propre repère.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NearForm {
    /// Rayon (m).
    Ball(f32),
    /// Demi-côtés (m).
    Block(Vec3),
}

impl NearSolid {
    /// Boule ou boîte qui remplace le solide, avec son centre et son orientation.
    #[must_use]
    pub fn form(&self) -> (NearForm, DVec3, Quat) {
        if let Some(ball) = self.shape.as_ball() {
            return (NearForm::Ball(single(ball.radius)), self.at, self.turn);
        }
        let bounds = self.shape.compute_local_aabb();
        let middle = from_v(bounds.center());
        let half = from_v(bounds.half_extents());
        let at = self.at + (self.turn * middle).as_dvec3();
        (NearForm::Block(half), at, self.turn)
    }

    /// Faux pour une surface sans épaisseur (terrain, modèle quelconque) : sa boîte ne la
    /// remplacerait pas.
    #[must_use]
    pub fn is_solid(&self) -> bool {
        self.shape.is_convex()
    }

    /// Rotation (rad/s).
    #[must_use]
    pub fn spin(&self) -> Vec3 {
        self.spin
    }

    /// Pose `back` secondes avant la fin du tick, d'après la vitesse du corps.
    fn pose(&self, back: f32) -> rp::Pose {
        if back == 0.0 || (self.velocity == Vec3::ZERO && self.spin == Vec3::ZERO) {
            return pose_at(self.at, self.turn);
        }
        let turned = Quat::from_scaled_axis(self.spin * -back);
        let at = self.pivot.as_dvec3()
            + (turned * (self.at - self.pivot.as_dvec3()).as_vec3() - self.velocity * back)
                .as_dvec3();
        pose_at(at, turned * self.turn)
    }

    /// `true` si une sphère de rayon `reach` autour de `p` peut toucher le solide.
    #[must_use]
    pub fn within(&self, p: Vec3, reach: f32) -> bool {
        p.cmpge(self.low - reach).all() && p.cmple(self.high + reach).all()
    }

    /// `true` si le solide touche la boîte de `low` à `high`.
    #[must_use]
    pub fn meets(&self, low: Vec3, high: Vec3) -> bool {
        self.low.cmple(high).all() && self.high.cmpge(low).all()
    }

    /// Vitesse du solide au point `p` (m/s).
    #[must_use]
    pub fn velocity_at(&self, p: Vec3) -> Vec3 {
        self.velocity + self.spin.cross(p - self.pivot)
    }

    /// Point de la surface le plus proche de `p`.
    #[must_use]
    pub fn nearest(&self, p: Vec3, back: f32) -> Option<NearPoint> {
        let found = self.shape.project_point(&self.pose(back), v(p), false);
        let point = from_v(found.point);
        let away = p - point;
        let distance = away.length();
        if distance < 1e-6 {
            return None;
        }
        let side = if found.is_inside { -1.0 } else { 1.0 };
        Some(NearPoint {
            point,
            normal: away / distance * side,
            distance: distance * side,
        })
    }

    /// Distance signée de `p` au solide, pour une grille de cellules de côté `cell`. Une paroi plus
    /// mince qu'une cellule, ou sans épaisseur, y compte pour une cellule : rien ne la traverse.
    #[must_use]
    pub fn gap(&self, p: Vec3, back: f32, cell: f32) -> f32 {
        let found = self.shape.project_point(&self.pose(back), v(p), false);
        let away = p - from_v(found.point);
        let distance = away.length();
        if self.shape.as_heightfield().is_some() {
            // Un terrain n'a rien au-dessous de lui.
            return if away.y < 0.0 { -distance } else { distance };
        }
        if self
            .shape
            .as_trimesh()
            .is_some_and(|m| m.pseudo_normals().is_none())
        {
            return distance - 0.5 * cell;
        }
        let half = single(self.shape.compute_local_aabb().half_extents().min_element());
        let pad = (0.5 * cell - half).max(0.0);
        if found.is_inside {
            -distance - pad
        } else {
            distance - pad
        }
    }

    /// Premier contact d'un trajet de `from` à `to` : part parcourue et normale.
    #[must_use]
    pub fn crossing(&self, from: Vec3, to: Vec3, back: f32) -> Option<(f32, Vec3)> {
        let ray = rp::Ray::new(v(from), v(to - from));
        let hit = self
            .shape
            .cast_ray_and_get_normal(&self.pose(back), &ray, 1.0, false)?;
        let normal = from_v(hit.normal);
        // Sortir d'un solide n'est pas un choc.
        (normal.dot(to - from) < 0.0).then_some((single(hit.time_of_impact), normal))
    }

    /// Boîte englobante, à la fin du tick.
    #[must_use]
    pub fn bounds(&self) -> (Vec3, Vec3) {
        (self.low, self.high)
    }

    /// Dit si le solide a bougé depuis un autre relevé.
    #[must_use]
    pub fn same_place(&self, other: &Self) -> bool {
        self.entity == other.entity && self.at == other.at && self.turn == other.turn
    }
}

impl Physics3d {
    /// Solides dont la boîte englobante touche celle de `low` à `high`, dans un ordre fixe.
    #[must_use]
    pub fn solids_near(&self, low: Vec3, high: Vec3, filter: &QueryFilter3d) -> Vec<NearSolid> {
        let world = self.rapier();
        let region = rp::Aabb::new(v(low), v(high));
        let mut found: Vec<(rp::ColliderHandle, NearSolid)> = filter.with(&|_| true, |f| {
            world
                .query_pipeline_with_filter(f)
                .intersect_aabb_conservative(region)
                .flat_map(|(handle, collider)| {
                    let body = collider.parent().and_then(|b| world.bodies.get(b));
                    let (mut velocity, mut spin, mut pivot) = (Vec3::ZERO, Vec3::ZERO, Vec3::ZERO);
                    if let Some(body) = body.filter(|b| !b.is_fixed()) {
                        velocity = from_v(body.linvel());
                        spin = from_v(body.angvel());
                        pivot = from_v(body.center_of_mass());
                    }
                    // Un seau est fait de plusieurs parois : chacune retient le liquide.
                    let parts: Vec<(rp::Pose, rp::SharedShape)> = match collider
                        .shape()
                        .as_compound()
                    {
                        Some(compound) => (compound.shapes().iter())
                            .map(|(local, shape)| (*collider.position() * *local, shape.clone()))
                            .collect(),
                        None => vec![(*collider.position(), collider.shared_shape().clone())],
                    };
                    let fixed = body.is_none_or(|b| b.is_fixed());
                    let (entity, dynamic) = (owner(collider), body.is_some_and(|b| b.is_dynamic()));
                    parts.into_iter().map(move |(pose, shape)| {
                        let (at, turn) = (from_exact(pose.translation), from_q(pose.rotation));
                        let bounds = shape.compute_aabb(&pose);
                        let solid = NearSolid {
                            entity,
                            dynamic,
                            fixed,
                            shape,
                            at,
                            turn,
                            pivot,
                            velocity,
                            spin,
                            low: from_v(bounds.mins),
                            high: from_v(bounds.maxs),
                        };
                        (handle, solid)
                    })
                })
                .collect()
        });
        found.sort_by_key(|(handle, _)| handle.into_raw_parts());
        found.into_iter().map(|(_, solid)| solid).collect()
    }

    /// `true` si [`Self::solids_near`] rendrait encore `before` pour cette boîte : aucun solide n'y a
    /// bougé, n'y est apparu ni n'en a disparu. Ne range rien en mémoire : à préférer pour surveiller
    /// un endroit calme.
    #[must_use]
    pub fn still_near(
        &self,
        (low, high): (Vec3, Vec3),
        filter: &QueryFilter3d,
        before: &[NearSolid],
    ) -> bool {
        let world = self.rapier();
        let region = rp::Aabb::new(v(low), v(high));
        let known = |entity, pose: &rp::Pose| {
            let (at, turn) = (from_exact(pose.translation), from_q(pose.rotation));
            (before.iter()).any(|s| s.entity == entity && s.at == at && s.turn == turn)
        };
        let mut count = 0;
        let same = filter.with(&|_| true, |f| {
            world
                .query_pipeline_with_filter(f)
                .intersect_aabb_conservative(region)
                .all(|(_, collider)| {
                    let entity = owner(collider);
                    match collider.shape().as_compound() {
                        Some(compound) => compound.shapes().iter().all(|(local, _)| {
                            count += 1;
                            known(entity, &(*collider.position() * *local))
                        }),
                        None => {
                            count += 1;
                            known(entity, collider.position())
                        }
                    }
                })
        });
        same && count == before.len()
    }
}

//! SimpleEngine: moving kinematic bodies while nothing else is awake.
//!
//! A step prepares a solver, refits its trees and walks every awake body even when all of
//! them are kinematic: a hundred cars on an empty road. When none of them comes near something it
//! could push or trigger, a step boils down to putting them at their new place, which is all
//! [`PhysicsPipeline::glide`] does.

use crate::alloc_prelude::*;

use crate::dynamics::{
    ImpulseJointSet, IntegrationParameters, IslandManager, MultibodyJointSet, RigidBodyHandle,
    RigidBodySet, RigidBodyType, RigidBodyVelocity, SoftBodySet,
};
use crate::geometry::{Aabb, BroadPhaseBvh, Collider, ColliderHandle, ColliderSet};
use crate::math::Pose;
use parry::bounding_volume::BoundingVolume;

use super::PhysicsPipeline;

/// Where a kinematic body goes during a [`PhysicsPipeline::glide`].
#[derive(Copy, Clone, Debug)]
pub struct KinematicGlide {
    /// The kinematic body to move.
    pub body: RigidBodyHandle,
    /// Its pose `integration_parameters.dt` seconds before the arrival: gives its velocity.
    pub before: Pose,
    /// Its pose at the arrival.
    pub to: Pose,
}

fn body_type(co: &Collider, bodies: &RigidBodySet) -> RigidBodyType {
    co.parent
        .and_then(|p| bodies.get(p.handle))
        .map_or(RigidBodyType::Fixed, |rb| rb.body_type)
}

/// Same filter as the broad phase: can these two colliders have contacts or intersections?
fn may_meet(one: &Collider, two: &Collider, bodies: &RigidBodySet) -> bool {
    let (type1, type2) = (body_type(one, bodies), body_type(two, bodies));
    (one.flags.active_collision_types.test(type1, type2)
        || two.flags.active_collision_types.test(type1, type2))
        && one
            .flags
            .collision_groups
            .test(two.flags.collision_groups)
}

impl PhysicsPipeline {
    /// Moves kinematic bodies without running a step, if that gives the same result: returns
    /// `false`, having changed nothing, when a full step is needed. The caller then steps as usual.
    ///
    /// Without any move, one call stands for one step: the world ends up exactly as after it. With
    /// moves, one call stands for a whole tick, and only the order in which later contacts are
    /// found may differ.
    ///
    /// A full step is needed as soon as a dynamic body is awake, a change made by the user is
    /// pending, the world has joints or soft bodies, or a moved body comes near a collider it
    /// could touch.
    #[allow(clippy::too_many_arguments)]
    pub fn glide(
        &mut self,
        integration_parameters: &IntegrationParameters,
        islands: &IslandManager,
        broad_phase: &mut BroadPhaseBvh,
        bodies: &mut RigidBodySet,
        colliders: &mut ColliderSet,
        impulse_joints: &ImpulseJointSet,
        multibody_joints: &MultibodyJointSet,
        soft_bodies: &SoftBodySet,
        moves: &[KinematicGlide],
    ) -> bool {
        let pending = !bodies.modified_bodies.is_empty()
            || !colliders.modified_colliders.is_empty()
            || !colliders.removed_colliders.is_empty();
        if pending
            || !impulse_joints.is_empty()
            || multibody_joints.multibodies().next().is_some()
            || !soft_bodies.is_empty()
            || islands.active_bodies().any(|h| {
                bodies
                    .get(h)
                    .is_none_or(|rb| rb.body_type != RigidBodyType::KinematicPositionBased)
            })
        {
            return false;
        }

        self.join_deferred_bvh_optimize(broad_phase);
        let mut places = core::mem::take(&mut self.end_step_collider_aabbs);
        places.clear();
        // What the last step moved has not been compared with its new neighbours yet.
        let free = broad_phase.unseen().iter().all(|handle| {
            let (Some(co), Some(leaf)) = (
                colliders.get(*handle),
                broad_phase.tree.leaf_node(handle.into_raw_parts().0),
            ) else {
                return false;
            };
            is_alone(broad_phase, bodies, colliders, (*handle, co), &leaf.aabb())
        }) && moves.iter().all(|m| {
            glide_is_free(
                integration_parameters,
                broad_phase,
                bodies,
                colliders,
                m,
                &mut places,
            )
        });
        if !free {
            places.clear();
            self.end_step_collider_aabbs = places;
            return false;
        }

        // A body at rest has no velocity: the full step finds it from the pose it does not leave.
        for handle in islands.active_bodies() {
            let rb = bodies.index_mut_internal(handle);
            if rb.vels != RigidBodyVelocity::zero() {
                rb.vels = RigidBodyVelocity::zero();
            }
        }
        let inv_dt = integration_parameters.inv_dt();
        for m in moves {
            let rb = bodies.index_mut_internal(m.body);
            rb.pos.position = m.before;
            rb.pos.next_position = m.to;
            rb.vels = rb
                .pos
                .interpolate_velocity(inv_dt, rb.mprops.local_mprops.local_com);
            rb.pos.position = m.to;
            for handle in rb.colliders.0.iter() {
                let co = colliders.index_mut_internal(*handle);
                if let Some(parent) = &co.parent {
                    co.pos = crate::geometry::ColliderPosition(m.to * parent.pos_wrt_parent);
                }
            }
            rb.mprops.update_world_mass_properties(rb.body_type, &m.to);
        }
        if moves.is_empty() {
            // The tree still ages as in a step: its shape gives the order of the contacts to come,
            // hence the way a pile falls.
            let mut events = Vec::new();
            broad_phase.update(
                integration_parameters,
                colliders,
                bodies,
                &[],
                &[],
                &mut events,
            );
            debug_assert!(events.is_empty());
        } else {
            broad_phase.glide_aabbs(integration_parameters, &places);
        }
        self.end_step_collider_aabbs = places;
        true
    }
}

/// Can this body reach its new pose without meeting anything? Adds the broad-phase AABB of its
/// colliders at the arrival to `places`.
fn glide_is_free(
    params: &IntegrationParameters,
    broad_phase: &BroadPhaseBvh,
    bodies: &RigidBodySet,
    colliders: &ColliderSet,
    m: &KinematicGlide,
    places: &mut Vec<(ColliderHandle, Aabb)>,
) -> bool {
    let Some(rb) = bodies.get(m.body) else {
        return false;
    };
    if rb.body_type != RigidBodyType::KinematicPositionBased
        || rb.soft_ccd_prediction() > 0.0
        || !m.to.is_finite()
        || !m.before.is_finite()
    {
        return false;
    }
    rb.colliders.0.iter().all(|handle| {
        let Some(co) = colliders.get(*handle) else {
            return false;
        };
        let Some(parent) = &co.parent else {
            return false;
        };
        if !co.is_enabled() {
            return true;
        }
        // Two moved colliders that may meet would have to be compared at both ends.
        let kinematic = RigidBodyType::KinematicPositionBased;
        if co.flags.active_collision_types.test(kinematic, kinematic) {
            return false;
        }
        let leaf_index = handle.into_raw_parts().0;
        let Some(leaf) = broad_phase.tree.leaf_node(leaf_index) else {
            return false;
        };
        let aabb = co
            .shape
            .compute_aabb(&(m.to * parent.pos_wrt_parent))
            .loosened(co.contact_skin() + params.prediction_distance() / 2.0);
        if !(aabb.mins.is_finite() && aabb.maxs.is_finite()) {
            return false;
        }
        // Everything between the leaf it leaves and the one it gets, margins included.
        let mut swept = aabb.loosened(broad_phase.change_detection_skin(params, &aabb));
        swept.merge(&leaf.aabb());
        places.push((*handle, aabb));
        is_alone(broad_phase, bodies, colliders, (*handle, co), &swept)
    })
}

/// Is there nothing in `aabb` that this collider could touch, nor anything it was near until now?
fn is_alone(
    broad_phase: &BroadPhaseBvh,
    bodies: &RigidBodySet,
    colliders: &ColliderSet,
    (handle, co): (ColliderHandle, &Collider),
    aabb: &Aabb,
) -> bool {
    let index = handle.into_raw_parts().0;
    !broad_phase.has_pairs(handle)
        && broad_phase.tree.intersect_aabb(aabb).all(|other| {
            other == index
                || colliders
                    .get_unknown_gen(other)
                    .is_none_or(|(two, _)| !two.is_enabled() || !may_meet(co, two, bodies))
        })
}

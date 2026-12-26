//! SimpleEngine (phase 174): the engine's own solver, `se_solver`, fed from Rapier's contacts.
//!
//! The awake bodies are cut into groups that share no constraint. One thread reads a group, solves
//! all its substeps and writes it back; the groups never wait for each other, so the result does
//! not depend on the number of threads.

use crate::alloc_prelude::*;
use crate::dynamics::solver::manifold_store::ManifoldStore;
use crate::dynamics::solver::solver_contact_graph::{ContactRef, SolverContactGraph};
use crate::dynamics::{
    IntegrationParameters, IslandManager, RigidBody, RigidBodyHandle, RigidBodySet, RigidBodyType,
    RigidBodyVelocity,
};
use crate::geometry::{ContactManifold, is_bouncy};
use crate::math::{MAX_MANIFOLD_POINTS, Pose, Real, Rotation, Vector};
use crate::utils::canonicalize_zero;
use core::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use se_solver::glam::{Quat, Vec3};
use rayon::prelude::*;
use se_solver::{
    BodyInput, ContactInput, ContactOutput, Group, POINTS, PointInput, Settings, Softness, Spin,
};

/// Contacts a group gathers before the next island opens another one.
const GROUP_CONTACTS: u32 = 192;

/// Largest rotation of one step (rad), as in the original solver.
const MAX_ROTATION: Real = 0.25 * core::f64::consts::PI;

#[derive(Default)]
struct Job {
    group: Group,
    bodies: Vec<RigidBodyHandle>,
    contacts: Vec<ContactRef>,
    /// Extra substeps asked by one of the bodies.
    extra: usize,
}

/// Working memory of the grouped solver.
#[derive(Default)]
pub(crate) struct GroupedSolver {
    jobs: Vec<Job>,
    refs: Vec<ContactRef>,
    owners: Vec<u32>,
    /// Island of each awake body, renumbered from zero.
    island_of: Vec<u32>,
    /// Number of each awake body in its group.
    local: Vec<u32>,
    renumbered: Vec<u32>,
    contacts_per_island: Vec<u32>,
    group_of: Vec<u32>,
}

impl GroupedSolver {
    /// Solves the awake bodies; returns whether one of them moves fast enough for the continuous
    /// collision pass.
    pub(crate) fn solve(
        &mut self,
        params: &IntegrationParameters,
        islands: &IslandManager,
        awake: usize,
        bodies: &mut RigidBodySet,
        graph: &SolverContactGraph,
        store: &ManifoldStore,
    ) -> bool {
        let awake = islands.island(awake).bodies();
        let used = self.share_out(awake, bodies, graph, store);
        let any_fast = AtomicBool::new(false);
        let local = &self.local;
        let bodies = AtomicPtr::new(bodies as *mut RigidBodySet);
        self.jobs[..used]
            .par_iter_mut()
            .with_max_len(1)
            .for_each(|job| {
                // SAFETY: a body belongs to one group, and a contact to the group of its bodies: each
                // task reads and writes its own bodies and manifolds only.
                let bodies = unsafe { &mut *bodies.load(Ordering::Relaxed) };
                if job.run(params, bodies, store, local) {
                    any_fast.store(true, Ordering::Relaxed);
                }
            });
        any_fast.into_inner()
    }

    /// Hands the bodies and contacts out to the groups; returns the number of groups.
    fn share_out(
        &mut self,
        awake: &[RigidBodyHandle],
        bodies: &RigidBodySet,
        graph: &SolverContactGraph,
        store: &ManifoldStore,
    ) -> usize {
        // Islands, renumbered in the order of the bodies.
        self.island_of.clear();
        self.renumbered.clear();
        let mut islands = 0u32;
        for handle in awake {
            let id = bodies[*handle].ids.island_id as usize;
            if self.renumbered.len() <= id {
                self.renumbered.resize(id + 1, u32::MAX);
            }
            let slot = &mut self.renumbered[id];
            if *slot == u32::MAX {
                *slot = islands;
                islands += 1;
            }
            self.island_of.push(*slot);
        }

        // Contacts, color by color: neighbors in the list seldom share a body.
        self.refs.clear();
        for (_, bucket) in graph.buckets() {
            self.refs.extend_from_slice(bucket);
        }
        let island_of = &self.island_of;
        self.refs
            .par_chunks(512)
            .map(|refs| {
                let mut owners = [0u32; 512];
                for (i, (r, owner)) in refs.iter().zip(&mut owners).enumerate() {
                    if let Some(next) = refs.get(i + 8) {
                        store.prefetch_pair(*next);
                    }
                    if let Some(next) = refs.get(i + 4) {
                        store.prefetch_manifold(*next);
                    }
                    let [a, b] = store.get(*r).data.solver_body_ids;
                    *owner = island_of
                        .get(a as usize)
                        .or_else(|| island_of.get(b as usize))
                        .copied()
                        .unwrap_or(0);
                }
                owners
            })
            .collect_into_vec_flat(&mut self.owners, self.refs.len());

        self.contacts_per_island.clear();
        self.contacts_per_island.resize(islands as usize, 0);
        for owner in &self.owners {
            self.contacts_per_island[*owner as usize] += 1;
        }

        // Small islands share a group: four contacts at a time, whatever island they are from.
        self.group_of.clear();
        let (mut group, mut held) = (0u32, 0u32);
        for count in &self.contacts_per_island {
            if held > 0 && held + count > GROUP_CONTACTS {
                group += 1;
                held = 0;
            }
            self.group_of.push(group);
            held += count.max(&1);
        }
        let used = if awake.is_empty() { 0 } else { group as usize + 1 };
        if self.jobs.len() < used {
            self.jobs.resize_with(used, Job::default);
        }
        for job in &mut self.jobs[..used] {
            job.bodies.clear();
            job.contacts.clear();
            job.extra = 0;
        }
        self.local.clear();
        for (handle, island) in awake.iter().zip(&self.island_of) {
            let job = &mut self.jobs[self.group_of[*island as usize] as usize];
            job.bodies.push(*handle);
            // Number 0 is the world.
            self.local.push(job.bodies.len() as u32);
        }
        for (r, owner) in self.refs.iter().zip(&self.owners) {
            self.jobs[self.group_of[*owner as usize] as usize]
                .contacts
                .push(*r);
        }
        used
    }
}

/// Collects fixed-size chunk results into one flat list.
trait CollectFlat {
    fn collect_into_vec_flat(self, out: &mut Vec<u32>, len: usize);
}

impl<I: IndexedParallelIterator<Item = [u32; 512]>> CollectFlat for I {
    fn collect_into_vec_flat(self, out: &mut Vec<u32>, len: usize) {
        let chunks: Vec<[u32; 512]> = self.collect();
        out.clear();
        for chunk in &chunks {
            let left = (len - out.len()).min(512);
            out.extend_from_slice(&chunk[..left]);
        }
    }
}

impl Job {
    /// Reads, solves and writes back one group.
    fn run(
        &mut self,
        params: &IntegrationParameters,
        bodies: &mut RigidBodySet,
        store: &ManifoldStore,
        local: &[u32],
    ) -> bool {
        self.extra = (self.bodies.iter())
            .map(|h| bodies[*h].additional_solver_iterations())
            .max()
            .unwrap_or(0);
        let substeps = params.num_solver_iterations + self.extra;
        let h = params.dt / substeps as Real;
        self.group.clear();
        for handle in &self.bodies {
            self.group.bodies.push(read_body(&bodies[*handle], h));
        }
        for (i, r) in self.contacts.iter().enumerate() {
            if let Some(next) = self.contacts.get(i + 8) {
                store.prefetch_pair(*next);
            }
            if let Some(next) = self.contacts.get(i + 4) {
                store.prefetch_manifold(*next);
            }
            let manifold = store.get(*r);
            let contact = read_contact(manifold, &self.bodies, bodies, local);
            self.group.contacts.push(contact);
        }

        let soft = |s: &crate::dynamics::SpringCoefficients<Real>| Softness {
            push: s.erp_inv_dt(h) as f32,
            kept: s.cfm_factor(h) as f32,
        };
        self.group.solve(&Settings {
            substep: h as f32,
            substeps,
            softness: [
                soft(&params.contact_softness),
                soft(&params.static_contact_softness),
            ],
            max_push: params.max_corrective_velocity() as f32,
            max_linear: params.max_linear_velocity().min(1.0e18) as f32,
            max_angular: (MAX_ROTATION * params.inv_dt()) as f32,
        });

        for (r, out) in self.contacts.iter().zip(self.group.contacts_out()) {
            // SAFETY: the contact belongs to this group alone.
            write_contact(unsafe { store.get_mut(*r) }, &out);
        }
        let mut any_fast = false;
        for (handle, out) in self.bodies.iter().zip(self.group.bodies_out().skip(1)) {
            any_fast |= write_body(bodies.index_mut_internal(*handle), &out, params);
        }
        any_fast
    }
}

fn read_body(rb: &RigidBody, h: Real) -> BodyInput {
    let mut body = BodyInput {
        linear: single(rb.vels.linvel),
        angular: single(rb.angvel()),
        fast_rotation: rb.ccd.allow_fast_rotation,
        ..Default::default()
    };
    if !rb.is_dynamic_or_kinematic() || rb.is_sleeping() {
        return body;
    }
    let mass = &rb.mprops;
    let inertia = &mass.effective_world_inv_inertia;
    body.inv_mass = single(mass.effective_inv_mass);
    body.inv_inertia = [
        inertia.m11 as f32,
        inertia.m12 as f32,
        inertia.m13 as f32,
        inertia.m22 as f32,
        inertia.m23 as f32,
        inertia.m33 as f32,
    ];
    body.linear_gain = single(rb.forces.force * mass.effective_inv_mass * h);
    body.angular_gain = single(*inertia * rb.forces.torque * h);
    if rb.forces.gyroscopic_forces_enabled && rb.is_dynamic() {
        let local = &mass.local_mprops;
        let inertia = local.principal_inertia();
        // A cube or a ball turns the same way around any axis.
        if inertia.max_element() > inertia.min_element() * 1.001 {
            let axes = rb.pos.position.rotation * local.principal_inertia_local_frame;
            body.spin = Some(Spin {
                axes: Quat::from_xyzw(axes.x as f32, axes.y as f32, axes.z as f32, axes.w as f32),
                inertia: single(inertia),
                inv_inertia: single(local.inv_principal_inertia),
            });
        }
    }
    body
}

fn write_body(
    rb: &mut RigidBody,
    out: &se_solver::BodyOutput,
    params: &IntegrationParameters,
) -> bool {
    let solved = RigidBodyVelocity {
        linvel: double(out.linear),
        angvel: double(out.angular),
    };
    rb.vels = solved.apply_damping(params.dt, &rb.damping);
    if rb.body_type != RigidBodyType::KinematicPositionBased {
        let local_com = rb.mprops.local_mprops.local_com;
        let start = rb.pos.position.prepend_translation(local_com);
        let t = out.turn;
        let turn = Rotation::from_xyzw(t.x.into(), t.y.into(), t.z.into(), t.w.into());
        let end = Pose::from_parts(
            start.translation + double(out.shift),
            (turn * start.rotation).normalize(),
        );
        rb.pos.next_position = end.prepend_translation(-local_com);
    }
    if params.max_ccd_substeps == 0 || !rb.is_dynamic() {
        rb.ccd_vels = RigidBodyVelocity::zero();
        return false;
    }
    rb.ccd_vels = rb
        .pos
        .interpolate_velocity(params.inv_dt(), rb.local_center_of_mass());
    let fast = rb.ccd.is_moving_fast_with_next_position(
        params.dt,
        &rb.ccd_vels,
        &rb.pos,
        rb.mprops.local_mprops.local_com,
        rb.mprops.max_extent(),
    );
    rb.ccd.ccd_active = fast;
    fast
}

fn read_contact(
    manifold: &ContactManifold,
    handles: &[RigidBodyHandle],
    bodies: &RigidBodySet,
    local: &[u32],
) -> ContactInput {
    let data = &manifold.data;
    let side = |id: u32, held: bool| {
        if held { 0 } else { local.get(id as usize).copied().unwrap_or(0) }
    };
    let ids = [
        side(data.solver_body_ids[0], data.relative_dominance > 0),
        side(data.solver_body_ids[1], data.relative_dominance < 0),
    ];
    // Center of mass and rotation of a side; the world has its points in world space.
    let pose = |id: u32| {
        (id != 0).then(|| {
            let rb = &bodies[handles[id as usize - 1]];
            (rb.pos.position).prepend_translation(rb.mprops.local_mprops.local_com)
        })
    };
    let poses = [pose(ids[0]), pose(ids[1])];
    let centers = poses.map(|p| p.map(|p| p.translation));
    // Arms on the world's side are measured from the other body, where numbers stay small.
    let origin = centers[1].or(centers[0]).unwrap_or(Vector::ZERO);
    let at = |s: usize, anchor: Vector| poses[s].map_or(anchor, |p| p * anchor);
    let arm = |s: usize, dp: Vector| if ids[s] == 0 { dp - origin } else { dp };

    let count = data.num_active_contacts().min(MAX_MANIFOLD_POINTS).min(POINTS);
    let share = 1.0 / count.max(1) as Real;
    let normal = -data.normal;
    let (mut slide, mut drag, mut twist) = (Vector::ZERO, Vector::ZERO, 0.0);
    let mut points = [PointInput::default(); POINTS];
    for (contact, point) in data.solver_contacts[..count].iter().zip(&mut points) {
        let p = &manifold.points[contact.contact_indices()[0] as usize].data;
        *point = PointInput {
            arms: [single(arm(0, p.solver_dp1)), single(arm(1, p.solver_dp2))],
            gap: (at(0, contact.anchor1) - at(1, contact.anchor2)).dot(normal) as f32,
            load: p.warmstart_impulse as f32,
            fresh: is_bouncy(1.0e-3, p.impulse == 0.0) != 0.0,
        };
        slide += contact.tangent_velocity * share;
        drag += p.warmstart_tangent_world * share;
        twist += p.warmstart_twist_impulse * share;
    }
    ContactInput {
        bodies: ids,
        normal: single(normal),
        friction: data.friction as f32,
        restitution: data.restitution as f32,
        count: count as u8,
        anchored: ids.contains(&0),
        points,
        slide: single(slide),
        drag: single(drag),
        twist: twist as f32,
    }
}

fn write_contact(manifold: &mut ContactManifold, out: &ContactOutput) {
    let clean = |v: f32| Real::from(canonicalize_zero(v));
    let count = manifold.data.num_active_contacts().min(MAX_MANIFOLD_POINTS).min(POINTS);
    for k in 0..count {
        let id = manifold.data.solver_contacts[k].contact_indices()[0] as usize;
        let p = &mut manifold.points[id].data;
        p.warmstart_impulse = clean(out.load[k]);
        p.impulse = clean(out.total[k]);
        p.warmstart_tangent_impulse = out.tangent.map(clean).into();
        p.tangent_impulse = out.tangent_total.map(clean).into();
        p.warmstart_tangent_world =
            Vector::new(clean(out.drag.x), clean(out.drag.y), clean(out.drag.z));
        p.warmstart_twist_impulse = clean(out.twist);
    }
}

fn single(v: Vector) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn double(v: Vec3) -> Vector {
    Vector::new(v.x.into(), v.y.into(), v.z.into())
}

//! Le squelette articulé dans le monde physique : un solide par os, des articulations limitées et
//! des muscles qui les tirent vers un angle, sans dépasser leur force.

use glam::{DVec3, Quat, Vec3};
use rapier3d::prelude as rp;
use se_ecs::entity::Entity;
use se_physics::convert::{from_exact, from_q, from_v, pose_at, pose_of, v};
use se_physics::{CollisionLayer, CollisionMask, with_flesh};

use crate::plan::{CreaturePlan, Leg, TOES};

/// Itérations du solveur ajoutées : un tronc lourd porté par des pattes légères.
const EXTRA_ITERATIONS: usize = 4;
/// Débattement d'une hanche autour de chaque axe (rad).
const HIP_RANGE: f64 = 1.6;
/// Débattement d'une cheville (rad).
const ANKLE_RANGE: f64 = 0.9;
/// Flexion la plus petite et la plus grande d'un genou (rad).
const KNEE_RANGE: [f32; 2] = [0.05, 2.7];
/// Couple d'un muscle rapporté au poids porté × longueur de patte.
const HIP_TORQUE: f32 = 1.3;
const KNEE_TORQUE: f32 = 1.1;
const ANKLE_TORQUE: f32 = 0.45;
/// Raideur : couple maximal atteint à cet écart (rad).
const FULL_EFFORT: f32 = 0.1;
/// Amortissement, en part du temps propre de la patte.
const DAMPING: f32 = 0.12;

const ANGLES: [rp::JointAxis; 3] = [
    rp::JointAxis::AngX,
    rp::JointAxis::AngY,
    rp::JointAxis::AngZ,
];

/// Géométrie d'une patte, calculée une fois.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limb {
    pub leg: Leg,
    /// Direction hanche → pied au repos.
    down: Vec3,
    /// Axe du genou au repos.
    hinge: Vec3,
    /// Angle à la hanche entre la cuisse et la ligne hanche → pied, au repos.
    alpha: f32,
    /// Flexion du genou au repos.
    bend: f32,
}

impl Limb {
    pub(crate) fn new(leg: Leg) -> Self {
        let line = leg.foot - leg.hip;
        let (alpha, bend) = triangle(leg.upper, leg.lower, line.length());
        Self {
            leg,
            down: line.normalize_or(Vec3::NEG_Y),
            hinge: leg.hinge(),
            alpha,
            bend,
        }
    }

    /// Du genou au repos (depuis la hanche), puis du pied (depuis le genou).
    pub(crate) fn bones(&self) -> [Vec3; 2] {
        let upper = Quat::from_axis_angle(self.hinge, -self.alpha) * self.down * self.leg.upper;
        [upper, self.leg.foot - self.leg.hip - upper]
    }

    /// Rotation de la cuisse (repère du corps) et du genou (autour de son axe) qui amènent le
    /// pied à `target`, mesuré depuis la hanche.
    pub(crate) fn reach(&self, target: Vec3) -> (Quat, f32) {
        let (upper, lower) = (self.leg.upper, self.leg.lower);
        let least = (upper - lower).abs() * 1.02 + 1e-4;
        let far = target.length().min((upper + lower) * 0.998).max(least);
        let (alpha, bend) = triangle(upper, lower, far);
        let turn = Quat::from_rotation_arc(self.down, target.normalize_or(self.down));
        (
            turn * Quat::from_axis_angle(self.hinge, self.alpha - alpha),
            bend.clamp(KNEE_RANGE[0], KNEE_RANGE[1]) - self.bend,
        )
    }
}

/// Angle à la hanche et flexion du genou d'une patte dont le bout est à `far` de la hanche.
fn triangle(upper: f32, lower: f32, far: f32) -> (f32, f32) {
    let corner =
        |a: f32, b: f32, c: f32| ((a * a + b * b - c * c) / (2.0 * a * b)).clamp(-1.0, 1.0);
    let hip = corner(upper, far.max(1e-4), lower).acos();
    let knee = corner(upper, lower, far).acos();
    (hip, std::f32::consts::PI - knee)
}

/// Une patte dans le monde physique.
#[derive(Debug, Clone)]
struct LegRig {
    limb: Limb,
    upper: rp::RigidBodyHandle,
    lower: rp::RigidBodyHandle,
    sole: Option<rp::RigidBodyHandle>,
    hip: rp::ImpulseJointHandle,
    knee: rp::ImpulseJointHandle,
    ankle: Option<rp::ImpulseJointHandle>,
    /// Couple maximal de la hanche, du genou et de la cheville (N·m).
    force: [f32; 3],
    /// Ce qui touche le sol.
    tip: rp::ColliderHandle,
}

/// Une créature dans le monde physique.
#[derive(Debug, Clone)]
pub struct Rig {
    trunk: rp::RigidBodyHandle,
    trunk_colliders: Vec<rp::ColliderHandle>,
    legs: Vec<LegRig>,
    /// Longueur de patte (m).
    pub scale: f32,
}

/// Ce qu'une patte sent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LegFelt {
    /// Bout de la patte (m, repère du corps).
    pub foot: Vec3,
    /// Le bout appuie sur quelque chose.
    pub touches: bool,
}

/// Ce que la créature sent de son corps.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Felt {
    /// Centre du tronc (monde).
    pub at: DVec3,
    /// Orientation du tronc.
    pub rotation: Quat,
    /// Vitesse du tronc (m/s, monde).
    pub velocity: Vec3,
    /// Vitesse de rotation (rad/s, monde).
    pub spin: Vec3,
    /// Une patte après l'autre.
    pub legs: Vec<LegFelt>,
    /// Le tronc touche quelque chose.
    pub belly: bool,
}

fn capsule(from: Vec3, to: Vec3, radius: f32) -> rp::ColliderBuilder {
    rp::ColliderBuilder::capsule_from_endpoints(v(from), v(to), radius.into())
}

/// Masse d'un os de patte : ses muscles l'entourent, plus larges que la peau de son bout.
fn flesh(mass: f32, bone: Vec3, radius: f32) -> rp::MassProperties {
    let wide = radius.max(0.2 * bone.length());
    let shape = rp::Capsule::new(v(Vec3::ZERO), v(bone), wide.into());
    let mut props = rp::Shape::mass_properties(&shape, 1.0);
    props.set_mass(mass.into(), true);
    props
}

/// Moments d'inertie d'une boîte pleine de côtés `size`.
fn box_inertia(mass: f32, size: Vec3) -> Vec3 {
    let s = size * size;
    Vec3::new(s.y + s.z, s.x + s.z, s.x + s.y) * (mass / 12.0)
}

impl Rig {
    /// Pose la créature, pattes au repos : `at` est le centre du tronc, `turn` son orientation.
    #[must_use]
    pub fn insert(
        world: &mut rp::PhysicsWorld,
        entity: Entity,
        plan: &CreaturePlan,
        at: DVec3,
        turn: Quat,
    ) -> Self {
        let place = |local: Vec3| pose_at(at + (turn * local).as_dvec3(), turn);
        let skin = |c: rp::ColliderBuilder| {
            c.friction(0.9)
                .restitution(0.0)
                .collision_groups(CollisionMask::ALL.groups(CollisionLayer::Ragdoll))
                .active_hooks(
                    rp::ActiveHooks::FILTER_CONTACT_PAIRS | rp::ActiveHooks::MODIFY_SOLVER_CONTACTS,
                )
                .user_data(with_flesh(entity, 0.0))
        };
        let body = |local: Vec3| {
            rp::RigidBodyBuilder::dynamic()
                .pose(place(local))
                .additional_solver_iterations(EXTRA_ITERATIONS)
                .angular_damping(0.05)
                .user_data(u128::from(entity.to_bits()))
        };
        let scale = plan.leg_length();
        let half = plan.body * 0.5;
        let border = 0.9 * half.min_element();
        let core = (half - Vec3::splat(border)).max(Vec3::splat(1e-3));
        let trunk_mass = plan.trunk_mass();
        let (trunk, hull) = world.insert(
            body(Vec3::ZERO)
                .additional_mass_properties(rp::MassProperties::new(
                    v(plan.trunk_centre()),
                    trunk_mass.into(),
                    v(box_inertia(trunk_mass, plan.body)),
                ))
                .build(),
            skin(rp::ColliderBuilder::round_cuboid(
                core.x.into(),
                core.y.into(),
                core.z.into(),
                border.into(),
            ))
            .density(0.0),
        );
        let mut trunk_colliders = vec![hull];
        if plan.head > 0.0 {
            let head = skin(rp::ColliderBuilder::ball((0.5 * plan.head).into()))
                .translation(v(plan.head_place()))
                .density(0.0);
            trunk_colliders.push(world.insert_collider(head, Some(trunk)));
        }
        // Chaque patte porte sa part ; à deux ou quatre pattes, la moitié seulement est au sol.
        let share = 2.0 / plan.legs.len() as f32;
        // Une patte écartée porte plus loin de sa hanche qu'une patte droite.
        let arm = plan
            .legs
            .iter()
            .map(|l| (l.foot - l.hip).with_y(0.0).length())
            .fold(scale, f32::max);
        let effort = plan.strength * plan.mass * 9.81 * arm * share;
        let legs = plan
            .legs
            .iter()
            .map(|leg| {
                let limb = Limb::new(*leg);
                let [thigh, shin] = limb.bones();
                let knee_at = leg.hip + thigh;
                let mass = plan.leg_mass();
                let (upper, _) = world.insert(
                    body(leg.hip).build(),
                    skin(capsule(Vec3::ZERO, thigh, leg.radius)).mass_properties(flesh(
                        0.62 * mass,
                        thigh,
                        leg.radius,
                    )),
                );
                let shin_mass = if leg.sole > 0.0 { 0.26 } else { 0.38 };
                let (lower, shin_skin) = world.insert(
                    body(knee_at).build(),
                    skin(capsule(Vec3::ZERO, shin, leg.radius)).mass_properties(flesh(
                        shin_mass * mass,
                        shin,
                        leg.radius,
                    )),
                );
                let hip = {
                    let mut joint =
                        rp::GenericJointBuilder::new(rp::JointAxesMask::LOCKED_SPHERICAL_AXES)
                            .local_anchor1(v(leg.hip))
                            .local_anchor2(rp::Vector::ZERO)
                            .contacts_enabled(false);
                    for axis in ANGLES {
                        joint = joint.limits(axis, [-HIP_RANGE, HIP_RANGE]);
                    }
                    muscle(joint, &ANGLES, HIP_TORQUE * effort, scale)
                };
                let along = Quat::from_rotation_arc(Vec3::X, limb.hinge);
                let knee = muscle(
                    rp::GenericJointBuilder::new(rp::JointAxesMask::LOCKED_REVOLUTE_AXES)
                        .local_frame1(pose_of(thigh, along))
                        .local_frame2(pose_of(Vec3::ZERO, along))
                        .contacts_enabled(false)
                        .limits(
                            rp::JointAxis::AngX,
                            KNEE_RANGE.map(|a| f64::from(a - limb.bend)),
                        ),
                    &ANGLES[..1],
                    KNEE_TORQUE * effort,
                    scale,
                );
                let hip = world.impulse_joints.insert(trunk, upper, hip, true);
                let knee = world.impulse_joints.insert(upper, lower, knee, true);
                let mut tip = shin_skin;
                let (mut sole, mut ankle) = (None, None);
                if leg.sole > 0.0 {
                    let size = Vec3::new(0.45 * leg.sole, 2.0 * leg.radius, leg.sole);
                    let (foot, plant) = world.insert(
                        body(leg.foot).build(),
                        skin(rp::ColliderBuilder::cuboid(
                            (0.5 * size.x).into(),
                            (0.5 * size.y).into(),
                            (0.5 * size.z).into(),
                        ))
                        .translation(v(Vec3::Z * ((0.5 - TOES) * leg.sole)))
                        .mass((0.12 * mass).into()),
                    );
                    let mut joint =
                        rp::GenericJointBuilder::new(rp::JointAxesMask::LOCKED_SPHERICAL_AXES)
                            .local_anchor1(v(shin))
                            .local_anchor2(rp::Vector::ZERO)
                            .contacts_enabled(false);
                    for axis in ANGLES {
                        joint = joint.limits(axis, [-ANKLE_RANGE, ANKLE_RANGE]);
                    }
                    let joint = muscle(joint, &ANGLES, ANKLE_TORQUE * effort, scale);
                    ankle = Some(world.impulse_joints.insert(lower, foot, joint, true));
                    sole = Some(foot);
                    tip = plant;
                }
                LegRig {
                    limb,
                    upper,
                    lower,
                    sole,
                    hip,
                    knee,
                    ankle,
                    force: [HIP_TORQUE, KNEE_TORQUE, ANKLE_TORQUE].map(|t| t * effort),
                    tip,
                }
            })
            .collect();
        Self {
            trunk,
            trunk_colliders,
            legs,
            scale,
        }
    }

    /// Retire la créature du monde.
    pub fn remove(&self, world: &mut rp::PhysicsWorld) {
        for handle in self.bodies() {
            world.remove_body(handle);
        }
    }

    /// Corps rigides : tronc, puis chaque patte de haut en bas.
    pub fn bodies(&self) -> impl Iterator<Item = rp::RigidBodyHandle> + '_ {
        std::iter::once(self.trunk).chain(
            self.legs
                .iter()
                .flat_map(|l| [Some(l.upper), Some(l.lower), l.sole])
                .flatten(),
        )
    }

    /// Place et orientation de chaque os, dans l'ordre de [`Self::bodies`].
    pub fn poses<'w>(
        &'w self,
        world: &'w rp::PhysicsWorld,
    ) -> impl Iterator<Item = (DVec3, Quat)> + 'w {
        self.bodies().filter_map(|h| {
            let pose = world.bodies.get(h)?.position();
            Some((from_exact(pose.translation), from_q(pose.rotation)))
        })
    }

    /// Rotation de chaque os par rapport à celui qui le porte, sans le tronc, dans l'ordre de
    /// [`Self::bodies`].
    #[must_use]
    pub fn joints(&self, world: &rp::PhysicsWorld) -> Vec<Quat> {
        let turn = |h: rp::RigidBodyHandle| {
            world.bodies.get(h).map_or(Quat::IDENTITY, |b| {
                from_q(b.position().rotation).normalize()
            })
        };
        let trunk = turn(self.trunk);
        let mut out = Vec::with_capacity(3 * self.legs.len());
        for leg in &self.legs {
            let mut above = trunk;
            for bone in [Some(leg.upper), Some(leg.lower), leg.sole]
                .into_iter()
                .flatten()
            {
                let own = turn(bone);
                out.push(above.inverse() * own);
                above = own;
            }
        }
        out
    }

    /// Remet le corps dans une pose lue par [`Self::joints`], tronc en place. Sans effet si elle
    /// vient d'un autre corps.
    pub fn restore(&self, world: &mut rp::PhysicsWorld, joints: &[Quat]) {
        if joints.len() + 1 != self.bodies().count() {
            return;
        }
        let Some(trunk) = world.bodies.get(self.trunk) else {
            return;
        };
        let (at, base) = (
            from_exact(trunk.position().translation),
            from_q(trunk.position().rotation),
        );
        let mut joints = joints.iter();
        for leg in &self.legs {
            let [thigh, shin] = leg.limb.bones();
            let (mut place, mut turn) = (leg.limb.leg.hip, Quat::IDENTITY);
            for (bone, next) in [
                (Some(leg.upper), thigh),
                (Some(leg.lower), shin),
                (leg.sole, Vec3::ZERO),
            ] {
                let Some(bone) = bone else { continue };
                turn *= joints.next().copied().unwrap_or_default();
                if let Some(b) = world.bodies.get_mut(bone) {
                    let world_turn = (base * turn).normalize();
                    b.set_position(pose_at(at + (base * place).as_dvec3(), world_turn), true);
                }
                place += turn * next;
            }
        }
    }

    /// Ajoute `kick` (m/s) à la vitesse de tout le corps.
    pub fn push(&self, world: &mut rp::PhysicsWorld, kick: Vec3) {
        for handle in self.bodies() {
            if let Some(b) = world.bodies.get_mut(handle) {
                b.set_linvel(b.linvel() + v(kick), true);
            }
        }
    }

    /// Lit le corps.
    pub fn feel(&self, world: &rp::PhysicsWorld, felt: &mut Felt) {
        let Some(trunk) = world.bodies.get(self.trunk) else {
            return;
        };
        let pose = trunk.position();
        felt.at = from_exact(pose.translation);
        felt.rotation = from_q(pose.rotation).normalize();
        felt.velocity = from_v(trunk.linvel());
        felt.spin = from_v(trunk.angvel());
        let back = felt.rotation.inverse();
        let touches = |handle| {
            world
                .narrow_phase
                .contact_pairs_with(handle)
                .any(rp::ContactPair::has_any_active_contact)
        };
        felt.legs.clear();
        felt.legs.extend(self.legs.iter().map(|l| {
            let [_, shin] = l.limb.bones();
            let foot = world.bodies.get(l.lower).map_or(l.limb.leg.foot, |b| {
                let tip = b.position().translation;
                let turned = from_q(b.position().rotation) * shin;
                back * ((from_exact(tip) - felt.at).as_vec3() + turned)
            });
            LegFelt {
                foot,
                touches: touches(l.tip),
            }
        }));
        felt.belly = self.trunk_colliders.iter().any(|c| touches(*c));
    }

    /// Règle les muscles de la patte `leg` pour amener son bout à `target` (repère du corps) et
    /// orienter sa plante. `effort` : part de leur force qu'ils peuvent donner.
    pub(crate) fn aim(
        &self,
        world: &mut rp::PhysicsWorld,
        leg: usize,
        target: Vec3,
        sole: Quat,
        effort: f32,
    ) {
        let Some(l) = self.legs.get(leg) else {
            return;
        };
        let (thigh, knee) = l.limb.reach(target - l.limb.leg.hip);
        set_ball(world, l.hip, thigh, effort * l.force[0]);
        if let Some(j) = world.impulse_joints.get_mut(l.knee, true)
            && let Some(motor) = j.data.motor(rp::JointAxis::AngX).copied()
        {
            j.data.set_motor_position(
                rp::JointAxis::AngX,
                knee.into(),
                motor.stiffness,
                motor.damping,
            );
            j.data
                .set_motor_max_force(rp::JointAxis::AngX, (effort * l.force[1]).into());
        }
        if let Some(ankle) = l.ankle {
            let shin = thigh * Quat::from_axis_angle(l.limb.hinge, knee);
            set_ball(world, ankle, shin.inverse() * sole, effort * l.force[2]);
        }
    }
}

/// Vise la rotation `q` dans une articulation à trois axes.
fn set_ball(world: &mut rp::PhysicsWorld, joint: rp::ImpulseJointHandle, q: Quat, torque: f32) {
    let q = if q.w < 0.0 { -q } else { q };
    if let Some(j) = world.impulse_joints.get_mut(joint, true) {
        for (axis, part) in ANGLES.into_iter().zip([q.x, q.y, q.z]) {
            // `rapier3d` compare des sinus de demi-angles, axe par axe.
            let to = 2.0 * part.clamp(-1.0, 1.0).asin();
            if let Some(motor) = j.data.motor(axis).copied() {
                j.data
                    .set_motor_position(axis, to.into(), motor.stiffness, motor.damping);
                j.data.set_motor_max_force(axis, torque.into());
            }
        }
    }
}

/// Donne des muscles à `axes` : `torque` au plus (N·m).
fn muscle(
    mut joint: rp::GenericJointBuilder,
    axes: &[rp::JointAxis],
    torque: f32,
    scale: f32,
) -> rp::GenericJoint {
    let stiffness = torque / FULL_EFFORT;
    let damping = stiffness * DAMPING * (scale / 9.81).sqrt();
    // Les cerveaux ont appris avec le solveur de Rapier.
    joint = joint.staged();
    for axis in axes {
        joint = joint
            .motor_model(*axis, rp::MotorModel::ForceBased)
            .motor_position(*axis, 0.0, stiffness.into(), damping.into())
            .motor_max_force(*axis, torque.into());
    }
    joint.build()
}

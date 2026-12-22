//! Ragdoll actif (phase 33 bis) : chutes « réalistes » à la manière des jeux à physique
//! comportementale.
//!
//! Le corps est un **squelette de corps rigides `rapier3d`** : un solide par os (bassin,
//! torse, tête, cuisses, tibias, pieds, bras, avant-bras, mains), avec un volume (capsules,
//! boîtes) qui touche le sol. Les os sont reliés par des **articulations anatomiques** :
//! genoux et coudes en charnière à un seul sens, hanches, épaules, chevilles et poignets en
//! rotule à amplitudes limitées (flexion, écartement, torsion), colonne et cou limités. Un
//! membre ne peut donc jamais se tordre au-delà de ce qu'un humain supporte.
//!
//! Des **muscles** (couples de rappel proportionnels-dérivés, comme des ressorts amortis)
//! ramènent chaque articulation vers l'angle de l'animation, avec un tonus qui dépend de
//! l'état :
//!
//! - `Standing` : l'animation décide seule (poids physique 0) ; une poussée fait passer en
//!   `Stumbling` (le corps physique naît dans la pose du moment, avec sa vitesse).
//! - `Stumbling` : muscles fermes, équilibre assisté (bassin maintenu droit et à hauteur),
//!   les pieds font des pas vers le dessous du corps ; l'élan est freiné par les appuis.
//!   Rattrapé → `GettingUp` court. Trop rapide, trop penché ou trop long → `Falling`.
//! - `Falling` : plus d'équilibre ; jambes souples, tronc tenu ; **réflexe de protection** :
//!   les bras se tendent vers le sol dans le sens de la chute, la tête rentre.
//! - `Down` : au sol, tonus faible ; après un délai → `GettingUp`.
//! - `GettingUp` : fondu de la pose physique vers l'animation, à la nouvelle position
//!   (le `Transform3d` est déplacé sous le bassin) ; puis `Standing`.
//!
//! Décidé par l'autorité (serveur, jeu local) et répliqué : le composant porte la position
//! et la rotation de chaque os, les clients affichent la même pose. Les os vivent dans le
//! monde physique commun ([`Physics3d`], phase 114) : ils butent sur le terrain, les murs,
//! les caisses et les véhicules, et les poussent. [`RagdollSims`] garde leurs poignées côté
//! autorité ; si elles sont perdues, le corps renaît depuis les os du composant. Chaque
//! tick lit le résultat du dernier pas physique, puis règle les muscles du suivant. `f32`, ordre fixe, `enhanced-determinism` :
//! déterministe.

use std::collections::HashMap;
use std::sync::Arc;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use glam::{Mat4, Quat, Vec3};
use rapier3d::prelude as rp;
use se_physics::{
    CollisionLayer, CollisionMask, Physics3d, PhysicsDriver, QueryFilter3d, RayQuery3d,
    StaticCollider3d, StaticShape3d, ray_in,
};
use serde::{Deserialize, Serialize};

use crate::pose::LocalPose;
use crate::skeleton::Skeleton;

/// État du ragdoll actif.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RagdollState {
    /// Debout, animation seule.
    #[default]
    Standing,
    /// Déséquilibré, essaie de se rattraper.
    Stumbling,
    /// Chute, bras en protection.
    Falling,
    /// Au sol.
    Down,
    /// Se relève (fondu vers l'animation).
    GettingUp,
}

impl RagdollState {
    /// Nom affiché (outils MCP).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Standing => "standing",
            Self::Stumbling => "stumbling",
            Self::Falling => "falling",
            Self::Down => "down",
            Self::GettingUp => "getting_up",
        }
    }
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn default_lean() -> f32 {
    0.32
}
fn default_down() -> f32 {
    1.2
}

/// Composant « ActiveRagdoll ».
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveRagdoll {
    /// État courant.
    #[serde(default)]
    pub state: RagdollState,
    /// Tonus musculaire (0 = pantin, 1 = normal, 2 = très solide).
    #[serde(default = "one")]
    pub strength: f32,
    /// Écart horizontal (m) entre le haut du corps et les pieds au-delà duquel le
    /// personnage tombe.
    #[serde(default = "default_lean")]
    pub fall_lean: f32,
    /// Réflexe de protection (mains en avant pendant la chute).
    #[serde(default = "yes")]
    pub protect: bool,
    /// Temps passé au sol avant de se relever (s).
    #[serde(default = "default_down")]
    pub down_time: f32,
    /// Poussée à appliquer au prochain tick (vitesse en m/s), remise à zéro ensuite.
    #[serde(default)]
    pub push: [f32; 3],
    /// Os poussé (vide = tout le corps, plus fort sur le haut du corps).
    #[serde(default)]
    pub push_bone: String,
    /// Croc-en-jambe en attente : pieds balayés dans ce sens (m/s), haut du corps à l'opposé.
    #[serde(default)]
    pub trip: [f32; 3],
    /// Temps passé dans l'état (calculé).
    #[serde(default)]
    pub timer: f32,
    /// Nombre de chutes depuis la création (calculé).
    #[serde(default)]
    pub falls: u32,
    /// Poids de la physique dans la pose affichée, 0 à 1 (calculé).
    #[serde(default)]
    pub physics_weight: f32,
    /// Position monde de chaque nœud (calculé).
    #[serde(default)]
    pub points: Vec<[f32; 3]>,
    /// Rotation monde de chaque nœud, quaternion `[x, y, z, w]` (calculé).
    #[serde(default)]
    pub rotations: Vec<[f32; 4]>,
    /// Pose physique au début du relevé : positions (calculé).
    #[serde(default)]
    pub getup_from: Vec<[f32; 3]>,
    /// Pose physique au début du relevé : rotations (calculé).
    #[serde(default)]
    pub getup_rotations: Vec<[f32; 4]>,
    /// Temps de calme continu pendant la chute (calculé).
    #[serde(default)]
    pub calm: f32,
    /// Décalage horizontal des pas de rattrapage (calculé).
    #[serde(default)]
    pub step_offset: [f32; 3],
    /// Sens de la chute (horizontal), fixé au début de la chute (calculé).
    #[serde(default)]
    pub fall_dir: [f32; 3],
    /// Durée du relevé en cours (s, calculé).
    #[serde(default)]
    pub getup_time: f32,
}

impl Default for ActiveRagdoll {
    fn default() -> Self {
        Self {
            state: RagdollState::Standing,
            strength: 1.0,
            fall_lean: default_lean(),
            protect: true,
            down_time: default_down(),
            push: [0.0; 3],
            push_bone: String::new(),
            trip: [0.0; 3],
            timer: 0.0,
            falls: 0,
            physics_weight: 0.0,
            points: Vec::new(),
            rotations: Vec::new(),
            getup_from: Vec::new(),
            getup_rotations: Vec::new(),
            calm: 0.0,
            step_offset: [0.0; 3],
            fall_dir: [0.0; 3],
            getup_time: 0.0,
        }
    }
}

impl ActiveRagdoll {
    /// `true` si la pose affichée vient (au moins en partie) de la physique.
    #[must_use]
    pub fn drives_pose(&self) -> bool {
        self.state != RagdollState::Standing
            && !self.points.is_empty()
            && self.rotations.len() == self.points.len()
    }
}

/// Résultat d'un pas : nouvelle position du personnage (pieds) si elle a changé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepOutcome {
    /// Nouvelle translation du `Transform3d` (rattrapé plus loin, ou relevé ailleurs).
    pub new_root: Option<Vec3>,
}

/// Simulations en cours, par entité (autorité seulement, jamais répliqué).
#[derive(Resource, Default)]
pub struct RagdollSims(pub HashMap<Entity, RagdollSim>);

/// Vitesse maximale des pas de rattrapage (m/s).
const CATCH_SPEED: f32 = 1.4;
/// Vitesse horizontale au-delà de laquelle des pas ne suffisent plus (m/s, force 1).
const FALL_SPEED: f32 = 1.1;
/// Durée du relevé après une chute (s).
const GETUP_TIME: f32 = 1.2;
/// Durée du retour à l'animation après s'être rattrapé (s).
const RECOVER_TIME: f32 = 0.4;
/// Fréquence des sous-pas de la physique tant qu'un corps est simulé (Hz).
const SUBSTEP_RATE: f32 = 120.0;
/// Morceau de décor du sol de repli (scène sans aucun sol sous le personnage).
const FALLBACK_GROUND: u64 = u64::MAX;
/// Profondeur (m) à laquelle un sol est cherché.
const GROUND_DEPTH: f32 = 200.0;
/// Freinage par les appuis pendant la titubation (m/s²).
const STEP_BRAKE: f32 = 2.2;

fn v3(p: &[f32; 3]) -> Vec3 {
    Vec3::from(*p)
}

fn q4(q: &[f32; 4]) -> Quat {
    Quat::from_array(*q).normalize()
}

fn horizontal(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn rv(v: Vec3) -> rp::Vector {
    rp::Vector::new(v.x.into(), v.y.into(), v.z.into())
}

fn gv(v: rp::Vector) -> Vec3 {
    Vec3::new(v.x as f32, v.y as f32, v.z as f32)
}

fn rq(q: Quat) -> rp::Rotation {
    rp::Rotation::from_xyzw(q.x.into(), q.y.into(), q.z.into(), q.w.into())
}

fn gq(q: rp::Rotation) -> Quat {
    Quat::from_xyzw(q.x as f32, q.y as f32, q.z as f32, q.w as f32)
}

fn pose(t: Vec3, q: Quat) -> rp::Pose {
    rp::Pose::from_parts(rv(t), rq(q))
}

/// Rotation qui amène `from` sur `to`, en vecteur de rotation (axe × angle, rad).
fn rotation_vector(from: Quat, to: Quat) -> Vec3 {
    let mut d = to * from.inverse();
    if d.w < 0.0 {
        d = -d;
    }
    let (axis, angle) = d.to_axis_angle();
    if angle.is_finite() && axis.is_finite() {
        axis * angle
    } else {
        Vec3::ZERO
    }
}

/// Amplitude d'un axe d'articulation (degrés).
type Range = [f32; 2];

/// Rôle anatomique d'un os : forme du solide et amplitudes de l'articulation avec son parent.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    Pelvis,
    Spine,
    Neck,
    Hip(f32),
    Knee,
    Ankle,
    Shoulder(f32),
    Elbow,
    Wrist,
    /// Squelette inconnu : rotule ±45°.
    Generic,
}

impl Role {
    fn of(name: &str) -> Option<Self> {
        let side = if name.ends_with(".G") { 1.0 } else { -1.0 };
        let base = name.split('.').next().unwrap_or(name);
        Some(match base {
            "bassin" => Self::Pelvis,
            "torse" => Self::Spine,
            "tete" => Self::Neck,
            "cuisse" => Self::Hip(side),
            "tibia" => Self::Knee,
            "pied" => Self::Ankle,
            "bras" => Self::Shoulder(side),
            "avant-bras" => Self::Elbow,
            "main" => Self::Wrist,
            _ => return None,
        })
    }

    /// Amplitudes (degrés) autour des axes du repère de repos du personnage : X latéral
    /// (flexion / extension), Y le long de l'os (torsion), Z avant-arrière (écartement).
    /// Le personnage regarde vers −Z : flexion de hanche, d'épaule et de coude = +X ;
    /// flexion du genou, de la colonne et du cou = −X ; écartement à gauche = +Z.
    /// `None` pour les axes : charnière (seul X libre).
    fn limits(self) -> (Range, Option<(Range, Range)>) {
        match self {
            Self::Spine => ([-40.0, 20.0], Some(([-30.0, 30.0], [-25.0, 25.0]))),
            Self::Neck => ([-45.0, 40.0], Some(([-60.0, 60.0], [-35.0, 35.0]))),
            Self::Hip(s) => {
                let z = if s > 0.0 {
                    [-15.0, 45.0]
                } else {
                    [-45.0, 15.0]
                };
                ([-20.0, 110.0], Some(([-35.0, 35.0], z)))
            }
            Self::Knee => ([-145.0, 0.0], None),
            Self::Ankle => ([-35.0, 35.0], Some(([-10.0, 10.0], [-20.0, 20.0]))),
            Self::Shoulder(s) => {
                let z = if s > 0.0 {
                    [-20.0, 120.0]
                } else {
                    [-120.0, 20.0]
                };
                ([-50.0, 150.0], Some(([-70.0, 70.0], z)))
            }
            Self::Elbow => ([0.0, 145.0], None),
            Self::Wrist => ([-60.0, 60.0], Some(([-20.0, 20.0], [-30.0, 30.0]))),
            Self::Pelvis | Self::Generic => ([-45.0, 45.0], Some(([-45.0, 45.0], [-45.0, 45.0]))),
        }
    }

    fn is_leg(self) -> bool {
        matches!(self, Self::Hip(_) | Self::Knee | Self::Ankle)
    }

    fn is_arm(self) -> bool {
        matches!(self, Self::Shoulder(_) | Self::Elbow | Self::Wrist)
    }
}

/// Forme du solide d'un os, en coordonnées monde de la pose de repos.
#[derive(Debug, Clone, Copy)]
enum Shape {
    Capsule(Vec3, Vec3, f32),
    Cuboid(Vec3, Vec3),
    Ball(Vec3, f32),
}

/// Os simulé.
#[derive(Clone)]
struct Part {
    node: usize,
    role: Role,
    body: rp::RigidBodyHandle,
    /// Os parent simulé (indice dans `parts`).
    parent: Option<usize>,
    /// Inertie ramenée à l'articulation (os et descendants), kg·m².
    inertia: f32,
    /// Direction de l'os (vers son enfant) dans le repère du solide.
    axis: Vec3,
    mass: f32,
    /// Articulation avec le parent.
    joint: Option<rp::ImpulseJointHandle>,
    /// Rotations de repos (monde) de l'os et de son parent : repère des articulations.
    rest_rot: Quat,
    parent_rest_rot: Quat,
}

/// Corps physique d'un ragdoll actif, dans le monde physique commun.
#[derive(Clone)]
pub struct RagdollSim(Arc<Rig>);

struct Rig {
    entity: Entity,
    parts: Vec<Part>,
    /// Indice dans `parts` de chaque nœud du squelette.
    of_node: Vec<Option<usize>>,
    total_mass: f32,
}

/// Collider d'un os : couche « ragdoll », sans contact avec les autres os du même
/// personnage ni avec sa capsule (même entité).
fn bone_collider(entity: Entity, shape: rp::ColliderBuilder) -> rp::ColliderBuilder {
    shape
        .density(985.0)
        .friction(0.8)
        .restitution(0.0)
        .collision_groups(CollisionMask::ALL.groups(CollisionLayer::Ragdoll))
        .active_hooks(rp::ActiveHooks::FILTER_CONTACT_PAIRS)
        .user_data(u128::from(entity.to_bits()))
}

fn shape_of(role: Role, node: usize, skeleton: &Skeleton, rest: &[Mat4]) -> Shape {
    let pos = |i: usize| rest[i].w_axis.truncate();
    let p = pos(node);
    let child = skeleton
        .nodes
        .iter()
        .position(|n| n.parent == Some(node))
        .map(pos);
    let capsule = |r: f32| {
        let end = child.unwrap_or(p + Vec3::NEG_Y * 0.2);
        let d = (end - p).normalize_or_zero();
        Shape::Capsule(p + d * r, end - d * r, r)
    };
    match role {
        Role::Pelvis => Shape::Cuboid(p + Vec3::Y * 0.05, Vec3::new(0.16, 0.09, 0.1)),
        Role::Spine => {
            let top = skeleton.node_index("tete").map_or(p + Vec3::Y * 0.4, pos);
            let h = ((top.y - p.y) * 0.5).max(0.1);
            Shape::Cuboid(Vec3::new(p.x, p.y + h, p.z), Vec3::new(0.18, h, 0.11))
        }
        Role::Neck => Shape::Ball(p + Vec3::Y * 0.13, 0.12),
        Role::Hip(_) => capsule(0.07),
        Role::Knee => capsule(0.055),
        Role::Ankle => Shape::Cuboid(
            p + Vec3::new(0.0, -0.045, -0.06),
            Vec3::new(0.05, 0.035, 0.11),
        ),
        Role::Shoulder(_) => capsule(0.05),
        Role::Elbow => capsule(0.045),
        Role::Wrist => Shape::Ball(p + Vec3::NEG_Y * 0.07, 0.05),
        Role::Generic => capsule(0.05),
    }
}

impl RagdollSim {
    /// Retire les os du monde physique.
    pub fn remove(&self, physics: &mut Physics3d) {
        physics.remove_driver(self.0.entity);
        physics.remove_static(self.0.entity, FALLBACK_GROUND);
        for part in &self.0.parts {
            physics.rapier_mut().remove_body(part.body);
        }
    }

    /// `true` si les os sont encore dans `physics` (faux après un changement de monde).
    fn is_alive(&self, physics: &Physics3d) -> bool {
        let owner = u128::from(self.0.entity.to_bits());
        self.0.parts.iter().all(|p| {
            physics
                .rapier()
                .bodies
                .get(p.body)
                .is_some_and(|b| b.user_data == owner)
        })
    }

    /// Crée le corps physique dans la pose `globals` (matrices monde par nœud), avec les
    /// vitesses `velocities` (m/s par nœud, ou vide).
    fn new(
        physics: &mut Physics3d,
        entity: Entity,
        skeleton: &Skeleton,
        globals: &[Mat4],
        velocities: &[Vec3],
        feet_y: f32,
    ) -> Option<Self> {
        let n = skeleton.nodes.len();
        if globals.len() != n {
            return None;
        }
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let named = skeleton.node_index("bassin").is_some();
        let start = globals
            .iter()
            .fold(Vec3::splat(f32::MIN), |m, g| m.max(g.w_axis.truncate()));
        let filter = QueryFilter3d::solid_ground().excluding(entity);
        if physics.ground_below(start, GROUND_DEPTH, &filter).is_none() {
            // Scène sans sol solide : un plancher à hauteur des pieds, comme à l'écran.
            let floor = StaticCollider3d::new(
                StaticShape3d::Box {
                    half_extents: Vec3::new(20.0, 0.5, 20.0),
                },
                Vec3::new(start.x, feet_y - 0.5, start.z),
                CollisionLayer::Terrain,
            );
            // Une boîte valide n'est jamais refusée ; sans elle, le corps tomberait.
            let _ = physics.insert_static(entity, FALLBACK_GROUND, &floor);
        }
        let world = physics.rapier_mut();
        let mut parts: Vec<Part> = Vec::new();
        let mut of_node = vec![None; n];
        for (i, node) in skeleton.nodes.iter().enumerate() {
            let role = if named {
                match Role::of(&node.name) {
                    Some(r) => r,
                    None => continue,
                }
            } else if node.parent.is_some() {
                Role::Generic
            } else {
                continue;
            };
            let (_, rest_rot, rest_pos) = rest[i].to_scale_rotation_translation();
            let to_local = |p: Vec3| rest_rot.inverse() * (p - rest_pos);
            let collider = match shape_of(role, i, skeleton, &rest) {
                Shape::Capsule(a, b, r) => rp::ColliderBuilder::capsule_from_endpoints(
                    rv(to_local(a)),
                    rv(to_local(b)),
                    r.into(),
                ),
                Shape::Cuboid(c, h) => {
                    rp::ColliderBuilder::cuboid(h.x.into(), h.y.into(), h.z.into())
                        .position(pose(to_local(c), rest_rot.inverse()))
                }
                Shape::Ball(c, r) => {
                    rp::ColliderBuilder::ball(r.into()).translation(rv(to_local(c)))
                }
            };
            let collider = bone_collider(entity, collider);
            let (_, rot, pos) = globals[i].to_scale_rotation_translation();
            let vel = velocities.get(i).copied().unwrap_or(Vec3::ZERO);
            let body = rp::RigidBodyBuilder::dynamic()
                .pose(pose(pos, rot.normalize()))
                .linvel(rv(vel))
                .linear_damping(0.05)
                .angular_damping(0.6)
                .user_data(u128::from(entity.to_bits()))
                .build();
            let (handle, _) = world.insert(body, collider);
            let parent = {
                let mut p = node.parent;
                let mut found = None;
                while let Some(pi) = p {
                    if let Some(k) = of_node[pi] {
                        found = Some(k);
                        break;
                    }
                    p = skeleton.nodes[pi].parent;
                }
                found
            };
            let child = skeleton.nodes.iter().position(|c| c.parent == Some(i));
            let axis = child.map_or(Vec3::NEG_Y, |c| {
                to_local(rest[c].w_axis.truncate()).normalize_or(Vec3::NEG_Y)
            });
            let mass = world.bodies.get(handle).map_or(1.0, |b| b.mass() as f32);
            of_node[i] = Some(parts.len());
            parts.push(Part {
                node: i,
                role,
                body: handle,
                parent,
                inertia: 0.0,
                axis,
                mass,
                joint: None,
                rest_rot,
                parent_rest_rot: Quat::IDENTITY,
            });
            // Articulation anatomique : repère = axes monde du repos, placé sur le nœud.
            if let Some(k) = parent {
                let pnode = parts[k].node;
                let (_, prot, ppos) = rest[pnode].to_scale_rotation_translation();
                let (x, yz) = role.limits();
                let locked = match yz {
                    None => rp::JointAxesMask::LOCKED_REVOLUTE_AXES,
                    Some(_) => rp::JointAxesMask::LOCKED_SPHERICAL_AXES,
                };
                let rad = |l: [f32; 2]| l.map(|a| f64::from(a.to_radians()));
                let mut joint = rp::GenericJointBuilder::new(locked)
                    .local_frame1(pose(prot.inverse() * (rest_pos - ppos), prot.inverse()))
                    .local_frame2(pose(Vec3::ZERO, rest_rot.inverse()))
                    .contacts_enabled(false)
                    .limits(rp::JointAxis::AngX, rad(x));
                if let Some((y, z)) = yz {
                    joint = joint
                        .limits(rp::JointAxis::AngY, rad(y))
                        .limits(rp::JointAxis::AngZ, rad(z));
                }
                let pbody = parts[k].body;
                let jh = world
                    .impulse_joints
                    .insert(pbody, handle, joint.build(), true);
                let last = parts.len() - 1;
                parts[last].joint = Some(jh);
                parts[last].parent_rest_rot = prot;
            }
        }
        if parts.is_empty() {
            return None;
        }
        // Inertie ramenée à chaque articulation : os et descendants, en pose de repos.
        let total_mass: f32 = parts.iter().map(|p| p.mass).sum();
        for k in 0..parts.len() {
            let joint = rest[parts[k].node].w_axis.truncate();
            let mut inertia = 0.0;
            for j in 0..parts.len() {
                let mut a = Some(j);
                while let Some(x) = a {
                    if x == k {
                        let c = shape_center(&parts[j], &rest, skeleton);
                        inertia += parts[j].mass * (c.distance_squared(joint) + 0.01);
                        break;
                    }
                    a = parts[x].parent;
                }
            }
            parts[k].inertia = inertia.max(1e-3);
        }
        Some(Self(Arc::new(Rig {
            entity,
            parts,
            of_node,
            total_mass,
        })))
    }
}

impl Rig {
    fn body<'w>(&self, world: &'w rp::PhysicsWorld, k: usize) -> Option<&'w rp::RigidBody> {
        world.bodies.get(self.parts[k].body)
    }

    fn body_mut<'w>(
        &self,
        world: &'w mut rp::PhysicsWorld,
        k: usize,
    ) -> Option<&'w mut rp::RigidBody> {
        world.bodies.get_mut(self.parts[k].body)
    }

    fn part_pose(&self, world: &rp::PhysicsWorld, k: usize) -> (Vec3, Quat) {
        self.body(world, k)
            .map_or((Vec3::ZERO, Quat::IDENTITY), |b| {
                (gv(b.translation()), gq(*b.rotation()).normalize())
            })
    }

    fn pelvis_position(&self, world: &rp::PhysicsWorld) -> Vec3 {
        self.part_pose(world, 0).0
    }

    /// Centre de masse et vitesse du centre de masse.
    fn center_of_mass(&self, world: &rp::PhysicsWorld) -> (Vec3, Vec3) {
        let mut c = Vec3::ZERO;
        let mut v = Vec3::ZERO;
        for k in 0..self.parts.len() {
            if let Some(b) = self.body(world, k) {
                c += gv(b.center_of_mass()) * self.parts[k].mass;
                v += gv(b.linvel()) * self.parts[k].mass;
            }
        }
        let m = self.total_mass.max(1e-3);
        (c / m, v / m)
    }

    /// Matrices monde de tous les nœuds : os simulés, puis les autres suivent leur parent
    /// (ou, pour la racine, le bassin) avec leur placement de repos.
    fn globals(&self, world: &rp::PhysicsWorld, skeleton: &Skeleton) -> Vec<Mat4> {
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let n = skeleton.nodes.len();
        let mut out: Vec<Option<Mat4>> = vec![None; n];
        for (k, part) in self.parts.iter().enumerate() {
            let (t, r) = self.part_pose(world, k);
            out[part.node] = Some(Mat4::from_rotation_translation(r, t));
        }
        // Ancêtres non simulés : déduits du premier os simulé (le bassin).
        if let Some(first) = self.parts.first() {
            let anchor = out[first.node].unwrap_or(Mat4::IDENTITY);
            let offset = anchor * rest[first.node].inverse();
            let mut a = skeleton.nodes[first.node].parent;
            while let Some(i) = a {
                out[i] = Some(offset * rest[i]);
                a = skeleton.nodes[i].parent;
            }
        }
        let mut result = Vec::with_capacity(n);
        for i in 0..n {
            let m = match out[i] {
                Some(m) => m,
                None => {
                    let local = match skeleton.nodes[i].parent {
                        Some(p) => rest[p].inverse() * rest[i],
                        None => rest[i],
                    };
                    let parent = skeleton.nodes[i]
                        .parent
                        .and_then(|p| result.get(p).copied())
                        .unwrap_or(Mat4::IDENTITY);
                    parent * local
                }
            };
            result.push(m);
            out[i] = Some(m);
        }
        result
    }
}

fn shape_center(part: &Part, rest: &[Mat4], skeleton: &Skeleton) -> Vec3 {
    match shape_of(part.role, part.node, skeleton, rest) {
        Shape::Capsule(a, b, _) => (a + b) * 0.5,
        Shape::Cuboid(c, _) | Shape::Ball(c, _) => c,
    }
}

/// Tonus d'un état : fréquence propre des muscles (Hz) par groupe, et équilibre assisté.
struct Tone {
    legs: f32,
    trunk: f32,
    neck: f32,
    arms: f32,
    assist: bool,
}

fn tone(state: RagdollState) -> Tone {
    match state {
        RagdollState::Stumbling => Tone {
            legs: 6.0,
            trunk: 6.0,
            neck: 5.0,
            arms: 4.0,
            assist: true,
        },
        RagdollState::Falling => Tone {
            legs: 1.6,
            trunk: 2.8,
            neck: 3.5,
            arms: 6.0,
            assist: false,
        },
        _ => Tone {
            legs: 0.8,
            trunk: 1.0,
            neck: 1.2,
            arms: 0.8,
            assist: false,
        },
    }
}

/// Os utiles (indices dans le squelette), trouvés par nom.
struct Bones {
    pelvis: Option<usize>,
    torso: Option<usize>,
    feet: [Option<usize>; 2],
}

impl Bones {
    fn find(skeleton: &Skeleton) -> Self {
        let idx = |n: &str| skeleton.node_index(n);
        Self {
            pelvis: idx("bassin"),
            torso: idx("torse"),
            feet: [idx("pied.G"), idx("pied.D")],
        }
    }
}

/// Avance le ragdoll actif d'un tick `dt` (autorité seulement) : lit les os dans `physics`
/// après son dernier pas, décide de l'état, règle les muscles du pas suivant. `targets` =
/// pose animée (matrices monde par nœud) ; `sim` = corps gardé entre les ticks (créé au
/// besoin, retiré de `physics` quand il ne sert plus).
pub fn step(
    rag: &mut ActiveRagdoll,
    sim: &mut Option<RagdollSim>,
    skeleton: &Skeleton,
    targets: &[Mat4],
    physics: &mut Physics3d,
    entity: Entity,
    dt: f32,
) -> StepOutcome {
    let n = skeleton.nodes.len();
    let mut outcome = StepOutcome { new_root: None };
    if targets.len() != n || n == 0 || dt <= 0.0 {
        return outcome;
    }
    let target_pos: Vec<Vec3> = targets.iter().map(|m| m.w_axis.truncate()).collect();
    let target_rot: Vec<Quat> = targets
        .iter()
        .map(|m| m.to_scale_rotation_translation().1.normalize())
        .collect();
    let bones = Bones::find(skeleton);
    rag.timer += dt;
    let push = Vec3::from(rag.push);
    let trip = Vec3::from(rag.trip);
    rag.push = [0.0; 3];
    rag.trip = [0.0; 3];
    let impulse = push.length_squared() > 1e-6 || trip.length_squared() > 1e-6;
    if sim.as_ref().is_some_and(|s| !s.is_alive(physics)) {
        *sim = None;
    }
    let drop_body = |sim: &mut Option<RagdollSim>, physics: &mut Physics3d| {
        if let Some(s) = sim.take() {
            s.remove(physics);
        }
    };

    match rag.state {
        RagdollState::Standing => {
            let previous: Vec<Vec3> = rag.points.iter().map(v3).collect();
            write_pose(rag, &target_pos, &target_rot);
            rag.physics_weight = 0.0;
            drop_body(sim, physics);
            if !impulse {
                return outcome;
            }
            // Le corps physique naît dans la pose animée, avec la vitesse de l'animation.
            let velocities: Vec<Vec3> = if previous.len() == n {
                target_pos
                    .iter()
                    .zip(&previous)
                    .map(|(a, b)| (*a - *b) / dt)
                    .collect()
            } else {
                Vec::new()
            };
            let feet_y = target_pos[0].y;
            *sim = RagdollSim::new(physics, entity, skeleton, targets, &velocities, feet_y);
            rag.state = RagdollState::Stumbling;
            rag.timer = 0.0;
            rag.calm = 0.0;
            rag.step_offset = [0.0; 3];
            // Croc-en-jambe : pieds balayés, aucun pas possible, chute vers l'arrière.
            if horizontal(trip).length() > 0.5 {
                start_fall(rag, -horizontal(trip).normalize_or_zero());
            }
            rag.physics_weight = 1.0;
            if let Some(s) = sim.as_ref() {
                let world = physics.rapier_mut();
                apply_impulses(&s.0, world, skeleton, &rag.push_bone, push, trip);
                prepare_step(
                    rag,
                    s,
                    skeleton,
                    &bones,
                    &target_pos,
                    &target_rot,
                    physics,
                    dt,
                );
            }
            return outcome;
        }
        RagdollState::GettingUp => {
            drop_body(sim, physics);
            let length = if rag.getup_time > 0.0 {
                rag.getup_time
            } else {
                GETUP_TIME
            };
            let s = smoothstep(rag.timer / length);
            if rag.getup_from.len() == n && rag.getup_rotations.len() == n {
                let pos: Vec<Vec3> = rag
                    .getup_from
                    .iter()
                    .zip(&target_pos)
                    .map(|(a, b)| v3(a).lerp(*b, s))
                    .collect();
                let rot: Vec<Quat> = rag
                    .getup_rotations
                    .iter()
                    .zip(&target_rot)
                    .map(|(a, b)| q4(a).slerp(*b, s).normalize())
                    .collect();
                write_pose(rag, &pos, &rot);
            } else {
                write_pose(rag, &target_pos, &target_rot);
            }
            rag.physics_weight = 1.0 - s;
            if rag.timer >= length {
                rag.state = RagdollState::Standing;
                rag.timer = 0.0;
                rag.physics_weight = 0.0;
                rag.getup_from.clear();
                rag.getup_rotations.clear();
                write_pose(rag, &target_pos, &target_rot);
            }
            return outcome;
        }
        _ => {}
    }

    // Simulation perdue (redémarrage, composant réécrit) : elle renaît depuis les os.
    if sim.is_none() {
        let globals: Vec<Mat4> = if rag.points.len() == n && rag.rotations.len() == n {
            rag.points
                .iter()
                .zip(&rag.rotations)
                .map(|(p, q)| Mat4::from_rotation_translation(q4(q), v3(p)))
                .collect()
        } else {
            targets.to_vec()
        };
        let feet_y = target_pos[0].y;
        *sim = RagdollSim::new(physics, entity, skeleton, &globals, &[], feet_y);
    }
    let Some(s) = sim.clone() else {
        return outcome;
    };
    let target_pelvis = bones.pelvis.map_or(target_pos[0], |i| target_pos[i]);
    let globals = s.0.globals(physics.rapier(), skeleton);
    write_matrices(rag, &globals);
    rag.physics_weight = 1.0;
    let floor_below = |physics: &Physics3d, at: Vec3| {
        let filter = QueryFilter3d::solid_ground().excluding(entity);
        let up = at + Vec3::Y;
        physics
            .ground_below(up, GROUND_DEPTH, &filter)
            .map_or(target_pos[0].y, |hit| hit.point.y)
    };

    // Transitions.
    let (com_now, com_vel) = s.0.center_of_mass(physics.rapier());
    let speed = horizontal(com_vel).length();
    let feet_now: Vec<Vec3> = bones
        .feet
        .iter()
        .flatten()
        .map(|&i| globals[i].w_axis.truncate())
        .collect();
    let feet_center = if feet_now.is_empty() {
        com_now
    } else {
        feet_now.iter().copied().sum::<Vec3>() / feet_now.len() as f32
    };
    let upper_now = bones
        .torso
        .map_or(com_now, |i| globals[i].w_axis.truncate());
    let lean_now = horizontal(upper_now - feet_center).length();
    match rag.state {
        RagdollState::Stumbling => {
            let capacity = rag.strength.clamp(0.3, 2.0);
            if speed > FALL_SPEED * capacity
                || lean_now > rag.fall_lean * capacity
                || rag.timer > 2.0
            {
                // Sens de la chute : celui de l'élan, sinon celui du penché.
                let dir = horizontal(com_vel)
                    .try_normalize()
                    .or_else(|| horizontal(upper_now - feet_center).try_normalize())
                    .unwrap_or(Vec3::NEG_Z);
                start_fall(rag, dir);
            } else if speed < 0.2 && lean_now < 0.15 && rag.timer > 0.3 {
                // Rattrapé : l'animation reprend sous les pieds actuels.
                let gy = floor_below(physics, feet_center);
                let root_offset = horizontal(target_pos[0] - target_pelvis);
                outcome.new_root = Some(Vec3::new(
                    feet_center.x + root_offset.x,
                    gy,
                    feet_center.z + root_offset.z,
                ));
                begin_getup(rag, RECOVER_TIME);
                drop_body(sim, physics);
                return outcome;
            }
        }
        RagdollState::Falling => {
            rag.calm = if speed < 0.3 { rag.calm + dt } else { 0.0 };
            if rag.timer > 0.5 && rag.calm > 0.4 {
                rag.state = RagdollState::Down;
                rag.timer = 0.0;
            }
        }
        RagdollState::Down if rag.timer >= rag.down_time => {
            let pelvis = bones
                .pelvis
                .map_or(com_now, |i| globals[i].w_axis.truncate());
            let gy = floor_below(physics, pelvis);
            outcome.new_root = Some(Vec3::new(pelvis.x, gy, pelvis.z));
            begin_getup(rag, GETUP_TIME);
            drop_body(sim, physics);
            return outcome;
        }
        _ => {}
    }
    if impulse {
        let world = physics.rapier_mut();
        apply_impulses(&s.0, world, skeleton, &rag.push_bone, push, trip);
    }
    prepare_step(
        rag,
        &s,
        skeleton,
        &bones,
        &target_pos,
        &target_rot,
        physics,
        dt,
    );
    outcome
}

/// Règle les muscles et l'équilibre pour le prochain pas de la physique.
#[allow(clippy::too_many_arguments)]
fn prepare_step(
    rag: &mut ActiveRagdoll,
    s: &RagdollSim,
    skeleton: &Skeleton,
    bones: &Bones,
    target_pos: &[Vec3],
    target_rot: &[Quat],
    physics: &mut Physics3d,
    dt: f32,
) {
    let strength = rag.strength.max(0.0);
    let t = tone(rag.state);
    // Pose visée par les muscles : animation, avec le réflexe de protection pendant la chute.
    let mut goal_rot = target_rot.to_vec();
    if rag.state == RagdollState::Falling && rag.protect {
        let dir = Vec3::from(rag.fall_dir);
        protect_pose(&s.0, skeleton, &mut goal_rot, dir, target_rot);
    }
    // Pas de rattrapage : les pieds visent le dessous du corps, à vitesse limitée.
    let target_pelvis = bones.pelvis.map_or(target_pos[0], |i| target_pos[i]);
    let mut feet_offset = Vec3::from(rag.step_offset);
    if rag.state == RagdollState::Stumbling {
        let drift = horizontal(s.0.pelvis_position(physics.rapier()) - target_pelvis);
        feet_offset += (drift - feet_offset).clamp_length_max(CATCH_SPEED * dt);
    }
    rag.step_offset = feet_offset.to_array();
    apply_muscles(&s.0, physics.rapier_mut(), &goal_rot, &t, strength);
    let feet = bones.feet.map(|foot| {
        let node = foot?;
        let part = s.0.of_node.get(node).copied().flatten()?;
        Some((part, target_pos[node] + feet_offset))
    });
    let balance = t.assist.then(|| Balance {
        pelvis_height: target_pelvis.y - target_pos[0].y,
        fallback_floor: target_pos[0].y,
        pelvis_rot: bones.pelvis.map_or(Quat::IDENTITY, |i| target_rot[i]),
        feet,
        strength,
    });
    let driver = RagdollDriver {
        rig: Arc::clone(&s.0),
        balance,
    };
    physics.set_driver(s.0.entity, Box::new(driver));
}

fn begin_getup(rag: &mut ActiveRagdoll, length: f32) {
    rag.state = RagdollState::GettingUp;
    rag.getup_from = rag.points.clone();
    rag.getup_rotations = rag.rotations.clone();
    rag.getup_time = length;
    rag.timer = 0.0;
}

fn write_pose(rag: &mut ActiveRagdoll, pos: &[Vec3], rot: &[Quat]) {
    rag.points = pos.iter().map(|p| p.to_array()).collect();
    rag.rotations = rot.iter().map(|q| q.to_array()).collect();
}

fn write_matrices(rag: &mut ActiveRagdoll, globals: &[Mat4]) {
    rag.points = globals
        .iter()
        .map(|m| m.w_axis.truncate().to_array())
        .collect();
    rag.rotations = globals
        .iter()
        .map(|m| m.to_scale_rotation_translation().1.normalize().to_array())
        .collect();
}

/// Passe en chute dans le sens `dir`.
fn start_fall(rag: &mut ActiveRagdoll, dir: Vec3) {
    rag.state = RagdollState::Falling;
    rag.timer = 0.0;
    rag.calm = 0.0;
    rag.falls += 1;
    rag.fall_dir = dir.to_array();
}

/// Muscles : moteurs des articulations (ressorts amortis implicites, réglés en
/// accélération : même tenue quelle que soit la masse de l'os) qui visent l'angle de
/// `goal`, avec une fréquence propre selon le tonus.
fn apply_muscles(s: &Rig, world: &mut rp::PhysicsWorld, goal: &[Quat], t: &Tone, strength: f32) {
    for k in 0..s.parts.len() {
        let part = &s.parts[k];
        let (Some(pk), Some(jh)) = (part.parent, part.joint) else {
            continue;
        };
        let freq = match part.role {
            r if r.is_leg() => t.legs,
            r if r.is_arm() => t.arms,
            Role::Neck => t.neck,
            _ => t.trunk,
        };
        let w = std::f32::consts::TAU * freq * strength.sqrt();
        let pnode = s.parts[pk].node;
        let rel = goal[pnode].inverse() * goal[part.node];
        let mut q = (part.parent_rest_rot * rel * part.rest_rot.inverse()).normalize();
        if q.w < 0.0 {
            q = -q;
        }
        let angle = |c: f32| f64::from(2.0 * c.clamp(-1.0, 1.0).asin());
        let (stiffness, damping) = (f64::from(w * w), f64::from(2.0 * w));
        let hinge = part.role.limits().1.is_none();
        if let Some(j) = world.impulse_joints.get_mut(jh, true) {
            j.data
                .set_motor_position(rp::JointAxis::AngX, angle(q.x), stiffness, damping);
            if !hinge {
                j.data
                    .set_motor_position(rp::JointAxis::AngY, angle(q.y), stiffness, damping);
                j.data
                    .set_motor_position(rp::JointAxis::AngZ, angle(q.z), stiffness, damping);
            }
        }
    }
}

/// Consignes de l'équilibre assisté.
struct Balance {
    /// Hauteur du bassin au-dessus du sol dans l'animation (m).
    pelvis_height: f32,
    /// Sol supposé s'il n'y en a pas sous le corps.
    fallback_floor: f32,
    pelvis_rot: Quat,
    /// Os et place visée de chaque pied.
    feet: [Option<(usize, Vec3)>; 2],
    strength: f32,
}

/// Muscles d'équilibre, appelés à chaque sous-pas du monde physique commun.
struct RagdollDriver {
    rig: Arc<Rig>,
    balance: Option<Balance>,
}

impl PhysicsDriver for RagdollDriver {
    fn rate(&self) -> f32 {
        SUBSTEP_RATE
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32) {
        if let Some(balance) = &self.balance {
            apply_balance(&self.rig, world, balance, h);
        }
    }
}

/// Équilibre assisté pendant la titubation : bassin ramené à hauteur et droit (comme les
/// jambes et le tronc d'un humain qui se rattrape), élan freiné par les appuis, pieds qui
/// font des pas vers le dessous du corps. Agit sur les vitesses (stable à tout pas).
fn apply_balance(s: &Rig, world: &mut rp::PhysicsWorld, b: &Balance, h: f32) {
    let strength = b.strength;
    let (p, r) = s.part_pose(world, 0);
    let down = RayQuery3d {
        origin: p + Vec3::Y * 0.5,
        dir: Vec3::NEG_Y,
        max_distance: GROUND_DEPTH,
    };
    let filter = QueryFilter3d::solid_ground().excluding(s.entity);
    let floor = ray_in(world, &down, &filter).map_or(b.fallback_floor, |hit| hit.point.y);
    let height = floor + b.pelvis_height;
    let target_pelvis_rot = b.pelvis_rot;
    let wr = std::f32::consts::TAU * 3.0 * strength.clamp(0.3, 2.0).sqrt();
    let blend = (wr * h).min(1.0);
    if let Some(b) = s.body_mut(world, 0) {
        let v = gv(b.linvel());
        let vy = (height - p.y) * wr;
        b.set_linvel(rv(Vec3::new(v.x, v.y + (vy - v.y) * blend, v.z)), true);
        let ang = gv(b.angvel());
        let want = rotation_vector(r, target_pelvis_rot) * wr;
        b.set_angvel(rv(ang + (want - ang) * blend), true);
    }
    // Freinage : les appuis absorbent l'élan horizontal.
    let (_, com_vel) = s.center_of_mass(world);
    let hv = horizontal(com_vel);
    let speed = hv.length();
    if speed > 1e-4 {
        let dv = -hv / speed * (STEP_BRAKE * h).min(speed);
        for k in 0..s.parts.len() {
            if let Some(b) = s.body_mut(world, k) {
                let v = gv(b.linvel());
                b.set_linvel(rv(v + dv), true);
            }
        }
    }
    // Pas : chaque pied rejoint sa place animée, décalée sous le corps.
    let wf = std::f32::consts::TAU * 3.0;
    for (k, goal) in b.feet.iter().flatten().copied() {
        let (fp, _) = s.part_pose(world, k);
        if let Some(b) = s.body_mut(world, k) {
            let v = gv(b.linvel());
            let want = horizontal(goal - fp) * wf;
            let nv = v + horizontal(want - v) * (wf * h).min(1.0);
            b.set_linvel(rv(nv), true);
        }
    }
}

/// Réflexe de protection : bras tendus vers le sol dans le sens de la chute, coudes
/// légèrement fléchis, tête rentrée.
fn protect_pose(s: &Rig, skeleton: &Skeleton, goal: &mut [Quat], dir: Vec3, target_rot: &[Quat]) {
    let dir = horizontal(dir).normalize_or(Vec3::NEG_Z);
    let reach = (dir * 0.8 + Vec3::NEG_Y * 0.6).normalize();
    for part in &s.parts {
        match part.role {
            Role::Shoulder(_) => {
                let current = target_rot[part.node] * part.axis;
                goal[part.node] =
                    Quat::from_rotation_arc(current.normalize(), reach) * target_rot[part.node];
                // Avant-bras et main : dans le prolongement (coude presque tendu).
                let mut child = skeleton
                    .nodes
                    .iter()
                    .position(|c| c.parent == Some(part.node));
                let mut parent = part.node;
                while let Some(c) = child {
                    let rel = target_rot[parent].inverse() * target_rot[c];
                    let rest_rel = skeleton.nodes[c].rotation;
                    let _ = rel;
                    goal[c] = goal[parent] * rest_rel;
                    parent = c;
                    child = skeleton.nodes.iter().position(|x| x.parent == Some(c));
                }
            }
            Role::Neck => {
                // Menton vers la poitrine (flexion du cou : −X dans le repère de repos).
                if let Some(p) = skeleton.nodes[part.node].parent {
                    let tuck = Quat::from_axis_angle(goal[p] * Vec3::X, -0.45);
                    goal[part.node] = tuck * goal[part.node];
                }
            }
            _ => {}
        }
    }
}

/// Applique une poussée (vitesse) et un croc-en-jambe aux os.
fn apply_impulses(
    s: &Rig,
    world: &mut rp::PhysicsWorld,
    skeleton: &Skeleton,
    push_bone: &str,
    push: Vec3,
    trip: Vec3,
) {
    let pushed = if push_bone.is_empty() {
        None
    } else {
        skeleton.node_index(push_bone)
    };
    let pushed_pos = pushed
        .and_then(|i| s.of_node.get(i).copied().flatten())
        .map(|k| s.part_pose(world, k).0);
    for k in 0..s.parts.len() {
        let role = s.parts[k].role;
        let (p, _) = s.part_pose(world, k);
        let mut v = Vec3::ZERO;
        if push.length_squared() > 0.0 {
            let w = match pushed_pos {
                // Plus fort près de l'os poussé.
                Some(at) => (1.0 - p.distance(at) / 1.2).clamp(0.25, 1.0),
                None if role.is_leg() => 0.45,
                None => 1.0,
            };
            v += push * w;
        }
        if trip.length_squared() > 0.0 {
            if role.is_leg() {
                v += trip;
            } else {
                v -= trip * 0.35;
            }
        }
        if let Some(b) = s.body_mut(world, k) {
            let lin = gv(b.linvel()) + v;
            b.set_linvel(rv(lin), true);
        }
    }
}

/// Matrices monde affichées : pose physique (positions et rotations des os) mélangée à la
/// pose animée selon [`ActiveRagdoll::physics_weight`].
#[must_use]
pub fn globals(
    rag: &ActiveRagdoll,
    skeleton: &Skeleton,
    root: Mat4,
    animated: &[Mat4],
) -> Option<Vec<Mat4>> {
    let _ = root;
    let n = skeleton.nodes.len();
    if rag.points.len() != n || rag.rotations.len() != n {
        return None;
    }
    let physical: Vec<Mat4> = rag
        .points
        .iter()
        .zip(&rag.rotations)
        .map(|(p, q)| Mat4::from_rotation_translation(q4(q), v3(p)))
        .collect();
    let w = rag.physics_weight.clamp(0.0, 1.0);
    if w >= 1.0 || animated.len() != n {
        return Some(physical);
    }
    Some(
        physical
            .iter()
            .zip(animated)
            .map(|(p, a)| {
                let (_, rp_, tp) = p.to_scale_rotation_translation();
                let (sa, ra, ta) = a.to_scale_rotation_translation();
                Mat4::from_scale_rotation_translation(
                    sa,
                    ra.slerp(rp_, w).normalize(),
                    ta.lerp(tp, w),
                )
            })
            .collect(),
    )
}

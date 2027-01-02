//! Physique 3D (phase 18) : `rapier3d` synchronisé avec l'ECS, à chaque tick logique.
//!
//! Même principe que la 2D ([`crate::world`]) : l'état vit dans l'ECS (`Transform3d`,
//! [`RigidBody3d`], [`Collider3d`]) et le monde `rapier3d` n'est qu'un cache. Les entités sont
//! traitées dans l'ordre des [`EntityId`] et `rapier3d` est compilé avec
//! `enhanced-determinism` : mêmes entrées ⇒ même état.
//!
//! Les rotations de `Transform3d` sont en degrés (Euler Y, X, Z) ; la physique travaille en
//! quaternions et réécrit des degrés.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::{DVec3, Quat, Vec3};
use rapier3d::prelude as rp;
use se_command::EntityId;
use se_core::{Engine, FixedStep};
use se_ecs::component::Component;
use se_ecs::entity::{Entity, EntityHash, EntityIndexSet};
use se_ecs::lifecycle::RemovedComponents;
use se_ecs::query::{Changed, Or, QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::system::SystemState;
use se_ecs::world::{Mut, World, WorldId};
use se_ecs::{AttachedTo, ComponentRegistry, EcsError, RealMaterial, Transform3d};
use serde::{Deserialize, Serialize};

use crate::contacts::ContactRecorder3d;
pub(crate) use crate::convert::*;
use crate::family::Families;
use crate::joints::{JointSet3d, Lines};
use crate::knocks::{ContactKnocks, KnockRecorder};
use crate::layers::{CollisionLayer, CollisionMask, layer_of};
use crate::pairs::{Pairs, library_changed};
use crate::query3d::owner;
pub use crate::shape3d::ColliderShape3d;
use crate::shape3d::{SHAPES_3D, positive};
use crate::{BodyKind, JointLine, JointState, Joints3d, PhysicsError};

/// Gravité 3D par défaut (m/s²), Y vers le haut.
pub const DEFAULT_GRAVITY_3D: Vec3 = Vec3::new(0.0, -9.81, 0.0);

/// Corps rigide 3D simulé côté serveur. À combiner avec [`Collider3d`] et `Transform3d`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RigidBody3d {
    /// `dynamic` (soumis aux forces), `fixed` (immobile), `kinematic` (piloté par son Transform3d).
    #[serde(default)]
    pub kind: BodyKind,
    /// Vitesse linéaire en m/s.
    #[serde(default)]
    pub velocity: Vec3,
    /// Vitesse angulaire en rad/s (axe × vitesse).
    #[serde(default)]
    pub angular_velocity: Vec3,
    /// Multiplicateur de gravité.
    #[serde(default = "RigidBody3d::default_gravity_scale")]
    pub gravity_scale: f32,
    /// Amortissement linéaire.
    #[serde(default)]
    pub linear_damping: f32,
    /// Amortissement angulaire.
    #[serde(default)]
    pub angular_damping: f32,
    /// Empêche toute rotation (personnages debout).
    #[serde(default)]
    pub lock_rotation: bool,
}

impl RigidBody3d {
    fn default_gravity_scale() -> f32 {
        1.0
    }

    /// Corps du type donné, immobile.
    #[must_use]
    pub fn new(kind: BodyKind) -> Self {
        Self {
            kind,
            velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            gravity_scale: 1.0,
            linear_damping: 0.0,
            angular_damping: 0.0,
            lock_rotation: false,
        }
    }

    fn same_settings(&self, other: &Self) -> bool {
        self.kind == other.kind
            && self.gravity_scale == other.gravity_scale
            && self.linear_damping == other.linear_damping
            && self.angular_damping == other.angular_damping
            && self.lock_rotation == other.lock_rotation
    }
}

/// Forme de collision 3D et matériau.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Collider3d {
    /// Forme.
    pub shape: ColliderShape3d,
    /// Frottement (0 = glace).
    #[serde(default = "Collider3d::default_friction")]
    pub friction: f32,
    /// Rebond (0 = aucun, 1 = parfait).
    #[serde(default)]
    pub restitution: f32,
    /// Densité (masse = densité × volume).
    #[serde(default = "Collider3d::default_density")]
    pub density: f32,
    /// Capteur : détecte sans bloquer.
    #[serde(default)]
    pub sensor: bool,
    /// Couche de collision (`object` par défaut).
    #[serde(default, skip_serializing_if = "is_default_layer")]
    pub layer: CollisionLayer,
    /// Couches touchées : `"all"` (défaut) ou une liste (`["terrain", "building"]`).
    #[serde(default, skip_serializing_if = "CollisionMask::is_all")]
    pub collides_with: CollisionMask,
    /// Centre de la forme dans le repère de l'entité (m), avant l'échelle.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: Vec3,
    /// Frottement une fois que l'objet glisse, s'il est plus faible qu'au départ (`friction`).
    /// Absent : le même. Deux vrais matériaux gardent celui de leur couple.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sliding_friction: Option<f32>,
    /// Creux intérieur, de 0 (plein) à 1 (paroi très mince) : un ballon, une caisse vide ; un
    /// cylindre creux est un tube ouvert (tuyau, anneau). Le poids ne change pas (`density` est
    /// la masse divisée par le volume extérieur) ; l'objet est plus dur à faire tourner.
    #[serde(default, skip_serializing_if = "is_full")]
    pub hollow: f32,
}

fn is_default_layer(layer: &CollisionLayer) -> bool {
    *layer == CollisionLayer::default()
}

fn is_full(hollow: &f32) -> bool {
    *hollow == 0.0
}

fn is_zero(v: &Vec3) -> bool {
    *v == Vec3::ZERO
}

impl Collider3d {
    fn default_friction() -> f32 {
        0.5
    }
    fn default_density() -> f32 {
        1.0
    }

    /// Collider d'une forme, matériau par défaut.
    #[must_use]
    pub fn new(shape: ColliderShape3d) -> Self {
        Self {
            shape,
            friction: Self::default_friction(),
            restitution: 0.0,
            density: Self::default_density(),
            sensor: false,
            layer: CollisionLayer::Object,
            collides_with: CollisionMask::ALL,
            offset: Vec3::ZERO,
            sliding_friction: None,
            hollow: 0.0,
        }
    }

    /// Le même collider dans la couche `layer`.
    #[must_use]
    pub fn in_layer(mut self, layer: CollisionLayer) -> Self {
        self.layer = layer;
        self
    }

    /// Le même collider, centré sur `offset` dans le repère de l'entité.
    #[must_use]
    pub fn at_offset(mut self, offset: Vec3) -> Self {
        self.offset = offset;
        self
    }

    fn validate(&self) -> Result<(), String> {
        self.shape.validate()?;
        if !self.offset.is_finite() {
            return Err(format!("offset = {} (valeur non finie)", self.offset));
        }
        if !(self.friction.is_finite() && self.friction >= 0.0) {
            return Err(format!("friction = {} (doit être ≥ 0)", self.friction));
        }
        if let Some(sliding) = self.sliding_friction
            && !(sliding.is_finite() && sliding >= 0.0)
        {
            return Err(format!("sliding_friction = {sliding} (doit être ≥ 0)"));
        }
        if !(0.0..=1.0).contains(&self.hollow) {
            return Err(format!(
                "hollow = {} (de 0, plein, à 1, paroi très mince)",
                self.hollow
            ));
        }
        positive("density", self.density)
    }

    /// Part du frottement qui reste en glissant.
    fn slide_ratio(&self) -> f32 {
        self.sliding_friction
            .map_or(1.0, |s| (s / self.friction.max(1e-6)).min(1.0))
    }

    /// Règle la densité pour que la forme pèse `mass` kg à l'échelle 1.
    ///
    /// # Errors
    /// Forme sans volume (surface `mesh`) ou masse invalide.
    pub fn weigh(&mut self, mass: f32) -> Result<(), String> {
        let volume = single(self.shape.build(Vec3::ONE)?.mass_properties(1.0).mass());
        if !(volume > 0.0 && mass.is_finite() && mass > 0.0) {
            return Err(format!("forme sans volume, ou masse {mass} kg invalide"));
        }
        self.density = mass / volume;
        Ok(())
    }

    /// Masse et inertie d'un objet creux.
    fn hollow_mass(&self, shape: &rp::SharedShape) -> rp::MassProperties {
        let full = shape.mass_properties(self.density.into());
        let h = rp::Real::from(self.hollow);
        let mut inertia = full.principal_inertia();
        if matches!(self.shape, ColliderShape3d::Cylinder { .. }) {
            // Tube ouvert : la cavité garde toute la longueur, I = m (R² + r²) / 2 sur l'axe.
            let axis = inertia.y;
            inertia += rp::Vector::new(0.5, 1.0, 0.5) * (axis * h * h);
        } else {
            // Coque fermée : cavité de même forme, (1 − h⁵) / (1 − h³), 5/3 à la limite.
            let cavity = 1.0 + h + h * h;
            inertia *= (cavity + h.powi(3) + h.powi(4)) / cavity;
        }
        rp::MassProperties::with_principal_inertia_frame(
            full.local_com,
            full.mass(),
            inertia,
            full.principal_inertia_local_frame,
        )
    }
}

/// Réglages globaux de la physique 3D (ressource ECS).
///
/// Phase 99 : sommeil et îlots réglables, synchronisation incrémentale.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct Physics3dConfig {
    /// Gravité en m/s².
    pub gravity: Vec3,
    /// Synchronisation ECS → `rapier3d` limitée aux entités modifiées depuis le tick
    /// précédent (détection de changement). `false` : tout relire à chaque tick (référence
    /// des tests ; même résultat, au bit près).
    pub incremental_sync: bool,
    /// Les corps immobiles s'endorment (îlots de `rapier3d`) : ni simulés ni relus tant que
    /// rien ne les touche.
    pub sleep: bool,
    /// Seuil de vitesse linéaire (normalisé, m/s pour une unité de 1 m) sous lequel un corps
    /// peut s'endormir.
    pub sleep_linear_threshold: f32,
    /// Seuil de vitesse angulaire (rad/s) sous lequel un corps peut s'endormir.
    pub sleep_angular_threshold: f32,
    /// Temps (s) passé sous les seuils avant de s'endormir.
    pub time_until_sleep: f32,
    /// Solveur qui sépare les objets et tient les articulations (phase 174).
    pub solver: SolverKind,
    /// Itérations du solveur par sous-pas (précision des piles contre coût).
    pub solver_iterations: usize,
    /// Fréquence minimale des sous-pas (Hz) : un tick de 50 ms à 60 Hz fait trois pas de
    /// physique. Un pilote actif (ragdoll) peut demander plus.
    pub substep_rate: f32,
    /// Fermeté des contacts (Hz). Plus haut : moins d'enfoncement au repos ; trop haut pour
    /// la fréquence des sous-pas : les piles tremblent.
    pub contact_frequency: f32,
    /// Garde les contacts d'un sous-pas à l'autre tant que les corps bougent peu : plus
    /// rapide, mais une pile glisse alors de quelques millimètres.
    pub recycle_contacts: bool,
    /// Fils de calcul : 0 choisit selon la charge et la machine, 1 reste sur un seul. Le
    /// résultat est le même au bit près quel que soit leur nombre.
    pub threads: usize,
    /// Corps éveillés simulés en pleine finesse. Au-delà, le tick fait moins de sous-pas
    /// (deux tiers, puis un tiers au double) : le jeu ralentit moins, les piles sont moins
    /// fermes. 0 : jamais. Compté en corps et non en millisecondes, pour qu'une partie se
    /// rejoue à l'identique sur une autre machine. [`PhysicsBudget`] le règle par scène.
    pub full_detail_bodies: usize,
}

/// Solveur d'un monde 3D.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SolverKind {
    /// Le plus rapide des deux à chaque tick : celui de SimpleEngine dans une foule d'objets
    /// (plus de mille éveillés, en plusieurs groupes), celui de Rapier sinon.
    #[default]
    Auto,
    /// Celui de Rapier : contacts recherchés à chaque sous-pas, une couleur à la fois.
    Rapier,
    /// Celui de SimpleEngine (`se_solver`) : un groupe d'objets à la fois, articulations
    /// et charges lourdes résolues d'un coup ; dans une foule, contacts recherchés une fois par
    /// tick. Les corps souples et les corps à muscles (ragdolls, créatures) y gardent le calcul de
    /// Rapier, avec ce qu'ils touchent.
    Simple,
}

/// Recherches de contacts par seconde du solveur maison : une par tick de 50 ms.
const DETECTION_RATE: f32 = 20.0;

/// Corps éveillés jusqu'auxquels le solveur maison cherche les contacts à chaque pas, comme
/// `rapier3d` : objets rapides, chocs et frottements y gagnent, et le temps ne manque pas.
const CLOSE_LOOK_BODIES: usize = 1_000;

/// Corps éveillés jusqu'auxquels [`SolverKind::Auto`] garde le solveur maison une fois pris.
const KEEP_OWN_BODIES: usize = 600;

/// Part des corps éveillés que peut tenir un seul groupe pour que [`SolverKind::Auto`] prenne le
/// solveur maison : il résout un groupe sur un seul fil, `rapier3d` le partage.
const LARGEST_GROUP: usize = 4;

/// Corps éveillés simulés en pleine finesse, par défaut.
const FULL_DETAIL_BODIES: usize = 10_000;

/// Budget de la physique 3D dans une scène (phase 117) : à poser sur une entité quelconque.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PhysicsBudget {
    /// Corps en mouvement simulés en pleine finesse ; au-delà, la physique fait moins de
    /// sous-pas par tick. 0 : toujours la pleine finesse.
    pub full_detail_bodies: u32,
    /// Solveur de ce monde (phase 174) ; sans ce champ, celui du projet (`auto` au départ).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub solver: Option<SolverKind>,
}

impl Default for PhysicsBudget {
    fn default() -> Self {
        Self {
            full_detail_bodies: FULL_DETAIL_BODIES as u32,
            solver: None,
        }
    }
}

/// Corps que mène un pilote qui vient d'être posé : les membres d'un ragdoll.
const DRIVEN_BODIES: usize = 15;
/// Voisins par corps éveillé au-delà desquels un tas est emmêlé.
const TANGLED: usize = 16;

/// Sous-pas gardés sur `count` quand `active` corps bougent.
fn affordable(count: usize, active: usize, full_detail: usize) -> usize {
    if full_detail == 0 || active <= full_detail {
        count
    } else if active <= 2 * full_detail {
        (2 * count).div_ceil(3)
    } else {
        count.div_ceil(3)
    }
}

impl Default for Physics3dConfig {
    fn default() -> Self {
        Self {
            gravity: DEFAULT_GRAVITY_3D,
            incremental_sync: true,
            sleep: true,
            sleep_linear_threshold: single(
                rp::RigidBodyActivation::default_normalized_linear_threshold(),
            ),
            sleep_angular_threshold: single(rp::RigidBodyActivation::default_angular_threshold()),
            // Une demi-seconde figeait un objet qui commence à glisser doucement.
            time_until_sleep: 1.0,
            solver: SolverKind::default(),
            solver_iterations: 4,
            substep_rate: 60.0,
            // Choisis d'après le banc de référence (phase 150, `docs/decisions.md`).
            contact_frequency: 45.0,
            recycle_contacts: false,
            threads: 0,
            full_detail_bodies: FULL_DETAIL_BODIES,
        }
    }
}

impl Physics3dConfig {
    fn same_activation(&self, other: &Self) -> bool {
        self.sleep == other.sleep
            && self.sleep_linear_threshold == other.sleep_linear_threshold
            && self.sleep_angular_threshold == other.sleep_angular_threshold
            && self.time_until_sleep == other.time_until_sleep
    }

    fn apply_activation(&self, rb: &mut rp::RigidBody) {
        let a = rb.activation_mut();
        if self.sleep {
            a.normalized_linear_threshold = self.sleep_linear_threshold.into();
            a.angular_threshold = self.sleep_angular_threshold.into();
            a.time_until_sleep = self.time_until_sleep.into();
        } else {
            a.normalized_linear_threshold = -1.0;
            a.angular_threshold = -1.0;
        }
    }
}

/// Compteurs du dernier pas (ressource lisible par les bancs et `get_tick_profile`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct Physics3dStats {
    /// Corps rigides.
    pub bodies: usize,
    /// Corps éveillés après le pas.
    pub active_bodies: usize,
    /// Entités relues (modifiées) ce tick.
    pub synced: usize,
    /// Corps réécrits dans l'ECS.
    pub written_back: usize,
    /// Corps retirés ce tick (entité détruite ou composant retiré).
    pub removed: usize,
    /// Sous-pas du dernier tick.
    pub substeps: usize,
    /// Rien d'autre que des corps cinématiques n'était éveillé, et ils n'approchaient de rien : ils
    /// ont été posés à leur place, sans vrai pas.
    pub glided: bool,
    /// Fils de calcul utilisés.
    pub threads: usize,
    /// Trop de corps bougent : le dernier tick a fait moins de sous-pas (voir
    /// [`Physics3dConfig::full_detail_bodies`]).
    pub reduced: bool,
    /// Le dernier tick est passé par le solveur de SimpleEngine (voir [`SolverKind`]).
    pub own_solver: bool,
    /// Morceaux de décor fixe (terrain, bâtiments générés).
    pub statics: usize,
    /// Temps de la synchronisation ECS → `rapier3d` (ms).
    pub sync_ms: f32,
    /// Temps du pas `rapier3d` (ms).
    pub step_ms: f32,
    /// Temps de la réécriture `rapier3d` → ECS (ms).
    pub write_back_ms: f32,
}

/// Corps piloté pendant les sous-pas (muscles d'un ragdoll…) : appelé avant chaque sous-pas.
pub trait PhysicsDriver: Send + Sync {
    /// Fréquence de sous-pas demandée (Hz).
    fn rate(&self) -> f32;

    /// Lit le monde avant un sous-pas de `h` secondes, en même temps que tous les autres pilotes :
    /// les recherches coûteuses vont ici, [`Self::before_substep`] s'en sert ensuite. Le résultat
    /// doit rester celui d'une lecture faite au tour du pilote.
    fn look(&mut self, _world: &rp::PhysicsWorld, _h: f32) {}

    /// Agit sur le monde commun avant un sous-pas de `h` secondes, chacun son tour.
    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32);

    /// `true` si le dernier [`Self::before_substep`] a déplacé un collider : ce que les pilotes
    /// suivants ont lu d'avance n'est plus vrai.
    fn moved_scenery(&self) -> bool {
        false
    }

    /// Oublie ce que [`Self::look`] a lu.
    fn forget_look(&mut self) {}
}

/// Pilotes par morceau de travail quand ils regardent le monde ensemble.
const LOOKS_PER_JOB: usize = 1;

/// Au-delà de cette vitesse (m/s), un corps cinématique est téléporté : il ne balaie pas ce
/// qui se trouve sur son trajet.
const TELEPORT_SPEED: f32 = 250.0;

/// Vitesse (m/s) sous laquelle rien n'est jamais « rapide ».
const FAST: f32 = 1.0;

/// Trajet par sous-pas (m) surveillé d'avance pour un objet qui rebondit.
const BOUNCE_LOOKAHEAD: f32 = 1.0;

/// Profondeur de chair (m) d'un os de ragdoll avant l'os lui-même, rangée au-dessus de l'entité
/// propriétaire (voir [`with_flesh`]).
#[must_use]
pub fn flesh_depth(collider: &rp::Collider) -> f32 {
    if layer_of(collider) == CollisionLayer::Ragdoll {
        f32::from_bits((collider.user_data >> 64) as u32)
    } else {
        0.0
    }
}

/// `user_data` d'un os de ragdoll de `entity` couvert de `depth` mètres de chair (phase 181).
///
/// Sa forme est celle de la peau. Le solveur ne l'arrête qu'une fois la chair écrasée : avant,
/// c'est le pilote du corps qui la fait résister, comme un ressort amorti.
#[must_use]
pub fn with_flesh(entity: Entity, depth: f32) -> u128 {
    u128::from(entity.to_bits()) | (u128::from(depth.max(0.0).to_bits()) << 64)
}

/// Règles de contact du moteur.
///
/// - Les colliders d'une même entité ne se touchent pas (membres d'un ragdoll entre eux, ou
///   avec la capsule de leur personnage).
/// - Un objet attaché ne touche ni son parent, ni les autres enfants (phase 110).
/// - Deux vrais matériaux se touchent avec le frottement et le rebond de leur couple (phase
///   116) : au repos, le frottement de départ ; en glissant, celui du mouvement.
/// - Un rebond rend `e` fois la vitesse à l'instant du choc. `rapier3d` voit le contact avec
///   jusqu'à un sous-pas de décalage, corps en l'air ou déjà enfoncé, et perdait 1 à 2 % de
///   hauteur à chaque rebond : le bilan d'énergie le corrige.
struct ContactRules {
    families: Families,
    pairs: Pairs,
    gravity: rp::Vector,
}

impl ContactRules {
    /// Accélération du corps due à la gravité (nulle s'il n'est pas libre).
    fn acceleration(&self, body: Option<&rp::RigidBody>) -> rp::Vector {
        body.filter(|b| b.is_dynamic())
            .map_or(rp::Vector::ZERO, |b| self.gravity * b.gravity_scale())
    }
}

impl rp::PhysicsHooks for ContactRules {
    fn modify_solver_contacts(&self, context: &mut rp::ContactModificationContext) {
        let bodies = context.bodies;
        let skins =
            [context.collider1, context.collider2].map(|h| context.colliders.get(h).map(owner));
        let pair = match skins {
            [Some(a), Some(b)] => self.pairs.between(a, b),
            _ => None,
        };
        let slides = match skins {
            [Some(a), Some(b)] => self.pairs.slide_ratio(a, b),
            _ => None,
        };
        // Frottement au départ : la moyenne des deux objets, comme `rapier3d`.
        let rest = [context.collider1, context.collider2]
            .iter()
            .filter_map(|h| context.colliders.get(*h))
            .map(|c| 0.5 * c.friction())
            .sum::<rp::Real>();
        let (one, two) = (
            context.rigid_body1.and_then(|h| bodies.get(h)),
            context.rigid_body2.and_then(|h| bodies.get(h)),
        );
        let pull = self.acceleration(two) - self.acceleration(one);
        // Sous la chair, l'os : le solveur ne voit que lui, la chair s'écrase avant.
        let flesh = [context.collider1, context.collider2]
            .map(|h| context.colliders.get(h).map_or(0.0, flesh_depth))
            .iter()
            .sum::<f32>();
        let Some(manifold) = context.rigid_mut() else {
            return;
        };
        if flesh > 0.0 {
            for contact in manifold.solver_contacts.iter_mut() {
                contact.dist += rp::Real::from(flesh);
            }
        }
        let normal = *manifold.normal;
        // Point le plus proche : c'est lui qui touchera le premier.
        let Some(contact) = manifold
            .solver_contacts
            .iter()
            .min_by(|a, b| a.dist.total_cmp(&b.dist))
        else {
            return;
        };
        let speed = |body: Option<&rp::RigidBody>, at| {
            body.map_or(rp::Vector::ZERO, |b| b.velocity_at_point(at))
        };
        // La normale va du premier corps vers le second : ils se rapprochent si c'est > 0.
        let relative = speed(one, contact.anchor1) - speed(two, contact.anchor2);
        let approach = relative.dot(normal);
        if let Some(ratio) = slides
            && pair.is_none_or(|p| !p.use_friction)
        {
            let slip = (relative - normal * approach).length();
            *manifold.friction = rp::Real::from(crate::pairs::sliding(single(slip), ratio)) * rest;
        }
        if let Some(pair) = pair {
            if pair.use_friction {
                let slip = (relative - normal * approach).length();
                *manifold.friction = pair.friction_at(single(slip)).into();
            }
            if pair.use_restitution {
                *manifold.restitution = pair.restitution.into();
            }
        }
        let e = *manifold.restitution;
        // Accélération qui les rapproche.
        let pull = -pull.dot(normal);
        if approach <= 0.0 || pull == 0.0 || e <= 0.0 || e >= 1.0 {
            return;
        }
        // Travail de la gravité entre maintenant et le contact exact : positif s'il reste un
        // écart à parcourir, négatif si le corps est déjà enfoncé.
        let work = 2.0 * pull * contact.dist;
        let impact = (approach * approach + work).max(0.0);
        // Un corps enfoncé doit en plus remonter jusqu'à la surface.
        let after = (e * e * impact - work.min(0.0)).sqrt();
        // À 1 et plus, `rapier3d` croirait à un rebond sans fin.
        *manifold.restitution = (after / approach).clamp(0.0, 0.999);
    }

    fn filter_contact_pair(&self, context: &rp::PairFilterContext) -> Option<rp::SolverFlags> {
        let (Some(one), Some(two)) = (
            context.colliders.get(context.collider1),
            context.colliders.get(context.collider2),
        ) else {
            return None;
        };
        let (one, two) = (owner(one), owner(two));
        // Le décor posé au nom d'une entité n'a pas de corps : il l'arrête comme les autres.
        let scenery = context.rigid_body1.is_none() || context.rigid_body2.is_none();
        (one == two && scenery || !self.families.same(one, two))
            .then_some(rp::SolverFlags::COMPUTE_RIGID_IMPULSES)
    }
}

/// Corps traités d'un bloc par un fil quand la scène est réécrite.
const MOVED_CHUNK: usize = 256;
/// Corps à réécrire à partir desquels la scène aussi se remplit sur plusieurs cœurs.
const MANY_MOVED: usize = 1024;

/// État d'un corps dynamique après le pas, à écrire dans la scène.
#[derive(Debug, Clone, Copy)]
struct Moved {
    handle: rp::RigidBodyHandle,
    entity: Entity,
    /// Au grain du composant : relue telle quelle, elle ne passe pas pour un déplacement.
    place: Transform3d,
    rotation: Vec3,
    velocity: Vec3,
    angular_velocity: Vec3,
}

impl Moved {
    /// Écrit dans la scène ce qui a changé, et rien d'autre : un corps immobile ne compte pas
    /// comme modifié.
    fn write(&self, place: Option<Mut<'_, Transform3d>>, body: Option<Mut<'_, RigidBody3d>>) {
        if let Some(mut t) = place
            && (t.translation != self.place.translation
                || t.fine != self.place.fine
                || t.rotation != self.rotation)
        {
            t.translation = self.place.translation;
            t.fine = self.place.fine;
            t.rotation = self.rotation;
        }
        if let Some(mut b) = body
            && (b.velocity != self.velocity || b.angular_velocity != self.angular_velocity)
        {
            b.velocity = self.velocity;
            b.angular_velocity = self.angular_velocity;
        }
    }

    /// `None` : corps disparu, ou piloté par son `Transform3d` (rien à réécrire).
    fn of(bodies: &rp::RigidBodySet, handle: rp::RigidBodyHandle) -> Option<Self> {
        let rb = bodies
            .get(handle)
            .filter(|b| !b.is_fixed() && !b.is_kinematic())?;
        let p = rb.position();
        Some(Self {
            handle,
            entity: Entity::from_bits(rb.user_data as u64),
            place: Transform3d::at(from_exact(p.translation)),
            rotation: degrees(from_q(p.rotation)),
            velocity: from_v(rb.linvel()),
            angular_velocity: from_v(rb.angvel()),
        })
    }
}

/// Écrit `moved` dans la scène, un corps après l'autre. Renvoie leur nombre.
fn write_in_order(world: &mut World, moved: &[Option<Moved>]) -> usize {
    let mut written = 0;
    for m in moved.iter().flatten() {
        if let Ok(mut e) = world.get_entity_mut(m.entity)
            && let Ok((place, body)) =
                e.get_components_mut::<(Option<&mut Transform3d>, Option<&mut RigidBody3d>)>()
        {
            m.write(place, body);
            written += 1;
        }
    }
    written
}

/// Comme [`write_in_order`], sur plusieurs cœurs : chaque entité n'est écrite que par un fil.
fn write_together(world: &mut World, queries: &mut Queries3d, moved: &[Option<Moved>]) -> usize {
    queries.targets.clear();
    queries
        .targets
        .extend(moved.iter().flatten().map(|m| m.entity));
    let mut waiting = moved.iter().flatten();
    // Dans l'ordre de `moved`, sans les entités disparues.
    let mut places: Vec<_> = queries
        .moving
        .iter_many_unique_mut(world, &queries.targets)
        .filter_map(|found| {
            let (entity, place, body) = found.ok()?;
            let m = waiting.find(|m| m.entity == entity)?;
            Some((m, place, body))
        })
        .collect();
    se_core::par_for_each_mut(&mut places, MOVED_CHUNK, |_, (m, place, body)| {
        m.write(place.take(), body.take());
    });
    places.len()
}

/// Dernier état d'un corps échangé avec la scène : ce qui en diffère a été changé par quelqu'un
/// d'autre que la physique.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Seen {
    position: DVec3,
    rotation: Vec3,
    velocity: Vec3,
    angular_velocity: Vec3,
}

impl Seen {
    fn read(t: &Transform3d, body: Option<&RigidBody3d>) -> Self {
        Self {
            position: t.position(),
            rotation: t.rotation,
            velocity: body.map_or(Vec3::ZERO, |b| b.velocity),
            angular_velocity: body.map_or(Vec3::ZERO, |b| b.angular_velocity),
        }
    }
}

/// États échangés avec la scène, rangés comme les corps de `rapier3d` : les relire et les
/// réécrire suit la mémoire au lieu de chercher chaque entité.
#[derive(Default)]
struct SeenBodies(Vec<Option<(rp::RigidBodyHandle, Seen)>>);

impl SeenBodies {
    fn slot(handle: rp::RigidBodyHandle) -> usize {
        handle.into_raw_parts().0 as usize
    }

    fn get_mut(&mut self, handle: rp::RigidBodyHandle) -> Option<&mut Seen> {
        match self.0.get_mut(Self::slot(handle)) {
            Some(Some((owner, seen))) if *owner == handle => Some(seen),
            _ => None,
        }
    }

    fn set(&mut self, handle: rp::RigidBodyHandle, seen: Seen) {
        let slot = Self::slot(handle);
        if self.0.len() <= slot {
            self.0.resize(slot + 1, None);
        }
        self.0[slot] = Some((handle, seen));
    }

    fn forget(&mut self, handle: rp::RigidBodyHandle) {
        if self.get_mut(handle).is_some() {
            self.0[Self::slot(handle)] = None;
        }
    }
}

/// Déplacement d'un corps cinématique pendant un tick, réparti sur les sous-pas.
#[derive(Debug, Clone, Copy)]
struct KinematicMove {
    body: rp::RigidBodyHandle,
    from: rp::Pose,
    to: rp::Pose,
}

impl KinematicMove {
    /// Pose à la fraction `t` du trajet.
    fn at(&self, t: f32) -> rp::Pose {
        rp::Pose::from_parts(
            self.from.translation.lerp(self.to.translation, t.into()),
            self.from.rotation.slerp(self.to.rotation, t.into()),
        )
    }
}

/// Morceau de décor immobile rendu par [`Physics3d::scenery`].
#[derive(Clone)]
pub struct Scenery3d {
    /// Forme (partagée, pas recopiée).
    pub shape: rp::SharedShape,
    /// Pose dans le monde.
    pub pose: rp::Pose,
    /// Couche.
    pub layer: CollisionLayer,
    /// Entité propriétaire.
    pub entity: Entity,
}

#[derive(Debug, Clone)]
struct Link {
    /// `EntityId` au dernier passage (contacts signalés aux scripts).
    id: Option<u64>,
    body: Option<rp::RigidBodyHandle>,
    collider: rp::ColliderHandle,
    body_settings: Option<RigidBody3d>,
    collider_settings: Collider3d,
    scale: Vec3,
    /// Plus petite épaisseur (m).
    thickness: f32,
    /// Dernière pose lue. Celle d'un corps est dans [`SeenBodies`].
    placed: Seen,
}

impl Link {
    /// Obstacle immobile : décor sans corps, corps fixe, ou élément mobile d'un bâtiment
    /// (porte).
    fn is_scenery(&self) -> bool {
        let c = &self.collider_settings;
        !c.sensor
            && match self.body_settings.map(|b| b.kind) {
                None | Some(BodyKind::Fixed) => matches!(
                    c.layer,
                    CollisionLayer::Object | CollisionLayer::Terrain | CollisionLayer::Building
                ),
                Some(BodyKind::Kinematic) => c.layer == CollisionLayer::Building,
                Some(BodyKind::Dynamic) => false,
            }
    }
}

type SortKey = (u8, u64);

type RemovedReaders = (
    RemovedComponents<'static, 'static, Transform3d>,
    RemovedComponents<'static, 'static, RigidBody3d>,
    RemovedComponents<'static, 'static, Collider3d>,
    RemovedComponents<'static, 'static, AttachedTo>,
    RemovedComponents<'static, 'static, RealMaterial>,
);

struct Entry {
    entity: Entity,
    /// `EntityId` s'il y en a un (le libellé d'erreur n'est construit qu'en cas d'erreur).
    id: Option<u64>,
    transform: Transform3d,
    body: Option<RigidBody3d>,
    collider: Option<Collider3d>,
}

/// État de la simulation 3D (ressource ECS, reconstruite depuis l'ECS).
#[derive(Resource)]
pub struct Physics3d {
    /// Dans sa propre mémoire : plus de cent Ko, que chaque échange de la ressource recopierait.
    world: Box<rp::PhysicsWorld>,
    links: HashMap<Entity, Link, EntityHash>,
    seen: SeenBodies,
    /// Contacts du pas en cours (phase 135).
    contacts: ContactRecorder3d,
    /// Chocs et frottements (phase 130), relevés si quelqu'un les écoute.
    knocks: KnockRecorder,
    listened: bool,
    /// Colliders retirés depuis le dernier pas : leur fin de contact arrive après eux.
    removed_colliders: Vec<(rp::ColliderHandle, Option<(u64, bool)>)>,
    /// Entités vues (liées ou ignorées) : sert à repérer les disparitions sans tout relire.
    known: HashSet<Entity, EntityHash>,
    /// Entités ignorées, avec la raison (gardées tant qu'elles ne changent pas).
    skipped: HashMap<Entity, (SortKey, PhysicsError), EntityHash>,
    warnings: Vec<PhysicsError>,
    warnings_dirty: bool,
    /// Tick ECS de la dernière synchronisation (détection de changement).
    since: Option<se_ecs::change_detection::Tick>,
    /// Réglages appliqués aux corps existants.
    applied: Option<Physics3dConfig>,
    /// Lecteurs des composants retirés (créés au premier pas).
    removed: Option<SystemState<RemovedReaders>>,
    /// [`se_ecs::RemovalsForgotten`] à la dernière lecture des retraits.
    removals_read: u64,
    /// Corps poussés par une force extérieure (créé au premier pas).
    forces: Option<QueryState<(Entity, &'static mut ExternalForce3d)>>,
    stats: Physics3dStats,
    // Tampons réutilisés d'un tick à l'autre (aucune allocation une fois chaud).
    entries: Vec<(SortKey, Entry)>,
    /// Corps créés depuis le dernier pas.
    new_bodies: bool,
    /// Morceaux ajoutés depuis le dernier pas.
    pub(crate) newborn: usize,
    family_changes: Vec<Entity>,
    material_changes: Vec<Entity>,
    fast: Vec<rp::RigidBodyHandle>,
    /// Corps à réécrire, un bit chacun, à leur rang.
    marks: Vec<u64>,
    /// Ceux dont la surveillance change.
    turns: Vec<bool>,
    handles: Vec<rp::RigidBodyHandle>,
    /// Corps qui ont reçu au dernier tick la pesanteur d'une zone.
    weighed: Vec<rp::RigidBodyHandle>,
    /// Ticks pendant lesquels un corps neuf peut manquer à la liste des corps éveillés.
    unweighed: u8,
    gone: Vec<Entity>,
    /// Corps à réécrire dans la scène.
    moved: Vec<Option<Moved>>,
    /// Corps poussés par un [`ExternalForce3d`] pendant ce pas.
    pushed: Vec<rp::RigidBodyHandle>,
    /// Requêtes gardées d'un tick à l'autre (recréées si le monde ECS est remplacé).
    queries: Option<Queries3d>,
    /// Décor fixe, par entité propriétaire (voir [`crate::statics`]).
    pub(crate) statics: BTreeMap<Entity, BTreeMap<u64, rp::ColliderHandle>>,
    /// Décor posé ou retiré depuis la dernière mise à jour des requêtes.
    pub(crate) statics_changed: bool,
    /// Compte les poses, retraits et déplacements du décor immobile.
    pub(crate) scenery_revision: u64,
    /// Pilotes des sous-pas, dans l'ordre des entités.
    drivers: BTreeMap<Entity, Box<dyn PhysicsDriver>>,
    kinematic_moves: Vec<KinematicMove>,
    /// Tampon des mêmes déplacements, pour un tick sans vrai pas.
    glides: Vec<rp::KinematicGlide>,
    /// Durée du tick en cours (s).
    tick_dt: f32,
    /// Objets attachés les uns aux autres.
    pub(crate) families: Families,
    /// Objets marqués [`crate::Climbable`] : grimpables partout, ou nulle part.
    pub(crate) climbables: HashMap<Entity, bool>,
    /// Vrais matériaux des objets (phase 116).
    pairs: Pairs,
    /// Articulations (phase 116).
    joints: JointSet3d,
    lines: Lines,
    /// Fils de calcul (phase 117).
    workers: crate::workers::Workers,
    /// Colliders des véhicules cinématiques, qui encaissent les chocs.
    pushers: BTreeMap<Entity, rp::ColliderHandle>,
    /// Impulsions reçues au dernier pas par ces véhicules (N·s).
    reactions: BTreeMap<Entity, Reaction>,
    /// Eau où marchent les personnages.
    pub(crate) waters: Option<crate::WaterMap>,
    pub(crate) soils: Option<crate::SoilMap>,
    /// Impulsions à rendre au prochain pas (choc réglé par un autre système, N·s).
    owed: BTreeMap<Entity, Reaction>,
}

/// Choc encaissé par un véhicule cinématique pendant un pas de la physique.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Reaction {
    /// Impulsion (N·s) des corps qu'il a poussés. Le solveur le croit de masse infinie : chaque
    /// corps est parti à sa vitesse d'avant le choc.
    pub pushed: Vec3,
    /// Impulsion (N·s) des objets qu'il a brisés ou pliés, déjà comptée avec sa vraie masse.
    pub broken: Vec3,
    /// Somme des points de contact et de leur poids (N·s).
    points: (DVec3, f64),
}

impl Reaction {
    /// Milieu des contacts, pesés par leur impulsion ; aucun sans choc.
    #[must_use]
    pub fn point(&self) -> Option<DVec3> {
        (self.points.1 > 0.0).then(|| self.points.0 / self.points.1)
    }

    /// `true` si rien ne l'a touché.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pushed == Vec3::ZERO && self.broken == Vec3::ZERO
    }

    fn touch(&mut self, point: DVec3, weight: f64) {
        self.points.0 += point * weight;
        self.points.1 += weight;
    }
}

impl Default for Physics3d {
    fn default() -> Self {
        Self {
            world: Box::new(rp::PhysicsWorld {
                narrow_phase: rp::NarrowPhase::with_query_dispatcher(crate::boxes::Dispatcher),
                ..rp::PhysicsWorld::default()
            }),
            links: Default::default(),
            seen: Default::default(),
            contacts: Default::default(),
            removed_colliders: Default::default(),
            known: Default::default(),
            skipped: Default::default(),
            warnings: Default::default(),
            warnings_dirty: Default::default(),
            since: Default::default(),
            applied: Default::default(),
            removed: Default::default(),
            removals_read: Default::default(),
            forces: Default::default(),
            stats: Default::default(),
            entries: Default::default(),
            new_bodies: Default::default(),
            newborn: 0,
            family_changes: Default::default(),
            material_changes: Default::default(),
            fast: Default::default(),
            turns: Default::default(),
            marks: Default::default(),
            handles: Default::default(),
            weighed: Default::default(),
            unweighed: 0,
            gone: Default::default(),
            moved: Default::default(),
            pushed: Default::default(),
            queries: Default::default(),
            statics: Default::default(),
            statics_changed: Default::default(),
            scenery_revision: 0,
            drivers: Default::default(),
            kinematic_moves: Default::default(),
            glides: Vec::new(),
            tick_dt: Default::default(),
            families: Default::default(),
            climbables: HashMap::new(),
            pairs: Default::default(),
            joints: Default::default(),
            lines: Default::default(),
            workers: Default::default(),
            pushers: Default::default(),
            reactions: Default::default(),
            waters: None,
            soils: None,
            owed: Default::default(),
            knocks: Default::default(),
            listened: Default::default(),
        }
    }
}

/// Requêtes ECS de la synchronisation, mises en cache (phase 101 : pas d'allocation par
/// tick une fois chaud).
struct Queries3d {
    world: WorldId,
    full: QueryState<BodyQuery, BodyFilter>,
    changed: QueryState<BodyQuery, ChangedFilter>,
    budget: QueryState<&'static PhysicsBudget>,
    moving: QueryState<MovingQuery>,
    /// Entités à réécrire.
    targets: EntityIndexSet,
}

/// Ce que la physique réécrit dans la scène.
type MovingQuery = (
    Entity,
    Option<&'static mut Transform3d>,
    Option<&'static mut RigidBody3d>,
);

impl Queries3d {
    fn get(slot: &mut Option<Self>, world: &mut World) -> Self {
        let id = world.id();
        match slot.take() {
            Some(q) if q.world == id => q,
            _ => Self {
                world: id,
                full: world.query_filtered(),
                changed: world.query_filtered(),
                budget: world.query(),
                moving: world.query(),
                targets: EntityIndexSet::default(),
            },
        }
    }
}

/// Pose d'un collider sans corps, décalé de `offset` dans le repère de l'entité.
fn collider_pose(t: &Transform3d, offset: Vec3) -> rp::Pose {
    let q = t.quat();
    pose_at(t.position() + (q * (offset * t.scale)).as_dvec3(), q)
}

/// Ce corps saute-t-il plus de la moitié de son épaisseur en un sous-pas de `h` secondes ?
fn too_fast(speed: f32, h: f32, thickness: f32) -> bool {
    speed > FAST && speed * h > 0.5 * thickness
}

/// Réveille un corps et ce qui le touche.
fn wake_with_neighbours(
    world: &mut rp::PhysicsWorld,
    body: Option<rp::RigidBodyHandle>,
    collider: rp::ColliderHandle,
) {
    let bodies: Vec<rp::RigidBodyHandle> = world
        .contact_pairs_with(collider)
        .flat_map(|pair| [pair.collider1, pair.collider2])
        .filter_map(|c| world.colliders.get(c)?.parent())
        .chain(body)
        .collect();
    for b in bodies {
        world.islands.wake_up(&mut world.bodies, b, true);
    }
}

/// Quaternion → degrés (Euler Y, X, Z), convention de `Transform3d`.
pub(crate) fn degrees(q: Quat) -> Vec3 {
    se_ecs::degrees_from_quat(q)
}

fn sort_key(entity: Entity, id: Option<&EntityId>) -> SortKey {
    match id {
        Some(id) => (0, id.0),
        None => (1, entity.to_bits()),
    }
}

/// Phase 110 : un corps dynamique attaché à une autre entité suit son parent, il ne tombe pas
/// tout seul. Détaché, il redevient dynamique.
fn follow_parent(world: &World, entry: &mut Entry) {
    if let Some(body) = &mut entry.body
        && body.kind == BodyKind::Dynamic
        && world.get::<AttachedTo>(entry.entity).is_some()
    {
        body.kind = BodyKind::Kinematic;
    }
}

type BodyQuery = (
    Entity,
    &'static Transform3d,
    Option<&'static RigidBody3d>,
    Option<&'static Collider3d>,
    Option<&'static EntityId>,
);
type BodyFilter = Or<(With<RigidBody3d>, With<Collider3d>)>;
type ChangedFilter = (
    BodyFilter,
    Or<(
        Changed<Transform3d>,
        Changed<RigidBody3d>,
        Changed<Collider3d>,
        Changed<EntityId>,
        Changed<AttachedTo>,
        Changed<RealMaterial>,
    )>,
);

impl Physics3d {
    /// Nombre de corps rigides simulés.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.world.bodies.len() - self.joints.extra_bodies()
    }

    /// Nombre de corps éveillés (les autres dorment : ni simulés ni relus).
    #[must_use]
    pub fn active_body_count(&self) -> usize {
        self.world.islands.active_bodies().count()
    }

    /// Entités ignorées (corps sans collider, valeurs invalides…), avec la raison.
    #[must_use]
    pub fn warnings(&self) -> &[PhysicsError] {
        &self.warnings
    }

    /// Compteurs et temps du dernier pas.
    #[must_use]
    pub fn stats(&self) -> Physics3dStats {
        self.stats
    }

    /// Monde `rapier3d` (requêtes avancées : rayons, formes…).
    #[must_use]
    pub fn rapier(&self) -> &rp::PhysicsWorld {
        &self.world
    }

    /// Monde `rapier3d`, pour les corps qui ne sont pas des entités simples (ragdolls).
    /// Leurs colliders portent l'entité propriétaire dans `user_data`.
    pub fn rapier_mut(&mut self) -> &mut rp::PhysicsWorld {
        &mut self.world
    }

    /// Branche le pilote de `entity` (remplace le précédent) : appelé avant chaque sous-pas.
    pub fn set_driver(&mut self, entity: Entity, driver: Box<dyn PhysicsDriver>) {
        if self.drivers.insert(entity, driver).is_none() {
            // Ses corps viennent d'être créés ou réveillés : aucun n'est encore compté éveillé.
            self.newborn += DRIVEN_BODIES;
        }
    }

    /// Débranche le pilote de `entity`.
    pub fn remove_driver(&mut self, entity: Entity) {
        self.drivers.remove(&entity);
    }

    /// Choc reçu par le véhicule `entity` pendant le dernier pas. Lu une seule fois : la lecture
    /// le remet à zéro.
    pub fn take_reaction(&mut self, entity: Entity) -> Reaction {
        self.reactions.remove(&entity).unwrap_or_default()
    }

    /// Vrai si le véhicule `entity` a reçu un choc qu'il n'a pas encore lu.
    #[must_use]
    pub fn has_reaction(&self, entity: Entity) -> bool {
        self.reactions.contains_key(&entity)
    }

    /// Rend `impulse` (N·s), reçue au point `at`, au véhicule cinématique `entity`, en plus de ce
    /// que les corps poussés lui renverront pendant le prochain pas : l'élan pris par un mur qui
    /// casse.
    pub fn give_reaction(&mut self, entity: Entity, impulse: Vec3, at: DVec3) {
        let owed = self.owed.entry(entity).or_default();
        owed.broken += impulse;
        owed.touch(at, f64::from(impulse.length()));
    }

    /// Retire tout de suite le corps d'une entité qui a changé de nature pendant ce pas, sans
    /// attendre la lecture de l'ECS : les requêtes suivantes voient ce qui était derrière.
    /// Une entité qui garde un `Collider3d` modifié retrouve un corps au prochain pas.
    pub fn withdraw(&mut self, entity: Entity) {
        self.unlink(entity);
    }

    /// `true` si le corps de `entity` dort (immobile, plus simulé).
    #[must_use]
    pub fn is_sleeping(&self, entity: Entity) -> bool {
        self.links
            .get(&entity)
            .and_then(|l| l.body)
            .and_then(|b| self.world.bodies.get(b))
            .is_some_and(rp::RigidBody::is_sleeping)
    }

    /// Change à chaque fois que le décor immobile change.
    #[must_use]
    pub fn scenery_revision(&self) -> u64 {
        self.scenery_revision
    }

    /// Décor immobile : terrain, bâtiments, murs. `keep` choisit parmi les entités (le décor
    /// généré est toujours gardé). Trié, donc identique d'une exécution à l'autre.
    #[must_use]
    pub fn scenery(&self, keep: impl Fn(Entity) -> bool) -> Vec<Scenery3d> {
        let mut found: Vec<((u8, u64, u64), Scenery3d)> = Vec::new();
        let mut push = |key, handle, layer, entity| {
            if let Some(c) = self.world.colliders.get(handle) {
                found.push((
                    key,
                    Scenery3d {
                        shape: c.shared_shape().clone(),
                        pose: *c.position(),
                        layer,
                        entity,
                    },
                ));
            }
        };
        for (entity, link) in &self.links {
            if link.is_scenery() && keep(*entity) {
                let key = link.id.map_or((1, entity.to_bits(), 0), |id| (0, id, 0));
                push(key, link.collider, link.collider_settings.layer, *entity);
            }
        }
        for (owner, parts) in &self.statics {
            for (part, handle) in parts {
                let layer = self
                    .world
                    .colliders
                    .get(*handle)
                    .map_or(CollisionLayer::Terrain, crate::layers::layer_of);
                push((2, owner.to_bits(), *part), *handle, layer, *owner);
            }
        }
        found.sort_unstable_by_key(|(key, _)| *key);
        found.into_iter().map(|(_, s)| s).collect()
    }

    /// Corps `rapier3d` de `entity`, s'il en a un.
    pub(crate) fn body_of(&self, entity: Entity) -> Option<rp::RigidBodyHandle> {
        self.links.get(&entity)?.body
    }

    /// Corps, collider et décalage local de `entity`.
    pub(crate) fn handles_of(
        &self,
        entity: Entity,
    ) -> Option<(Option<rp::RigidBodyHandle>, rp::ColliderHandle, Vec3)> {
        let link = self.links.get(&entity)?;
        Some((
            link.body,
            link.collider,
            link.collider_settings.offset * link.scale,
        ))
    }

    /// Collider `rapier3d` de l'objet entier `entity`.
    #[must_use]
    pub fn collider_of(&self, entity: Entity) -> Option<rp::ColliderHandle> {
        self.links.get(&entity).map(|l| l.collider)
    }

    /// Corps ajouté hors de l'ECS : éveillé au prochain pas, mêmes réglages de sommeil.
    pub(crate) fn body_added(&mut self, handle: rp::RigidBodyHandle) {
        self.new_bodies = true;
        self.unweighed = 3;
        if let (Some(config), Some(rb)) = (self.applied, self.world.bodies.get_mut(handle)) {
            config.apply_activation(rb);
        }
    }

    /// Entité d'un collider `rapier3d` (résultat d'une requête avancée).
    #[must_use]
    pub fn entity_of_collider(&self, handle: rp::ColliderHandle) -> Option<Entity> {
        self.world
            .colliders
            .get(handle)
            .map(|c| Entity::from_bits(c.user_data as u64))
    }

    /// Masse d'un corps en kg (`None` : entité pas encore simulée, ou corps immobile).
    #[must_use]
    pub fn mass_of(&self, entity: Entity) -> Option<f32> {
        let body = self.links.get(&entity)?.body?;
        let mass = self.world.bodies.get(body)?.mass();
        (mass > 0.0).then_some(single(mass))
    }

    /// Calcule un tick : ECS → `rapier3d` (entités modifiées seulement), un pas de `dt`
    /// secondes, `rapier3d` → ECS (corps éveillés seulement).
    pub fn step(&mut self, world: &mut World, dt: f32, config: Physics3dConfig) {
        let started = web_time::Instant::now();
        let (synced, removed) = self.sync(world, dt, &config);
        self.sync_joints(world, dt);
        let synced_at = web_time::Instant::now();
        self.listened = world.contains_resource::<ContactKnocks>();
        self.prepare(world, &config);
        let active = self.handles.len();
        let count = self.rhythm(dt, active, &config);
        self.stats.glided = self.coast(count);
        if self.stats.glided {
            self.newborn = 0;
            self.finish(world);
            self.since = Some(world.increment_change_tick());
            self.stats.threads = 1;
            self.lines.stretch(world, &self.joints, &self.world);
            self.count_up(
                [started, synced_at, web_time::Instant::now()],
                [synced, 0, removed],
            );
            return;
        }
        let mut workers = std::mem::take(&mut self.workers);
        // Des morceaux encore emboîtés se touchent tous : leur premier pas est le plus lourd.
        let load = active + 3 * std::mem::take(&mut self.newborn);
        let ((stepped, written), threads) = workers.run(config.threads, load, || {
            self.advance(world, dt, count);
            let stepped = web_time::Instant::now();
            (stepped, self.write_back_all(world))
        });
        self.workers = workers;
        self.stats.threads = threads;
        self.lines.stretch(world, &self.joints, &self.world);
        self.count_up([started, synced_at, stepped], [synced, written, removed]);
    }

    /// Bilan du tick : début, fin de la recopie, fin du calcul ; corps recopiés, réécrits,
    /// retirés.
    fn count_up(&mut self, at: [web_time::Instant; 3], bodies: [usize; 3]) {
        let [started, synced_at, stepped] = at;
        let [synced, written_back, removed] = bodies;
        let done = web_time::Instant::now();
        self.stats = Physics3dStats {
            bodies: self.body_count(),
            active_bodies: self.world.islands.active_bodies().count(),
            synced,
            written_back,
            removed,
            substeps: self.stats.substeps,
            glided: self.stats.glided,
            threads: self.stats.threads,
            reduced: self.stats.reduced,
            own_solver: self.stats.own_solver,
            statics: self.static_count(),
            sync_ms: (synced_at - started).as_secs_f32() * 1000.0,
            step_ms: (stepped - synced_at).as_secs_f32() * 1000.0,
            write_back_ms: (done - stepped).as_secs_f32() * 1000.0,
        };
    }

    /// Budget de la scène ; le plus grand s'il y en a plusieurs.
    fn scene_budget(&mut self, world: &mut World) -> Option<PhysicsBudget> {
        let mut queries = Queries3d::get(&mut self.queries, world);
        let budget = queries
            .budget
            .iter(world)
            .copied()
            // 0 veut dire « sans limite ».
            .max_by_key(|b| b.full_detail_bodies.wrapping_sub(1));
        self.queries = Some(queries);
        budget
    }

    /// Recopie l'ECS sans avancer la simulation : les requêtes (rayons, balayages) voient
    /// aussitôt les entités de `world`. Sert au monde miroir d'un client réseau, qui ne
    /// simule rien, et aux outils quand la partie est en pause.
    pub fn mirror(&mut self, world: &mut World) {
        let config = world
            .get_resource::<Physics3dConfig>()
            .copied()
            .unwrap_or_default();
        // Tick de durée nulle : les corps cinématiques sont posés à leur place, sans balayage.
        let (synced, removed) = self.sync(world, 0.0, &config);
        self.since = Some(world.increment_change_tick());
        if synced + removed > 0 || self.statics_changed {
            self.refresh_queries();
        }
    }

    /// Articulations de l'ECS → `rapier3d`.
    fn sync_joints(&mut self, world: &mut World, dt: f32) {
        let links = &self.links;
        let before = self.joints.errors.len();
        self.joints.sync(
            world,
            &mut self.world,
            &|e| links.get(&e).and_then(|l| l.body),
            dt,
        );
        if before + self.joints.errors.len() > 0 {
            self.list_warnings();
        }
    }

    /// État des articulations portées par `entity`, dans l'ordre de `Joints3d` : angle ou
    /// déplacement, force transmise, écart à l'articulation parfaite.
    #[must_use]
    pub fn joint_states(&self, entity: Entity) -> Vec<JointState> {
        self.joints.states(&self.world, entity)
    }

    /// Une machine (phase 209) mène la charnière ou la glissière `index` de `entity` à `speed`
    /// (rad/s ou m/s), sans dépasser `most` (N·m ou N). `None` : l'articulation reprend son propre
    /// moteur. Rend `false` si elle n'existe pas encore.
    pub fn lead_joint(&mut self, entity: EntityId, index: usize, lead: Option<[f32; 2]>) -> bool {
        self.joints.lead(&mut self.world, (entity, index), lead)
    }

    /// Place (rad ou m) d'une articulation menée, et effort moyen qu'elle a demandé au dernier tick
    /// (N·m ou N), positif quand il pousse dans le sens des places croissantes.
    #[must_use]
    pub fn led_joint(&mut self, entity: EntityId, index: usize) -> Option<[f32; 2]> {
        self.joints.felt(&self.world, entity, index)
    }

    /// Masse (kg) du corps de `entity`, et inertie (kg·m²) autour de l'axe `axis` passant par
    /// `point` (monde).
    #[must_use]
    pub fn heft(&self, entity: Entity, point: glam::DVec3, axis: Vec3) -> Option<[f32; 2]> {
        let body = self
            .collider_of(entity)
            .and_then(|c| self.world.colliders.get(c)?.parent())
            .and_then(|b| self.world.bodies.get(b))?;
        let mass = body.mass();
        let own = body.mass_properties().local_mprops.principal_inertia();
        let c = body.center_of_mass();
        let off = glam::DVec3::new(c.x, c.y, c.z) - point;
        let off = off.reject_from_normalized(axis.as_dvec3());
        let spin = (own.x + own.y + own.z) / 3.0;
        Some([mass as f32, (spin + mass * off.length_squared()) as f32])
    }

    fn list_warnings(&mut self) {
        let mut list: Vec<&(SortKey, PhysicsError)> =
            self.skipped.values().chain(&self.joints.errors).collect();
        list.sort_by_key(|(k, _)| *k);
        self.warnings = list.into_iter().map(|(_, e)| e.clone()).collect();
    }

    /// `true` avant la première synchronisation.
    #[must_use]
    pub fn is_fresh(&self) -> bool {
        self.since.is_none()
    }

    /// ECS → `rapier3d`. Renvoie les nombres d'entités relues et retirées.
    fn sync(&mut self, world: &mut World, dt: f32, config: &Physics3dConfig) -> (usize, usize) {
        self.kinematic_moves.clear();
        self.tick_dt = dt;
        self.drop_orphan_statics(world);
        self.climbables.clear();
        if world.component_id::<crate::Climbable>().is_some() {
            let mut query = world.query::<(Entity, &crate::Climbable)>();
            self.climbables
                .extend(query.iter(world).map(|(e, c)| (e, c.everywhere)));
        }
        let mut since = if config.incremental_sync {
            self.since
        } else {
            None
        };
        if library_changed(world, self.since) {
            self.pairs.clear();
            since = None;
        }
        // Physique restée arrêtée (système désactivé) : des retraits ont pu lui échapper.
        if se_ecs::RemovalsForgotten::missed_since(world, self.removals_read) {
            since = None;
        }
        self.removals_read = se_ecs::RemovalsForgotten::count(world);
        self.collect_entries(world, since);
        // Composants retirés et entités détruites (la détection de changement ne les voit pas).
        let state = self.removed.get_or_insert_with(|| SystemState::new(world));
        self.gone.clear();
        if let Ok((mut transforms, mut bodies, mut colliders, mut attached, mut matter)) =
            state.get_mut(world)
        {
            let known = &self.known;
            self.gone.extend(
                transforms
                    .read()
                    .chain(bodies.read())
                    .chain(colliders.read())
                    .chain(attached.read())
                    .chain(matter.read())
                    .filter(|e| known.contains(e)),
            );
        }
        let bodies_before = self.links.len();
        if since.is_some() {
            self.handle_removals(world);
        } else {
            // Relecture complète : le nombre d'entités présentes dit s'il en manque.
            let present = world
                .query_filtered::<BodyQuery, BodyFilter>()
                .iter(world)
                .len();
            if present != self.known.len() + self.unknown_entries() {
                self.remove_gone(world);
            }
        }
        let removed = bodies_before - self.links.len();
        if self.applied.is_none_or(|a| !a.same_activation(config)) {
            let handles: Vec<rp::RigidBodyHandle> =
                self.world.bodies.iter().map(|(h, _)| h).collect();
            for h in handles {
                if let Some(rb) = self.world.bodies.get_mut(h)
                    && rb.is_dynamic()
                {
                    config.apply_activation(rb);
                }
            }
            self.joints.set_calm(
                &mut self.world,
                if config.sleep {
                    [
                        config.sleep_linear_threshold,
                        config.sleep_angular_threshold,
                    ]
                } else {
                    [-1.0; 2]
                },
            );
        }
        self.applied = Some(*config);
        let mut entries = std::mem::take(&mut self.entries);
        for (_, entry) in &mut entries {
            follow_parent(world, entry);
            self.families
                .refresh(world, entry.entity, &mut self.family_changes);
            if let Some(c) = &entry.collider
                && self.pairs.refresh(
                    world,
                    entry.entity,
                    c.friction,
                    c.restitution,
                    c.slide_ratio(),
                )
                && self.links.contains_key(&entry.entity)
            {
                // Autre matière : le contact se recalcule, et un objet posé sur une pente
                // devenue glissante doit repartir.
                self.material_changes.push(entry.entity);
            }
        }
        for entity in self.family_changes.drain(..) {
            let Some(link) = self.links.get(&entity) else {
                continue;
            };
            if let Some(c) = self.world.colliders.get_mut(link.collider) {
                let hooks = c.active_hooks() | rp::ActiveHooks::FILTER_CONTACT_PAIRS;
                c.set_active_hooks(hooks);
            }
            if let Some(body) = link.body {
                self.world
                    .islands
                    .wake_up(&mut self.world.bodies, body, true);
            }
        }
        for entity in self.material_changes.drain(..) {
            let Some(link) = self.links.get(&entity) else {
                continue;
            };
            let bouncing = link.collider_settings.restitution > 0.0;
            if let Some(c) = self.world.colliders.get_mut(link.collider) {
                let mut hooks = c.active_hooks();
                hooks.set(
                    rp::ActiveHooks::MODIFY_SOLVER_CONTACTS,
                    bouncing
                        || self.pairs.contains(entity)
                        || link.collider_settings.sliding_friction.is_some(),
                );
                c.set_active_hooks(hooks);
            }
            wake_with_neighbours(&mut self.world, link.body, link.collider);
        }
        for (key, entry) in &entries {
            self.known.insert(entry.entity);
            match self.sync_entry(entry, config) {
                Ok(()) => {
                    if self.skipped.remove(&entry.entity).is_some() {
                        self.warnings_dirty = true;
                    }
                }
                Err(reason) => {
                    self.unlink(entry.entity);
                    let error = PhysicsError::EntitySkipped {
                        entity: match entry.id {
                            Some(id) => id.to_string(),
                            None => format!("{} (sans ID)", entry.entity),
                        },
                        reason,
                    };
                    self.skipped.insert(entry.entity, (*key, error));
                    self.warnings_dirty = true;
                }
            }
        }
        let synced = entries.len();
        self.entries = entries;
        self.entries.clear();
        if self.warnings_dirty {
            self.list_warnings();
            self.warnings_dirty = false;
        }
        (synced, removed)
    }

    /// Réglages et forces du tick à venir.
    fn prepare(&mut self, world: &mut World, config: &Physics3dConfig) {
        // Corps éveillés avant le pas (ceux qui s'endorment pendant le pas sont relus une
        // dernière fois) puis après (ceux que le pas a réveillés).
        self.handles.clear();
        self.handles.extend(self.world.islands.active_bodies());
        self.world.gravity = v(config.gravity);
        self.world.integration_parameters.num_solver_iterations = config.solver_iterations.max(1);
        let p = &mut self.world.integration_parameters;
        p.contact_recycling = config.recycle_contacts;
        // Malgré son nom, `Simplified` rend exactement le frottement demandé (banc de
        // référence) ; `Coulomb` laisse glisser 6 à 14 % trop facilement selon la forme.
        p.friction_model = rp::FrictionModel::Simplified;
        self.weigh(world, config.gravity);
        self.push_external_forces(world);
    }

    /// Un tick de simulation en `count` sous-pas, contacts signalés aux scripts.
    fn advance(&mut self, world: &mut World, dt: f32, count: usize) {
        self.substeps(dt, count);
        self.finish(world);
    }

    /// Après le pas : forces oubliées, contacts et chocs signalés.
    fn finish(&mut self, world: &mut World) {
        self.clear_external_forces();
        self.statics_changed = false;
        self.report_contacts(world);
        let broken = self.joints.report_broken(world);
        crate::contacts::report_broken(world, &broken);
        if let Some(mut heard) = world.get_resource_mut::<ContactKnocks>() {
            let (knocks, rubs) = self.knocks.end();
            heard.push(knocks, rubs);
        }
    }

    /// Donne aux corps des [`GravityZones`] la pesanteur du lieu (phase 170). Sans zone, rien à
    /// faire.
    fn weigh(&mut self, world: &World, outside: Vec3) {
        let own = |world: &World, body: &rp::RigidBody| {
            Entity::try_from_bits(body.user_data as u64)
                .and_then(|e| world.get::<RigidBody3d>(e))
                .map_or(1.0, |b| rp::Real::from(b.gravity_scale))
        };
        for handle in std::mem::take(&mut self.weighed) {
            if let Some(body) = self.world.bodies.get_mut(handle) {
                let scale = own(world, body);
                body.set_gravity_scale(scale, false);
            }
        }
        let Some(zones) = (world.get_resource::<crate::GravityZones>())
            .filter(|z| !z.0.is_empty() && outside.y != 0.0)
        else {
            return;
        };
        let mut waiting = Vec::new();
        if self.unweighed > 0 {
            self.unweighed -= 1;
            waiting.extend(self.links.values().filter_map(|l| l.body));
        }
        for handle in self.handles.iter().chain(&waiting) {
            let Some(body) = self.world.bodies.get_mut(*handle) else {
                continue;
            };
            let place = body.translation();
            let Some(gravity) = zones.at(DVec3::new(place.x, place.y, place.z)) else {
                continue;
            };
            let scale = own(world, body) * rp::Real::from(gravity / -outside.y);
            body.set_gravity_scale(scale, false);
            self.weighed.push(*handle);
        }
    }

    /// Range `handles` dans l'ordre de la mémoire, chaque corps une fois. Un corps disparu n'y
    /// est plus.
    fn line_up(&mut self) {
        self.marks.clear();
        for handle in &self.handles {
            let rank = handle.into_raw_parts().0 as usize;
            if self.marks.len() <= rank / 64 {
                self.marks.resize(rank / 64 + 1, 0);
            }
            self.marks[rank / 64] |= 1 << (rank % 64);
        }
        self.handles.clear();
        for (word, bits) in (0u32..).zip(&self.marks) {
            let mut bits = *bits;
            while bits != 0 {
                let rank = word * 64 + bits.trailing_zeros();
                bits &= bits - 1;
                if let Some((_, handle)) = self.world.bodies.get_unknown_gen(rank) {
                    self.handles.push(handle);
                }
            }
        }
    }

    /// `rapier3d` → ECS, corps éveillés avant ou après le pas. Renvoie leur nombre.
    fn write_back_all(&mut self, world: &mut World) -> usize {
        self.handles.extend(self.world.islands.active_bodies());
        self.line_up();
        let mut moved = std::mem::take(&mut self.moved);
        moved.clear();
        moved.resize(self.handles.len(), None);
        let bodies = &self.world.bodies;
        se_core::par_fill(&self.handles, &mut moved, MOVED_CHUNK, |_, h| {
            Moved::of(bodies, *h)
        });
        // Un corps qui n'est pas dans la scène (membre d'un ragdoll) n'y est pas écrit.
        for slot in &mut moved {
            if let Some(m) = slot {
                match self.seen.get_mut(m.handle) {
                    Some(seen) => {
                        *seen = Seen {
                            position: m.place.position(),
                            rotation: m.rotation,
                            velocity: m.velocity,
                            angular_velocity: m.angular_velocity,
                        }
                    }
                    None => *slot = None,
                }
            }
        }
        let written = if moved.len() < MANY_MOVED {
            write_in_order(world, &moved)
        } else {
            let mut queries = Queries3d::get(&mut self.queries, world);
            let written = write_together(world, &mut queries, &moved);
            self.queries = Some(queries);
            written
        };
        self.moved = moved;
        // Les réécritures ci-dessus ne compteront pas comme des changements au prochain tick.
        self.since = Some(world.increment_change_tick());
        written
    }

    fn contact_rules(&self) -> ContactRules {
        ContactRules {
            families: self.families.clone(),
            pairs: self.pairs.clone(),
            gravity: self.world.gravity,
        }
    }

    /// `rapier3d` prend en compte les changements (corps, colliders, contacts, requêtes) sans
    /// rien déplacer.
    pub(crate) fn apply_changes(&mut self) {
        let rules = self.contact_rules();
        // `detect_collisions` seul oublierait d'éveiller les corps neufs, figés ensuite ; un pas
        // de durée nulle les éveille, mais laisse l'arbre des requêtes en attente.
        if std::mem::take(&mut self.new_bodies) {
            self.world.integration_parameters.dt = 0.0;
            self.world.step_with_events(&rules, &self.contacts);
        }
        self.world.detect_collisions(&rules, &self.contacts);
    }

    /// Un corps qui parcourt plus que son épaisseur en un sous-pas de `h` secondes surveille
    /// tout son trajet, objets mobiles compris (phase 116). Les autres n'y pensent pas : deux
    /// corps ainsi surveillés s'ignorent, seuls les plus rapides doivent l'être.
    fn watch_fast_bodies(&mut self, h: f32) {
        self.fast.clear();
        self.fast.extend(self.world.islands.active_bodies());
        self.turns.clear();
        self.turns.resize(self.fast.len(), false);
        let (bodies, links) = (&self.world.bodies, &self.links);
        se_core::par_fill(&self.fast, &mut self.turns, MOVED_CHUNK, |_, handle| {
            let Some(body) = bodies.get(*handle).filter(|b| b.is_dynamic()) else {
                return false;
            };
            let speed = single(body.linvel().length());
            let fast = speed > FAST
                && links
                    .get(&Entity::from_bits(body.user_data as u64))
                    .is_some_and(|l| too_fast(speed, h, l.thickness));
            fast != body.is_ccd_enabled()
        });
        for (handle, turns) in self.fast.iter().zip(&self.turns) {
            if *turns && let Some(body) = self.world.bodies.get_mut(*handle) {
                body.enable_ccd(!body.is_ccd_enabled());
            }
        }
    }

    /// Choisit le nombre de sous-pas égaux d'un tick de `dt` secondes et règle les contacts en
    /// conséquence. Renvoie ce nombre.
    fn rhythm(&mut self, dt: f32, active: usize, config: &Physics3dConfig) -> usize {
        // 50 ms à 60 Hz tombe juste : l'arrondi ne doit pas ajouter un sous-pas.
        let steps = |rate: f32| ((dt * rate - 1e-3).ceil() as usize).clamp(1, 64);
        let full = steps(config.substep_rate);
        // Des éclats emmêlés ont dix fois plus de voisins que des caisses empilées : ce sont alors
        // les voisinages qui coûtent, pas les corps.
        let pairs = self.world.narrow_phase.contact_graph().raw_graph();
        let pairs = pairs.raw_edges().len();
        let busy = if pairs > TANGLED * active {
            active.max(pairs)
        } else {
            active
        };
        let kept = affordable(full, busy, config.full_detail_bodies);
        // Un ragdoll garde la cadence de ses muscles.
        let needed = self.drivers.values().map(|d| d.rate()).fold(0.0, f32::max);
        let count = kept.max(steps(needed));
        self.stats.reduced = count < full;
        self.stats.substeps = count;
        let firmness = config.contact_frequency * (count as f32 / full as f32).min(1.0);
        let iterations = config.solver_iterations.max(1);
        // Le solveur maison garde la même cadence de calcul avec moins de recherches de contacts.
        // Il calcule sur plusieurs cœurs : le navigateur, qui n'a qu'un fil, garde Rapier.
        let searches = if busy <= CLOSE_LOOK_BODIES {
            count
        } else {
            steps(DETECTION_RATE).max(steps(needed)).min(count)
        };
        let own = cfg!(not(target_arch = "wasm32"))
            && match config.solver {
                // Des éclats emmêlés peuvent être peu nombreux : Rapier les pose plus vite.
                // Pris, le solveur maison est gardé jusque bien plus bas : chaque solveur reprend les
                // charges de l'autre de travers, et un nombre d'objets qui oscille autour du seuil
                // ferait tomber les piles chargées.
                SolverKind::Auto if self.stats.own_solver => {
                    active > KEEP_OWN_BODIES
                        && (searches < count || busy <= CLOSE_LOOK_BODIES)
                        && self.scattered(LARGEST_GROUP / 2)
                }
                SolverKind::Auto => {
                    active > CLOSE_LOOK_BODIES && searches < count && self.scattered(LARGEST_GROUP)
                }
                SolverKind::Rapier => false,
                SolverKind::Simple => true,
            };
        self.stats.own_solver = own;
        let (count, iterations) = if own {
            (searches, (count * iterations).div_ceil(searches))
        } else {
            (count, iterations)
        };
        let h = dt / count as f32;
        let p = &mut self.world.integration_parameters;
        p.dt = h.into();
        #[cfg(not(target_arch = "wasm32"))]
        {
            p.grouped_solver = own;
        }
        // Des contacts trop fermes pour des sous-pas longs font trembler les piles : elles ne
        // s'endormiraient jamais et la scène resterait au-dessus de son budget.
        p.num_solver_iterations = iterations;
        p.contact_softness.natural_frequency = firmness.into();
        // Contre un support fixe, deux fois plus ferme (rapport d'origine de `rapier3d`).
        p.static_contact_softness.natural_frequency = 2.0 * rp::Real::from(firmness);
        // Rapier serre quatre fois plus les contacts des corps mous : plus vite que les sous-pas, ce
        // ressort rend plus qu'il n'a reçu, et une balle de mousse roulait des minutes.
        p.soft_bodies.contact_stiffening = 1.0;
        // Résolution directe jusqu'aux plus gros maillages permis : elle est gardée d'un pas à l'autre.
        p.soft_bodies.fem.max_dense_dofs = 4000;
        count
    }

    /// Vrai si aucun groupe d'objets qui se touchent ne tient plus d'un `part`-ième des corps
    /// éveillés.
    fn scattered(&self, part: usize) -> bool {
        let (islands, bodies) = (&self.world.islands, &self.world.bodies);
        let most = islands.num_active_bodies() / part;
        let mut sizes: HashMap<u32, usize> = HashMap::new();
        islands.active_bodies().all(|h| {
            islands.persistent_island_of(bodies, h).is_none_or(|group| {
                let size = sizes.entry(group).or_default();
                *size += 1;
                *size <= most
            })
        })
    }

    /// Tick où rien d'autre que des corps cinématiques n'est éveillé, et où ils ne s'approchent
    /// de rien : les poser à leur place donne le même résultat qu'un vrai pas, pour bien moins
    /// cher (cent voitures sur une route vide). Renvoie faux, sans avoir rien changé, s'il faut
    /// un vrai pas.
    fn coast(&mut self, count: usize) -> bool {
        if self.new_bodies || !self.drivers.is_empty() {
            return false;
        }
        let mut glides = std::mem::take(&mut self.glides);
        glides.clear();
        glides.extend(self.kinematic_moves.iter().map(|m| rp::KinematicGlide {
            body: m.body,
            before: if count == 1 {
                m.from
            } else {
                m.at((count - 1) as f32 / count as f32)
            },
            to: m.to,
        }));
        // Rien ne bouge : autant d'appels que de sous-pas, pour laisser le même monde qu'eux.
        let calls = if glides.is_empty() { count } else { 1 };
        let done = (0..calls).all(|_| self.world.glide(&glides));
        self.glides = glides;
        if done {
            self.reactions = std::mem::take(&mut self.owed);
            self.knocks.quiet();
        }
        done
    }

    /// Avance d'un tick de `dt` secondes en `count` sous-pas égaux.
    fn substeps(&mut self, dt: f32, count: usize) {
        let h = dt / count as f32;
        self.reactions = std::mem::take(&mut self.owed);
        self.knocks.begin();
        let rules = self.contact_rules();
        let mut drivers = std::mem::take(&mut self.drivers);
        self.joints.begin();
        self.watch_fast_bodies(h);
        for i in 1..=count {
            let t = i as f32 / count as f32;
            for m in &self.kinematic_moves {
                if let Some(rb) = self.world.bodies.get_mut(m.body) {
                    let next = if i == count { m.to } else { m.at(t) };
                    rb.set_next_kinematic_position(next);
                }
            }
            if drivers.len() > 1 {
                let mut all: Vec<_> = drivers.values_mut().collect();
                let world = &self.world;
                se_core::par_for_each_mut(&mut all, LOOKS_PER_JOB, |_, d| d.look(world, h));
            }
            let mut stale = false;
            for driver in drivers.values_mut() {
                if stale {
                    driver.forget_look();
                }
                driver.before_substep(&mut self.world, h);
                stale |= driver.moved_scenery();
            }
            self.joints.drive(&mut self.world, count + 1 - i);
            if self.listened {
                self.knocks.watch(&self.world);
            }
            self.world.step_with_events(&rules, &self.contacts);
            self.joints.measure(&mut self.world);
            if self.listened {
                self.knocks.record(&self.world, h, i == count);
            }
            self.new_bodies = false;
            self.collect_reactions();
        }
        self.drivers = drivers;
    }

    /// Ajoute les impulsions de contact des corps dynamiques sur les véhicules cinématiques :
    /// `rapier3d` leur donne une masse infinie, le véhicule perd ici l'élan qu'il a cédé.
    fn collect_reactions(&mut self) {
        for (entity, handle) in &self.pushers {
            let mut felt = Reaction::default();
            for pair in self.world.contact_pairs_with(*handle) {
                let (other, sign) = if pair.collider1 == *handle {
                    (pair.collider2, -1.0)
                } else {
                    (pair.collider1, 1.0)
                };
                let dynamic = self
                    .world
                    .colliders
                    .get(other)
                    .and_then(rp::Collider::parent)
                    .and_then(|b| self.world.bodies.get(b))
                    .is_some_and(rp::RigidBody::is_dynamic);
                let impulse = pair.total_impulse();
                if !dynamic || impulse == rp::Vector::ZERO {
                    continue;
                }
                felt.pushed += from_v(impulse) * sign;
                let Some(first) = self.world.colliders.get(pair.collider1) else {
                    continue;
                };
                for manifold in pair.solver_manifolds() {
                    for p in &manifold.points {
                        let place = manifold
                            .subshape_pos1()
                            .map_or(*first.position(), |sub| *first.position() * sub);
                        let at = place.transform_point(p.local_p1);
                        felt.touch(from_exact(at), p.data.impulse);
                    }
                }
            }
            if felt.pushed != Vec3::ZERO {
                let all = self.reactions.entry(*entity).or_default();
                all.pushed += felt.pushed;
                all.points.0 += felt.points.0;
                all.points.1 += felt.points.1;
            }
        }
    }

    /// Entités physiques modifiées depuis `since` (toutes si `None`), triées par
    /// `EntityId` : même ordre de création des corps que la relecture complète.
    fn collect_entries(
        &mut self,
        world: &mut World,
        since: Option<se_ecs::change_detection::Tick>,
    ) {
        let mut entries = std::mem::take(&mut self.entries);
        entries.clear();
        let push = |entries: &mut Vec<(SortKey, Entry)>,
                    (entity, transform, body, collider, id): (
            Entity,
            &Transform3d,
            Option<&RigidBody3d>,
            Option<&Collider3d>,
            Option<&EntityId>,
        )| {
            entries.push((
                sort_key(entity, id),
                Entry {
                    entity,
                    id: id.map(|id| id.0),
                    transform: *transform,
                    body: body.copied(),
                    collider: collider.cloned(),
                },
            ));
        };
        let mut queries = Queries3d::get(&mut self.queries, world);
        match since {
            Some(tick) => world.last_change_tick_scope(tick, |world| {
                for item in queries.changed.iter(world) {
                    push(&mut entries, item);
                }
            }),
            None => {
                for item in queries.full.iter(world) {
                    push(&mut entries, item);
                }
            }
        }
        self.queries = Some(queries);
        entries.sort_unstable_by_key(|(key, e)| (*key, e.entity.to_bits()));
        self.entries = entries;
    }

    fn unknown_entries(&self) -> usize {
        self.entries
            .iter()
            .filter(|(_, e)| !self.known.contains(&e.entity))
            .count()
    }

    /// Synchronisation incrémentale : les entités de `self.gone` (composant retiré ou
    /// entité détruite) encore physiques sont relues, les autres perdent leur corps.
    fn handle_removals(&mut self, world: &mut World) {
        if self.gone.is_empty() {
            return;
        }
        self.gone.sort_unstable();
        self.gone.dedup();
        let mut gone = std::mem::take(&mut self.gone);
        let mut queries = Queries3d::get(&mut self.queries, world);
        let query = &mut queries.full;
        let mut added = false;
        gone.retain(|&entity| {
            let Ok((entity, transform, body, collider, id)) = query.get(world, entity) else {
                return true;
            };
            if !self.entries.iter().any(|(_, e)| e.entity == entity) {
                self.entries.push((
                    sort_key(entity, id),
                    Entry {
                        entity,
                        id: id.map(|id| id.0),
                        transform: *transform,
                        body: body.copied(),
                        collider: collider.cloned(),
                    },
                ));
                added = true;
            }
            false
        });
        self.queries = Some(queries);
        if added {
            self.entries
                .sort_unstable_by_key(|(key, e)| (*key, e.entity.to_bits()));
        }
        for &entity in &gone {
            self.unlink(entity);
            self.known.remove(&entity);
            if self.skipped.remove(&entity).is_some() {
                self.warnings_dirty = true;
            }
        }
        gone.clear();
        self.gone = gone;
    }

    /// Retire, dans l'ordre des entités, les corps dont l'entité a disparu ou a perdu ses
    /// composants physiques.
    fn remove_gone(&mut self, world: &mut World) {
        let present: HashSet<Entity> = world
            .query_filtered::<BodyQuery, BodyFilter>()
            .iter(world)
            .map(|(e, ..)| e)
            .collect();
        self.gone.clear();
        self.gone
            .extend(self.known.iter().filter(|e| !present.contains(e)).copied());
        self.gone.sort_unstable();
        let gone = std::mem::take(&mut self.gone);
        for &entity in &gone {
            self.unlink(entity);
            self.known.remove(&entity);
            if self.skipped.remove(&entity).is_some() {
                self.warnings_dirty = true;
            }
        }
        self.gone = gone;
    }

    /// Dépose les débuts et fins de contact du pas dans [`se_command::Signals`], si quelqu'un
    /// les lit (hôte de scripts).
    fn report_contacts(&mut self, world: &mut World) {
        let (colliders, links, removed) =
            (&self.world.colliders, &self.links, &self.removed_colliders);
        let signals = self.contacts.drain(|handle| match colliders.get(handle) {
            Some(c) => links
                .get(&Entity::from_bits(c.user_data as u64))
                .and_then(|l| Some((l.id?, l.collider_settings.sensor))),
            None => removed
                .iter()
                .find(|(h, _)| *h == handle)
                .and_then(|(_, seen)| *seen),
        });
        self.removed_colliders.clear();
        if let Some(mut queue) = world.get_resource_mut::<se_command::Signals>() {
            for signal in signals {
                queue.push(signal);
            }
        }
    }

    fn unlink(&mut self, entity: Entity) {
        let Some(link) = self.links.remove(&entity) else {
            return;
        };
        self.pushers.remove(&entity);
        self.families.forget(entity);
        if link.is_scenery() {
            self.scenery_revision += 1;
        }
        self.pairs.forget(entity);
        self.removed_colliders.push((
            link.collider,
            link.id.map(|id| (id, link.collider_settings.sensor)),
        ));
        match link.body {
            Some(body) => {
                self.seen.forget(body);
                self.world.remove_body(body);
            }
            None => {
                self.world.remove_collider(link.collider);
            }
        }
    }

    fn sync_entry(&mut self, entry: &Entry, config: &Physics3dConfig) -> Result<(), String> {
        let Some(collider) = &entry.collider else {
            return Err(
                "RigidBody3d sans Collider3d (ajouter un composant « Collider3d »)".to_owned(),
            );
        };
        // Forme déjà acceptée : rien à revoir.
        let known = |l: &Link| l.collider_settings == *collider;
        if !self.links.get(&entry.entity).is_some_and(known) {
            collider
                .validate()
                .map_err(|e| format!("Collider3d invalide : {e} ; formes : {SHAPES_3D}"))?;
        }
        if collider.shape.is_surface()
            && !collider.sensor
            && entry.body.is_some_and(|b| b.kind == BodyKind::Dynamic)
        {
            return Err(
                "un corps « dynamic » ne peut pas avoir la forme « mesh » (une surface n'a pas \
                 de masse) : prendre « convex » ou « compound » (outil collider_fit), ou un corps \
                 « fixed » ou « kinematic »"
                    .to_owned(),
            );
        }
        let t = &entry.transform;
        if !(t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()) {
            return Err("Transform3d contient une valeur non finie (NaN ou infini)".to_owned());
        }
        crate::shape3d::within_world(&t.translation.to_array())?;
        let scale = t.scale.abs();
        if scale.min_element() <= 0.0 {
            return Err(format!("échelle du Transform3d nulle ({})", t.scale));
        }
        let rebuild = match self.links.get(&entry.entity) {
            None => true,
            Some(link) => {
                link.collider_settings != *collider
                    || link.scale != scale
                    || match (link.body_settings, entry.body) {
                        (Some(old), Some(new)) => !old.same_settings(&new),
                        (None, None) => false,
                        _ => true,
                    }
            }
        };
        if rebuild {
            let shape = collider
                .shape
                .build(scale)
                .map_err(|e| format!("Collider3d invalide : {e}"))?;
            let matter = self.pairs.clone();
            self.unlink(entry.entity);
            self.pairs = matter;
            self.create(entry, collider, shape, scale, config);
            return Ok(());
        }
        let Some(link) = self.links.get_mut(&entry.entity) else {
            return Ok(());
        };
        link.id = entry.id;
        let seen = match link.body {
            Some(body) => self.seen.get_mut(body).unwrap_or(&mut link.placed),
            None => &mut link.placed,
        };
        let before = std::mem::replace(seen, Seen::read(t, entry.body.as_ref()));
        let moved = before.position != t.position() || before.rotation != t.rotation;
        match (link.body, entry.body) {
            (Some(handle), Some(body)) => {
                if body.kind == BodyKind::Kinematic {
                    // Lu sans `get_mut`, qui compterait comme un changement à prendre en compte.
                    let Some(rb) = self.world.bodies.get(handle).filter(|_| moved) else {
                        return Ok(());
                    };
                    let (from, to) = (*rb.position(), pose(t));
                    let jump = single((from.translation - to.translation).length());
                    if jump <= TELEPORT_SPEED * self.tick_dt {
                        self.kinematic_moves.push(KinematicMove {
                            body: handle,
                            from,
                            to,
                        });
                    } else if let Some(rb) = self.world.bodies.get_mut(handle) {
                        rb.set_position(to, true);
                    }
                    return Ok(());
                }
                let Some(rb) = self.world.bodies.get_mut(handle) else {
                    return Ok(());
                };
                if moved {
                    rb.set_position(pose(t), true);
                }
                if body.kind == BodyKind::Dynamic {
                    if before.velocity != body.velocity {
                        rb.set_linvel(v(body.velocity), true);
                    }
                    if before.angular_velocity != body.angular_velocity {
                        rb.set_angvel(v(body.angular_velocity), true);
                    }
                }
            }
            _ => {
                if moved && let Some(c) = self.world.colliders.get_mut(link.collider) {
                    c.set_position(collider_pose(t, collider.offset));
                }
            }
        }
        if moved && link.is_scenery() {
            self.scenery_revision += 1;
        }
        Ok(())
    }

    fn create(
        &mut self,
        entry: &Entry,
        collider: &Collider3d,
        shape: rp::SharedShape,
        scale: Vec3,
        config: &Physics3dConfig,
    ) {
        let thickness = single(shape.ccd_thickness());
        let has_matter = self.pairs.contains(entry.entity);
        let t = &entry.transform;
        let mut hooks = rp::ActiveHooks::empty();
        // Seuls les objets qui rebondissent, ou d'une vraie matière, paient ces corrections.
        let special =
            collider.restitution > 0.0 || has_matter || collider.sliding_friction.is_some();
        hooks.set(rp::ActiveHooks::MODIFY_SOLVER_CONTACTS, special);
        hooks.set(
            rp::ActiveHooks::FILTER_CONTACT_PAIRS,
            self.families.contains(entry.entity),
        );
        let hollow = (collider.hollow > 0.0).then(|| collider.hollow_mass(&shape));
        let mut shape = rp::ColliderBuilder::new(shape)
            .friction(collider.friction.into())
            .restitution(collider.restitution.into())
            .density(collider.density.into())
            .sensor(collider.sensor)
            .collision_groups(collider.collides_with.groups(collider.layer))
            .user_data(u128::from(entry.entity.to_bits()))
            .active_events(rp::ActiveEvents::COLLISION_EVENTS)
            // Une zone voit aussi les personnages et les plateformes, déplacés à la main.
            .active_collision_types(if collider.sensor {
                rp::ActiveCollisionTypes::all()
            } else {
                rp::ActiveCollisionTypes::default()
            })
            .active_hooks(hooks);
        if let Some(mass) = hollow {
            shape = shape.mass_properties(mass);
        }
        let (body_handle, collider_handle) = match entry.body {
            Some(body) => {
                let builder = match body.kind {
                    BodyKind::Dynamic => rp::RigidBodyBuilder::dynamic(),
                    BodyKind::Fixed => rp::RigidBodyBuilder::fixed(),
                    BodyKind::Kinematic => rp::RigidBodyBuilder::kinematic_position_based(),
                };
                let mut builder = builder
                    .pose(pose(t))
                    .linvel(v(body.velocity))
                    .angvel(v(body.angular_velocity))
                    .gravity_scale(body.gravity_scale.into())
                    // Voit un choc un sous-pas à l'avance, avant tout enfoncement.
                    .soft_ccd_prediction(if special {
                        BOUNCE_LOOKAHEAD.into()
                    } else {
                        0.0
                    })
                    .linear_damping(body.linear_damping.into())
                    .angular_damping(body.angular_damping.into())
                    // Un tir touche dès son premier tick.
                    .ccd_enabled(too_fast(
                        body.velocity.length(),
                        config.substep_rate.recip(),
                        thickness,
                    ))
                    .user_data(u128::from(entry.entity.to_bits()));
                if body.lock_rotation {
                    builder = builder.lock_rotations();
                }
                let shape = shape.translation(v(collider.offset * t.scale));
                let (b, c) = self.world.insert(builder, shape);
                self.new_bodies = true;
                self.unweighed = 3;
                if body.kind == BodyKind::Dynamic
                    && let Some(rb) = self.world.bodies.get_mut(b)
                {
                    config.apply_activation(rb);
                }
                (Some(b), c)
            }
            None => (
                None,
                self.world
                    .insert_collider(shape.position(collider_pose(t, collider.offset)), None),
            ),
        };
        if collider.layer == CollisionLayer::Vehicle
            && entry.body.is_some_and(|b| b.kind == BodyKind::Kinematic)
        {
            self.pushers.insert(entry.entity, collider_handle);
        }
        let placed = Seen::read(t, entry.body.as_ref());
        let link = Link {
            id: entry.id,
            body: body_handle,
            collider: collider_handle,
            body_settings: entry.body,
            collider_settings: collider.clone(),
            scale,
            thickness,
            placed,
        };
        if let Some(body) = body_handle {
            self.seen.set(body, placed);
        }
        if link.is_scenery() {
            self.scenery_revision += 1;
        }
        self.links.insert(entry.entity, link);
    }
}

/// Masse (kg) d'un corps cinématique quand il en heurte un autre : `rapier3d` lui donne une
/// masse infinie. Posé par le système qui le pilote (véhicules) ; ce n'est pas un composant de
/// scène.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct KinematicMass(pub f32);

/// Masse (kg) d'un joueur debout sur ses pieds, zéro en l'air : ce qu'un pont sent sous lui. Posé
/// par le système qui fait marcher les joueurs ; ce n'est pas un composant de scène.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Footing(pub f32);

/// Force extérieure sur un corps dynamique (liquide, vent…), valable pour le prochain pas et
/// ajoutée au poids. À réécrire à chaque tick : ce n'est pas un composant de scène. Plusieurs
/// systèmes poussent le même corps : chacun ajoute sa part avec [`Self::add`].
///
/// Un corps endormi le reste tant que la force ne change pas, puis se réveille. Les seuils de
/// sommeil de la physique sont larges (0,4 m/s) : `settling` garde éveillé un corps qui
/// dérive ou s'enfonce lentement.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default)]
pub struct ExternalForce3d {
    /// Force au centre de masse (N), remise à zéro une fois appliquée.
    pub force: Vec3,
    /// Couple (N·m).
    pub torque: Vec3,
    /// Le corps n'a pas fini de bouger : il ne doit pas s'endormir. Remis à faux à chaque pas.
    pub settling: bool,
    /// Dernière force appliquée au corps éveillé.
    applied: Vec3,
    /// La force est trop faible pour vaincre le frottement : un corps endormi l'ignore.
    held: bool,
}

impl ExternalForce3d {
    /// Remplace la force et le couple du prochain pas.
    pub fn set(&mut self, force: Vec3, torque: Vec3) {
        self.force = force;
        self.torque = torque;
        self.held = false;
    }

    /// Ajoute une force et un couple à ceux du prochain pas.
    pub fn add(&mut self, force: Vec3, torque: Vec3) {
        self.force += force;
        self.torque += torque;
        self.held = false;
    }

    /// Le corps reçoit une poussée que son frottement retient : s'il dort, il continue. Sans
    /// effet si une autre force agit déjà sur lui.
    pub fn hold(&mut self) {
        self.held = self.force == Vec3::ZERO && self.torque == Vec3::ZERO;
    }

    /// Force appliquée au dernier pas (N).
    #[must_use]
    pub fn applied(&self) -> Vec3 {
        self.applied
    }
}

impl Physics3d {
    fn push_external_forces(&mut self, world: &mut World) {
        /// Écart relatif de force qui réveille un corps.
        const WAKE: f32 = 0.01;
        self.pushed.clear();
        let query = self.forces.get_or_insert_with(|| world.query());
        for (entity, mut external) in query.iter_mut(world) {
            // Consommée ici : les systèmes repartent de zéro au tick suivant.
            let (force, torque) = (
                std::mem::take(&mut external.force),
                std::mem::take(&mut external.torque),
            );
            let held = std::mem::take(&mut external.held);
            let settling = std::mem::take(&mut external.settling);
            let Some(handle) = self.links.get(&entity).and_then(|l| l.body) else {
                continue;
            };
            let Some(rb) = self.world.bodies.get_mut(handle) else {
                continue;
            };
            if held && rb.is_sleeping() {
                external.applied = Vec3::ZERO;
                continue;
            }
            if !rb.is_dynamic() || !force.is_finite() || !torque.is_finite() {
                continue;
            }
            let change = (force - external.applied).length();
            if rb.is_sleeping() && change <= WAKE * force.length() {
                continue;
            }
            external.applied = force;
            let wake = settling || rb.is_sleeping();
            rb.add_force(v(force), wake);
            rb.add_torque(v(torque), wake);
            self.pushed.push(handle);
        }
    }

    fn clear_external_forces(&mut self) {
        for handle in &self.pushed {
            if let Some(rb) = self.world.bodies.get_mut(*handle) {
                rb.reset_forces(false);
                rb.reset_torques(false);
            }
        }
    }
}

/// Monde physique vide, gardé pour remplacer le vrai pendant [`physics3d_step`].
#[derive(Resource, Default)]
struct Stand(Option<Box<Physics3d>>);

/// Système exclusif : un pas de physique 3D par tick.
pub fn physics3d_step(world: &mut World) {
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(1.0 / se_core::DEFAULT_TICK_RATE as f32, |s| s.0);
    let mut config = *world.get_resource_or_insert_with(Physics3dConfig::default);
    world.get_resource_or_insert_with(Physics3d::default);
    crate::controller::step_3d(world, dt);
    // Sorti du monde le temps du pas, un monde vide à sa place. `resource_scope` retirerait la
    // ressource puis la remettrait : bien plus long, à chaque tick, que d'en échanger le contenu.
    let mut stand = world.get_resource_or_insert_with(Stand::default);
    let mut physics = stand.0.take().unwrap_or_default();
    std::mem::swap(
        &mut *physics,
        &mut *world.get_resource_or_insert_with(Physics3d::default),
    );
    if let Some(budget) = physics.scene_budget(world) {
        config.full_detail_bodies = budget.full_detail_bodies as usize;
        config.solver = budget.solver.unwrap_or(config.solver);
    }
    physics.step(world, dt, config);
    std::mem::swap(
        &mut *physics,
        &mut *world.get_resource_or_insert_with(Physics3d::default),
    );
    world.get_resource_or_insert_with(Stand::default).0 = Some(physics);
}

/// Enregistre « RigidBody3d » et « Collider3d ». Sans effet s'ils le sont déjà : plusieurs
/// systèmes (véhicules, animation) partagent le même monde physique.
///
/// # Errors
/// [`EcsError::DuplicateName`] si un autre composant porte l'un de ces noms.
pub fn register_physics3d_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("RigidBody3d") && registry.contains("Collider3d") {
        return Ok(());
    }
    registry.register::<RigidBody3d>("RigidBody3d")?;
    registry.register::<Collider3d>("Collider3d")?;
    registry.register::<Joints3d>("Joints3d")?;
    registry.register::<JointLine>("JointLine")?;
    registry.register::<PhysicsBudget>("PhysicsBudget")?;
    registry.register::<crate::ImposedDrag>("ImposedDrag")?;
    crate::joints::link_entities(registry, "Joints3d");
    crate::world::register_controller(registry)
}

/// Installe la physique 3D : composants + système à pas fixe (après les scripts). Peut être
/// rappelée : les composants déjà connus sont gardés.
///
/// # Errors
/// Voir [`register_physics3d_components`].
pub fn install_physics3d(engine: &mut Engine, config: Physics3dConfig) -> Result<(), EcsError> {
    register_physics3d_components(&mut engine.registry)?;
    add_physics3d_systems(engine, config);
    Ok(())
}

/// Ajoute les ressources et le système [`physics3d_step`] (après les scripts). Déjà
/// installés : seuls les réglages changent (il n'y a qu'un monde physique par moteur).
pub fn add_physics3d_systems(engine: &mut Engine, config: Physics3dConfig) {
    engine.world.insert_resource(config);
    if engine.world.contains_resource::<Physics3d>() {
        return;
    }
    engine.world.insert_resource(Physics3d::default());
    // Partie rejouable (phase 111) : le monde rapier est refait depuis l'ECS au départ.
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("physics3d", |world, _| {
            let old = world.remove_resource::<Physics3d>();
            world.insert_resource(old.map(Physics3d::restarted).unwrap_or_default());
        });
    engine.add_fixed_systems(physics3d_step);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RayQuery3d;

    fn engine() -> Engine {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        engine
    }

    fn ground(engine: &mut Engine) {
        engine.world.spawn((
            EntityId(1),
            Transform3d::from_xyz(0.0, -0.5, 0.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(50.0, 0.5, 50.0),
            }),
        ));
    }

    #[test]
    fn ball_falls_and_rests_on_ground() {
        let mut engine = engine();
        ground(&mut engine);
        let ball = engine
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, 5.0, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
            ))
            .id();
        engine.run_ticks(100);
        let y = engine.world.get::<Transform3d>(ball).unwrap().translation.y;
        assert!((y - 0.5).abs() < 0.05, "y = {y}");
    }

    #[test]
    fn an_attached_body_follows_its_parent_then_falls_once_detached() {
        for incremental_sync in [true, false] {
            let mut engine = engine();
            engine.world.insert_resource(Physics3dConfig {
                incremental_sync,
                ..Physics3dConfig::default()
            });
            ground(&mut engine);
            let crane = engine
                .world
                .spawn(Transform3d::from_xyz(0.0, 8.0, 0.0))
                .id();
            let load = engine
                .world
                .spawn((
                    EntityId(2),
                    Transform3d::from_xyz(0.0, 5.0, 0.0),
                    RigidBody3d::new(BodyKind::Dynamic),
                    Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
                ))
                .id();
            engine.run_ticks(2);
            se_ecs::attach(&mut engine.world, load, crane, None).unwrap();
            let held = engine.world.get::<Transform3d>(load).unwrap().translation.y;
            engine.run_ticks(20);
            let y = engine.world.get::<Transform3d>(load).unwrap().translation.y;
            assert!((y - held).abs() < 1e-3, "la charge tombe : {held} → {y}");
            engine
                .world
                .get_mut::<Transform3d>(crane)
                .unwrap()
                .translation
                .x = 3.0;
            engine.run_ticks(2);
            let x = engine.world.get::<Transform3d>(load).unwrap().translation.x;
            assert!((x - 3.0).abs() < 1e-3, "x = {x}");
            se_ecs::detach(&mut engine.world, load);
            engine.run_ticks(100);
            let y = engine.world.get::<Transform3d>(load).unwrap().translation.y;
            assert!((y - 0.5).abs() < 0.05, "y = {y}");
        }
    }

    #[test]
    fn same_inputs_give_same_state() {
        let run = || {
            let mut engine = engine();
            ground(&mut engine);
            for i in 0..30u64 {
                engine.world.spawn((
                    EntityId(10 + i),
                    Transform3d {
                        translation: Vec3::new(
                            (i % 5) as f32 * 0.3,
                            2.0 + i as f32 * 0.6,
                            (i / 5) as f32 * 0.3,
                        ),
                        rotation: Vec3::new(i as f32 * 7.0, i as f32 * 13.0, 0.0),
                        scale: Vec3::ONE,
                        ..Transform3d::IDENTITY
                    },
                    RigidBody3d::new(BodyKind::Dynamic),
                    Collider3d::new(ColliderShape3d::Box {
                        half_extents: Vec3::splat(0.25),
                    }),
                ));
            }
            engine.run_ticks(120);
            let mut q = engine.world.query::<(&EntityId, &Transform3d)>();
            let mut out: Vec<(u64, [u32; 6])> = q
                .iter(&engine.world)
                .map(|(id, t)| {
                    let a = t.translation.to_array();
                    let b = t.rotation.to_array();
                    (id.0, [a[0], a[1], a[2], b[0], b[1], b[2]].map(f32::to_bits))
                })
                .collect();
            out.sort_unstable();
            out
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn kinematic_capsule_follows_transform_and_bad_collider_is_reported() {
        let mut engine = engine();
        let bot = engine
            .world
            .spawn((
                EntityId(1),
                Transform3d::from_xyz(0.0, 0.9, 0.0),
                RigidBody3d::new(BodyKind::Kinematic),
                Collider3d::new(ColliderShape3d::Capsule {
                    half_height: 0.5,
                    radius: 0.3,
                }),
            ))
            .id();
        engine.world.spawn((
            EntityId(2),
            Transform3d::IDENTITY,
            Collider3d::new(ColliderShape3d::Sphere { radius: -1.0 }),
        ));
        engine.run_ticks(1);
        engine
            .world
            .get_mut::<Transform3d>(bot)
            .unwrap()
            .translation
            .x = 3.0;
        engine.run_ticks(1);
        let physics = engine.world.resource::<Physics3d>();
        assert_eq!(physics.body_count(), 1);
        let warning = physics.warnings()[0].to_string();
        assert!(
            warning.contains("radius = -1") && warning.contains("capsule"),
            "{warning}"
        );
        let rb = physics.rapier().bodies.iter().next().unwrap().1;
        assert!((rb.translation().x - 3.0).abs() < 1e-5);
    }

    /// Scénario chargé : chute, poussées, disparitions, ajouts, changements de forme.
    fn scripted_run(config: Physics3dConfig) -> (Vec<(u64, [u32; 9])>, Vec<Physics3dStats>) {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, config).unwrap();
        ground(&mut engine);
        let mut boxes = Vec::new();
        for i in 0..60u64 {
            let e = engine
                .world
                .spawn((
                    EntityId(10 + i),
                    Transform3d {
                        translation: Vec3::new(
                            (i % 6) as f32 * 1.1,
                            1.0 + (i / 6) as f32 * 1.2,
                            (i % 4) as f32 * 0.4,
                        ),
                        rotation: Vec3::new(0.0, i as f32 * 11.0, 0.0),
                        scale: Vec3::ONE,
                        ..Transform3d::IDENTITY
                    },
                    RigidBody3d::new(BodyKind::Dynamic),
                    Collider3d::new(ColliderShape3d::Box {
                        half_extents: Vec3::splat(0.5),
                    }),
                ))
                .id();
            boxes.push(e);
        }
        let mut stats = Vec::new();
        // Assez long pour que la boule tombée de la pile s'arrête et s'endorme, quel que soit
        // le tick où elle la quitte : il change avec l'arrondi des sinus de chaque système.
        for tick in 0..600u64 {
            match tick {
                60 => {
                    engine
                        .world
                        .get_mut::<RigidBody3d>(boxes[3])
                        .unwrap()
                        .velocity = Vec3::new(4.0, 2.0, 0.0);
                }
                80 => {
                    engine.world.despawn(boxes[7]);
                    engine.world.entity_mut(boxes[8]).remove::<Collider3d>();
                }
                100 => {
                    engine.world.spawn((
                        EntityId(500),
                        Transform3d::from_xyz(2.0, 6.0, 0.5),
                        // Sans frein, une boule qui quitte la pile roulerait sans fin.
                        RigidBody3d {
                            linear_damping: 0.5,
                            angular_damping: 0.5,
                            ..RigidBody3d::new(BodyKind::Dynamic)
                        },
                        Collider3d::new(ColliderShape3d::Sphere { radius: 0.4 }),
                    ));
                    engine.world.get_mut::<Collider3d>(boxes[9]).unwrap().shape =
                        ColliderShape3d::Sphere { radius: 0.5 };
                }
                130 => {
                    engine
                        .world
                        .get_mut::<Transform3d>(boxes[12])
                        .unwrap()
                        .translation
                        .y = 8.0;
                }
                _ => {}
            }
            engine.tick();
            stats.push(engine.world.resource::<Physics3d>().stats());
        }
        let mut q = engine
            .world
            .query::<(&EntityId, &Transform3d, Option<&RigidBody3d>)>();
        let mut out: Vec<(u64, [u32; 9])> = q
            .iter(&engine.world)
            .map(|(id, t, b)| {
                let a = t.translation.to_array();
                let r = t.rotation.to_array();
                let vel = b.map_or([0.0; 3], |b| b.velocity.to_array());
                (
                    id.0,
                    [a[0], a[1], a[2], r[0], r[1], r[2], vel[0], vel[1], vel[2]].map(f32::to_bits),
                )
            })
            .collect();
        out.sort_unstable();
        (out, stats)
    }

    #[test]
    fn incremental_sync_matches_full_sync_bit_for_bit() {
        let (full, _) = scripted_run(Physics3dConfig {
            incremental_sync: false,
            ..Physics3dConfig::default()
        });
        let (incremental, stats) = scripted_run(Physics3dConfig::default());
        assert_eq!(full, incremental);
        // Une fois la pile endormie, plus rien n'est relu ni réécrit.
        let last = stats.last().unwrap();
        assert_eq!(last.active_bodies, 0, "{last:?}");
        assert_eq!((last.synced, last.written_back), (0, 0), "{last:?}");
        assert_eq!((stats[80].removed, stats[200].removed), (1, 0));
    }

    #[test]
    fn sleep_can_be_disabled_and_tuned() {
        let (_, stats) = scripted_run(Physics3dConfig {
            sleep: false,
            ..Physics3dConfig::default()
        });
        assert!(stats.last().unwrap().active_bodies > 50);
        // Réglage du délai : une caisse posée au sol (aucune pile chaotique, donc le même
        // résultat sur toutes les plateformes) s'endort au bout de 0,1 s, de 0,5 s par
        // défaut, de 5 s si on l'allonge, et jamais sans sommeil.
        let resting = |config: Physics3dConfig, ticks: u64| {
            let mut engine = Engine::new(20.0).unwrap();
            install_physics3d(&mut engine, config).unwrap();
            ground(&mut engine);
            engine.world.spawn((
                EntityId(2),
                Transform3d::from_xyz(0.0, 0.5, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.5),
                }),
            ));
            engine.run_ticks(ticks);
            engine.world.resource::<Physics3d>().stats().active_bodies
        };
        let quick = Physics3dConfig {
            time_until_sleep: 0.1,
            ..Physics3dConfig::default()
        };
        let slow = Physics3dConfig {
            time_until_sleep: 5.0,
            ..Physics3dConfig::default()
        };
        assert_eq!(resting(quick, 6), 0);
        assert_eq!(resting(Physics3dConfig::default(), 6), 1);
        assert_eq!(resting(Physics3dConfig::default(), 60), 0);
        assert_eq!(resting(slow, 60), 1);
        let awake = Physics3dConfig {
            sleep: false,
            ..Physics3dConfig::default()
        };
        assert_eq!(resting(awake, 120), 1);
    }

    #[test]
    fn grouped_rays_hit_in_order() {
        let mut engine = engine();
        ground(&mut engine);
        let ball = engine
            .world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(3.0, 1.0, 0.0),
                RigidBody3d::new(BodyKind::Fixed),
                Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
            ))
            .id();
        engine.run_ticks(1);
        let rays: Vec<RayQuery3d> = (0..200)
            .map(|i| RayQuery3d {
                origin: Vec3::new(if i % 2 == 0 { 3.0 } else { -3.0 }, 10.0, 0.0),
                dir: Vec3::NEG_Y,
                max_distance: if i == 199 { 1.0 } else { 100.0 },
            })
            .collect();
        let physics = engine.world.resource::<Physics3d>();
        let hits = physics.cast_rays(&rays);
        let first = hits[0].unwrap();
        assert_eq!(first.entity, ball);
        assert!((first.distance - 8.5).abs() < 1e-3 && (first.normal.y - 1.0).abs() < 1e-3);
        let second = hits[1].unwrap();
        assert!((second.point.y).abs() < 1e-3, "{second:?}");
        assert!(hits[199].is_none());
    }

    /// Les retraits ne restent lisibles qu'un tick : une physique restée arrêtée relit tout.
    #[test]
    fn a_body_removed_while_physics_is_off_does_not_stay_behind() {
        let mut engine = Engine::new(20.0).unwrap();
        install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        let body = |x: f32| {
            (
                Transform3d::from_xyz(x, 5.0, 0.0),
                RigidBody3d::new(BodyKind::Dynamic),
                Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
            )
        };
        let gone = engine.world.spawn(body(0.0)).id();
        let kept = engine.world.spawn(body(3.0)).id();
        engine.run_ticks(3);
        engine.enable_system("physics3d_step", false).unwrap();
        engine.run_ticks(1);
        engine.world.despawn(gone);
        engine.run_ticks(5);
        // Un corps parti, un corps arrivé : leur nombre ne dit rien.
        let new = engine.world.spawn(body(6.0)).id();
        engine.enable_system("physics3d_step", true).unwrap();
        engine.run_ticks(1);
        let physics = engine.world.resource::<Physics3d>();
        assert_eq!(physics.body_count(), 2);
        assert!(physics.mass_of(gone).is_none());
        assert!(physics.mass_of(kept).is_some() && physics.mass_of(new).is_some());
    }

    #[test]
    fn euler_round_trip() {
        let t = Transform3d {
            rotation: Vec3::new(20.0, 45.0, -10.0),
            ..Transform3d::IDENTITY
        };
        let back = degrees(t.quat());
        assert!((back - t.rotation).length() < 1e-3, "{back}");
    }
}

//! Articulations (phase 116) : charnières, glissières, rotules, ressorts et cordes, en 2D
//! ([`Joints2d`]) et en 3D ([`Joints3d`]).
//!
//! Une articulation est une donnée de l'ECS, portée par l'un des deux corps qu'elle relie. Le
//! moteur la recopie dans `rapier` et complète, au premier tick, ce qui n'a pas été donné : la
//! position au repos est celle où les deux objets se trouvent. Tout reste lisible dans le
//! composant, y compris la longueur d'un câble que son treuil enroule.
//!
//! Longueurs en mètres, angles en degrés, forces en newtons, couples en newtons-mètres.

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_ecs::component::Component;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::physics3d::single;

/// Vitesse de correction (1/s) d'un moteur qui vise une position.
const APPROACH: f32 = 10.0;

/// Raideur (1/s) d'un moteur : il atteint sa vitesse en quelques millisecondes, si sa force
/// le permet.
const MOTOR_GAIN: f32 = 10_000.0;

/// Fréquence (Hz) d'un ressort dont la raideur n'est pas donnée.
const SPRING_HZ: f32 = 2.0;

/// Amortissement d'un ressort sans réglage, en part de l'amortissement critique.
const SPRING_DAMPING: f32 = 0.1;

/// Vitesse (m/s, rad/s) sous laquelle un corps articulé est immobile. Un objet posé peut
/// s'endormir plus tôt ; un pendule ou un ressort ralentit à chaque bout de sa course et
/// resterait figé en l'air.
const STILL: f32 = 0.01;

/// Passages en plus du solveur sur les corps articulés, à chaque pas interne : l'effort
/// remonte d'un maillon par passage. Sans eux, un pont de 39 planches s'étire de 7 mm par
/// corde et rebondit sans fin ; avec eux, 0,6 mm.
const EXTRA_SWEEPS: usize = 7;

/// Fermeté (Hz) d'un câble de treuil : il cède de quelques millimètres sous la charge. Tout à
/// fait raide, chaque centimètre enroulé serait rattrapé d'un coup sec et la charge sauterait.
const WINCH_HZ: f32 = 30.0;

/// Genre d'articulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JointKind {
    /// Les deux objets ne font qu'un (`break_force` : jusqu'à un certain effort).
    Fixed,
    /// Charnière : rotation autour de `axis` (porte, roue, flèche de grue).
    Hinge,
    /// Glissière : déplacement le long de `axis` (tiroir, ascenseur, chariot).
    Slider,
    /// Rotule : toutes les rotations (3D seulement ; en 2D, `hinge`).
    Ball,
    /// Ressort entre les deux points d'attache.
    Spring,
    /// Corde ou câble : les deux points ne s'éloignent pas de plus de `length`.
    Rope,
}

impl JointKind {
    /// Nom dans les fichiers.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Hinge => "hinge",
            Self::Slider => "slider",
            Self::Ball => "ball",
            Self::Spring => "spring",
            Self::Rope => "rope",
        }
    }

    /// Relie deux points par leur seule distance.
    fn by_distance(self) -> bool {
        matches!(self, Self::Spring | Self::Rope)
    }

    /// Vitesse (rad/s ou m/s) d'un moteur qui vise une position sans vitesse donnée.
    fn cruise(self) -> f32 {
        if self == Self::Hinge {
            std::f32::consts::FRAC_PI_2
        } else {
            1.0
        }
    }

    /// Unité du fichier (degrés, mètres) vers celle du calcul (radians, mètres).
    fn unit(self) -> f32 {
        if self == Self::Hinge {
            std::f32::consts::PI / 180.0
        } else {
            1.0
        }
    }
}

/// Moteur d'une charnière, d'une glissière, ou treuil d'une corde.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JointMotor {
    /// Vitesse (°/s ou m/s ; pour un treuil, négative = le câble s'enroule). Avec `position`,
    /// vitesse maximale pour s'y rendre.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f32>,
    /// Position visée (° ou m ; pour un treuil, longueur de câble).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position: Option<f32>,
    /// Couple (N·m) ou force (N) maximal. Sans lui, le moteur ne cale jamais.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_force: Option<f32>,
    /// Fermeté (N/m ou N·m/rad) avec laquelle il tient `position`, comme un ressort ou un gaz
    /// comprimé. Sans elle, il s'y rend à vitesse réglée et la tient fermement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stiffness: Option<f32>,
}

impl JointMotor {
    fn validate(&self) -> Result<(), String> {
        if self.speed.is_none() && self.position.is_none() {
            return Err("motor : donner « speed », « position », ou les deux".to_owned());
        }
        for (name, value) in [("speed", self.speed), ("position", self.position)] {
            if value.is_some_and(|v| !v.is_finite()) {
                return Err(format!("motor.{name} : valeur non finie"));
            }
        }
        if self.stiffness.is_some() && self.position.is_none() {
            return Err(
                "motor.stiffness : donner aussi « position », celle qu'il tient".to_owned(),
            );
        }
        optional_positive("motor.stiffness", self.stiffness)?;
        optional_positive("motor.max_force", self.max_force)
    }

    /// Vitesse à donner maintenant, `at` étant la position actuelle (unités du calcul).
    fn drive(&self, kind: JointKind, at: f32, turn: bool) -> f32 {
        let unit = kind.unit();
        let speed = self.speed.map(|s| s * unit);
        let Some(target) = self.position else {
            return speed.unwrap_or(0.0);
        };
        let mut gap = target * unit - at;
        if turn {
            // Sans butée, une charnière prend le plus court chemin.
            let full = std::f32::consts::TAU;
            gap -= (gap / full).round() * full;
        }
        let most = speed.map_or(kind.cruise(), f32::abs);
        (gap * APPROACH).clamp(-most, most)
    }
}

fn optional_positive(name: &str, value: Option<f32>) -> Result<(), String> {
    match value {
        Some(v) if !(v.is_finite() && v > 0.0) => Err(format!("{name} = {v} (doit être > 0)")),
        _ => Ok(()),
    }
}

/// Ce qu'une articulation fait en ce moment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct JointState {
    /// Genre.
    pub kind: JointKind,
    /// Entité à l'autre bout (`None` : le monde).
    pub to: Option<EntityId>,
    /// Angle (°), déplacement (m), ou distance entre les deux points (m).
    pub position: f32,
    /// Force transmise (N).
    pub force: f32,
    /// Écart (m) entre les deux points d'attache d'une charnière, d'une rotule ou d'une
    /// soudure, ou dépassement d'une corde : zéro pour une articulation parfaite.
    pub error: f32,
}

macro_rules! joint_components {
    ($joint:ident, $list:ident, $vec:ident, $rest:ty, $axis:expr, $ball:expr, $name:literal) => {
        /// Une articulation entre l'entité qui la porte et `to`.
        ///
        #[doc = concat!(
                                    "`{\"kind\": \"hinge\", \"to\": 12, \"anchor\": [",
                                    $name,
                                    "], \"limits\": [0, 110]}`"
                                )]
        #[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $joint {
            /// Genre d'articulation.
            pub kind: JointKind,
            /// ID de l'autre entité ; absent : le monde (un gond dans un mur).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub to: Option<EntityId>,
            /// Point d'attache dans le repère de cette entité (m, avant l'échelle).
            #[serde(default)]
            pub anchor: $vec,
            /// Point d'attache dans le repère de `to` (ou dans le monde). Absent : le point où
            /// se trouve `anchor` au premier tick ; pour un ressort ou une corde, le centre de
            /// `to`.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub to_anchor: Option<$vec>,
            /// Axe d'une charnière (3D) ou d'une glissière, dans le repère de cette entité.
            #[serde(default = "default_axis")]
            pub axis: $vec,
            /// Orientation de cette entité vue de `to` à la position zéro (°). Absente : celle
            /// du premier tick.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub rest: Option<$rest>,
            /// Butées [min, max] : degrés pour une charnière, mètres pour une glissière.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub limits: Option<[f32; 2]>,
            /// Moteur (charnière, glissière) ou treuil (corde).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub motor: Option<JointMotor>,
            /// Frottement d'une charnière (N·m) ou d'une glissière (N) sans moteur.
            #[serde(default, skip_serializing_if = "is_zero")]
            pub friction: f32,
            /// Longueur d'une corde, ou d'un ressort au repos (m). Absente : la distance au
            /// premier tick.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub length: Option<f32>,
            /// Raideur d'un ressort (N/m). Absente : deux oscillations par seconde.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub stiffness: Option<f32>,
            /// Amortissement d'un ressort (N·s/m).
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub damping: Option<f32>,
            /// Force (N) au-delà de laquelle l'articulation casse et disparaît.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub break_force: Option<f32>,
            /// Les deux objets reliés se cognent entre eux. Absent : oui pour une corde ou un
            /// ressort, non pour les autres.
            #[serde(default, skip_serializing_if = "Option::is_none")]
            pub collide: Option<bool>,
        }

        fn default_axis() -> $vec {
            $axis
        }

        fn is_zero(v: &f32) -> bool {
            *v == 0.0
        }

        impl $joint {
            /// Articulation de ce genre avec `to` (`None` : le monde), au centre de l'entité.
            #[must_use]
            pub fn new(kind: JointKind, to: Option<EntityId>) -> Self {
                Self {
                    kind,
                    to,
                    anchor: $vec::ZERO,
                    to_anchor: None,
                    axis: default_axis(),
                    rest: None,
                    limits: None,
                    motor: None,
                    friction: 0.0,
                    length: None,
                    stiffness: None,
                    damping: None,
                    break_force: None,
                    collide: None,
                }
            }

            /// Vérifie que les réglages vont ensemble.
            ///
            /// # Errors
            /// Le réglage fautif et, s'il ne sert pas à ce genre, à quoi il sert.
            pub fn validate(&self) -> Result<(), String> {
                let kind = self.kind;
                if kind == JointKind::Ball && !$ball {
                    return Err("kind « ball » n'existe qu'en 3D (en 2D : hinge)".to_owned());
                }
                let turns = matches!(kind, JointKind::Hinge | JointKind::Slider);
                for (name, given, allowed, used) in [
                    ("limits", self.limits.is_some(), turns, "hinge et slider"),
                    ("friction", self.friction != 0.0, turns, "hinge et slider"),
                    (
                        "motor",
                        self.motor.is_some(),
                        turns || kind == JointKind::Rope,
                        "hinge, slider et rope",
                    ),
                    (
                        "length",
                        self.length.is_some(),
                        kind.by_distance(),
                        "rope et spring",
                    ),
                    (
                        "stiffness",
                        self.stiffness.is_some(),
                        kind == JointKind::Spring,
                        "spring",
                    ),
                    (
                        "damping",
                        self.damping.is_some(),
                        kind == JointKind::Spring,
                        "spring",
                    ),
                ] {
                    if given && !allowed {
                        return Err(format!(
                            "« {name} » ne sert pas à « {} » (seulement à {used})",
                            kind.name()
                        ));
                    }
                }
                if !(self.anchor.is_finite() && self.to_anchor.is_none_or(|a| a.is_finite())) {
                    return Err("anchor ou to_anchor : valeur non finie".to_owned());
                }
                if turns && self.axis.normalize_or_zero() == $vec::ZERO {
                    return Err(format!("axis = {} (direction non nulle attendue)", self.axis));
                }
                if let Some([low, high]) = self.limits {
                    if !(low.is_finite() && high.is_finite() && low <= high) {
                        return Err(format!("limits = [{low}, {high}] ([min, max] attendu)"));
                    }
                    if kind == JointKind::Hinge && (low < -180.0 || high > 180.0) {
                        return Err(format!(
                            "limits = [{low}, {high}] (entre -180 et 180 degrés ; sans butée, enlever « limits »)"
                        ));
                    }
                }
                if !(self.friction.is_finite() && self.friction >= 0.0) {
                    return Err(format!("friction = {} (doit être ≥ 0)", self.friction));
                }
                if let Some(d) = self.damping
                    && !(d.is_finite() && d >= 0.0)
                {
                    return Err(format!("damping = {d} (doit être ≥ 0)"));
                }
                if let Some(motor) = &self.motor {
                    motor.validate()?;
                    if motor.stiffness.is_some() && !turns {
                        return Err("motor.stiffness ne sert qu'à hinge et slider".to_owned());
                    }
                }
                optional_positive("length", self.length)?;
                optional_positive("stiffness", self.stiffness)?;
                optional_positive("break_force", self.break_force)
            }
        }

        /// Articulations portées par une entité : `{"links": [{"kind": "hinge", …}]}`.
        #[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(deny_unknown_fields)]
        pub struct $list {
            /// Articulations, dans un ordre quelconque.
            pub links: Vec<$joint>,
        }

        impl From<$joint> for $list {
            fn from(joint: $joint) -> Self {
                Self { links: vec![joint] }
            }
        }
    };
}

/// Recopie des articulations de l'ECS dans `rapier`, identique en 2D et en 3D.
macro_rules! joint_set {
    ($set:ident, $joint:ident, $list:ident, $rapier:ident, $transform:ident, $vec:ident) => {
        /// Clé stable : ordre des `EntityId`, puis rang dans la liste.
        type Key = ((u8, u64), Entity, usize);

        type Query = (Entity, &'static $list, Option<&'static EntityId>);

        /// Repère d'une articulation dans un corps, ou dans le monde.
        #[derive(Clone, Copy, PartialEq)]
        struct End {
            body: rp::RigidBodyHandle,
            frame: rp::Pose,
        }

        struct Linked {
            settings: $joint,
            target: Option<Entity>,
            ends: [End; 2],
            handle: rp::ImpulseJointHandle,
            /// Vitesse donnée au moteur (rad/s ou m/s).
            speed: f32,
            /// Longueur de corde donnée au calcul : elle rejoint celle du composant en
            /// quelques sous-pas quand un treuil tourne.
            reel: f32,
            /// Force la plus forte du dernier tick (N).
            force: f32,
            broken: bool,
            /// Vitesse imposée par une machine (rad/s ou m/s), et effort le plus fort.
            lead: Option<[f32; 2]>,
            /// Effort du moteur, cumulé sur le tick, et sous-pas comptés.
            effort: [f32; 2],
        }

        /// Articulations vivantes.
        #[derive(Default)]
        pub(crate) struct $set {
            links: BTreeMap<Key, Linked>,
            query: Option<(WorldId, QueryState<Query>)>,
            /// Corps immobile auquel s'accroche ce qui tient au monde.
            ground: Option<rp::RigidBodyHandle>,
            seen: Vec<Key>,
            calm: [f32; 2],
            pub(crate) errors: Vec<((u8, u64), PhysicsError)>,
        }

        impl $set {
            /// Seuils de sommeil (m/s, rad/s) des corps libres : ceux qu'un corps retrouve quand
            /// plus rien ne le retient. Un changement refait les articulations.
            pub(crate) fn set_calm(&mut self, rapier: &mut rp::PhysicsWorld, calm: [f32; 2]) {
                if self.calm != calm {
                    self.calm = calm;
                    for link in std::mem::take(&mut self.links).values() {
                        detach(rapier, link, calm);
                    }
                }
            }

            /// Corps ajoutés par les articulations, à ne pas compter parmi ceux du jeu.
            pub(crate) fn extra_bodies(&self) -> usize {
                usize::from(self.ground.is_some())
            }

            /// ECS → `rapier`. `body_of` donne le corps d'une entité.
            pub(crate) fn sync(
                &mut self,
                world: &mut World,
                rapier: &mut rp::PhysicsWorld,
                body_of: &dyn Fn(Entity) -> Option<rp::RigidBodyHandle>,
                dt: f32,
            ) {
                let id = world.id();
                let mut query = match self.query.take() {
                    Some((w, q)) if w == id => q,
                    _ => world.query(),
                };
                self.errors.clear();
                if self.links.is_empty() && query.iter(world).next().is_none() {
                    self.query = Some((id, query));
                    return;
                }
                let mut list: Vec<((u8, u64), Entity, usize)> = query
                    .iter(world)
                    .map(|(e, joints, id)| {
                        let key = id.map_or((1, e.to_bits()), |id| (0, id.0));
                        (key, e, joints.links.len())
                    })
                    .collect();
                self.query = Some((id, query));
                list.sort_unstable();
                self.seen.clear();
                // Table des IDs, construite seulement si une cible est à chercher.
                let mut ids: Option<HashMap<u64, Entity>> = None;
                for (order, entity, count) in list {
                    for index in 0..count {
                        let key = (order, entity, index);
                        match self.sync_one(world, rapier, body_of, key, dt, &mut ids) {
                            Ok(()) => self.seen.push(key),
                            Err(reason) => {
                                let who = if order.0 == 0 {
                                    order.1.to_string()
                                } else {
                                    format!("{entity} (sans ID)")
                                };
                                self.errors.push((
                                    order,
                                    PhysicsError::JointSkipped {
                                        entity: who,
                                        index,
                                        reason,
                                    },
                                ));
                            }
                        }
                    }
                }
                let seen = std::mem::take(&mut self.seen);
                let gone: Vec<Key> = self
                    .links
                    .keys()
                    .filter(|k| seen.binary_search(k).is_err())
                    .copied()
                    .collect();
                self.seen = seen;
                for key in gone {
                    if let Some(link) = self.links.remove(&key) {
                        detach(rapier, &link, self.calm);
                    }
                }
            }

            fn sync_one(
                &mut self,
                world: &mut World,
                rapier: &mut rp::PhysicsWorld,
                body_of: &dyn Fn(Entity) -> Option<rp::RigidBodyHandle>,
                key: Key,
                dt: f32,
                ids: &mut Option<HashMap<u64, Entity>>,
            ) -> Result<(), String> {
                let (_, entity, index) = key;
                let Some(mut joint) = world
                    .get::<$list>(entity)
                    .and_then(|l| l.links.get(index))
                    .copied()
                else {
                    return Err("articulation disparue".to_owned());
                };
                let own = body_of(entity).ok_or(
                    "cette entité n'a pas de corps : lui donner un RigidBody et un Collider \
                     (RigidBody3d et Collider3d en 3D)",
                )?;
                let place = *world
                    .get::<$transform>(entity)
                    .ok_or("entité sans position")?;
                let known = self.links.get(&key);
                let target = match joint.to {
                    None => None,
                    Some(to) => Some(
                        known
                            .filter(|l| l.settings.to == joint.to)
                            .and_then(|l| l.target)
                            .filter(|e| world.get::<EntityId>(*e) == Some(&to))
                            .or_else(|| {
                                ids.get_or_insert_with(|| {
                                    world
                                        .query::<(Entity, &EntityId)>()
                                        .iter(world)
                                        .map(|(e, id)| (id.0, e))
                                        .collect()
                                })
                                .get(&to.0)
                                .copied()
                            })
                            .ok_or_else(|| format!("entité {to} introuvable (« to »)"))?,
                    ),
                };
                if target == Some(entity) {
                    return Err("« to » désigne l'entité elle-même".to_owned());
                }
                if known.is_none_or(|l| l.settings != joint) {
                    joint.validate()?;
                }
                let other = match target {
                    None => $transform::IDENTITY,
                    Some(e) => *world
                        .get::<$transform>(e)
                        .ok_or("l'entité « to » n'a pas de position")?,
                };
                let before = joint;
                complete(&mut joint, &place, &other, target.is_some(), || {
                    rapier
                        .bodies
                        .get(own)
                        .map_or(1.0, |b| single(b.mass()).max(1e-3))
                })?;
                if let (JointKind::Rope, Some(motor), Some(length)) =
                    (joint.kind, joint.motor, joint.length)
                {
                    // Le câble s'enroule ou se déroule ; trop lourd, le treuil cale.
                    let tension = known.map_or(0.0, |l| l.force);
                    let speed = motor.drive(JointKind::Rope, length, false);
                    let stalled = speed < 0.0 && motor.max_force.is_some_and(|f| tension > f);
                    if !stalled {
                        joint.length = Some((length + speed * dt).max(0.05));
                    }
                }
                if joint != before
                    && let Some(mut list) = world.get_mut::<$list>(entity)
                    && let Some(stored) = list.links.get_mut(index)
                {
                    *stored = joint;
                }
                let (near, far) = frames(&joint, place.scale.abs(), other.scale.abs());
                let far = match target.and_then(body_of) {
                    Some(body) => End { body, frame: far },
                    // Un décor sans corps, ou le monde : repère absolu.
                    None => End {
                        body: *self.ground.get_or_insert_with(|| {
                            rapier.insert_body(rp::RigidBodyBuilder::fixed())
                        }),
                        frame: if target.is_some() {
                            pose(&other) * far
                        } else {
                            far
                        },
                    },
                };
                let ends = [
                    far,
                    End {
                        body: own,
                        frame: near,
                    },
                ];
                if let Some(link) = self.links.get_mut(&key) {
                    let alive = rapier.impulse_joints.get(link.handle).is_some();
                    let same_bodies =
                        ends[0].body == link.ends[0].body && ends[1].body == link.ends[1].body;
                    if alive && same_bodies {
                        link.target = target;
                        if link.settings != joint || link.ends != ends {
                            if let Some(j) = rapier.impulse_joints.get_mut(link.handle, true) {
                                j.data = build(&joint, &ends);
                                if let Some(lead) = link.lead {
                                    follow(&mut j.data, joint.kind, lead);
                                }
                                if joint.kind == JointKind::Rope {
                                    j.data.set_limits(axis(joint.kind), [0.0, link.reel.into()]);
                                }
                            }
                            link.settings = joint;
                            link.ends = ends;
                            link.speed = 0.0;
                        }
                        return Ok(());
                    }
                }
                if let Some(old) = self.links.remove(&key) {
                    detach(rapier, &old, self.calm);
                }
                let handle =
                    crate::joints::$rapier(rapier, ends[0].body, own, build(&joint, &ends));
                for end in &ends {
                    if let Some(b) = rapier.bodies.get_mut(end.body) {
                        let a = b.activation_mut();
                        // Un sommeil désactivé (seuil négatif) le reste.
                        a.normalized_linear_threshold =
                            a.normalized_linear_threshold.min(STILL.into());
                        a.angular_threshold = a.angular_threshold.min(STILL.into());
                    }
                }
                self.links.insert(
                    key,
                    Linked {
                        settings: joint,
                        target,
                        ends,
                        handle,
                        speed: 0.0,
                        reel: joint.length.unwrap_or(0.0),
                        force: 0.0,
                        broken: false,
                        lead: None,
                        effort: [0.0; 2],
                    },
                );
                Ok(())
            }

            /// Avant un sous-pas, `left` restant à faire dans ce tick : les moteurs qui visent
            /// une position ajustent leur vitesse, les treuils enroulent leur part de câble.
            pub(crate) fn drive(&mut self, rapier: &mut rp::PhysicsWorld, left: usize) {
                for link in self.links.values_mut() {
                    let kind = link.settings.kind;
                    if link.lead.is_some() {
                        continue;
                    }
                    if let (JointKind::Rope, Some(length)) = (kind, link.settings.length) {
                        if link.reel != length {
                            link.reel += (length - link.reel) / left.max(1) as f32;
                            if let Some(j) = rapier.impulse_joints.get_mut(link.handle, true) {
                                j.data.set_limits(axis(kind), [0.0, link.reel.into()]);
                            }
                        }
                        continue;
                    }
                    let Some(motor) = link
                        .settings
                        .motor
                        .filter(|m| kind != JointKind::Rope && m.stiffness.is_none())
                    else {
                        continue;
                    };
                    let Some(at) = position(rapier, link) else {
                        continue;
                    };
                    let turn = kind == JointKind::Hinge && link.settings.limits.is_none();
                    let speed = motor.drive(kind, at, turn);
                    // En place, il se tait : les corps peuvent s'endormir.
                    if (speed - link.speed).abs() <= 1e-4 {
                        continue;
                    }
                    link.speed = speed;
                    if let Some(j) = rapier.impulse_joints.get_mut(link.handle, true) {
                        j.data
                            .set_motor_velocity(axis(kind), speed.into(), MOTOR_GAIN.into());
                    }
                }
            }

            /// Remet à zéro les efforts relevés, au début d'un tick.
            pub(crate) fn begin(&mut self) {
                for link in self.links.values_mut() {
                    link.force = 0.0;
                    link.effort = [0.0; 2];
                }
            }

            #[allow(dead_code, reason = "seules les articulations 3D sont menées")]
            fn link_mut(&mut self, entity: EntityId, index: usize) -> Option<&mut Linked> {
                let order = (0, entity.0);
                self.links
                    .iter_mut()
                    .find(|((o, _, i), _)| *o == order && *i == index)
                    .map(|(_, l)| l)
            }

            #[allow(dead_code, reason = "seules les articulations 3D sont menées")]
            /// Impose la vitesse d'une charnière ou d'une glissière, ou lui rend son moteur.
            pub(crate) fn lead(
                &mut self,
                rapier: &mut rp::PhysicsWorld,
                (entity, index): (EntityId, usize),
                lead: Option<[f32; 2]>,
            ) -> bool {
                let Some(link) = self.link_mut(entity, index) else {
                    return false;
                };
                let kind = link.settings.kind;
                if !matches!(kind, JointKind::Hinge | JointKind::Slider) {
                    return false;
                }
                if link.lead == lead {
                    return true;
                }
                link.lead = lead;
                link.speed = 0.0;
                if let Some(j) = rapier.impulse_joints.get_mut(link.handle, true) {
                    match lead {
                        Some(lead) => follow(&mut j.data, kind, lead),
                        None => j.data = build(&link.settings, &link.ends),
                    }
                }
                true
            }

            #[allow(dead_code, reason = "seules les articulations 3D sont menées")]
            /// Place (rad ou m) et effort moyen du moteur au dernier tick (N·m ou N).
            pub(crate) fn felt(
                &mut self,
                rapier: &rp::PhysicsWorld,
                entity: EntityId,
                index: usize,
            ) -> Option<[f32; 2]> {
                let link = self.link_mut(entity, index)?;
                let [sum, count] = link.effort;
                // `rapier` compte l'impulsion du moteur dans l'autre sens.
                Some([position(rapier, link)?, -sum / count.max(1.0)])
            }

            /// Après un sous-pas : relève les efforts et casse ce qui doit casser.
            pub(crate) fn measure(&mut self, rapier: &mut rp::PhysicsWorld) {
                let p = &rapier.integration_parameters;
                // Les impulsions rendues sont celles du dernier pas interne.
                let steps = p.num_solver_iterations.max(1) + crate::reference::JOINT_ITERATIONS;
                let inner = single(p.dt) / steps as f32;
                for link in self.links.values_mut() {
                    let Some(j) = rapier.impulse_joints.get(link.handle) else {
                        continue;
                    };
                    let asleep = |h| {
                        rapier
                            .bodies
                            .get(h)
                            .is_none_or(|b| !b.is_dynamic() || b.is_sleeping())
                    };
                    if link.lead.is_some() {
                        let motor = &j.data.motors[axis(link.settings.kind) as usize];
                        link.effort[0] += single(motor.impulse) / inner;
                        link.effort[1] += 1.0;
                    }
                    if asleep(link.ends[0].body) && asleep(link.ends[1].body) {
                        // Endormis : l'effort n'a pas changé depuis le dernier calcul.
                        link.force = link.force.max(force_of(j, link.settings.kind) / inner);
                        continue;
                    }
                    let force = force_of(j, link.settings.kind) / inner;
                    link.force = link.force.max(force);
                    if link.settings.break_force.is_some_and(|most| force > most) {
                        link.broken = true;
                        rapier.impulse_joints.remove(link.handle, true);
                    }
                }
            }

            /// Retire de l'ECS les articulations cassées pendant le tick. Renvoie les entités
            /// touchées.
            pub(crate) fn report_broken(&mut self, world: &mut World) -> Vec<Broken> {
                let mut out = Vec::new();
                // À l'envers : retirer la troisième ne décale pas la première.
                let keys: Vec<Key> = self
                    .links
                    .iter()
                    .rev()
                    .filter(|(_, l)| l.broken)
                    .map(|(k, _)| *k)
                    .collect();
                for key in keys {
                    let (_, entity, index) = key;
                    let Some(link) = self.links.remove(&key) else {
                        continue;
                    };
                    if let Some(mut list) = world.get_mut::<$list>(entity)
                        && index < list.links.len()
                    {
                        list.links.remove(index);
                    }
                    out.push(Broken {
                        entity: world.get::<EntityId>(entity).copied(),
                        to: link.settings.to,
                        kind: link.settings.kind,
                        force: link.force,
                    });
                }
                out
            }

            /// État des articulations portées par `entity`.
            pub(crate) fn states(
                &self,
                rapier: &rp::PhysicsWorld,
                entity: Entity,
            ) -> Vec<JointState> {
                self.links
                    .iter()
                    .filter(|((_, e, _), _)| *e == entity)
                    .map(|(_, link)| {
                        let kind = link.settings.kind;
                        let at = position(rapier, link).unwrap_or(0.0);
                        JointState {
                            kind,
                            to: link.settings.to,
                            position: at / kind.unit(),
                            force: link.force,
                            error: error_of(rapier, link),
                        }
                    })
                    .collect()
            }
        }

        fn detach(rapier: &mut rp::PhysicsWorld, link: &Linked, calm: [f32; 2]) {
            rapier.impulse_joints.remove(link.handle, true);
            for end in link.ends {
                let free = rapier
                    .impulse_joints
                    .attached_joints(end.body)
                    .next()
                    .is_none();
                if free && let Some(b) = rapier.bodies.get_mut(end.body) {
                    b.set_additional_solver_iterations(0);
                    b.set_additional_pgs_iterations(0);
                    let a = b.activation_mut();
                    [a.normalized_linear_threshold, a.angular_threshold] = calm.map(Into::into);
                }
            }
        }

        /// Repères des deux bouts dans le monde.
        fn placed(rapier: &rp::PhysicsWorld, link: &Linked) -> Option<[rp::Pose; 2]> {
            let at = |end: &End| Some(*rapier.bodies.get(end.body)?.position() * end.frame);
            Some([at(&link.ends[0])?, at(&link.ends[1])?])
        }

        /// Angle (rad), déplacement (m) ou distance (m).
        fn position(rapier: &rp::PhysicsWorld, link: &Linked) -> Option<f32> {
            let [a, b] = placed(rapier, link)?;
            let gap = b.translation - a.translation;
            Some(match link.settings.kind {
                JointKind::Hinge => angle(&a, &b),
                JointKind::Slider => single((a.rotation.inverse() * gap).x),
                JointKind::Fixed | JointKind::Ball | JointKind::Spring | JointKind::Rope => {
                    single(gap.length())
                }
            })
        }

        /// Écart à l'articulation parfaite (m).
        fn error_of(rapier: &rp::PhysicsWorld, link: &Linked) -> f32 {
            let Some([a, b]) = placed(rapier, link) else {
                return 0.0;
            };
            let mut gap = b.translation - a.translation;
            match link.settings.kind {
                JointKind::Spring => 0.0,
                JointKind::Rope => {
                    (single(gap.length()) - link.settings.length.unwrap_or(0.0)).max(0.0)
                }
                JointKind::Slider => {
                    gap = a.rotation.inverse() * gap;
                    gap.x = 0.0;
                    single(gap.length())
                }
                JointKind::Fixed | JointKind::Hinge | JointKind::Ball => single(gap.length()),
            }
        }

        /// Le moteur suit la vitesse d'une machine.
        fn follow(data: &mut rp::GenericJoint, kind: JointKind, [speed, most]: [f32; 2]) {
            data.set_motor_velocity(axis(kind), speed.into(), MOTOR_GAIN.into());
            data.set_motor_max_force(axis(kind), most.into());
        }

        fn axis(kind: JointKind) -> rp::JointAxis {
            if kind == JointKind::Hinge {
                rp::JointAxis::AngX
            } else {
                rp::JointAxis::LinX
            }
        }

        fn build(joint: &$joint, ends: &[End; 2]) -> rp::GenericJoint {
            let kind = joint.kind;
            let mut out = rp::GenericJointBuilder::new(locked(kind))
                .coupled_axes(if kind.by_distance() {
                    rp::JointAxesMask::LIN_AXES
                } else {
                    rp::JointAxesMask::empty()
                })
                .local_frame1(ends[0].frame)
                .local_frame2(ends[1].frame)
                .contacts_enabled(joint.collide.unwrap_or(kind.by_distance()))
                .build();
            let axis = axis(kind);
            match kind {
                JointKind::Hinge | JointKind::Slider => {
                    if let Some([low, high]) = joint.limits {
                        out.set_limits(
                            axis,
                            [(low * kind.unit()).into(), (high * kind.unit()).into()],
                        );
                    }
                    if let Some(motor) = joint.motor {
                        if let (Some(stiffness), Some(at)) = (motor.stiffness, motor.position) {
                            out.set_motor_model(axis, rp::MotorModel::ForceBased);
                            out.set_motor_position(
                                axis,
                                (at * kind.unit()).into(),
                                stiffness.into(),
                                0.0,
                            );
                        } else {
                            out.set_motor_velocity(axis, 0.0, MOTOR_GAIN.into());
                        }
                        out.set_motor_max_force(axis, motor.max_force.unwrap_or(f32::MAX).into());
                    } else if joint.friction > 0.0 {
                        out.set_motor_velocity(axis, 0.0, MOTOR_GAIN.into());
                        out.set_motor_max_force(axis, joint.friction.into());
                    }
                }
                JointKind::Rope => {
                    out.set_limits(axis, [0.0, joint.length.unwrap_or(1.0).into()]);
                    if joint.motor.is_some() {
                        out.softness = rp::SpringCoefficients::new(WINCH_HZ.into(), 1.0);
                    }
                }
                JointKind::Spring => {
                    out.set_motor_model(axis, rp::MotorModel::ForceBased);
                    out.set_motor_position(
                        axis,
                        joint.length.unwrap_or(1.0).into(),
                        joint.stiffness.unwrap_or(1.0).into(),
                        joint.damping.unwrap_or(0.0).into(),
                    );
                }
                JointKind::Fixed | JointKind::Ball => {}
            }
            out
        }

        fn length_and_spring(joint: &mut $joint, distance: f32, mass: impl Fn() -> f32) {
            if !joint.kind.by_distance() {
                return;
            }
            joint.length.get_or_insert(distance.max(0.05));
            if joint.kind == JointKind::Spring {
                let rate = std::f32::consts::TAU * SPRING_HZ;
                let k = *joint.stiffness.get_or_insert_with(|| mass() * rate * rate);
                joint
                    .damping
                    .get_or_insert_with(|| 2.0 * SPRING_DAMPING * (k * mass()).sqrt());
            }
        }
    };
}

/// Câble visible : l'entité (un modèle d'un mètre de côté, comme le cube) s'étire à chaque tick
/// entre les deux points d'attache d'une articulation 3D.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointLine {
    /// Entité qui porte l'articulation.
    pub joint: EntityId,
    /// Rang de l'articulation dans `Joints3d`.
    #[serde(default)]
    pub index: usize,
    /// Épaisseur (m).
    #[serde(default = "JointLine::default_thickness")]
    pub thickness: f32,
}

impl JointLine {
    fn default_thickness() -> f32 {
        0.03
    }
}

/// Articulation cassée pendant un tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Broken {
    /// Entité qui la portait.
    pub entity: Option<EntityId>,
    /// Entité à l'autre bout.
    pub to: Option<EntityId>,
    /// Genre.
    pub kind: JointKind,
    /// Force qui l'a cassée (N).
    pub force: f32,
}

/// Insère une articulation 3D avec la précision du banc de référence.
fn rapier3d(
    world: &mut rapier3d::prelude::PhysicsWorld,
    a: rapier3d::prelude::RigidBodyHandle,
    b: rapier3d::prelude::RigidBodyHandle,
    joint: rapier3d::prelude::GenericJoint,
) -> rapier3d::prelude::ImpulseJointHandle {
    let handle = crate::reference::join(world, a, b, joint);
    for h in [a, b] {
        if let Some(body) = world.bodies.get_mut(h) {
            body.set_additional_pgs_iterations(EXTRA_SWEEPS);
        }
    }
    handle
}

/// Insère une articulation 2D, même réglage qu'en 3D.
fn rapier2d(
    world: &mut rapier2d::prelude::PhysicsWorld,
    a: rapier2d::prelude::RigidBodyHandle,
    b: rapier2d::prelude::RigidBodyHandle,
    joint: rapier2d::prelude::GenericJoint,
) -> rapier2d::prelude::ImpulseJointHandle {
    for h in [a, b] {
        if let Some(body) = world.bodies.get_mut(h) {
            body.set_additional_solver_iterations(crate::reference::JOINT_ITERATIONS);
            body.set_additional_pgs_iterations(EXTRA_SWEEPS);
        }
    }
    world.impulse_joints.insert(a, b, joint, true)
}

mod deep {
    use std::collections::{BTreeMap, HashMap};

    use glam::{EulerRot, Quat};
    use rapier3d::prelude as rp;
    use se_ecs::Transform3d;
    use se_ecs::entity::Entity;
    use se_ecs::query::QueryState;
    use se_ecs::world::{World, WorldId};

    use super::*;
    use crate::PhysicsError;
    use crate::physics3d::{degrees, from_exact, from_v, pose, pose_of};

    joint_components!(Joint3d, Joints3d, Vec3, Vec3, Vec3::Y, true, "0.5, 0, 0");
    joint_set!(JointSet3d, Joint3d, Joints3d, rapier3d, Transform3d, Vec3);

    /// Câbles visibles à tendre après chaque tick.
    #[derive(Default)]
    pub(crate) struct Lines {
        query: Option<(WorldId, QueryState<(Entity, &'static JointLine)>)>,
        list: Vec<(Entity, JointLine)>,
    }

    impl Lines {
        /// Tend chaque [`JointLine`] entre les deux points d'attache de son articulation.
        pub(crate) fn stretch(
            &mut self,
            world: &mut World,
            joints: &JointSet3d,
            rapier: &rp::PhysicsWorld,
        ) {
            if joints.links.is_empty() && self.list.is_empty() {
                return;
            }
            let id = world.id();
            let mut query = match self.query.take() {
                Some((w, q)) if w == id => q,
                _ => world.query(),
            };
            self.list.clear();
            self.list.extend(query.iter(world).map(|(e, l)| (e, *l)));
            self.query = Some((id, query));
            if self.list.is_empty() {
                return;
            }
            let ends: HashMap<(u64, usize), [rp::Pose; 2]> = joints
                .links
                .iter()
                .filter(|(((unknown, _), _, _), _)| *unknown == 0)
                .filter_map(|(((_, id), _, index), l)| Some(((*id, *index), placed(rapier, l)?)))
                .collect();
            for (entity, line) in &self.list {
                let Some(mut t) = world.get_mut::<Transform3d>(*entity) else {
                    continue;
                };
                let next = match ends.get(&(line.joint.0, line.index)) {
                    Some([a, b]) => {
                        let line_of = from_v(b.translation - a.translation);
                        let turn = Quat::from_rotation_arc(Vec3::Y, line_of.normalize_or(Vec3::Y));
                        let middle = (a.translation + b.translation) * 0.5;
                        Transform3d {
                            rotation: degrees(turn),
                            scale: Vec3::new(line.thickness, line_of.length(), line.thickness),
                            ..Transform3d::at(from_exact(middle))
                        }
                    }
                    // Câble rompu : plus rien à voir.
                    None => Transform3d {
                        scale: Vec3::ZERO,
                        ..*t
                    },
                };
                if *t != next {
                    *t = next;
                }
            }
        }
    }

    fn locked(kind: JointKind) -> rp::JointAxesMask {
        match kind {
            JointKind::Fixed => rp::JointAxesMask::LOCKED_FIXED_AXES,
            JointKind::Hinge => rp::JointAxesMask::LOCKED_REVOLUTE_AXES,
            JointKind::Slider => rp::JointAxesMask::LOCKED_PRISMATIC_AXES,
            JointKind::Ball => rp::JointAxesMask::LOCKED_SPHERICAL_AXES,
            JointKind::Spring | JointKind::Rope => rp::JointAxesMask::empty(),
        }
    }

    fn quat(degrees: Vec3) -> Quat {
        let r = degrees * (std::f32::consts::PI / 180.0);
        Quat::from_euler(EulerRot::YXZ, r.y, r.x, r.z)
    }

    /// Complète ce qui n'a pas été donné, d'après la position actuelle des deux objets.
    fn complete(
        joint: &mut Joint3d,
        place: &Transform3d,
        other: &Transform3d,
        has_target: bool,
        mass: impl Fn() -> f32,
    ) -> Result<(), String> {
        // Mesuré depuis l'autre objet : exact aussi loin du centre du monde.
        let place = &place.seen_from(other.position());
        let at = place.translation + place.quat() * (joint.anchor * place.scale.abs());
        let back = other.quat().inverse();
        if joint.to_anchor.is_none() {
            joint.to_anchor = Some(if joint.kind.by_distance() {
                if !has_target {
                    return Err(format!(
                        "« to_anchor » (point du monde) manque : à quoi accrocher « {} » ?",
                        joint.kind.name()
                    ));
                }
                Vec3::ZERO
            } else {
                back * at / other.scale.abs()
            });
        }
        if joint.rest.is_none()
            && matches!(
                joint.kind,
                JointKind::Fixed | JointKind::Hinge | JointKind::Slider
            )
        {
            joint.rest = Some(degrees(back * place.quat()));
        }
        let end = joint.to_anchor.unwrap_or_default() * other.scale.abs();
        let far = other.quat() * end;
        length_and_spring(joint, at.distance(far), mass);
        Ok(())
    }

    /// Repères de l'articulation dans l'entité qui la porte, puis dans l'autre. Leur axe X est
    /// celui de l'articulation.
    fn frames(joint: &Joint3d, scale: Vec3, other: Vec3) -> (rp::Pose, rp::Pose) {
        let turn = if matches!(joint.kind, JointKind::Hinge | JointKind::Slider) {
            Quat::from_rotation_arc(Vec3::X, joint.axis.normalize_or(Vec3::Y))
        } else {
            Quat::IDENTITY
        };
        (
            pose_of(joint.anchor * scale, turn),
            pose_of(
                joint.to_anchor.unwrap_or_default() * other,
                quat(joint.rest.unwrap_or_default()) * turn,
            ),
        )
    }

    /// Rotation de `b` autour de l'axe X de `a`, entre −π et π.
    fn angle(a: &rp::Pose, b: &rp::Pose) -> f32 {
        let q = a.rotation.inverse() * b.rotation;
        let full = std::f32::consts::TAU;
        let angle = single(2.0 * q.x.atan2(q.w));
        angle - (angle / full).round() * full
    }

    fn force_of(joint: &rp::ImpulseJoint, kind: JointKind) -> f32 {
        let i = &joint.impulses;
        let x = rp::JointAxis::LinX as usize;
        match kind {
            JointKind::Rope => single(joint.data.limits[x].impulse.abs()),
            JointKind::Spring => single(joint.data.motors[x].impulse.abs()),
            JointKind::Slider => single(
                rp::Vector::new(
                    joint.data.limits[x].impulse + joint.data.motors[x].impulse,
                    i[1],
                    i[2],
                )
                .length(),
            ),
            JointKind::Fixed | JointKind::Hinge | JointKind::Ball => {
                single(rp::Vector::new(i[0], i[1], i[2]).length())
            }
        }
    }
}

mod flat {
    use std::collections::{BTreeMap, HashMap};

    use rapier2d::prelude as rp;
    use se_ecs::Transform;
    use se_ecs::entity::Entity;
    use se_ecs::query::QueryState;
    use se_ecs::world::{World, WorldId};

    use super::*;
    use crate::PhysicsError;

    joint_components!(Joint2d, Joints2d, Vec2, f32, Vec2::X, false, "0.5, 0");
    joint_set!(JointSet2d, Joint2d, Joints2d, rapier2d, Transform, Vec2);

    fn locked(kind: JointKind) -> rp::JointAxesMask {
        match kind {
            JointKind::Fixed => rp::JointAxesMask::LOCKED_FIXED_AXES,
            JointKind::Hinge | JointKind::Ball => rp::JointAxesMask::LOCKED_REVOLUTE_AXES,
            JointKind::Slider => rp::JointAxesMask::LOCKED_PRISMATIC_AXES,
            JointKind::Spring | JointKind::Rope => rp::JointAxesMask::empty(),
        }
    }

    fn turned(at: Vec2, angle: f32) -> rp::Pose {
        rp::Pose::new(rp::Vector::new(at.x, at.y), angle)
    }

    fn pose(t: &Transform) -> rp::Pose {
        turned(t.translation, t.rotation)
    }

    /// Complète ce qui n'a pas été donné, d'après la position actuelle des deux objets.
    fn complete(
        joint: &mut Joint2d,
        place: &Transform,
        other: &Transform,
        has_target: bool,
        mass: impl Fn() -> f32,
    ) -> Result<(), String> {
        let turn = |angle: f32, v: Vec2| Vec2::from_angle(angle).rotate(v);
        let at = place.translation + turn(place.rotation, joint.anchor * place.scale.abs());
        if joint.to_anchor.is_none() {
            joint.to_anchor = Some(if joint.kind.by_distance() {
                if !has_target {
                    return Err(format!(
                        "« to_anchor » (point du monde) manque : à quoi accrocher « {} » ?",
                        joint.kind.name()
                    ));
                }
                Vec2::ZERO
            } else {
                turn(-other.rotation, at - other.translation) / other.scale.abs()
            });
        }
        if joint.rest.is_none() && !joint.kind.by_distance() {
            joint.rest = Some((place.rotation - other.rotation).to_degrees());
        }
        let end = joint.to_anchor.unwrap_or_default() * other.scale.abs();
        let far = other.translation + turn(other.rotation, end);
        length_and_spring(joint, at.distance(far), mass);
        Ok(())
    }

    fn frames(joint: &Joint2d, scale: Vec2, other: Vec2) -> (rp::Pose, rp::Pose) {
        let turn = if joint.kind == JointKind::Slider {
            joint.axis.to_angle()
        } else {
            0.0
        };
        (
            turned(joint.anchor * scale, turn),
            turned(
                joint.to_anchor.unwrap_or_default() * other,
                joint.rest.unwrap_or(0.0).to_radians() + turn,
            ),
        )
    }

    fn angle(a: &rp::Pose, b: &rp::Pose) -> f32 {
        (a.rotation.inverse() * b.rotation).angle()
    }

    fn force_of(joint: &rp::ImpulseJoint, kind: JointKind) -> f32 {
        let i = &joint.impulses;
        let x = rp::JointAxis::LinX as usize;
        match kind {
            JointKind::Rope => single(joint.data.limits[x].impulse.abs()),
            JointKind::Spring => single(joint.data.motors[x].impulse.abs()),
            JointKind::Slider => Vec2::new(
                joint.data.limits[x].impulse + joint.data.motors[x].impulse,
                i[1],
            )
            .length(),
            JointKind::Fixed | JointKind::Hinge | JointKind::Ball => Vec2::new(i[0], i[1]).length(),
        }
    }
}

pub use deep::{Joint3d, Joints3d};
pub(crate) use deep::{JointSet3d, Lines};
pub(crate) use flat::JointSet2d;
pub use flat::{Joint2d, Joints2d};

/// Une scène rechargée garde ses liens même si les identifiants changent. Une articulation dont
/// l'autre bout n'existe plus disparaît : elle ne doit pas s'accrocher au monde.
pub(crate) fn link_entities(registry: &mut ComponentRegistry, list: &'static str) {
    registry.link_entities(list, |v, map| {
        if let Some(links) = v.get_mut("links").and_then(Value::as_array_mut) {
            links.retain_mut(|link| match link.get("to").and_then(Value::as_u64) {
                None => true,
                Some(to) => map(to).is_some_and(|to| {
                    link["to"] = Value::from(to);
                    true
                }),
            });
        }
    });
    registry.link_entities("JointLine", |v, map| {
        let joint = v["joint"].as_u64().and_then(map);
        v["joint"] = Value::from(joint.unwrap_or(0));
    });
}

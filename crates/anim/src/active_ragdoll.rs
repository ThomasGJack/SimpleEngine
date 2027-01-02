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
//! - `GettingUp` : il se relève pour de vrai, depuis le dos ou depuis le ventre
//!   ([`crate::getup`]), mains et pieds sur le sol réel, vers une place libre choisie autour
//!   de lui ; puis `Standing`. Après s'être rattrapé, simple fondu vers l'animation.
//!
//! Phase 127 : la masse, le centre et l'inertie de chaque membre, les butées et la force des
//! muscles viennent de tables anatomiques ([`crate::anatomy`]). Un muscle ne dépasse jamais sa
//! force, et rien ne freine le corps en l'air : son centre de masse suit la gravité.
//!
//! Décidé par l'autorité (serveur, jeu local) et répliqué : le composant porte la position
//! et la rotation de chaque os, les clients affichent la même pose. Les os vivent dans le
//! monde physique commun ([`Physics3d`], phase 114) : ils butent sur le terrain, les murs,
//! les caisses et les véhicules, et les poussent. [`RagdollSims`] garde leurs poignées côté
//! autorité ; si elles sont perdues, le corps renaît depuis les os du composant. Chaque
//! tick lit le résultat du dernier pas physique, puis règle les muscles du suivant. `f32`, ordre fixe, `enhanced-determinism` :
//! déterministe.

use std::collections::HashMap;
use std::f32::consts::FRAC_PI_2;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{DVec3, Mat4, Quat, Vec2, Vec3};
use rapier3d::prelude as rp;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_physics::convert::{exact, from_exact, pose_at};
use se_physics::{
    ColliderShape3d, CollisionLayer, CollisionMask, Physics3d, PhysicsDriver, QueryFilter3d,
    RayQuery3d, StaticCollider3d, StaticShape3d, flesh_depth, nearest_in, ray_in, sunk_in,
    with_flesh,
};
use serde::{Deserialize, Serialize};

use crate::anatomy::{BODY_MASS, BodyPart};
use crate::body::{position, rotation};
use crate::flesh::muscles::{self, JointTorque};
use crate::flesh::pads::{ImpactSample, ImpactTrace, Impulses, Pad, Softness};
use crate::flesh::{BoneSkin, Build};
use crate::getup::{Lying, getup_pose};
use crate::ik::{align_hinge, two_bone_ik};
use crate::joints;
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
fn default_mass() -> f32 {
    BODY_MASS
}

/// Élan donné à un corps livré à la physique (saut, chute, malaise).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    /// Vitesse ajoutée à celle de l'animation (m/s).
    #[serde(default)]
    pub velocity: [f32; 3],
    /// Vitesse de rotation du corps entier (rad/s).
    #[serde(default)]
    pub spin: [f32; 3],
    /// Tonus pendant cette chute : 1 = conscient, 0 = évanoui.
    #[serde(default = "one")]
    pub tone: f32,
    /// Part de ce tonus gardée par les genoux : sous 1 ils cèdent les premiers, comme quand les
    /// jambes butent sur un obstacle bas.
    #[serde(default = "one")]
    pub knees: f32,
    /// Secondes avant la chute.
    #[serde(default)]
    pub delay: f32,
    /// Marche pendant cette attente (m/s) : le personnage avance dans la pose de son animation.
    #[serde(default)]
    pub approach: [f32; 3],
}

impl Default for Launch {
    fn default() -> Self {
        Self {
            velocity: [0.0; 3],
            spin: [0.0; 3],
            tone: 1.0,
            knees: 1.0,
            delay: 0.0,
            approach: [0.0; 3],
        }
    }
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
    /// Chute à lancer au prochain tick, sans passer par le déséquilibre ; vidé ensuite.
    #[serde(default)]
    pub launch: Option<Launch>,
    /// Tonus de la chute en cours, voir [`Launch::tone`] (calculé).
    #[serde(default = "one")]
    pub tone: f32,
    /// Tonus des genoux de la chute en cours, voir [`Launch::knees`] (calculé).
    #[serde(default = "one")]
    pub knees: f32,
    /// Amortit une chute sur les pieds par une roulade quand l'élan et la place le permettent.
    #[serde(default = "yes")]
    pub roll: bool,
    /// Secondes depuis que les pieds ont touché, pendant une roulade ; 0 sinon (calculé).
    #[serde(default)]
    pub rolling: f32,
    /// Chair du personnage, lue dans son composant `Flesh` : elle amortit les chocs du corps
    /// physique.
    #[serde(skip)]
    pub build: Build,
    /// La roulade en cours est passée par-dessus la tête.
    #[serde(skip)]
    pub rolled_over: bool,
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
    /// Lieu du centre de masse la dernière fois que le corps a bougé, et secondes depuis
    /// (calculé).
    #[serde(default)]
    pub posed: ([f32; 3], f32),
    /// Pose tenue par le frottement une fois au sol : position et rotation de chaque membre
    /// (calculée).
    #[serde(default)]
    pub held: Vec<([f32; 3], [f32; 4])>,
    /// Décalage horizontal des pas de rattrapage (calculé).
    #[serde(default)]
    pub step_offset: [f32; 3],
    /// Sens de la chute (horizontal), fixé au début de la chute (calculé).
    #[serde(default)]
    pub fall_dir: [f32; 3],
    /// Durée du relevé en cours (s, calculé).
    #[serde(default)]
    pub getup_time: f32,
    /// Masse du corps (kg) : répartie entre les membres, et force des muscles en proportion.
    #[serde(default = "default_mass")]
    pub mass: f32,
    /// Côté d'où il se relève ; absent quand il s'est rattrapé sans tomber (calculé).
    #[serde(default)]
    pub lying: Option<Lying>,
    /// Relevés manqués depuis la chute, bloqués par le décor (calculé).
    #[serde(default)]
    pub tries: u32,
    /// Hauteur ajoutée à chaque pied pour passer les marches en se relevant (m, calculé).
    #[serde(default)]
    pub lifts: [f32; 2],
    /// Point du monde d'où sont mesurées les positions ci-dessus : exactes même loin du centre
    /// (calculé).
    #[serde(default, skip_serializing_if = "is_center")]
    pub origin: DVec3,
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
            launch: None,
            tone: 1.0,
            knees: 1.0,
            roll: true,
            rolling: 0.0,
            build: Build::default(),
            rolled_over: false,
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
            mass: default_mass(),
            lying: None,
            tries: 0,
            lifts: [0.0; 2],
            posed: ([0.0; 3], 0.0),
            held: Vec::new(),
            origin: DVec3::ZERO,
        }
    }
}

impl ActiveRagdoll {
    /// Mesure les positions depuis un point proche de `position`. Sans effet pendant une chute :
    /// le corps physique garde son repère.
    pub(crate) fn follow(&mut self, position: DVec3) {
        let origin = se_ecs::local_origin(position);
        if self.state != RagdollState::Standing || origin == self.origin {
            return;
        }
        let shift = (self.origin - origin).as_vec3();
        for p in self.points.iter_mut().chain(&mut self.getup_from) {
            *p = (v3(p) + shift).to_array();
        }
        self.origin = origin;
    }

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
    /// Nouveau lacet (degrés) : il se relève dans l'axe où il est couché.
    pub new_yaw: Option<f32>,
}

/// Simulations en cours, par entité (autorité seulement, jamais répliqué).
#[derive(Resource, Default)]
pub struct RagdollSims(pub HashMap<Entity, RagdollSim>);

/// Vitesse maximale des pas de rattrapage (m/s).
const CATCH_SPEED: f32 = 1.4;
/// Vitesse horizontale au-delà de laquelle des pas ne suffisent plus (m/s, force 1).
const FALL_SPEED: f32 = 1.1;
/// Temps pour prendre appui, avant le geste du relevé (s).
const GETUP_GATHER: f32 = 0.9;
/// Part du geste à partir de laquelle l'animation reprend la main.
const GETUP_END: f32 = 0.86;
/// Écart du bassin (m) à partir duquel un relevé est manqué.
const GETUP_MISS: f32 = 0.2;
/// Rayon d'une cheville, d'une épaule ou de la tête tenue à l'écart du décor (m) : moins que la
/// hauteur de la cheville, pied à plat.
const ANKLE_RADIUS: f32 = 0.04;
/// Hauteur d'un pas fait en se relevant (m).
const STEP_CLEARANCE: f32 = 0.06;
/// Écart d'un pied (m) à partir duquel l'animation reprend sous les pieds.
const GETUP_STRIDE: f32 = 0.2;
/// Écart d'un pied (m) à partir duquel le relevé est à refaire.
const GETUP_FAR: f32 = 0.45;
/// Temps d'attente d'un pied qui n'arrive pas à sa place (s).
const GETUP_WAIT: f32 = 2.5;
/// Retard du corps sur le geste qu'il suit (s).
const GUIDE_LAG: f32 = 0.06;
/// Vitesses maximales d'un membre pendant le relevé (m/s, puis rad/s).
const GUIDE_SPEED: [f32; 2] = [2.5, 9.0];
/// Contacts prévus à l'avance sur cette distance (m) : un membre rapide n'entre pas dans une
/// marche entre deux sous-pas.
const SOFT_CCD: f32 = 0.08;
/// Itérations du solveur ajoutées pour ce corps : quinze os reliés demandent plus qu'une pile de
/// caisses pour tenir leurs butées au moment d'un choc.
const EXTRA_ITERATIONS: usize = 12;
/// Dépassement d'une butée toléré avant de la corriger (degrés).
const LIMIT_SLACK: f32 = 0.5;
/// Points d'un membre où l'on cherche un objet qui l'aurait englouti (part de sa longueur).
const ALONG: [f32; 3] = [0.0, 0.5, 1.0];
/// Distance gardée entre l'axe d'un membre et la surface qu'il vient de franchir (m).
const SKIN: f32 = 0.015;
/// Vitesse sous laquelle un membre est posé (m/s).
const REST_SPEED: f32 = 0.08;
/// Rotation sous laquelle un objet est posé (rad/s).
const REST_SPIN: f32 = 0.3;
/// Durée au sol avant qu'un corps que rien ne pousse s'endorme (s).
const HELD_AWAKE: f32 = 0.5;
/// Vitesse du centre de masse sous laquelle son appui le tient (m/s) : bien moins que ce que la
/// pesanteur donne en un sous-pas à un corps sans appui.
const HELD_SPEED: f32 = 0.03;
/// Écart à sa pose sous lequel un membre d'un corps couché est en place (m, rad).
const IN_PLACE: f32 = 0.002;
const IN_PLACE_TURN: f32 = 0.01;
/// Vitesse sous laquelle le frottement arrête un membre d'un corps couché (m/s).
const CREEP_SPEED: f32 = 0.3;
/// Un corps dont le centre de masse bouge de moins que cela (m)…
const POSED_DRIFT: f32 = 0.05;
/// … pendant ce temps (s) est posé, même si un membre coincé tremble encore.
const POSED_TIME: f32 = 1.0;
/// Vitesse du centre de masse au-delà de laquelle un corps au sol est poussé, porté ou perd son
/// appui (m/s) : le frottement ne le tient plus.
const HOLD_SPEED: f32 = 0.3;
/// Vitesses d'un pied qui se lève par-dessus une marche et qui redescend derrière (m/s).
const FOOT_UP: f32 = 6.0;
const FOOT_DOWN: f32 = 3.0;
/// Passes au plus pour accorder butées et décor avant d'afficher le corps.
const SETTLE_PASSES: usize = 6;
/// Part de sa prise au vent qu'un corps garde une fois couché.
const LYING_AREA: f32 = 0.35;
/// Durée d'immobilité avant d'être considéré au sol (s).
const REST_TIME: f32 = 0.4;
/// Au-delà, un corps qui n'arrive pas à s'immobiliser (sur un objet qui bouge) se relève (s).
const FALL_LIMIT: f32 = 8.0;
/// Durée au sol avant de guetter un appui qui cède (s) : la physique vient de s'y arrêter.
const SLIP_WATCH: f32 = 0.1;
/// Durée du retour à l'animation après s'être rattrapé (s).
const RECOVER_TIME: f32 = 1.0;
/// Fréquence des sous-pas de la physique tant qu'un corps est simulé (Hz).
const SUBSTEP_RATE: f32 = 120.0;
/// Morceau de décor du sol de repli (scène sans aucun sol sous le personnage).
const FALLBACK_GROUND: u64 = u64::MAX;
/// Profondeur (m) à laquelle un sol est cherché.
const GROUND_DEPTH: f32 = 200.0;
/// Part de la hauteur du bassin que des jambes tendues rattrapent encore (une marche).
const LEG_REACH: f32 = 0.3;
/// Freinage par les appuis pendant la titubation (m/s²).
const STEP_BRAKE: f32 = 2.2;

/// `true` au centre du monde : rien à enregistrer.
pub(crate) fn is_center(origin: &DVec3) -> bool {
    *origin == DVec3::ZERO
}

/// Sol et murs vus par le corps de `entity`, mesurés depuis `origin`.
fn solid(entity: Entity, origin: DVec3) -> QueryFilter3d {
    QueryFilter3d::solid_ground()
        .excluding(entity)
        .measured_from(origin)
}

/// Place libre la plus proche de `at`. Trop à l'étroit entre un mur et une caisse, c'est la caisse
/// qui cède : elle peut bouger, pas le mur.
fn clear_of(
    physics: &Physics3d,
    shape: &ColliderShape3d,
    (at, facing): (Vec3, Quat),
    walkable_y: f32,
    filter: &QueryFilter3d,
) -> Vec3 {
    let free = physics.push_out(shape, at, facing, walkable_y, filter);
    let walls = QueryFilter3d {
        fixed_only: true,
        ..*filter
    };
    physics.push_out(shape, free, facing, walkable_y, &walls)
}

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

/// Rôle anatomique d'un os : forme du solide et amplitudes de l'articulation avec son parent.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Role {
    Pelvis,
    Spine,
    Neck,
    Hip(f32),
    Knee,
    Ankle(f32),
    Shoulder(f32),
    Elbow,
    Wrist(f32),
    /// Squelette inconnu : rotule ±45°.
    Generic,
}

impl Role {
    /// `side` : signe de X au repos.
    fn of(name: &str, side: f32) -> Option<Self> {
        let base = name.split('.').next().unwrap_or(name);
        Some(match base {
            "bassin" => Self::Pelvis,
            "torse" => Self::Spine,
            "tete" => Self::Neck,
            "cuisse" => Self::Hip(side),
            "tibia" => Self::Knee,
            "pied" => Self::Ankle(side),
            "bras" => Self::Shoulder(side),
            "avant-bras" => Self::Elbow,
            "main" => Self::Wrist(side),
            _ => return None,
        })
    }

    fn part(self) -> Option<BodyPart> {
        Some(match self {
            Self::Pelvis => BodyPart::Pelvis,
            Self::Spine => BodyPart::Torso,
            Self::Neck => BodyPart::Head,
            Self::Hip(_) => BodyPart::Thigh,
            Self::Knee => BodyPart::Shank,
            Self::Ankle(_) => BodyPart::Foot,
            Self::Shoulder(_) => BodyPart::UpperArm,
            Self::Elbow => BodyPart::Forearm,
            Self::Wrist(_) => BodyPart::Hand,
            Self::Generic => return None,
        })
    }

    /// Butées (degrés) autour de X, Y et Z, voir [`joints::joint_limits`].
    fn limits(self) -> [[f32; 2]; 3] {
        let side = match self {
            Self::Hip(s) | Self::Ankle(s) | Self::Shoulder(s) | Self::Wrist(s) => s,
            _ => 1.0,
        };
        self.part()
            .and_then(|part| joints::joint_limits(part, side))
            .unwrap_or([[-45.0, 45.0]; 3])
    }

    /// Charnière : seul X est libre.
    fn is_hinge(self) -> bool {
        matches!(self, Self::Knee | Self::Elbow)
    }

    fn is_leg(self) -> bool {
        matches!(self, Self::Hip(_) | Self::Knee | Self::Ankle(_))
    }

    fn is_arm(self) -> bool {
        matches!(self, Self::Shoulder(_) | Self::Elbow | Self::Wrist(_))
    }
}

/// Forme du solide d'un os, en coordonnées monde de la pose de repos.
#[derive(Debug, Clone, Copy)]
enum Shape {
    Capsule(Vec3, Vec3, f32),
    Cuboid(Vec3, Vec3),
    Ball(Vec3, f32),
    /// Boîte aux bords ronds, tournée : centre, demi-tailles arrondi compris, rotation, arrondi.
    Rounded(Vec3, Vec3, Quat, f32),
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
    /// Bout de l'os dans le repère du solide.
    tip: Vec3,
    mass: f32,
    /// Centre de masse au repos (repère du modèle).
    center: Vec3,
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
    /// Point du monde d'où toutes les positions sont mesurées ([`ActiveRagdoll::origin`]).
    origin: DVec3,
    parts: Vec<Part>,
    /// Chair de chaque os, dans le même ordre.
    pads: Vec<Pad>,
    /// Indice dans `parts` de chaque nœud du squelette.
    of_node: Vec<Option<usize>>,
    total_mass: f32,
    /// Chocs reçus depuis que ce corps existe.
    felt: Mutex<Felt>,
}

/// Temps de lissage du couple des muscles (s).
const TORQUE_TIME: f32 = 0.02;

/// Résistance de la chair et mesure de ce que le corps reçoit.
#[derive(Default)]
struct Felt {
    impulses: Impulses,
    trace: ImpactTrace,
    /// Couple lissé de chaque articulation, dans l'ordre des os (N·m), et son raidissement.
    torques: Vec<(Vec3, f32)>,
    /// Lu d'avance pour le sous-pas en cours : le corps n'a rien à corriger ([`Rig::is_settled`]).
    settled: bool,
    /// Le corps dormait au début du dernier sous-pas.
    slept: bool,
    /// Le dernier sous-pas a écarté un objet du décor.
    pushed_object: bool,
}

/// Masse, centre et inertie d'un membre dans le repère de son os.
fn segment_mass(
    skeleton: &Skeleton,
    rest: &[Mat4],
    node: usize,
    part: BodyPart,
    body_mass: f32,
) -> (Vec3, rp::MassProperties) {
    let segment = part.segment();
    let [a, b] = joints::segment_axis(skeleton, rest, node, part);
    let mass = segment.mass * body_mass;
    let length = a.distance(b);
    let inertia = segment.gyration.map(|g| mass * (g * length).powi(2));
    // Au repos : [avant-arrière, latéral, long du membre], donc Z, X et Y, sauf le pied, couché
    // le long de Z.
    let around = if part == BodyPart::Foot {
        Vec3::new(inertia[1], inertia[0], inertia[2])
    } else {
        Vec3::new(inertia[1], inertia[2], inertia[0])
    };
    let center = a.lerp(b, segment.center);
    let local = rest[node].inverse().transform_point3(center);
    let axes = rotation(&rest[node]).inverse();
    (
        center,
        rp::MassProperties::with_principal_inertia_frame(
            rv(local),
            mass.into(),
            rv(around),
            rq(axes),
        ),
    )
}

/// Collider d'un os : couche « ragdoll », sans contact avec les autres os du même
/// personnage ni avec sa capsule (même entité).
fn bone_collider(entity: Entity, shape: rp::ColliderBuilder, flesh: f32) -> rp::ColliderBuilder {
    shape
        .friction(0.8)
        .restitution(0.0)
        .collision_groups(CollisionMask::ALL.groups(CollisionLayer::Ragdoll))
        .active_hooks(
            rp::ActiveHooks::FILTER_CONTACT_PAIRS | rp::ActiveHooks::MODIFY_SOLVER_CONTACTS,
        )
        .user_data(with_flesh(entity, flesh))
}

/// Forme d'un os d'après la peau du modèle : le corps physique a la taille du personnage.
fn fitted_shape(skin: &BoneSkin, skeleton: &Skeleton, rest: &[Mat4]) -> Shape {
    let frame = rest[skin.node] * Mat4::from(skin.to_chart.inverse());
    let at = |x: f32, y: f32, z: f32| frame.transform_point3(Vec3::new(x, y, z));
    let turn = rotation(&frame);
    let full = skin.length;
    match skin.part {
        BodyPart::Torso | BodyPart::Pelvis | BodyPart::Hand | BodyPart::Foot => {
            let g = skin.girth(0.1, 0.9);
            let thin = g.half.min_element().min(full * 0.5);
            // Une semelle est plate jusqu'aux bords.
            let border = match skin.part {
                BodyPart::Foot => 0.0,
                _ => 0.9,
            } * thin;
            Shape::Rounded(
                at(g.center.x, g.center.y, full * 0.5),
                g.half.extend(full * 0.5),
                turn,
                border,
            )
        }
        BodyPart::Head => {
            let g = skin.girth(0.2, 0.8);
            let radius = (g.half.x * g.half.y).sqrt().min(full * 0.5);
            Shape::Capsule(
                at(g.center.x, g.center.y, radius),
                at(g.center.x, g.center.y, (full - radius).max(radius + 1e-3)),
                radius,
            )
        }
        // Jusqu'aux articulations : un coude ou un genou plié touche aussi le décor.
        part => {
            let g = skin.girth(0.2, 0.8);
            let [a, b] = joints::segment_axis(skeleton, rest, skin.node, part);
            Shape::Capsule(a, b, (g.half.x * g.half.y).sqrt())
        }
    }
}

fn shape_of(role: Role, node: usize, skeleton: &Skeleton, rest: &[Mat4]) -> Shape {
    if let (Some(_), Some(skin)) = (
        role.part(),
        skeleton.body.as_deref().and_then(|b| b.of_node(node)),
    ) {
        return fitted_shape(skin, skeleton, rest);
    }
    let pos = |i: usize| rest[i].w_axis.truncate();
    let p = pos(node);
    let child = skeleton
        .nodes
        .iter()
        .position(|n| n.parent == Some(node))
        .map(pos);
    let capsule = |r: f32| {
        let end = child.unwrap_or(p + Vec3::NEG_Y * 0.2);
        // Jusqu'aux articulations : une épaule ou un genou plié touche aussi le décor.
        Shape::Capsule(p, end, r)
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
        Role::Ankle(_) => Shape::Cuboid(
            p + Vec3::new(0.0, -0.045, -0.06),
            Vec3::new(0.05, 0.035, 0.11),
        ),
        Role::Shoulder(_) => capsule(0.05),
        Role::Elbow => capsule(0.045),
        Role::Wrist(_) => Shape::Ball(p + Vec3::NEG_Y * 0.07, 0.05),
        Role::Generic => capsule(0.05),
    }
}

impl RagdollSim {
    /// Oublie ce corps après la remise à neuf du monde physique : ses os n'y sont plus, mais le
    /// sol de secours, si.
    pub(crate) fn forget(&self, physics: &mut Physics3d) {
        if self.is_alive(physics) {
            self.remove(physics);
        } else {
            physics.remove_static(self.0.entity, FALLBACK_GROUND);
        }
    }

    /// Chocs reçus et vitesse du bassin depuis que ce corps est livré à la physique.
    #[must_use]
    pub fn trace(&self) -> ImpactTrace {
        self.0.felt().trace.clone()
    }

    /// Couple que donnent les muscles à chaque articulation, lissé sur quelques centièmes de
    /// seconde.
    #[must_use]
    pub fn torques(&self) -> Vec<JointTorque> {
        let felt = self.0.felt();
        (self.0.parts.iter().zip(&felt.torques))
            .filter_map(|(part, (torque, brace))| {
                Some(JointTorque {
                    part: part.role.part()?,
                    side: if part.role.part()?.is_paired() {
                        part.center.x.signum()
                    } else {
                        0.0
                    },
                    torque: *torque,
                    brace: *brace,
                })
            })
            .collect()
    }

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
        (entity, origin): (Entity, DVec3),
        skeleton: &Skeleton,
        globals: &[Mat4],
        velocities: &[Vec3],
        feet_y: f32,
        (body_mass, build): (f32, Build),
    ) -> Option<Self> {
        let n = skeleton.nodes.len();
        if globals.len() != n {
            return None;
        }
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let named = skeleton.node_index("bassin").is_some();
        // Du plus haut point, au milieu du corps : couché, un coin de sa boîte peut dépasser du sol.
        let places = || globals.iter().map(|g| g.w_axis.truncate());
        let top = places().map(|p| p.y).fold(f32::MIN, f32::max);
        let start = (places().sum::<Vec3>() / n as f32).with_y(top);
        let filter = solid(entity, origin);
        if physics.ground_below(start, GROUND_DEPTH, &filter).is_none() {
            // Scène sans sol solide : un plancher à hauteur des pieds, comme à l'écran.
            let floor = StaticCollider3d::new(
                StaticShape3d::Box {
                    half_extents: Vec3::new(20.0, 0.5, 20.0),
                },
                origin + Vec3::new(start.x, feet_y - 0.5, start.z).as_dvec3(),
                CollisionLayer::Terrain,
            );
            // Une boîte valide n'est jamais refusée ; sans elle, le corps tomberait.
            let _ = physics.insert_static(entity, FALLBACK_GROUND, &floor);
        }
        let world = physics.rapier_mut();
        let mut parts: Vec<Part> = Vec::new();
        let mut pads: Vec<Pad> = Vec::new();
        let mut of_node = vec![None; n];
        for (i, node) in skeleton.nodes.iter().enumerate() {
            let role = if named {
                match Role::of(&node.name, position(&rest[i]).x.signum()) {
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
                Shape::Rounded(c, h, turn, border) => {
                    let core = (h - Vec3::splat(border)).max(Vec3::splat(1e-3));
                    let [x, y, z] = core.to_array().map(f64::from);
                    if border > 0.0 {
                        rp::ColliderBuilder::round_cuboid(x, y, z, border.into())
                    } else {
                        rp::ColliderBuilder::cuboid(x, y, z)
                    }
                    .position(pose(to_local(c), rest_rot.inverse() * turn))
                }
            };
            let softness = role.part().map_or(
                Softness {
                    depth: 0.0,
                    stiffness: 0.0,
                },
                |part| Softness::of(part).scaled(build.fat, build.firm),
            );
            let collider = bone_collider(entity, collider, softness.depth);
            // Os inconnu : la densité moyenne du corps sur le volume du solide.
            let table = role
                .part()
                .map(|part| segment_mass(skeleton, &rest, i, part, body_mass));
            let collider = collider.density(if table.is_some() { 0.0 } else { 985.0 });
            let tip = match shape_of(role, i, skeleton, &rest) {
                Shape::Capsule(_, end, _) => end,
                Shape::Ball(center, _) => center,
                Shape::Cuboid(center, half) if role == Role::Spine => center + Vec3::Y * half.y,
                Shape::Cuboid(center, _) => center,
                Shape::Rounded(center, half, turn, _) => match role {
                    // Vers le haut du torse ; le relevé d'une main ou d'un pied va vers son bout.
                    Role::Spine => center + (turn * Vec3::Z).abs() * half.z,
                    _ => center,
                },
            };
            let (_, rot, pos) = globals[i].to_scale_rotation_translation();
            let vel = velocities.get(i).copied().unwrap_or(Vec3::ZERO);
            let mut body = rp::RigidBodyBuilder::dynamic()
                .pose(pose_at(origin + pos.as_dvec3(), rot.normalize()))
                .linvel(rv(vel))
                .ccd_enabled(true)
                .soft_ccd_prediction(SOFT_CCD.into())
                .additional_solver_iterations(EXTRA_ITERATIONS)
                .user_data(u128::from(entity.to_bits()));
            if let Some((_, mass)) = table {
                body = body.additional_mass_properties(mass);
            }
            let (handle, inserted) = world.insert(body.build(), collider);
            let center = table.map_or_else(
                || rest_pos + rest_rot * to_local_center(world, inserted),
                |(center, _)| center,
            );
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
            if let Some(b) = world.bodies.get_mut(handle) {
                b.recompute_mass_properties_from_colliders(&world.colliders);
            }
            let mass = world.bodies.get(handle).map_or(1.0, |b| b.mass() as f32);
            of_node[i] = Some(parts.len());
            pads.push(Pad {
                body: handle,
                collider: inserted,
                stiffness: softness.stiffness * body_mass / BODY_MASS,
            });
            parts.push(Part {
                node: i,
                role,
                body: handle,
                parent,
                inertia: 0.0,
                axis,
                tip: to_local(tip),
                mass,
                center,
                joint: None,
                rest_rot,
                parent_rest_rot: Quat::IDENTITY,
            });
            // Articulation anatomique : repère = axes monde du repos, placé sur le nœud.
            if let Some(k) = parent {
                let pnode = parts[k].node;
                let (_, prot, ppos) = rest[pnode].to_scale_rotation_translation();
                let limits = role.limits().map(|l| l.map(|a| f64::from(a.to_radians())));
                let locked = if role.is_hinge() {
                    rp::JointAxesMask::LOCKED_REVOLUTE_AXES
                } else {
                    rp::JointAxesMask::LOCKED_SPHERICAL_AXES
                };
                let mut joint = rp::GenericJointBuilder::new(locked)
                    .local_frame1(pose(prot.inverse() * (rest_pos - ppos), prot.inverse()))
                    .local_frame2(pose(Vec3::ZERO, rest_rot.inverse()))
                    .contacts_enabled(false)
                    .staged()
                    .limits(rp::JointAxis::AngX, limits[0]);
                if !role.is_hinge() {
                    joint = joint
                        .limits(rp::JointAxis::AngY, limits[1])
                        .limits(rp::JointAxis::AngZ, limits[2]);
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
                        let c = parts[j].center;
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
            origin,
            parts,
            pads,
            of_node,
            total_mass,
            felt: Mutex::default(),
        })))
    }
}

impl Rig {
    fn felt(&self) -> std::sync::MutexGuard<'_, Felt> {
        self.felt.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Relève les chocs du sous-pas qui vient de finir.
    fn feel(&self, world: &rp::PhysicsWorld, h: f32) {
        let mut felt = self.felt();
        if let Some(sample) = felt.impulses.measure(world, &self.pads, h) {
            felt.trace.push(sample);
        } else if felt.slept {
            // Réveillé pendant le sous-pas où il dormait : cet élan aussi lui a été donné.
            felt.trace.correct(self.momentum(world));
        }
        felt.slept = false;
        // Le solveur garde l'impulsion de chaque moteur pendant son dernier petit pas, vue du
        // membre porteur : de signe contraire au couple reçu par le membre porté.
        let steps = world.integration_parameters.num_solver_iterations.max(1) as f32;
        let k = 1.0 - (-h / TORQUE_TIME).exp();
        felt.torques.resize(self.parts.len(), (Vec3::ZERO, 0.0));
        for (part, felt) in self.parts.iter().zip(&mut felt.torques) {
            let Some(joint) = part.joint.and_then(|j| world.impulse_joints.get(j)) else {
                continue;
            };
            let motors = &joint.data.motors;
            let push = [3, 4, 5].map(|axis| motors[axis].impulse as f32);
            felt.0 += (Vec3::from(push) * -steps / h - felt.0) * k;
            let hertz = (motors[3].stiffness as f32).sqrt() / std::f32::consts::TAU;
            felt.1 += (muscles::brace(hertz) - felt.1) * k;
        }
    }

    /// [`Rig::feel`] d'un corps endormi : son élan ne change pas, il reçoit donc de son appui
    /// l'exact contraire de son poids, plus `stopped`, l'élan qui l'a arrêté.
    fn feel_asleep(&self, world: &rp::PhysicsWorld, h: f32, stopped: Vec3) {
        let mass: f32 = self.parts.iter().map(|p| p.mass).sum();
        let mut felt = self.felt();
        felt.slept = true;
        felt.trace.push(ImpactSample {
            dt: h,
            impulse: gv(world.gravity) * -mass * h + stopped,
            ..ImpactSample::default()
        });
    }

    /// Lit d'avance ce que le sous-pas à venir va demander, sans rien changer au monde : tous les
    /// corps regardent en même temps.
    fn look(&self, world: &rp::PhysicsWorld, h: f32) {
        if self.sleeps(world) {
            self.forget_look();
            return;
        }
        let settled = self.is_settled(world);
        let mut felt = self.felt();
        felt.impulses.look(world, &self.pads, h);
        felt.settled = settled;
    }

    fn forget_look(&self) {
        let mut felt = self.felt();
        felt.impulses.forget_look();
        felt.settled = false;
    }

    fn pushed_object(&self) -> bool {
        self.felt().pushed_object
    }

    /// [`Rig::settle`] avant un sous-pas, sauf si [`Rig::look`] a vu qu'il ne changerait rien.
    fn settle_looked(&self, world: &mut rp::PhysicsWorld) {
        let known = {
            let mut felt = self.felt();
            felt.pushed_object = false;
            std::mem::take(&mut felt.settled)
        };
        if !known {
            self.settle(world);
            let mut felt = self.felt();
            if felt.pushed_object {
                felt.impulses.forget_look();
            }
        }
    }

    /// Les mains et les pieds entretiennent la rotation d'une roulade autour de `axis`, tant que
    /// le corps touche quelque chose. L'élan du corps entier n'en change pas.
    fn keep_rolling(&self, world: &mut rp::PhysicsWorld, axis: Vec3, h: f32) {
        if !self.felt().trace.touches() {
            return;
        }
        let (center, speed) = self.center_of_mass(world);
        let (mut turning, mut inertia) = (0.0, 0.0);
        for (k, part) in self.parts.iter().enumerate() {
            if let Some(b) = self.body(world, k) {
                let arm = self.near(b.center_of_mass()) - center;
                turning += part.mass * arm.cross(gv(b.linvel()) - speed).dot(axis);
                inertia += part.mass * axis.cross(arm).length_squared();
            }
        }
        let [wanted, force] = ROLL_SPIN;
        let gain = (wanted - turning / inertia.max(0.1)).clamp(0.0, force * h);
        for k in 0..self.parts.len() {
            if let Some(b) = self.body_mut(world, k) {
                let arm = self.near(b.center_of_mass()) - center;
                b.set_linvel(b.linvel() + rv(axis.cross(arm) * gain), true);
                b.set_angvel(b.angvel() + rv(axis * gain), true);
            }
        }
    }

    /// Quantité de mouvement du corps.
    fn momentum(&self, world: &rp::PhysicsWorld) -> Vec3 {
        (0..self.parts.len())
            .filter_map(|k| self.body(world, k))
            .map(|b| gv(b.linvel() * b.mass()))
            .sum()
    }

    /// Exécute `act`, un appui sur le décor qui agit sur les vitesses, et compte l'élan qu'il
    /// donne comme venu du sol.
    fn supported<R>(
        &self,
        world: &mut rp::PhysicsWorld,
        act: impl FnOnce(&Self, &mut rp::PhysicsWorld) -> R,
    ) -> R {
        let before = self.momentum(world);
        let result = act(self, world);
        self.felt().impulses.add(self.momentum(world) - before);
        result
    }

    /// La chair résiste à ce qui l'écrase.
    fn press(&self, world: &mut rp::PhysicsWorld, h: f32) {
        self.felt().impulses.press(world, &self.pads, h);
    }

    /// Place `p` du monde physique, dans le repère du corps.
    fn near(&self, p: rp::Vector) -> Vec3 {
        (from_exact(p) - self.origin).as_vec3()
    }

    /// Contraire de [`Self::near`].
    fn far(&self, p: Vec3) -> rp::Vector {
        exact(self.origin + p.as_dvec3())
    }

    fn far_pose(&self, p: Vec3, q: Quat) -> rp::Pose {
        pose_at(self.origin + p.as_dvec3(), q)
    }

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

    /// Pousse chaque membre par la loi de la traînée. `area` : surface de traînée par kilo
    /// (m²/kg), la même pour tous les membres.
    fn blow(&self, world: &mut rp::PhysicsWorld, air: Vec3, area: f32, dt: f32) {
        for k in 0..self.parts.len() {
            if let Some(b) = self.body_mut(world, k) {
                let v = gv(b.linvel());
                let flow = air - v;
                let rate = 0.5 * se_wind::AIR_DENSITY * area * flow.length() * dt;
                // Pas implicite : un corps léger prend la vitesse du vent sans la dépasser.
                b.set_linvel(rv(v + flow * (rate / (1.0 + rate))), true);
            }
        }
    }

    /// Donne au corps entier l'élan de `launch` ; renvoie la vitesse de son centre de masse.
    fn launch(&self, world: &mut rp::PhysicsWorld, launch: &Launch) -> Vec3 {
        let (center, _) = self.center_of_mass(world);
        let (go, spin) = (Vec3::from(launch.velocity), Vec3::from(launch.spin));
        for k in 0..self.parts.len() {
            let at = self
                .body(world, k)
                .map_or(center, |b| self.near(b.center_of_mass()));
            if let Some(b) = self.body_mut(world, k) {
                b.set_linvel(b.linvel() + rv(go + spin.cross(at - center)), true);
                b.set_angvel(b.angvel() + rv(spin), true);
            }
        }
        self.center_of_mass(world).1
    }

    fn part_pose(&self, world: &rp::PhysicsWorld, k: usize) -> (Vec3, Quat) {
        self.body(world, k)
            .map_or((Vec3::ZERO, Quat::IDENTITY), |b| {
                (self.near(b.translation()), gq(*b.rotation()).normalize())
            })
    }

    fn pelvis_position(&self, world: &rp::PhysicsWorld) -> Vec3 {
        self.part_pose(world, 0).0
    }

    /// Vitesse du membre le plus rapide (m/s).
    fn fastest(&self, world: &rp::PhysicsWorld) -> f32 {
        (0..self.parts.len())
            .filter_map(|k| Some(gv(self.body(world, k)?.linvel()).length()))
            .fold(0.0, f32::max)
    }

    /// Centre de masse et vitesse du centre de masse.
    fn center_of_mass(&self, world: &rp::PhysicsWorld) -> (Vec3, Vec3) {
        let mut c = Vec3::ZERO;
        let mut v = Vec3::ZERO;
        for k in 0..self.parts.len() {
            if let Some(b) = self.body(world, k) {
                c += self.near(b.center_of_mass()) * self.parts[k].mass;
                v += gv(b.linvel()) * self.parts[k].mass;
            }
        }
        let m = self.total_mass.max(1e-3);
        (c / m, v / m)
    }

    /// Os `k` au-delà de sa butée : son parent, et la rotation qui l'y ramène.
    fn over_limit(&self, world: &rp::PhysicsWorld, k: usize) -> Option<(usize, Quat)> {
        let part = &self.parts[k];
        let up = part.parent?;
        part.role.part()?;
        let parent = self.part_pose(world, up).1 * part.parent_rest_rot.inverse();
        let turned = self.part_pose(world, k).1 * part.rest_rot.inverse();
        let angles = joints::joint_angles(parent, turned);
        let kept = joints::clamp_joint(angles, part.role.limits(), LIMIT_SLACK)?;
        Some((up, (parent * kept * turned.inverse()).normalize()))
    }

    /// Butées osseuses. Celles du solveur sont des ressorts très raides, qu'un choc sur un
    /// membre léger dépasse un instant : le membre (et ce qu'il porte) revient sur sa butée et
    /// perd la vitesse qui l'y enfonçait. Le centre de masse du corps ne bouge pas.
    fn hold_limits(&self, world: &mut rp::PhysicsWorld) -> bool {
        let mut moved = Vec3::ZERO;
        let mut changed = false;
        for k in 0..self.parts.len() {
            let Some((up, fix)) = self.over_limit(world, k) else {
                continue;
            };
            let joint = self.part_pose(world, k).0;
            changed = true;
            let back = rotation_vector(Quat::IDENTITY, fix).normalize_or_zero();
            let spin = |k: usize| self.body(world, k).map_or(Vec3::ZERO, |b| gv(b.angvel()));
            let into = (spin(k) - spin(up)).dot(back).min(0.0);
            for j in k..self.parts.len() {
                if !self.carried_by(j, k) {
                    continue;
                }
                let mass = self.parts[j].mass;
                let Some(b) = self.body_mut(world, j) else {
                    continue;
                };
                let (center, at) = (self.near(b.center_of_mass()), self.near(b.translation()));
                let to = joint + fix * (at - joint);
                let rot = (fix * gq(*b.rotation())).normalize();
                b.set_position(self.far_pose(to, rot), true);
                moved += (joint + fix * (center - joint) - center) * mass;
                if j == k {
                    let w = gv(b.angvel()) - back * into;
                    b.set_angvel(rv(w), true);
                }
            }
        }
        if moved != Vec3::ZERO {
            let shift = moved / self.total_mass.max(1e-3);
            for k in 0..self.parts.len() {
                if let Some(b) = self.body_mut(world, k) {
                    let at = self.near(b.translation()) - shift;
                    b.set_translation(self.far(at), true);
                }
            }
        }
        changed
    }

    /// Position et rotation de chaque membre.
    fn poses(&self, world: &rp::PhysicsWorld) -> Vec<([f32; 3], [f32; 4])> {
        (0..self.parts.len())
            .filter_map(|k| self.body(world, k))
            .map(|b| {
                (
                    self.near(b.translation()).to_array(),
                    gq(*b.rotation()).to_array(),
                )
            })
            .collect()
    }

    /// `true` si la physique a endormi tous les membres.
    fn sleeps(&self, world: &rp::PhysicsWorld) -> bool {
        (0..self.parts.len()).all(|k| self.body(world, k).is_some_and(rp::RigidBody::is_sleeping))
    }

    /// `true` si rien de ce que le corps touche ne bouge : décor, objets posés, autres corps couchés.
    fn is_left_alone(&self, world: &rp::PhysicsWorld) -> bool {
        self.pads.iter().all(|pad| {
            world.contact_pairs_with(pad.collider).all(|pair| {
                let other = if pair.collider1 == pad.collider {
                    pair.collider2
                } else {
                    pair.collider1
                };
                (world.colliders.get(other))
                    .and_then(rp::Collider::parent)
                    .and_then(|b| world.bodies.get(b))
                    .is_none_or(|b| {
                        let (speed, spin) = (gv(b.linvel()).length(), gv(b.angvel()).length());
                        // Un membre couché contre un autre frémit tant qu'aucun des deux ne dort.
                        let limb = flesh_depth(&world.colliders[other]) > 0.0;
                        b.is_fixed()
                            || b.is_sleeping()
                            || speed < REST_SPEED && spin < REST_SPIN
                            || limb && speed < HOLD_SPEED
                    })
            })
        })
    }

    /// Endort un corps couché que rien ne pousse, là où il est : le remettre d'abord dans sa pose
    /// exacte, à moins d'un millimètre de là d'habitude, le réveillerait aussitôt.
    fn falls_asleep(&self, world: &mut rp::PhysicsWorld) -> bool {
        if self.center_of_mass(world).1.length() >= HELD_SPEED || !self.is_left_alone(world) {
            return false;
        }
        for k in 0..self.parts.len() {
            if let Some(b) = self.body_mut(world, k) {
                b.sleep();
            }
        }
        // Au réveil, les impulsions gardées par les contacts seront celles d'avant.
        self.felt().impulses.pause();
        true
    }

    /// Remet chaque membre à la pose donnée par [`Rig::poses`], sans vitesse.
    fn put_back(&self, world: &mut rp::PhysicsWorld, poses: &[([f32; 3], [f32; 4])]) {
        for (k, (at, turn)) in poses.iter().enumerate() {
            if let Some(b) = self.body_mut(world, k) {
                let pose = self.far_pose(v3(at), q4(turn));
                // Déjà en place : le reposer au cheveu près relancerait ses contacts, et ceux de
                // ses voisins couchés, qui ne s'endormiraient jamais.
                let off = pose.inverse() * *b.position();
                if off.translation.length() > IN_PLACE as rp::Real
                    || off.rotation.to_scaled_axis().length() > IN_PLACE_TURN as rp::Real
                {
                    b.set_position(pose, true);
                }
                b.set_linvel(rv(Vec3::ZERO), true);
                b.set_angvel(rv(Vec3::ZERO), true);
            }
        }
    }

    /// Freine tous les membres : leurs vitesses sont multipliées par `kept`.
    fn damp(&self, world: &mut rp::PhysicsWorld, kept: f32) {
        for k in 0..self.parts.len() {
            if let Some(b) = self.body_mut(world, k) {
                let (v, w) = (gv(b.linvel()), gv(b.angvel()));
                b.set_linvel(rv(v * kept), true);
                b.set_angvel(rv(w * kept), true);
            }
        }
    }

    /// Retire à un corps couché ses vitesses de glissement, comme le frottement d'un tissu.
    fn hold_still(&self, world: &mut rp::PhysicsWorld) {
        for k in 0..self.parts.len() {
            if let Some(b) = self.body_mut(world, k) {
                let (v, w) = (gv(b.linvel()), gv(b.angvel()));
                if v.length() < CREEP_SPEED {
                    b.set_linvel(rv(v * 0.1), true);
                    b.set_angvel(rv(w * 0.1), true);
                }
            }
        }
    }

    /// Remet le corps dans ce qu'un corps permet : articulations dans leurs butées, membres hors
    /// du décor. `true` s'il a fallu corriger.
    fn settle(&self, world: &mut rp::PhysicsWorld) -> bool {
        let bent = self.clear_scenery(world, true);
        let held = self.hold_limits(world);
        let shifted = self.clear_scenery(world, false);
        let parted = self.part_from_objects(world);
        bent || held || shifted || parted
    }

    /// Un membre peut rester enfoncé dans un objet qui bouge : pour en sortir, il devrait plier
    /// au-delà de sa butée. Le corps et l'objet s'écartent alors, chacun selon son poids : leur
    /// centre de gravité commun ne bouge pas.
    fn part_from_objects(&self, world: &mut rp::PhysicsWorld) -> bool {
        let filter = solid(self.entity, self.origin);
        let mut changed = false;
        for (k, part) in self.parts.iter().enumerate() {
            for along in ALONG {
                let (joint, turn) = self.part_pose(world, k);
                let at = joint + turn * part.tip * along;
                let Some((object, out)) = sunk_in(world, at, &filter) else {
                    continue;
                };
                let out = out + out.normalize_or_zero() * (SKIN * 0.5);
                let Some(body) = world.bodies.get_mut(object) else {
                    continue;
                };
                let share = body.mass() as f32 / (body.mass() as f32 + self.total_mass);
                let place = from_exact(body.translation()) - (out * (1.0 - share)).as_dvec3();
                body.set_translation(exact(place), true);
                // Les recherches suivantes du même pas doivent voir l'objet à sa nouvelle place.
                let (pose, colliders) = (*body.position(), body.colliders().to_vec());
                for handle in colliders {
                    if let Some(c) = world.colliders.get_mut(handle)
                        && let Some(local) = c.position_wrt_parent().copied()
                    {
                        c.set_position(pose * local);
                    }
                }
                self.shift(world, out * share);
                self.felt().pushed_object = true;
                changed = true;
            }
        }
        changed
    }

    /// `true` si [`Rig::settle`] ne changerait rien : mêmes questions, sans toucher au monde.
    fn is_settled(&self, world: &rp::PhysicsWorld) -> bool {
        let all = solid(self.entity, self.origin);
        let fixed = QueryFilter3d {
            fixed_only: true,
            ..all
        };
        self.parts.iter().enumerate().all(|(k, part)| {
            let (joint, turn) = self.part_pose(world, k);
            let tip = joint + turn * part.tip;
            self.over_limit(world, k).is_none()
                && self.trunk_of(k).is_none_or(|up| {
                    crossed(world, self.part_pose(world, up).0, joint, &fixed).is_none()
                })
                && crossed(world, joint, tip, &all).is_none()
                && crossed(world, joint, tip, &fixed).is_none()
                && ALONG
                    .iter()
                    .all(|along| sunk_in(world, joint + turn * part.tip * *along, &all).is_none())
        })
    }

    /// Hanches et épaules sont écartées de l'axe du tronc : le tronc qui porte l'os `k`.
    fn trunk_of(&self, k: usize) -> Option<usize> {
        self.parts[k]
            .parent
            .filter(|&up| matches!(self.parts[up].role, Role::Pelvis | Role::Spine))
    }

    /// Un membre léger coincé sous tout le poids du corps finit par être enfoncé dans une marche :
    /// le solveur partage mal un choc entre 0,5 kg et 70 kg. Quand l'axe d'un membre franchit une
    /// surface, il ressort par où il est entré : il plie d'abord à son articulation (`bend`),
    /// puis c'est le corps entier qui recule.
    fn clear_scenery(&self, world: &mut rp::PhysicsWorld, bend: bool) -> bool {
        let mut changed = false;
        // Un membre plie aussi contre une caisse qui bouge ; le corps entier, lui, ne recule que
        // devant ce qui est fixe.
        let filter = QueryFilter3d {
            fixed_only: !bend,
            ..solid(self.entity, self.origin)
        };
        for (k, part) in self.parts.iter().enumerate() {
            let (joint, turn) = self.part_pose(world, k);
            // Du tronc à l'articulation.
            if let (Some(up), false) = (self.trunk_of(k), bend) {
                let from = self.part_pose(world, up).0;
                if let Some((out, _)) = crossed(world, from, joint, &filter) {
                    self.shift(world, out);
                    changed = true;
                }
            }
            let joint = if bend {
                joint
            } else {
                self.part_pose(world, k).0
            };
            let tip = joint + turn * part.tip;
            let Some((out, normal)) = crossed(world, joint, tip, &filter) else {
                continue;
            };
            changed = true;
            if bend && part.parent.is_some() {
                let (from, to) = (tip - joint, tip + out - joint);
                let (Some(from), Some(to)) = (from.try_normalize(), to.try_normalize()) else {
                    continue;
                };
                let fix = Quat::from_rotation_arc(from, to);
                for j in k..self.parts.len() {
                    if self.carried_by(j, k)
                        && let Some(b) = self.body_mut(world, j)
                    {
                        let at = joint + fix * (self.near(b.translation()) - joint);
                        b.set_position(
                            self.far_pose(at, (fix * gq(*b.rotation())).normalize()),
                            true,
                        );
                    }
                }
            } else {
                self.shift(world, out);
            }
            if let Some(b) = self.body_mut(world, k) {
                let v = gv(b.linvel());
                b.set_linvel(rv(v - normal * v.dot(normal).min(0.0)), true);
            }
        }
        changed
    }

    /// Déplace tout le corps.
    fn shift(&self, world: &mut rp::PhysicsWorld, by: Vec3) {
        for k in 0..self.parts.len() {
            if let Some(b) = self.body_mut(world, k) {
                let at = self.near(b.translation()) + by;
                b.set_translation(self.far(at), true);
            }
        }
    }

    /// `true` si l'os `k` est `above` ou en dépend.
    fn carried_by(&self, k: usize, above: usize) -> bool {
        let mut at = Some(k);
        while let Some(i) = at {
            if i == above {
                return true;
            }
            at = self.parts[i].parent;
        }
        false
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

/// Surface franchie, ou presque, entre `from` (dehors) et `to` : déplacement qui ramène `to` devant elle, et
/// sa normale.
fn crossed(
    world: &rp::PhysicsWorld,
    from: Vec3,
    to: Vec3,
    filter: &QueryFilter3d,
) -> Option<(Vec3, Vec3)> {
    let query = RayQuery3d {
        origin: from,
        dir: to - from,
        max_distance: from.distance(to) + SKIN,
    };
    // À distance nulle, le départ est déjà dans le solide : aucune sortie connue.
    let hit = ray_in(world, &query, filter).filter(|hit| hit.distance > 1e-4);
    let out = hit.map(|hit| {
        let depth = (hit.point - to).dot(hit.normal) + SKIN;
        (hit.normal * depth, hit.normal, depth)
    });
    if let Some((by, normal, _)) = out.filter(|out| out.2 > 0.0) {
        return Some((by, normal));
    }
    // Rien de franchi, mais le bout ou le milieu du membre peut raser une surface ou une arête.
    // Le milieu avance deux fois moins que le bout quand le membre plie.
    let graze = |at: Vec3, reach: f32| {
        let near = nearest_in(world, at, SKIN * 0.9, filter)?;
        let normal = (at - near).try_normalize()?;
        Some(((near + normal * SKIN - at) * reach, normal))
    };
    graze(to, 1.0).or_else(|| graze(from.midpoint(to), 2.0))
}

/// Centre d'un collider dans le repère de son corps.
fn to_local_center(world: &rp::PhysicsWorld, collider: rp::ColliderHandle) -> Vec3 {
    world
        .colliders
        .get(collider)
        .and_then(rp::Collider::position_wrt_parent)
        .map_or(Vec3::ZERO, |p| gv(p.translation))
}

/// Tonus d'un état : fréquence propre des muscles (Hz) par groupe, et équilibre assisté.
struct Tone {
    legs: f32,
    /// Part du tonus des jambes gardée par les genoux.
    knees: f32,
    trunk: f32,
    neck: f32,
    arms: f32,
    assist: bool,
}

fn tone(state: RagdollState) -> Tone {
    match state {
        RagdollState::Stumbling => Tone {
            legs: 6.0,
            knees: 1.0,
            trunk: 6.0,
            neck: 5.0,
            arms: 4.0,
            assist: true,
        },
        RagdollState::Falling => Tone {
            legs: 7.0,
            knees: 1.0,
            trunk: 6.0,
            neck: 3.5,
            arms: 6.0,
            assist: false,
        },
        _ => Tone {
            legs: 0.8,
            knees: 1.0,
            trunk: 1.0,
            neck: 1.2,
            arms: 0.8,
            assist: false,
        },
    }
}

impl ActiveRagdoll {
    /// Raidissement moyen des muscles (0 à 1) dans l'état du corps, pour un client qui n'a pas sa
    /// physique.
    #[must_use]
    pub fn bracing(&self) -> f32 {
        let of = |state| muscles::brace(tone(state).legs);
        match self.state {
            RagdollState::Falling => of(RagdollState::Falling) * self.tone.clamp(0.0, 1.0),
            RagdollState::Stumbling => of(RagdollState::Stumbling),
            RagdollState::Down => of(RagdollState::Down),
            RagdollState::Standing | RagdollState::GettingUp => 0.0,
        }
    }
}

/// Muscles d'une roulade : le corps se tient en boule.
const ROLL_TONE: Tone = Tone {
    legs: 8.0,
    knees: 1.0,
    trunk: 5.0,
    neck: 6.0,
    arms: 5.0,
    assist: false,
};
/// Durée d'une roulade avant que les muscles ne se relâchent (s).
const ROLL_TIME: f32 = 2.0;
/// Vitesses à partir desquelles une réception sur les pieds se finit en roulade (m/s) : vers
/// l'avant, et vers le bas.
const ROLL_SPEED: [f32; 2] = [1.3, 2.5];
/// Place libre qu'il faut devant soi pour rouler (m).
const ROLL_ROOM: f32 = 1.6;
/// Temps pendant lequel les jambes plient avant que le corps ne se mette en boule (s).
const ROLL_ABSORB: f32 = 0.1;
/// Temps que mettent les muscles à lâcher pendant un malaise (s).
const FAINT_TIME: f32 = 0.6;
/// Rotation (rad/s) qu'entretiennent les appuis pendant une roulade, et leur force (rad/s²).
const ROLL_SPIN: [f32; 2] = [6.0, 14.0];

/// Inclinaison du torse vers `dir` (degrés) : 0 debout, 90 à plat ventre, ±180 la tête en bas,
/// −90 sur le dos.
fn pitch(rig: &Rig, world: &rp::PhysicsWorld, torso: usize, dir: Vec3) -> f32 {
    let up = rig.part_pose(world, torso).1 * rig.parts[torso].rest_rot.inverse() * Vec3::Y;
    up.dot(dir).atan2(up.y).to_degrees()
}

/// Avance la roulade en cours, ou la commence : réception sur les pieds avec de l'élan, ou chute
/// en avant vers un sol qui descend.
fn rolls(
    rag: &mut ActiveRagdoll,
    s: &RagdollSim,
    bones: &Bones,
    physics: &Physics3d,
    dt: f32,
) -> bool {
    if rag.state != RagdollState::Falling || !rag.roll || !rag.protect || rag.tone <= 0.5 {
        return false;
    }
    if rag.rolling > 0.0 {
        rag.rolling += dt;
        return true;
    }
    let world = physics.rapier();
    let part = |node: Option<usize>| s.0.of_node.get(node?).copied().flatten();
    let (Some(torso), Some(left), Some(right)) =
        (part(bones.torso), part(bones.feet[0]), part(bones.feet[1]))
    else {
        return false;
    };
    let (center, speed) = s.0.center_of_mass(world);
    let ahead = horizontal(speed);
    let Some(dir) = ahead.try_normalize() else {
        return false;
    };
    // On roule vers l'avant : ni de côté ni en arrière.
    let turn = s.0.part_pose(world, torso).1 * s.0.parts[torso].rest_rot.inverse();
    if ahead.length() < ROLL_SPEED[0] || horizontal(turn * Vec3::NEG_Z).dot(dir) < 0.4 {
        return false;
    }
    let feet = [left, right].map(|k| s.0.part_pose(world, k).0);
    let filter = solid(s.0.entity, rag.origin);
    let floor = |at: Vec3| {
        physics
            .ground_below(at + Vec3::Y * 0.3, GROUND_DEPTH, &filter)
            .map(|hit| hit.point.y)
    };
    let low = feet[0].y.min(feet[1].y);
    let Some(ground) = floor(feet[0].midpoint(feet[1])) else {
        return false;
    };
    let lean = pitch(&s.0, world, torso, dir);
    let landing = speed.y < -ROLL_SPEED[1] && low - ground < 0.25 && lean.abs() < 40.0;
    let downhill = || {
        (25.0..120.0).contains(&lean)
            && floor(center + dir * 0.7).is_some_and(|below| ground - below > 0.35)
    };
    if !landing && !downhill() {
        return false;
    }
    let path = RayQuery3d {
        origin: center,
        dir,
        max_distance: ROLL_ROOM,
    };
    if ray_in(world, &path, &filter).is_some_and(|hit| hit.normal.y < 0.5) {
        return false;
    }
    rag.fall_dir = dir.to_array();
    rag.rolling = if landing { dt } else { ROLL_ABSORB };
    true
}

/// Pose visée pendant une roulade : jambes qui plient, puis boule, puis assis quand le torse est
/// revenu à l'endroit. `turned` : voir [`pitch`].
fn roll_pose(s: &Rig, skeleton: &Skeleton, goal: &mut [Quat], rag: &ActiveRagdoll, turned: f32) {
    // Flexions (degrés) : buste, cou, hanche, genou, épaule, coude.
    let bend = if rag.rolling < ROLL_ABSORB {
        [35.0, 25.0, 75.0, 60.0, 95.0, 25.0]
    } else if rag.rolled_over && (-65.0..50.0).contains(&turned) {
        [30.0, 30.0, 85.0, 70.0, 60.0, 40.0]
    } else if (0.0..100.0).contains(&turned) {
        // Les mains vont chercher le sol, les hanches passent au-dessus.
        [58.0, 45.0, 100.0, 50.0, 140.0, 45.0]
    } else {
        [55.0, 45.0, 120.0, 115.0, 90.0, 80.0]
    };
    for part in &s.parts {
        let Some(up) = skeleton.nodes[part.node].parent else {
            continue;
        };
        let angle: f32 = match part.role {
            Role::Spine => -bend[0],
            Role::Neck => -bend[1],
            Role::Hip(_) => bend[2],
            Role::Knee => -bend[3],
            Role::Shoulder(_) => bend[4],
            Role::Elbow => bend[5],
            Role::Ankle(_) | Role::Wrist(_) => 0.0,
            Role::Pelvis | Role::Generic => continue,
        };
        let flex = Quat::from_rotation_x(angle.to_radians());
        let parent = goal[up] * part.parent_rest_rot.inverse();
        goal[part.node] = parent * flex * part.rest_rot;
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
/// après son dernier pas, décide de l'état, règle les muscles du pas suivant. `targets` = pose
/// animée (matrices monde par nœud) ; `root` = place du personnage ; `sim` = corps gardé entre
/// les ticks (créé au besoin, retiré de `physics` quand il ne sert plus) ; `air` = vitesse du
/// vent autour de lui (m/s).
#[allow(clippy::too_many_arguments)]
pub fn step(
    rag: &mut ActiveRagdoll,
    sim: &mut Option<RagdollSim>,
    skeleton: &Skeleton,
    targets: &[Mat4],
    root: Mat4,
    physics: &mut Physics3d,
    entity: Entity,
    air: Vec3,
    dt: f32,
) -> StepOutcome {
    let n = skeleton.nodes.len();
    let mut outcome = StepOutcome {
        new_root: None,
        new_yaw: None,
    };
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
    let stance = crate::gale::body_stance(rag.mass);
    let mut push = Vec3::from(rag.push);
    if rag.state == RagdollState::Standing {
        // Une rafale plus forte que l'adhérence des semelles l'emporte.
        push += stance.blow(Vec3::ZERO, Vec3::ZERO, air, true, dt);
    }
    let trip = Vec3::from(rag.trip);
    let mut launch = rag.launch.take();
    if let Some(l) = launch.as_mut().filter(|l| l.delay > dt * 0.5) {
        l.delay -= dt;
        let walk = Vec3::from(l.approach);
        rag.launch = launch.take();
        if rag.state == RagdollState::Standing && walk != Vec3::ZERO {
            outcome.new_root = Some(root.w_axis.truncate() + walk * dt);
        }
    }
    rag.push = [0.0; 3];
    rag.trip = [0.0; 3];
    // Couché, il offre bien moins de prise : seul un ouragan l'emporte.
    let swept = stance.force(air).length() * LYING_AREA > stance.hold();
    let impulse = launch.is_some() || push.length_squared() > 1e-6 || trip.length_squared() > 1e-6;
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
            *sim = RagdollSim::new(
                physics,
                (entity, rag.origin),
                skeleton,
                targets,
                &velocities,
                feet_y,
                (rag.mass, rag.build),
            );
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
                if let Some(launch) = &launch {
                    let carried = s.0.launch(world, launch);
                    let ahead = horizontal(root.transform_vector3(Vec3::NEG_Z));
                    let dir = horizontal(carried).try_normalize();
                    start_fall(rag, dir.unwrap_or_else(|| ahead.normalize_or(Vec3::NEG_Z)));
                    rag.tone = launch.tone;
                    rag.knees = launch.knees;
                }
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
        RagdollState::GettingUp if rag.lying.is_none() => {
            drop_body(sim, physics);
            let length = rag.getup_time.max(dt);
            let f = rag.timer / length;
            let from = captured(rag, n);
            let back = from.and_then(|from| blend(skeleton, &from, targets, smoothstep(f)));
            match back {
                Some(mut globals) => {
                    let place = Place::new(skeleton, physics, (entity, rag.origin), root);
                    let lifts = &mut rag.lifts;
                    lift_feet(skeleton, &mut globals, &bones.feet, &place, lifts, dt);
                    hold_pose(skeleton, &mut globals);
                    keep_body_off_walls(skeleton, &mut globals, bones.pelvis, &place);
                    keep_off_walls(skeleton, &mut globals, &bones.feet, &place);
                    write_matrices(rag, &globals);
                }
                None => write_pose(rag, &target_pos, &target_rot),
            }
            // Le retour à l'animation est déjà dans la pose : l'affichage ne mélange pas en plus.
            rag.physics_weight = 1.0;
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
        *sim = RagdollSim::new(
            physics,
            (entity, rag.origin),
            skeleton,
            &globals,
            &[],
            feet_y,
            (rag.mass, rag.build),
        );
    }
    let Some(s) = sim.clone() else {
        return outcome;
    };
    if let Some(launch) = &launch {
        // Déjà livré à la physique : l'élan s'ajoute à son mouvement.
        let carried = s.0.launch(physics.rapier_mut(), launch);
        start_fall(rag, horizontal(carried).normalize_or(Vec3::NEG_Z));
        rag.tone = launch.tone;
        rag.knees = launch.knees;
    }
    let target_pelvis = bones.pelvis.map_or(target_pos[0], |i| target_pos[i]);
    s.0.felt().trace.resting = rag.state == RagdollState::Down;
    if rag.state != RagdollState::Down {
        rag.held.clear();
    } else if !rag.held.is_empty() && rag.timer < rag.down_time && !impulse && !swept {
        // Au repos, le frottement tient tout : rien ne bouge tant que rien ne pousse le corps ni
        // ne lui retire son appui.
        // Endormi, il ne coûte plus rien : la physique le réveille dès que quelque chose le touche
        // ou que son appui disparaît.
        if s.0.sleeps(physics.rapier()) {
            return outcome;
        }
        let (_, carried) = s.0.center_of_mass(physics.rapier());
        if carried.length() < HOLD_SPEED {
            s.0.supported(physics.rapier_mut(), |rig, world| {
                rig.put_back(world, &rag.held);
            });
            if rag.timer > HELD_AWAKE {
                let driver = RagdollDriver {
                    rig: Arc::clone(&s.0),
                    balance: None,
                    spin: None,
                    held: true,
                    resting: 0,
                };
                physics.set_driver(entity, Box::new(driver));
            }
            return outcome;
        }
        rag.held.clear();
    }
    // Une correction peut en défaire une autre (butée qui ramène un membre dans le décor) : on
    // recommence jusqu'à ce que tout s'accorde, en deux passes d'habitude.
    for _ in 0..SETTLE_PASSES {
        if !s.0.supported(physics.rapier_mut(), Rig::settle) {
            break;
        }
    }
    let globals = s.0.globals(physics.rapier(), skeleton);
    write_matrices(rag, &globals);
    rag.physics_weight = 1.0;
    let floor_below = |physics: &Physics3d, at: Vec3| {
        let filter = solid(entity, rag.origin);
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
    let rag_origin = rag.origin;
    // Racine du personnage pour que l'animation reprenne sous les pieds actuels.
    let under_feet = |physics: &Physics3d| {
        let gy = floor_below(physics, feet_center);
        let root_offset = horizontal(target_pos[0] - target_pelvis);
        let at = Vec3::new(feet_center.x, gy, feet_center.z) + root_offset;
        // Debout contre un mur, pas dedans.
        let standing = ColliderShape3d::Capsule {
            half_height: 0.45,
            radius: 0.3,
        };
        let lift = Vec3::Y * 0.9;
        let filter = solid(entity, rag_origin);
        let free = clear_of(
            physics,
            &standing,
            (at + lift, Quat::IDENTITY),
            0.4,
            &filter,
        );
        Vec3::new(free.x, gy, free.z)
    };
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
                outcome.new_root = Some(under_feet(physics));
                begin_getup(rag, None, RECOVER_TIME);
                drop_body(sim, physics);
                return outcome;
            }
        }
        RagdollState::Falling => {
            // Immobile dans toutes les directions : au sommet d'un bond ou en pleine chute droite,
            // la vitesse horizontale seule est nulle aussi.
            let fastest = s.0.fastest(physics.rapier());
            // Les muscles se relâchent dès le calme (`calm` > 0) ; le temps de repos ne compte
            // qu'une fois les membres, relâchés, retombés.
            // Un membre relâché qui retombe ne les retend pas : seul le corps entier le peut.
            let (whole, limb) = if rag.calm > 0.0 {
                (0.6, f32::MAX)
            } else {
                (0.3, 0.8)
            };
            rag.calm = if com_vel.length() >= whole || fastest >= limb {
                0.0
            } else if fastest < REST_SPEED {
                rag.calm + dt
            } else {
                f32::EPSILON
            };
            if rag.calm > 0.0 {
                s.0.supported(physics.rapier_mut(), Rig::hold_still);
            }
            // Le corps est posé mais un membre s'agite encore : les frottements l'arrêtent.
            if rag.timer > 2.0 && com_vel.length() < 0.3 {
                s.0.supported(physics.rapier_mut(), |rig, world| rig.damp(world, 0.6));
            }
            // Coincé entre deux appuis, un membre peut trembler sans fin alors que le corps ne
            // bouge plus : il est posé.
            if com_now.distance(v3(&rag.posed.0)) > POSED_DRIFT {
                rag.posed = (com_now.to_array(), 0.0);
            } else {
                rag.posed.1 += dt;
            }
            let still = rag.timer > 0.5 && rag.calm > REST_TIME;
            let posed = rag.timer > 2.0 && rag.posed.1 > POSED_TIME;
            if still || posed || rag.timer > FALL_LIMIT {
                rag.state = RagdollState::Down;
                if !still && !posed {
                    // Porté par ce qui bouge : inutile d'attendre qu'il s'arrête.
                    rag.posed.1 = -1.0;
                }
                // Après un relevé manqué il n'est plus sonné : il réessaie aussitôt.
                rag.timer = if rag.tries > 0 { rag.down_time } else { 0.0 };
                rag.held = s.0.poses(physics.rapier());
            }
        }
        RagdollState::Down if rag.timer < rag.down_time => {
            let fastest = s.0.fastest(physics.rapier());
            if rag.posed.1 >= 0.0
                && rag.timer > SLIP_WATCH
                && (com_vel.length() >= HOLD_SPEED || fastest >= 0.8)
            {
                // Son appui a cédé (caisse qui bascule, bord d'une marche) : il tombe encore, et ne
                // se relèvera qu'une fois arrêté pour de bon.
                rag.state = RagdollState::Falling;
                rag.timer = FALL_LIMIT * 0.5;
                rag.calm = 0.0;
                rag.posed = (com_now.to_array(), 0.0);
            } else {
                // Réveillé par ce qui l'a touché.
                s.0.supported(physics.rapier_mut(), Rig::hold_still);
            }
        }
        RagdollState::Down => {
            let bed = Bed::read(skeleton, &globals, root);
            let (place, yaw) = bed.choose(skeleton, physics, (entity, rag.origin), root);
            outcome.new_root = Some(place);
            outcome.new_yaw = Some(yaw);
            let gesture = bed.lying.seconds() * (1.0 - bed.lying.ready());
            begin_getup(rag, Some(bed.lying), GETUP_GATHER + gesture);
            return outcome;
        }
        RagdollState::GettingUp => {
            let lying = rag.lying.unwrap_or(Lying::Back);
            // Bousculé pendant qu'il se relève : il retombe.
            if impulse {
                rag.lying = None;
                let dir = horizontal(push - trip);
                start_fall(rag, dir.try_normalize().unwrap_or(Vec3::NEG_Z));
            } else {
                let gesture = (rag.getup_time - GETUP_GATHER).max(dt);
                let part = (rag.timer - GETUP_GATHER).max(0.0) / gesture;
                let f = lying.ready() + (1.0 - lying.ready()) * part;
                let end = smoothstep((f - GETUP_END) / (1.0 - GETUP_END));
                let place = Place::new(skeleton, physics, (entity, rag.origin), root);
                let goal = getup_pose(skeleton, lying, f, &|x, z| place.ground(x, z))
                    .map(|pose| pose.globals(skeleton, root))
                    .and_then(|pose| blend(skeleton, &pose, targets, end))
                    .unwrap_or_else(|| targets.to_vec());
                let stride = (bones.feet.iter().flatten())
                    .map(|&i| position(&globals[i]).distance(position(&goal[i])))
                    .fold(0.0, f32::max);
                // Coincé loin de sa place : il se repose et essaie ailleurs.
                let missed = bones
                    .pelvis
                    .map_or(0.0, |i| position(&globals[i]).distance(position(&goal[i])));
                // Un pied resté sur une autre marche ou contre un meuble : debout, il glisserait.
                // Il finit de ramener ses jambes sous lui avant de pousser dessus.
                if rag.timer > GETUP_GATHER * 0.6 && rag.timer < GETUP_GATHER && stride > 0.2 {
                    rag.timer -= dt * 0.8;
                    rag.calm += dt;
                }
                if f > GETUP_END && missed > GETUP_MISS && rag.tries < 4 {
                    rag.tries += 1;
                    rag.lying = None;
                    rag.state = RagdollState::Falling;
                    rag.timer = 0.0;
                    rag.calm = 0.0;
                    physics.remove_driver(entity);
                    return outcome;
                }
                // Presque debout, il finit de poser ses pieds à leur place, un pas après l'autre.
                if f > GETUP_END && end < 0.02 && stride > 0.1 {
                    rag.timer -= dt * 0.97;
                    rag.calm += dt;
                }
                // Un pied bloqué contre une marche ne viendra pas : l'animation reprend sous lui.
                let waited = rag.calm > GETUP_WAIT;
                let blended = |f: f32| smoothstep((f - GETUP_END) / (1.0 - GETUP_END)) >= 0.02;
                let step = dt / gesture * (1.0 - lying.ready());
                let entering = blended(f) && !blended(f - step);
                // Debout, un pied resté sur une autre marche : l'animation reprend là où il est,
                // au lieu de traîner le pied jusqu'à la place prévue.
                if (entering || waited) && stride > GETUP_FAR && rag.tries < 1 {
                    // Une jambe restée sur un meuble : il se repose et essaie ailleurs.
                    rag.tries += 1;
                    rag.lying = None;
                    rag.state = RagdollState::Falling;
                    rag.timer = 0.0;
                    rag.calm = 0.0;
                    physics.remove_driver(entity);
                    return outcome;
                }
                if entering && stride > GETUP_STRIDE || waited {
                    outcome.new_root = Some(under_feet(physics));
                    begin_getup(rag, None, RECOVER_TIME);
                    drop_body(sim, physics);
                    return outcome;
                }
                if let Some(mut shown) = blend(skeleton, &globals, &goal, end) {
                    if end > 0.0 {
                        let lifts = &mut rag.lifts;
                        lift_feet(skeleton, &mut shown, &bones.feet, &place, lifts, dt);
                        hold_pose(skeleton, &mut shown);
                        keep_body_off_walls(skeleton, &mut shown, bones.pelvis, &place);
                        keep_off_walls(skeleton, &mut shown, &bones.feet, &place);
                    }
                    write_matrices(rag, &shown);
                }
                if part >= 1.0 {
                    rag.state = RagdollState::Standing;
                    rag.timer = 0.0;
                    rag.physics_weight = 0.0;
                    rag.getup_from.clear();
                    rag.getup_rotations.clear();
                    rag.lying = None;
                    write_pose(rag, &target_pos, &target_rot);
                    drop_body(sim, physics);
                    return outcome;
                }
                let mut goal = goal;
                step_over(skeleton, &mut goal, &globals, &bones.feet, &place);
                guide(rag, &s.0, physics, &goal);
                return outcome;
            }
        }
        _ => {}
    }
    if impulse {
        let world = physics.rapier_mut();
        apply_impulses(&s.0, world, skeleton, &rag.push_bone, push, trip);
    }
    if air != Vec3::ZERO {
        let exposed = if rag.state == RagdollState::Down {
            LYING_AREA
        } else {
            1.0
        };
        let world = physics.rapier_mut();
        s.0.blow(world, air, stance.area * exposed / stance.mass, dt);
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
    let mut strength = rag.strength.max(0.0);
    if rag.state == RagdollState::Falling {
        // Un malaise ne coupe pas les muscles d'un coup : ils lâchent en une demi-seconde.
        let kept = (-rag.timer / FAINT_TIME).exp();
        strength *= rag.tone + (1.0 - rag.tone) * kept;
    }
    let relaxed = rag.state == RagdollState::Falling && (rag.calm > 0.0 || rag.rolling > ROLL_TIME);
    let rolling = !relaxed && rolls(rag, s, bones, physics, dt);
    let mut t = if rolling {
        ROLL_TONE
    } else {
        tone(if relaxed {
            RagdollState::Down
        } else {
            rag.state
        })
    };
    if rag.state == RagdollState::Falling && !rolling {
        t.knees = rag.knees;
    }
    // Pose visée par les muscles : animation, avec le réflexe de protection pendant la chute.
    let mut goal_rot = target_rot.to_vec();
    if rag.state == RagdollState::Falling && rag.protect && rag.tone > 0.5 && !relaxed {
        let dir = Vec3::from(rag.fall_dir);
        if rolling {
            let turned = bones
                .torso
                .and_then(|i| s.0.of_node.get(i).copied().flatten())
                .map_or(0.0, |k| pitch(&s.0, physics.rapier(), k, dir));
            rag.rolled_over |= !(-70.0..110.0).contains(&turned);
            roll_pose(&s.0, skeleton, &mut goal_rot, rag, turned);
        } else {
            protect_pose(&s.0, skeleton, &mut goal_rot, dir, target_rot);
        }
    }
    // Pas de rattrapage : les pieds visent le dessous du corps, à vitesse limitée.
    let target_pelvis = bones.pelvis.map_or(target_pos[0], |i| target_pos[i]);
    let mut feet_offset = Vec3::from(rag.step_offset);
    if rag.state == RagdollState::Stumbling {
        let drift = horizontal(s.0.pelvis_position(physics.rapier()) - target_pelvis);
        feet_offset += (drift - feet_offset).clamp_length_max(CATCH_SPEED * dt);
    }
    rag.step_offset = feet_offset.to_array();
    let force = strength * rag.mass / BODY_MASS;
    apply_muscles(&s.0, physics.rapier_mut(), &goal_rot, &t, strength, force);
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
    // Une fois le torse revenu à l'endroit, plus rien ne l'entraîne.
    let turned = bones
        .torso
        .and_then(|i| s.0.of_node.get(i).copied().flatten())
        .map_or(0.0, |k| {
            pitch(&s.0, physics.rapier(), k, Vec3::from(rag.fall_dir))
        });
    let done = rag.rolled_over && (-40.0..30.0).contains(&turned);
    let spin = (rolling && !done && rag.rolling < ROLL_TIME)
        .then(|| Vec3::Y.cross(Vec3::from(rag.fall_dir)).normalize_or_zero());
    let driver = RagdollDriver {
        rig: Arc::clone(&s.0),
        balance,
        spin,
        held: false,
        resting: 0,
    };
    physics.set_driver(s.0.entity, Box::new(driver));
}

fn begin_getup(rag: &mut ActiveRagdoll, lying: Option<Lying>, length: f32) {
    rag.lying = lying;
    rag.state = RagdollState::GettingUp;
    rag.getup_from = rag.points.clone();
    rag.getup_rotations = rag.rotations.clone();
    rag.getup_time = length;
    rag.calm = 0.0;
    rag.timer = 0.0;
    rag.lifts = [0.0; 2];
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
    rag.posed.1 = 0.0;
    rag.falls += 1;
    rag.tries = 0;
    rag.tone = 1.0;
    rag.knees = 1.0;
    rag.rolling = 0.0;
    rag.rolled_over = false;
    rag.fall_dir = dir.to_array();
}

/// Muscles : moteurs des articulations (ressorts amortis implicites, réglés en
/// accélération : même tenue quelle que soit la masse de l'os) qui visent l'angle de
/// `goal`, avec une fréquence propre selon le tonus, sans dépasser le couple d'un muscle
/// humain ([`joints::joint_strength`], multiplié par `force`).
fn apply_muscles(
    s: &Rig,
    world: &mut rp::PhysicsWorld,
    goal: &[Quat],
    t: &Tone,
    strength: f32,
    force: f32,
) {
    for k in 0..s.parts.len() {
        let part = &s.parts[k];
        let (Some(pk), Some(jh)) = (part.parent, part.joint) else {
            continue;
        };
        let freq = match part.role {
            Role::Knee => t.legs * t.knees,
            r if r.is_leg() => t.legs,
            r if r.is_arm() => t.arms,
            Role::Neck => t.neck,
            _ => t.trunk,
        };
        let w = std::f32::consts::TAU * freq * strength.sqrt();
        let pnode = s.parts[pk].node;
        let rel = goal[pnode].inverse() * goal[part.node];
        // Mêmes angles que les butées : une pose visée hors limite s'arrête à la limite.
        let relative = |rel: Quat| {
            let q = part.parent_rest_rot * rel * part.rest_rot.inverse();
            joints::joint_angles(Quat::IDENTITY, q)
        };
        let limits = part.role.limits();
        let aim = relative(rel).to_array();
        let now = {
            let (parent, child) = (s.part_pose(world, pk).1, s.part_pose(world, k).1);
            relative(parent.inverse() * child).to_array()
        };
        let torque = part.role.part().map(joints::joint_strength);
        let axes = [
            rp::JointAxis::AngX,
            rp::JointAxis::AngY,
            rp::JointAxis::AngZ,
        ];
        let free = if part.role.is_hinge() { 1 } else { 3 };
        if let Some(j) = world.impulse_joints.get_mut(jh, true) {
            for (i, axis) in axes.into_iter().enumerate().take(free) {
                let to = aim[i].clamp(limits[i][0], limits[i][1]);
                j.data.set_motor_position(
                    axis,
                    to.to_radians().into(),
                    f64::from(w * w),
                    f64::from(2.0 * w),
                );
                if let Some(torque) = torque {
                    let side = usize::from(to < now[i]);
                    j.data
                        .set_motor_max_force(axis, f64::from(torque[i][side] * force));
                }
            }
        }
    }
}

/// Le corps suit le geste du relevé en restant dans la physique : ses membres butent sur les
/// marches, les murs et les meubles au lieu de les traverser.
fn guide(rag: &ActiveRagdoll, rig: &Arc<Rig>, physics: &mut Physics3d, goal: &[Mat4]) {
    let strength = rag.strength.clamp(0.3, 2.0);
    let rotations: Vec<Quat> = goal.iter().map(rotation).collect();
    let force = strength * rag.mass / BODY_MASS;
    let tone = tone(RagdollState::Stumbling);
    apply_muscles(
        rig,
        physics.rapier_mut(),
        &rotations,
        &tone,
        strength,
        force,
    );
    let goals = rig
        .parts
        .iter()
        .map(|p| (position(&goal[p.node]), rotations[p.node]));
    let driver = GuideDriver {
        rig: Arc::clone(rig),
        goals: goals.collect(),
        // Il prend appui doucement.
        ease: smoothstep(rag.timer / GETUP_GATHER).max(0.2),
    };
    physics.set_driver(rig.entity, Box::new(driver));
}

/// Conduit chaque membre vers sa place dans le geste, à vitesse limitée.
struct GuideDriver {
    rig: Arc<Rig>,
    /// Place et rotation visées de chaque os simulé.
    goals: Vec<(Vec3, Quat)>,
    ease: f32,
}

impl PhysicsDriver for GuideDriver {
    fn rate(&self) -> f32 {
        SUBSTEP_RATE
    }

    fn look(&mut self, world: &rp::PhysicsWorld, h: f32) {
        self.rig.look(world, h);
    }

    fn moved_scenery(&self) -> bool {
        self.rig.pushed_object()
    }

    fn forget_look(&mut self) {
        self.rig.forget_look();
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32) {
        if self.rig.sleeps(world) {
            self.rig.feel_asleep(world, h, Vec3::ZERO);
            return;
        }
        self.rig.feel(world, h);
        self.rig.supported(world, Rig::settle_looked);
        self.rig.press(world, h);
        let [linear, angular] = GUIDE_SPEED;
        let k = (h / GUIDE_LAG).min(1.0);
        for (i, (at, rot)) in self.goals.iter().enumerate() {
            let (p, r) = self.rig.part_pose(world, i);
            let Some(b) = self.rig.body_mut(world, i) else {
                continue;
            };
            let turn = (rotation_vector(r, *rot) / GUIDE_LAG).clamp_length_max(angular * self.ease);
            let spin = gv(b.angvel());
            let spin = spin + (turn - spin) * k;
            b.set_angvel(rv(spin), true);
            // Vitesse voulue à l'articulation, ramenée au centre de masse.
            let arm = self.rig.near(b.center_of_mass()) - p;
            let go = ((*at - p) / GUIDE_LAG).clamp_length_max(linear * self.ease);
            let v = gv(b.linvel());
            b.set_linvel(rv(v + (go + spin.cross(arm) - v) * k), true);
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
    /// Axe d'une roulade en cours.
    spin: Option<Vec3>,
    /// Corps couché, tenu dans sa pose : il s'endort dès que rien autour de lui ne bouge.
    held: bool,
    /// Sous-pas commencés depuis que ce pilote est posé.
    resting: u32,
}

impl PhysicsDriver for RagdollDriver {
    fn rate(&self) -> f32 {
        SUBSTEP_RATE
    }

    fn look(&mut self, world: &rp::PhysicsWorld, h: f32) {
        self.rig.look(world, h);
    }

    fn moved_scenery(&self) -> bool {
        self.rig.pushed_object()
    }

    fn forget_look(&mut self) {
        self.rig.forget_look();
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32) {
        if self.rig.sleeps(world) {
            self.rig.feel_asleep(world, h, Vec3::ZERO);
            return;
        }
        self.rig.feel(world, h);
        // Au premier sous-pas, le corps vient d'être remis dans sa pose : il resterait éveillé.
        self.resting += 1;
        if self.held && self.resting >= 2 {
            let momentum = self.rig.momentum(world);
            if self.rig.falls_asleep(world) {
                self.rig.feel_asleep(world, h, -momentum);
                return;
            }
        }
        self.rig.supported(world, |rig, world| {
            rig.settle_looked(world);
            if let Some(balance) = &self.balance {
                apply_balance(rig, world, balance, h);
            }
        });
        if let Some(axis) = self.spin {
            self.rig.keep_rolling(world, axis, h);
        }
        self.rig.press(world, h);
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
    let filter = solid(s.entity, s.origin);
    let floor = ray_in(world, &down, &filter).map_or(b.fallback_floor, |hit| hit.point.y);
    let height = floor + b.pelvis_height;
    // Des jambes poussent, elles ne tirent pas : sans sol à leur portée, aucun appui.
    if p.y > height + b.pelvis_height * LEG_REACH {
        return;
    }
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
    let reach = (dir * 0.95 + Vec3::NEG_Y * 0.3).normalize();
    // Buste et jambes se tendent : on tombe de toute sa longueur, pas plié dans le pas en cours.
    for part in &s.parts {
        if !matches!(part.role, Role::Spine | Role::Hip(_) | Role::Knee) {
            continue;
        }
        if let Some(up) = skeleton.nodes[part.node].parent {
            goal[part.node] = goal[up] * part.parent_rest_rot.inverse() * part.rest_rot;
        }
    }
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
pub fn globals(rag: &ActiveRagdoll, skeleton: &Skeleton, animated: &[Mat4]) -> Option<Vec<Mat4>> {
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

/// Pose physique gardée au début du relevé.
fn captured(rag: &ActiveRagdoll, n: usize) -> Option<Vec<Mat4>> {
    if rag.getup_from.len() != n || rag.getup_rotations.len() != n {
        return None;
    }
    let bones = rag.getup_from.iter().zip(&rag.getup_rotations);
    Some(
        bones
            .map(|(p, q)| Mat4::from_rotation_translation(q4(q), v3(p)))
            .collect(),
    )
}

/// Passe de la pose `a` à la pose `b` (matrices monde par nœud) sans étirer un membre : le
/// bassin se déplace, chaque articulation tourne. `None` sans bassin.
fn blend(skeleton: &Skeleton, a: &[Mat4], b: &[Mat4], w: f32) -> Option<Vec<Mat4>> {
    let pelvis = crate::body::standard_bone(skeleton, "bassin")?;
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let scale = b[pelvis].to_scale_rotation_translation().0;
    let mut out = vec![Mat4::IDENTITY; b.len()];
    for (i, node) in skeleton.nodes.iter().enumerate() {
        out[i] = match node.parent {
            Some(p) if i != pelvis && under(skeleton, i, pelvis) => {
                let local = |g: &[Mat4]| rotation(&g[p]).inverse() * rotation(&g[i]);
                let turn = local(a).slerp(local(b), w).normalize();
                let bone = (rest[p].inverse() * rest[i]).w_axis.truncate() * scale;
                let (_, r, at) = out[p].to_scale_rotation_translation();
                Mat4::from_rotation_translation(r * turn, at + r * bone)
            }
            _ => Mat4::from_rotation_translation(
                rotation(&a[i]).slerp(rotation(&b[i]), w).normalize(),
                position(&a[i]).lerp(position(&b[i]), w),
            ),
        };
    }
    Some(out)
}

/// Un pied loin de sa place y va par un pas : il se lève au-dessus du sol qui l'en sépare, au
/// lieu de buter contre le nez d'une marche.
fn step_over(
    skeleton: &Skeleton,
    goal: &mut [Mat4],
    now: &[Mat4],
    feet: &[Option<usize>; 2],
    place: &Place,
) {
    let to_place = place.root.inverse();
    for foot in feet.iter().flatten().copied() {
        let (from, to) = (position(&now[foot]), position(&goal[foot]));
        let away = Vec2::new(to.x - from.x, to.z - from.z).length();
        if away < 0.08 {
            continue;
        }
        let [a, b] = [from, to].map(|p| to_place.transform_point3(p));
        let highest = [0.0, 0.25, 0.5, 0.75, 1.0]
            .map(|w| a.lerp(b, w))
            .iter()
            .map(|p| place.ground(p.x, p.z))
            .fold(f32::MIN, f32::max);
        let over = (highest - place.ground(b.x, b.z)).min(0.5) + STEP_CLEARANCE;
        let lift = Vec3::Y * (over * smoothstep((away - 0.08) / 0.12));
        goal[foot].w_axis += lift.extend(0.0);
        // Le genou suit le pied.
        if let Some(knee) = skeleton.nodes[foot].parent {
            goal[knee].w_axis += (lift * 0.5).extend(0.0);
        }
    }
}

/// Pendant le retour à l'animation, un pied qui passe d'une marche à l'autre la contourne par le
/// dessus : le genou plie jusqu'à ce que le talon et les orteils soient au-dessus du sol.
/// `lifts` : hauteur ajoutée à chaque pied au tick d'avant, que celle-ci suit à la vitesse d'une
/// jambe pendant `dt` secondes.
fn lift_feet(
    skeleton: &Skeleton,
    globals: &mut [Mat4],
    feet: &[Option<usize>; 2],
    place: &Place,
    lifts: &mut [f32; 2],
    dt: f32,
) {
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let to_place = place.root.inverse();
    for (foot, last) in feet.iter().zip(lifts) {
        let Some(foot) = *foot else { continue };
        let Some(knee) = skeleton.nodes[foot].parent else {
            continue;
        };
        let Some(hip) = skeleton.nodes[knee].parent else {
            continue;
        };
        let sole = position(&rest[foot]).y;
        let turn = rotation(&globals[foot]) * rotation(&rest[foot]).inverse();
        let ankle = position(&globals[foot]);
        let scale = globals[foot].to_scale_rotation_translation().0;
        let mut lift = 0.0f32;
        for z in [0.06, -0.06, -0.17] {
            let under =
                to_place.transform_point3(ankle + turn * (Vec3::new(0.0, -sole, z) * scale));
            // Rampe autour des arêtes : il monte avant de les atteindre, sans à-coup.
            for (r, turn) in (0..4)
                .flat_map(|k| [(0.08, k), (0.16, k)])
                .chain([(0.0, 0)])
            {
                let side = Vec2::from_angle(turn as f32 * FRAC_PI_2) * r;
                let ground = place.ground(under.x + side.x, under.z + side.y);
                // Un meuble voisin n'est pas une marche, mais une caisse basse sous le pied
                // s'enjambe. Hauteur comptée depuis la place où il se relève : la réponse ne
                // change pas pendant que le pied descend.
                let highest = if r == 0.0 { 0.6 } else { 0.4 };
                if ground < highest {
                    lift = lift.max(ground - under.y - 1.1 * r);
                }
            }
        }
        let lift = lift.min(0.45).max(*last - FOOT_DOWN * dt);
        let lift = lift.min(*last + FOOT_UP * dt);
        *last = lift;
        if lift < 0.01 {
            continue;
        }
        let up = place.root.transform_vector3(Vec3::Y * lift);
        let mut pose = local_pose(skeleton, globals);
        let front = rotation(&globals[hip]) * rotation(&rest[hip]).inverse() * Vec3::NEG_Z;
        let bend = position(&globals[knee]) + front * 0.3;
        let (chain, root) = ([hip, knee, foot], Mat4::IDENTITY);
        let goal = within_knee(globals, chain, ankle + up);
        two_bone_ik(skeleton, &mut pose, root, chain, goal, bend, 1.0);
        align_hinge(skeleton, &mut pose, root, &rest, chain, -1.0);
        // La hanche non plus : une jambe ramenée sous le corps ne se tord pas pour y arriver.
        if let Some(pelvis) = skeleton.nodes[hip].parent {
            let now = pose.globals(skeleton, root);
            let up = rotation(&now[pelvis]) * rotation(&rest[pelvis]).inverse();
            let thigh = rotation(&now[hip]) * rotation(&rest[hip]).inverse();
            let side = position(&rest[hip]).x.signum();
            let kept = joints::joint_limits(BodyPart::Thigh, side)
                .and_then(|l| joints::clamp_joint(joints::joint_angles(up, thigh), l, 0.0));
            if let Some(kept) = kept {
                let turned = up * kept * rotation(&rest[hip]);
                pose.nodes[hip].rotation = (rotation(&now[pelvis]).inverse() * turned).normalize();
            }
        }
        // La cheville ne plie pas plus qu'un humain : le talon se lève.
        crate::body::set_global_rotation(
            skeleton,
            &mut pose,
            root,
            foot,
            turn * rotation(&rest[foot]),
        );
        bend_ankle(skeleton, &mut pose, &rest, [knee, foot]);
        globals.copy_from_slice(&pose.globals(skeleton, root));
    }
}

/// Ramène chaque articulation dans ses butées : deux poses permises se mélangent parfois en une
/// qui ne l'est pas.
fn hold_pose(skeleton: &Skeleton, globals: &mut [Mat4]) {
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let mut pose = local_pose(skeleton, globals);
    for (i, node) in skeleton.nodes.iter().enumerate() {
        let (Some(up), Some(part)) = (node.parent, joints::part_of(&node.name)) else {
            continue;
        };
        let side = position(&rest[i]).x.signum();
        let Some(limits) = joints::joint_limits(part, side) else {
            continue;
        };
        let parent = rotation(&globals[up]) * rotation(&rest[up]).inverse();
        let turned = rotation(&globals[i]) * rotation(&rest[i]).inverse();
        let angles = joints::joint_angles(parent, turned);
        let Some(kept) = joints::clamp_joint(angles, limits, 0.0) else {
            continue;
        };
        let to = parent * kept * rotation(&rest[i]);
        pose.nodes[i].rotation = (rotation(&globals[up]).inverse() * to).normalize();
        globals.copy_from_slice(&pose.globals(skeleton, Mat4::IDENTITY));
    }
}

/// Écarte tout le corps des murs où l'animation ferait entrer sa tête ou une épaule.
fn keep_body_off_walls(
    skeleton: &Skeleton,
    globals: &mut [Mat4],
    pelvis: Option<usize>,
    place: &Place,
) {
    let Some(pelvis) = pelvis else { return };
    let shape = ColliderShape3d::Sphere {
        radius: ANKLE_RADIUS,
    };
    let filter = solid(place.entity, place.origin);
    for (i, node) in skeleton.nodes.iter().enumerate() {
        if !matches!(
            BodyPart::of_bone(&node.name),
            Some(BodyPart::UpperArm | BodyPart::Head)
        ) {
            continue;
        }
        let from = position(&globals[pelvis]);
        let reach = position(&globals[i]) - from;
        let hit = place
            .physics
            .sweep(&shape, from, Quat::IDENTITY, reach, &filter);
        let Some(hit) = hit else { continue };
        let out = horizontal(hit.normal).normalize_or_zero();
        let depth = -(reach * (1.0 - hit.fraction)).dot(out);
        if depth > 0.0 {
            for m in globals.iter_mut() {
                m.w_axis += (out * depth).extend(0.0);
            }
        }
    }
}

/// Place la plus proche de `ankle` qui ne plie pas le genou plus qu'un humain.
fn within_knee(globals: &[Mat4], [hip, knee, foot]: [usize; 3], ankle: Vec3) -> Vec3 {
    let [hip, knee, foot] = [hip, knee, foot].map(|i| position(&globals[i]));
    let (thigh, shin) = (hip.distance(knee), knee.distance(foot));
    let folded = joints::joint_limits(BodyPart::Shank, 1.0).map_or(-2.4, |l| l[0][0].to_radians());
    let closest = (thigh * thigh + shin * shin + 2.0 * thigh * shin * folded.cos()).sqrt();
    let reach = ankle - hip;
    hip + reach.normalize_or(Vec3::NEG_Y) * reach.length().max(closest)
}

/// Ramène dans ses butées la cheville d'un pied, sans déplacer la jambe.
fn bend_ankle(skeleton: &Skeleton, pose: &mut LocalPose, rest: &[Mat4], [knee, foot]: [usize; 2]) {
    let now = pose.globals(skeleton, Mat4::IDENTITY);
    let shank = rotation(&now[knee]) * rotation(&rest[knee]).inverse();
    let turn = rotation(&now[foot]) * rotation(&rest[foot]).inverse();
    let angles = joints::joint_angles(shank, turn);
    let limits = joints::joint_limits(BodyPart::Foot, position(&rest[foot]).x.signum());
    if let Some(kept) = limits.and_then(|l| joints::clamp_joint(angles, l, 0.0)) {
        let flat = shank * kept * rotation(&rest[foot]);
        pose.nodes[foot].rotation = (rotation(&now[knee]).inverse() * flat).normalize();
    }
}

/// Écarte des murs, des meubles et du nez des marches les chevilles que l'animation y ferait
/// entrer : la jambe se replie le long de la paroi. Poser le pied à plat reste l'affaire de
/// [`lift_feet`].
fn keep_off_walls(
    skeleton: &Skeleton,
    globals: &mut [Mat4],
    feet: &[Option<usize>; 2],
    place: &Place,
) {
    let ankle_shape = ColliderShape3d::Sphere {
        radius: ANKLE_RADIUS,
    };
    let filter = solid(place.entity, place.origin);
    for foot in feet.iter().flatten().copied() {
        let Some(knee) = skeleton.nodes[foot].parent else {
            continue;
        };
        let Some(hip) = skeleton.nodes[knee].parent else {
            continue;
        };
        let (from, ankle) = (position(&globals[hip]), position(&globals[foot]));
        let leg = ankle - from;
        let Some(hit) = place
            .physics
            .sweep(&ankle_shape, from, Quat::IDENTITY, leg, &filter)
        else {
            continue;
        };
        let depth = -(leg * (1.0 - hit.fraction)).dot(hit.normal);
        if depth <= 0.0 {
            continue;
        }
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let front = rotation(&globals[hip]) * rotation(&rest[hip]).inverse() * Vec3::NEG_Z;
        let bend = position(&globals[knee]) + front * 0.3;
        let turn = rotation(&globals[foot]);
        let mut pose = local_pose(skeleton, globals);
        let (chain, root) = ([hip, knee, foot], Mat4::IDENTITY);
        let goal = within_knee(globals, chain, ankle + hit.normal * depth);
        two_bone_ik(skeleton, &mut pose, root, chain, goal, bend, 1.0);
        align_hinge(skeleton, &mut pose, root, &rest, chain, -1.0);
        crate::body::set_global_rotation(skeleton, &mut pose, root, foot, turn);
        bend_ankle(skeleton, &mut pose, &rest, [knee, foot]);
        globals.copy_from_slice(&pose.globals(skeleton, root));
    }
}

/// Pose locale équivalente à des matrices monde.
fn local_pose(skeleton: &Skeleton, globals: &[Mat4]) -> LocalPose {
    let mut pose = LocalPose::rest(skeleton);
    for (i, node) in pose.nodes.iter_mut().enumerate() {
        let parent = skeleton.nodes[i]
            .parent
            .map_or(Mat4::IDENTITY, |p| globals[p]);
        let (scale, rotation, translation) =
            (parent.inverse() * globals[i]).to_scale_rotation_translation();
        node.scale = scale;
        node.rotation = rotation.normalize();
        node.translation = translation;
    }
    pose
}

fn under(skeleton: &Skeleton, node: usize, ancestor: usize) -> bool {
    let mut above = skeleton.nodes[node].parent;
    while let Some(p) = above {
        if p == ancestor {
            return true;
        }
        above = skeleton.nodes[p].parent;
    }
    false
}

/// Sol autour d'un personnage qui se relève, dans son repère.
struct Place<'a> {
    physics: &'a Physics3d,
    entity: Entity,
    origin: DVec3,
    root: Mat4,
    /// Hauteur d'où le sol est cherché (m, monde).
    above: f32,
}

impl<'a> Place<'a> {
    fn new(
        skeleton: &Skeleton,
        physics: &'a Physics3d,
        (entity, origin): (Entity, DVec3),
        root: Mat4,
    ) -> Self {
        let hip = crate::body::standard_bone(skeleton, "bassin").map_or(0.9, |i| {
            let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
            position(&rest[i]).y
        });
        Self {
            physics,
            entity,
            origin,
            root,
            above: root.transform_vector3(Vec3::Y * hip * 0.7).length(),
        }
    }

    /// Hauteur du sol sous un point du repère du personnage.
    fn ground(&self, x: f32, z: f32) -> f32 {
        let at = self.root.transform_point3(Vec3::new(x, 0.0, z));
        let filter = solid(self.entity, self.origin);
        let depth = self.above * 2.0;
        self.physics
            .ground_below(at + Vec3::Y * self.above, depth, &filter)
            .map_or(0.0, |hit| self.root.inverse().transform_point3(hit.point).y)
    }
}

/// Corps couché, prêt à se relever.
struct Bed {
    lying: Lying,
    pelvis: Vec3,
    /// Lacet du personnage relevé (degrés).
    yaw: f32,
    /// Pieds là où ils reposent : les ramener de loin les coince dans les marches.
    feet: [Option<(usize, Vec3)>; 2],
}

impl Bed {
    fn read(skeleton: &Skeleton, globals: &[Mat4], root: Mat4) -> Self {
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let bone = |name: &str| crate::body::standard_bone(skeleton, name);
        let (Some(pelvis), Some(head)) = (bone("bassin"), bone("tete")) else {
            return Self {
                lying: Lying::Back,
                pelvis: globals.first().map_or(position(&root), position),
                yaw: 0.0,
                feet: [None; 2],
            };
        };
        // Le torse décide : on peut avoir le bassin sur le côté.
        let chest = bone("torse").unwrap_or(pelvis);
        let front = |i: usize| rotation(&globals[i]) * rotation(&rest[i]).inverse() * Vec3::NEG_Z;
        let lying = Lying::from_front(front(chest) + front(pelvis));
        let axis = horizontal(position(&globals[head]) - position(&globals[pelvis]));
        let axis = axis
            .try_normalize()
            .unwrap_or_else(|| root.transform_vector3(Vec3::NEG_Z));
        Self {
            lying,
            pelvis: position(&globals[pelvis]),
            yaw: lying.yaw(axis),
            feet: ["pied.G", "pied.D"].map(|name| bone(name).map(|i| (i, position(&globals[i])))),
        }
    }

    /// Place et lacet où se relever : dans l'axe du corps si c'est libre, sinon le côté où le
    /// geste entier touche le moins le décor.
    fn choose(
        &self,
        skeleton: &Skeleton,
        physics: &Physics3d,
        (entity, origin): (Entity, DVec3),
        root: Mat4,
    ) -> (Vec3, f32) {
        let filter = solid(entity, origin);
        let scale = root.to_scale_rotation_translation().0;
        let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let hip = crate::body::standard_bone(skeleton, "bassin")
            .map_or(0.9, |i| position(&rest[i]).y)
            * scale.y;
        let standing = ColliderShape3d::Capsule {
            half_height: hip * 0.55,
            radius: 0.32 * scale.x,
        };
        let limb = ColliderShape3d::Sphere {
            radius: 0.05 * scale.x,
        };
        let mut best = (f32::MAX, self.pelvis, self.yaw);
        // Un peu plus près ou plus loin aide à poser les deux pieds sur la même marche.
        let turns = [
            0.0f32, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 135.0, -135.0, 180.0,
        ];
        let shifts = [0.0f32, 0.08, -0.08, 0.16, -0.16];
        for (turn, shift) in turns
            .into_iter()
            .flat_map(|t| shifts.into_iter().map(move |s| (t, s)))
        {
            let yaw = self.yaw + turn;
            let facing = Quat::from_rotation_y(yaw.to_radians());
            let forward = facing * Vec3::NEG_Z;
            let mut at = self.pelvis + forward * (self.lying.stand_ahead() * hip + shift);
            // Marche la plus haute qu'il gravit en se relevant : pas au-dessus de la hanche.
            let probe = Vec3::new(at.x, self.pelvis.y + hip * 0.5, at.z);
            let Some(floor) = physics.ground_below(probe, hip * 2.5, &filter) else {
                continue;
            };
            at.y = floor.point.y;
            let lift = Vec3::Y * (hip * 0.55 + 0.32 * scale.x + 0.1);
            at = clear_of(physics, &standing, (at + lift, facing), 0.7, &filter) - lift;
            let place = Place::new(
                skeleton,
                physics,
                (entity, origin),
                Mat4::from_scale_rotation_translation(scale, facing, at),
            );
            let mut cost = turn.abs() / 90.0
                + shift.abs()
                + 8.0 * physics.overlap(&standing, at + lift, facing, &filter).len() as f32;
            // Pieds à plat, du talon aux orteils.
            for (x, z) in [(0.1, 0.06), (-0.1, 0.06), (0.1, -0.18), (-0.1, -0.18)] {
                cost += 20.0 * (place.ground(x, z).abs() - 0.02).max(0.0);
            }
            for f in [self.lying.ready(), 0.45, 0.6, 0.75, 0.9, 0.96] {
                let Some(pose) = getup_pose(skeleton, self.lying, f, &|x, z| place.ground(x, z))
                else {
                    continue;
                };
                let pose = pose.globals(skeleton, place.root);
                if f == self.lying.ready() {
                    for (foot, from) in self.feet.iter().flatten() {
                        cost += 0.7 * position(&pose[*foot]).distance(*from) / scale.x;
                    }
                }
                for (node, m) in skeleton.nodes.iter().zip(pose) {
                    let part = joints::part_of(&node.name);
                    // Pieds et mains sont posés exprès sur le sol.
                    if matches!(part, None | Some(BodyPart::Foot | BodyPart::Hand)) {
                        continue;
                    }
                    let touched = physics.overlap(&limb, position(&m), Quat::IDENTITY, &filter);
                    cost += 3.0 * touched.len() as f32;
                }
            }
            if cost < best.0 {
                best = (cost, at, yaw);
            }
        }
        (best.1, best.2)
    }
}

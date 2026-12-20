//! Ragdoll actif (phase 33 bis) : chutes « réalistes » à la manière des jeux à physique
//! comportementale. Le corps est un ensemble de points (un par os, intégration de Verlet)
//! reliés par les contraintes de distance du ragdoll passif ; des **muscles** ramènent chaque
//! point vers la pose animée, avec une force qui dépend de l'état :
//!
//! - `Standing` : l'animation décide seule (poids physique 0) ; une poussée fait passer en
//!   `Stumbling`.
//! - `Stumbling` : muscles forts, le corps garde sa pose et dérive avec son centre de masse ;
//!   pas de rattrapage : la pose cible glisse sous le centre de masse (les pieds « suivent »).
//!   Centre de masse revenu au-dessus des pieds et lent → `Standing` (rattrapé). Trop penché
//!   ou trop long → `Falling`.
//! - `Falling` : jambes molles, tronc peu tenu ; **réflexe de protection** : les mains vont
//!   vers le point d'impact prévu, devant le corps dans le sens de la chute, avant la tête.
//! - `Down` : au sol, immobile ; après un délai → `GettingUp`.
//! - `GettingUp` : fondu de la pose physique vers l'animation, à la nouvelle position
//!   (le `Transform3d` est déplacé sous le bassin) ; puis `Standing`.
//!
//! Décidé par l'autorité (serveur, jeu local) et répliqué tel quel : les clients affichent
//! les mêmes points. Ordre fixe, `f32` : déterministe.

use bevy_ecs::component::Component;
use glam::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::foot_ik::GroundQuery;
use crate::ragdoll;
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
    /// Écart horizontal (m) entre le centre de masse et les pieds au-delà duquel le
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
    /// Positions au tick précédent (calculé).
    #[serde(default)]
    pub previous: Vec<[f32; 3]>,
    /// Pose physique au début du relevé (calculé).
    #[serde(default)]
    pub getup_from: Vec<[f32; 3]>,
    /// Temps de calme continu pendant la chute (calculé).
    #[serde(default)]
    pub calm: f32,
    /// Décalage horizontal des pieds de la cible (pas de rattrapage, calculé).
    #[serde(default)]
    pub step_offset: [f32; 3],
    /// Point du sol visé par les mains pendant la chute, fixé au début de la chute (calculé).
    #[serde(default)]
    pub impact: [f32; 3],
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
            previous: Vec::new(),
            getup_from: Vec::new(),
            calm: 0.0,
            step_offset: [0.0; 3],
            impact: [0.0; 3],
        }
    }
}

impl ActiveRagdoll {
    /// `true` si la pose affichée vient (au moins en partie) de la physique.
    #[must_use]
    pub fn drives_pose(&self) -> bool {
        self.state != RagdollState::Standing && !self.points.is_empty()
    }
}

/// Résultat d'un pas : nouvelle position du personnage (pieds) si elle a changé.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepOutcome {
    /// Nouvelle translation du `Transform3d` (rattrapé plus loin, ou relevé ailleurs).
    pub new_root: Option<Vec3>,
}

const GRAVITY: Vec3 = Vec3::new(0.0, -9.81, 0.0);
const ITERATIONS: usize = 10;
const RADIUS: f32 = 0.05;
/// Vitesse maximale des pas de rattrapage (m/s).
const CATCH_SPEED: f32 = 1.4;
/// Vitesse horizontale au-delà de laquelle des pas ne suffisent plus (m/s, force 1).
const FALL_SPEED: f32 = 1.1;
/// Durée du relevé (s).
const GETUP_TIME: f32 = 1.2;

/// Os utiles (indices dans le squelette), trouvés par nom.
struct Bones {
    pelvis: Option<usize>,
    head: Option<usize>,
    torso: Option<usize>,
    hands: [Option<usize>; 2],
    forearms: [Option<usize>; 2],
    feet: [Option<usize>; 2],
    legs: Vec<usize>,
    upper: Vec<usize>,
}

impl Bones {
    fn find(skeleton: &Skeleton) -> Self {
        let idx = |n: &str| skeleton.node_index(n);
        let side = |base: &str| [idx(&format!("{base}.G")), idx(&format!("{base}.D"))];
        let legs: Vec<usize> = ["cuisse", "tibia", "pied"]
            .iter()
            .flat_map(|b| side(b))
            .flatten()
            .collect();
        let upper: Vec<usize> = ["torse", "tete"]
            .iter()
            .map(|b| idx(b))
            .chain(["bras", "avant-bras", "main"].iter().flat_map(|b| side(b)))
            .flatten()
            .collect();
        Self {
            pelvis: idx("bassin"),
            head: idx("tete"),
            torso: idx("torse"),
            hands: side("main"),
            forearms: side("avant-bras"),
            feet: side("pied"),
            legs,
            upper,
        }
    }
}

fn v3(p: &[f32; 3]) -> Vec3 {
    Vec3::from(*p)
}

fn horizontal(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

fn mean(points: &[Vec3]) -> Vec3 {
    if points.is_empty() {
        return Vec3::ZERO;
    }
    points.iter().copied().sum::<Vec3>() / points.len() as f32
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Un pas de ragdoll actif. `targets` : matrices monde de la pose animée du tick (à la
/// position actuelle du personnage).
pub fn step(
    rag: &mut ActiveRagdoll,
    skeleton: &Skeleton,
    targets: &[Mat4],
    ground: &dyn GroundQuery,
    dt: f32,
) -> StepOutcome {
    let n = skeleton.nodes.len();
    let mut outcome = StepOutcome { new_root: None };
    if targets.len() != n || n == 0 || dt <= 0.0 {
        return outcome;
    }
    let target: Vec<Vec3> = targets.iter().map(|m| m.w_axis.truncate()).collect();
    let bones = Bones::find(skeleton);
    if rag.points.len() != n || rag.previous.len() != n {
        rag.points = target.iter().map(|p| p.to_array()).collect();
        rag.previous = rag.points.clone();
    }
    rag.timer += dt;
    let push = Vec3::from(rag.push);
    let trip = Vec3::from(rag.trip);
    rag.push = [0.0; 3];
    rag.trip = [0.0; 3];

    match rag.state {
        RagdollState::Standing => {
            // L'animation décide ; les points suivent (vitesse = celle de l'animation).
            rag.previous = std::mem::take(&mut rag.points);
            rag.points = target.iter().map(|p| p.to_array()).collect();
            rag.physics_weight = 0.0;
            if push.length_squared() > 1e-6 || trip.length_squared() > 1e-6 {
                apply_impulses(rag, skeleton, &bones, push, trip, dt);
                rag.state = RagdollState::Stumbling;
                rag.timer = 0.0;
                rag.calm = 0.0;
                rag.step_offset = [0.0; 3];
                // Croc-en-jambe : pieds balayés, aucun pas possible, chute vers l'arrière.
                if horizontal(trip).length() > 0.5 {
                    let pelvis = bones.pelvis.map_or(Vec3::ZERO, |i| v3(&rag.points[i]));
                    start_fall(rag, pelvis, -horizontal(trip).normalize_or_zero());
                }
            }
            return outcome;
        }
        RagdollState::GettingUp => {
            let s = smoothstep(rag.timer / GETUP_TIME);
            rag.previous = rag.points.clone();
            rag.points = rag
                .getup_from
                .iter()
                .zip(&target)
                .map(|(a, b)| v3(a).lerp(*b, s).to_array())
                .collect();
            rag.physics_weight = 1.0 - s;
            if rag.timer >= GETUP_TIME {
                rag.state = RagdollState::Standing;
                rag.timer = 0.0;
                rag.physics_weight = 0.0;
                rag.getup_from.clear();
            }
            return outcome;
        }
        _ => {}
    }

    if push.length_squared() > 1e-6 || trip.length_squared() > 1e-6 {
        apply_impulses(rag, skeleton, &bones, push, trip, dt);
    }

    let p: Vec<Vec3> = rag.points.iter().map(v3).collect();
    let prev: Vec<Vec3> = rag.previous.iter().map(v3).collect();
    let com = mean(&p);
    let target_com = mean(&target);
    let strength = rag.strength.max(0.0);

    let (k_upper, k_legs, damping) = match rag.state {
        RagdollState::Stumbling => (0.30 * strength, 0.30 * strength, 0.97),
        RagdollState::Falling => (0.0, 0.0, 0.985),
        _ => (0.0, 0.0, 0.9),
    };

    // Freinage par les pas : une fois les pieds revenus sous le corps, chaque appui absorbe
    // une part de l'élan (comme un humain qui se rattrape en deux ou trois pas).
    let planted = rag.state == RagdollState::Stumbling
        && (horizontal(com - target_com) - Vec3::from(rag.step_offset)).length() < 0.08;
    let damping = if planted { damping * 0.88 } else { damping };
    let mut next: Vec<Vec3> = (0..n)
        .map(|i| p[i] + (p[i] - prev[i]) * damping + GRAVITY * dt * dt)
        .collect();

    // Pose cible déplacée avec le corps : le haut du corps suit le centre de masse ; les pieds
    // le rattrapent par des pas à vitesse limitée (`CATCH_SPEED`). Poussée faible : les pieds
    // reviennent sous le corps ; poussée forte : le corps part trop vite et tombe.
    // Centre de masse prévu (inertie seule) : les muscles ne freinent pas l'élan.
    let drift = horizontal(com - target_com);
    let mut feet_offset = Vec3::from(rag.step_offset);
    if rag.state == RagdollState::Stumbling {
        let gap = drift - feet_offset;
        feet_offset += gap.clamp_length_max(CATCH_SPEED * dt);
    }
    rag.step_offset = feet_offset.to_array();
    let shifted: Vec<Vec3> = target
        .iter()
        .enumerate()
        .map(|(i, t)| {
            if bones.legs.contains(&i) {
                *t + feet_offset
            } else {
                *t + drift
            }
        })
        .collect();

    // Muscles : rapprochent chaque point de la pose cible déplacée.
    for i in 0..n {
        let k = if bones.legs.contains(&i) {
            k_legs
        } else if bones.upper.contains(&i) || Some(i) == bones.pelvis {
            k_upper
        } else {
            k_upper * 0.5
        };
        if k > 0.0 {
            next[i] = next[i].lerp(shifted[i], k.min(1.0));
        }
    }

    // Réflexe de protection : mains tendues vers le point d'impact choisi au début de la
    // chute. Une main qui touche le sol se relâche (le bras amortit puis reste passif).
    if rag.state == RagdollState::Falling && rag.protect {
        let impact = Vec3::from(rag.impact);
        let base = bones.pelvis.map_or(com, |i| p[i]);
        let dir = horizontal(impact - base).normalize_or_zero();
        let side = Vec3::Y.cross(dir).normalize_or_zero();
        let k = (0.35 * strength).min(1.0);
        for (s, (hand, forearm)) in bones.hands.iter().zip(&bones.forearms).enumerate() {
            let sign = if s == 0 { 1.0 } else { -1.0 };
            let Some(h) = hand else { continue };
            let floor = ground
                .ground_height(p[*h].x, p[*h].z, p[*h].y + 1.0)
                .unwrap_or(base.y - 1.0);
            if p[*h].y < floor + 0.1 {
                continue;
            }
            let mut goal = impact + side * (0.22 * sign);
            goal.y = ground
                .ground_height(goal.x, goal.z, goal.y + 2.0)
                .unwrap_or(floor)
                + 0.06;
            next[*h] = next[*h].lerp(goal, k);
            if let Some(f) = forearm {
                let mid = (goal + base + Vec3::Y * 0.4) * 0.5;
                next[*f] = next[*f].lerp(mid, k * 0.6);
            }
        }
        // La tête rentre un peu (menton vers la poitrine) : elle reste derrière les mains.
        if let (Some(h), Some(t)) = (bones.head, bones.torso) {
            let back = next[t] - dir * 0.05 + Vec3::Y * 0.1;
            next[h] = next[h].lerp(back, (0.15 * strength).min(1.0));
        }
    }

    let links = ragdoll::constraints(skeleton);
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
        for q in &mut next {
            if let Some(g) = ground.ground_height(q.x, q.z, q.y + 1.0) {
                let floor = g + RADIUS;
                if q.y < floor {
                    q.y = floor;
                }
            }
        }
    }
    // Frottement au sol (vitesse horizontale réduite pour les points posés).
    let mut new_prev = p.clone();
    for i in 0..n {
        if let Some(g) = ground.ground_height(next[i].x, next[i].z, next[i].y + 1.0)
            && next[i].y <= g + RADIUS + 1e-3
            && rag.state != RagdollState::Stumbling
        {
            let v = next[i] - p[i];
            new_prev[i] += Vec3::new(v.x, 0.0, v.z) * 0.35;
        }
    }

    rag.previous = new_prev.iter().map(|x| x.to_array()).collect();
    rag.points = next.iter().map(|x| x.to_array()).collect();

    // Transitions.
    let com_now = mean(&next);
    let speed = (com_now - com).length() / dt;
    let feet_now: Vec<Vec3> = bones.feet.iter().flatten().map(|&i| next[i]).collect();
    let feet_center = if feet_now.is_empty() {
        com_now
    } else {
        mean(&feet_now)
    };
    // Penché : haut du corps (torse, sinon centre de masse) par rapport aux pieds.
    let upper_now = bones.torso.map_or(com_now, |i| next[i]);
    let lean_now = horizontal(upper_now - feet_center).length();
    match rag.state {
        RagdollState::Stumbling => {
            rag.physics_weight = 1.0;
            let ground_y = ground
                .ground_height(com_now.x, com_now.z, com_now.y + 1.0)
                .unwrap_or(0.0);
            let root = Vec3::new(feet_center.x, ground_y, feet_center.z);
            // Trop d'élan pour être rattrapé par des pas, ou trop penché : chute.
            let capacity = strength.clamp(0.3, 2.0);
            if speed > FALL_SPEED * capacity
                || lean_now > rag.fall_lean * capacity
                || rag.timer > 2.0
            {
                // Sens de la chute : celui de l'élan, sinon celui du penché.
                let vel = horizontal(com_now - com);
                let dir = vel
                    .try_normalize()
                    .or_else(|| horizontal(upper_now - feet_center).try_normalize())
                    .unwrap_or(Vec3::Z);
                let pelvis = bones.pelvis.map_or(com_now, |i| next[i]);
                start_fall(rag, pelvis, dir);
            } else if speed < 0.25 && lean_now < 0.15 && rag.timer > 0.3 {
                // Rattrapé : l'animation reprend sous les pieds actuels.
                rag.state = RagdollState::GettingUp;
                rag.getup_from = rag.points.clone();
                rag.timer = 0.0;
                outcome.new_root = Some(root);
            }
        }
        RagdollState::Falling => {
            rag.physics_weight = 1.0;
            rag.calm = if speed < 0.35 { rag.calm + dt } else { 0.0 };
            if rag.timer > 0.5 && rag.calm > 0.4 {
                rag.state = RagdollState::Down;
                rag.timer = 0.0;
            }
        }
        RagdollState::Down => {
            rag.physics_weight = 1.0;
            if rag.timer >= rag.down_time {
                let pelvis = bones.pelvis.map_or(com_now, |i| next[i]);
                let ground_y = ground
                    .ground_height(pelvis.x, pelvis.z, pelvis.y + 1.0)
                    .unwrap_or(0.0);
                outcome.new_root = Some(Vec3::new(pelvis.x, ground_y, pelvis.z));
                rag.state = RagdollState::GettingUp;
                rag.getup_from = rag.points.clone();
                rag.timer = 0.0;
            }
        }
        _ => {}
    }
    outcome
}

/// Passe en chute dans le sens `dir` : les mains visent le sol à 0,9 m devant le bassin.
fn start_fall(rag: &mut ActiveRagdoll, pelvis: Vec3, dir: Vec3) {
    rag.state = RagdollState::Falling;
    rag.timer = 0.0;
    rag.calm = 0.0;
    rag.falls += 1;
    rag.impact = (horizontal(pelvis) + dir * 0.9).to_array();
}

/// Applique une poussée (vitesse) et un croc-en-jambe aux points.
fn apply_impulses(
    rag: &mut ActiveRagdoll,
    skeleton: &Skeleton,
    bones: &Bones,
    push: Vec3,
    trip: Vec3,
    dt: f32,
) {
    let pushed = if rag.push_bone.is_empty() {
        None
    } else {
        skeleton.node_index(&rag.push_bone)
    };
    let pushed_pos = pushed.and_then(|i| rag.points.get(i)).map(v3);
    for i in 0..rag.points.len() {
        let p = v3(&rag.points[i]);
        let mut v = Vec3::ZERO;
        if push.length_squared() > 0.0 {
            let w = match pushed_pos {
                // Plus fort près de l'os poussé.
                Some(at) => (1.0 - p.distance(at) / 1.2).clamp(0.25, 1.0),
                None if bones.legs.contains(&i) => 0.45,
                None => 1.0,
            };
            v += push * w;
        }
        if trip.length_squared() > 0.0 {
            if bones.legs.contains(&i) {
                v += trip;
            } else if bones.upper.contains(&i) {
                v -= trip * 0.35;
            }
        }
        let prev = p - v * dt;
        if let Some(slot) = rag.previous.get_mut(i) {
            *slot = prev.to_array();
        }
    }
}

/// Matrices monde affichées : pose physique (rotations déduites des points) mélangée à la
/// pose animée selon [`ActiveRagdoll::physics_weight`].
#[must_use]
pub fn globals(
    rag: &ActiveRagdoll,
    skeleton: &Skeleton,
    root: Mat4,
    animated: &[Mat4],
) -> Option<Vec<Mat4>> {
    let physical = ragdoll::globals_from_points(&rag.points, skeleton, root)?;
    let w = rag.physics_weight.clamp(0.0, 1.0);
    if w >= 1.0 || animated.len() != physical.len() {
        return Some(physical);
    }
    Some(
        physical
            .iter()
            .zip(animated)
            .map(|(p, a)| {
                let (sp, rp, tp) = p.to_scale_rotation_translation();
                let (sa, ra, ta) = a.to_scale_rotation_translation();
                Mat4::from_scale_rotation_translation(
                    sa.lerp(sp, w),
                    ra.slerp(rp, w).normalize(),
                    ta.lerp(tp, w),
                )
            })
            .collect(),
    )
}

//! Allure (phase 79) : motion matching.
//!
//! Au lieu d'une machine à états écrite à la main, le personnage cherche, plusieurs fois par
//! seconde, **la pose de sa base de mouvements qui ressemble le plus à ce qu'il fait et à ce
//! qu'on lui demande** : position et vitesse des pieds, vitesse du bassin, et trajectoire
//! voulue pour les 0,6 s à venir. Quand une autre pose est nettement meilleure, il y passe
//! par un fondu ; sinon il continue son clip.
//!
//! - [`MotionDatabase`] : base de mouvements construite depuis les clips d'un modèle (une
//!   pose tous les 1/30 s, 21 caractéristiques normalisées, vitesse propre de chaque clip
//!   déduite du pied en appui).
//! - [`Allure`] : composant. Entrée : vitesse et orientation voulues. État décidé par
//!   l'autorité et répliqué : têtes de lecture ([`Playhead`]) ancrées sur des ticks, donc
//!   la pose ne dépend que du tick affiché : identique sur tous les clients.
//! - Déplacement par l'appui (`drive_root`, PNJ) : le corps avance de façon à ce que le pied
//!   en appui reste fixe au sol. Pas de glissement, même pendant les fondus et les virages
//!   (le personnage pivote autour de son pied d'appui).
//! - Déplacement externe (`drive_root = false`, joueurs) : le jeu déplace l'entité (règle
//!   réseau prédite) ; Allure choisit le clip d'après la vitesse réelle et règle la vitesse de
//!   lecture pour que les pieds suivent le sol. [`predict_allure`] rejoue la même recherche
//!   chez le client pour son propre joueur (prédiction, pas d'attente du serveur).
//!
//! Compatible avec l'IK des pieds (phase 31, appliquée après) et le ragdoll actif (la pose
//! d'Allure sert de cible aux muscles ; le déplacement s'arrête pendant la chute).

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use glam::{DVec3, Mat4, Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

use crate::assets::AnimAssets;
use crate::error::AnimError;
use crate::foot_ik::legs;
use crate::ik::two_bone_ik;
use crate::pose::LocalPose;
use crate::retarget::standard_name;
use crate::skeleton::{AnimationClip, Skeleton};

/// Clips de locomotion utilisés par défaut (ceux qui existent dans le modèle).
pub const DEFAULT_CLIPS: &[&str] = &["repos", "marche", "course", "recul"];
/// Poses échantillonnées par seconde de clip.
pub const SAMPLE_RATE: f32 = 30.0;
/// Instants futurs de la trajectoire comparée (s).
pub const TRAJECTORY_TIMES: [f32; 3] = [0.2, 0.4, 0.6];
/// Nombre de caractéristiques d'une pose : trajectoire (3 × 2), pieds (2 × 3), vitesses des
/// pieds (2 × 3), vitesse du bassin (3).
pub const FEATURES: usize = 21;

/// Groupes de caractéristiques : (début, fin, poids).
const GROUPS: [(usize, usize, f32); 4] = [(0, 6, 1.0), (6, 12, 0.6), (12, 18, 0.4), (18, 21, 0.4)];
/// Raideur du ressort de la trajectoire voulue (1/s).
const TRAJECTORY_STIFFNESS: f32 = 6.0;
/// Un pied est en appui sous cette hauteur au-dessus de sa hauteur de repos (m).
const CONTACT_MARGIN: f32 = 0.012;

type Features = [f32; FEATURES];

/// Clip de la base.
#[derive(Debug, Clone, PartialEq)]
pub struct DbClip {
    /// Nom du clip dans le modèle.
    pub name: String,
    /// Durée (s).
    pub duration: f32,
    /// Vitesse propre du clip dans le repère du modèle (m/s, avant = −Z), déduite du pied
    /// en appui (clips « sur place »).
    pub velocity: Vec3,
    first: usize,
    count: usize,
}

/// Pose de la base.
#[derive(Debug, Clone, PartialEq)]
pub struct DbFrame {
    /// Indice du clip dans [`MotionDatabase::clips`].
    pub clip: usize,
    /// Temps dans le clip (s).
    pub time: f32,
    /// Caractéristiques normalisées.
    pub features: [f32; FEATURES],
    /// Chevilles gauche et droite (repère du modèle, m).
    pub feet: [Vec3; 2],
}

/// Base de mouvements d'un modèle.
#[derive(Debug, Clone)]
pub struct MotionDatabase {
    /// Modèle `.glb`.
    pub model: String,
    /// Clips retenus.
    pub clips: Vec<DbClip>,
    /// Toutes les poses, clip par clip.
    pub frames: Vec<DbFrame>,
    /// Échelle de chaque caractéristique (poids / écart type).
    scale: Features,
    /// Chevilles gauche et droite.
    pub feet: [usize; 2],
    /// Bassin.
    pub hip: usize,
    /// Hauteur sous laquelle une cheville est en appui (repère du modèle, m).
    pub contact_height: f32,
}

fn node(skeleton: &Skeleton, standard: &str) -> Option<usize> {
    skeleton.node_index(standard).or_else(|| {
        skeleton
            .nodes
            .iter()
            .position(|n| standard_name(&n.name) == Some(standard))
    })
}

fn wrap(time: f32, duration: f32) -> f32 {
    if duration <= 0.0 {
        0.0
    } else {
        time.rem_euclid(duration)
    }
}

impl MotionDatabase {
    /// Construit la base depuis `clips` (nom, clip) du squelette `skeleton`.
    ///
    /// # Errors
    /// [`AnimError::Model`] sans jambes reconnues (`cuisse/tibia/pied.G|D` ou Mixamo) ou
    /// sans clip.
    pub fn build(
        model: &str,
        skeleton: &Skeleton,
        clips: &[(String, Arc<AnimationClip>)],
    ) -> Result<Self, AnimError> {
        let fail = |reason: String| AnimError::Model {
            path: model.to_owned(),
            reason,
        };
        let found = legs(skeleton, &[]);
        let (Some(left), Some(right)) = (found.first(), found.get(1)) else {
            return Err(fail(format!(
                "Allure a besoin de deux jambes (cuisse/tibia/pied.G|D ou noms Mixamo) ; os existants : {}",
                skeleton.node_names().join(", ")
            )));
        };
        if clips.is_empty() {
            return Err(fail(format!(
                "aucun clip pour la base de mouvements ; clips existants : {}",
                skeleton.clip_names().join(", ")
            )));
        }
        let feet = [left.chain[2], right.chain[2]];
        let hip = node(skeleton, "bassin")
            .or_else(|| skeleton.nodes.get(left.chain[0])?.parent)
            .unwrap_or(0);
        let contact_height = left.ankle_height.min(right.ankle_height) + CONTACT_MARGIN;
        let mut db = Self {
            model: model.to_owned(),
            clips: Vec::new(),
            frames: Vec::new(),
            scale: [1.0; FEATURES],
            feet,
            hip,
            contact_height,
        };
        let mut raw: Vec<Features> = Vec::new();
        for (name, clip) in clips {
            let velocity = db.clip_velocity(skeleton, clip);
            let first = db.frames.len();
            let count = ((clip.duration * SAMPLE_RATE).round() as usize).max(1);
            for k in 0..count {
                let time = k as f32 / SAMPLE_RATE;
                let f = db.raw_features(skeleton, clip, time, velocity);
                let foot = |k: usize| Vec3::new(f[6 + k * 3], f[7 + k * 3], f[8 + k * 3]);
                db.frames.push(DbFrame {
                    clip: db.clips.len(),
                    time,
                    features: [0.0; FEATURES],
                    feet: [foot(0), foot(1)],
                });
                raw.push(f);
            }
            db.clips.push(DbClip {
                name: name.clone(),
                duration: clip.duration,
                velocity,
                first,
                count,
            });
        }
        // Normalisation par groupe : écart type moyen du groupe, puis poids.
        let n = raw.len() as f32;
        for (start, end, weight) in GROUPS {
            let mut spread = 0.0;
            for i in start..end {
                let mean = raw.iter().map(|f| f[i]).sum::<f32>() / n;
                let var = raw.iter().map(|f| (f[i] - mean).powi(2)).sum::<f32>() / n;
                spread += var.sqrt();
            }
            let std = (spread / (end - start) as f32).max(1e-3);
            for s in &mut db.scale[start..end] {
                *s = weight / std;
            }
        }
        for (frame, f) in db.frames.iter_mut().zip(&raw) {
            for i in 0..FEATURES {
                frame.features[i] = f[i] * db.scale[i];
            }
        }
        Ok(db)
    }

    /// Vitesse propre d'un clip sur place : opposée de la vitesse moyenne du pied en appui.
    fn clip_velocity(&self, skeleton: &Skeleton, clip: &AnimationClip) -> Vec3 {
        let steps = ((clip.duration * 60.0).ceil() as usize).max(2);
        let dt = clip.duration / steps as f32;
        if dt <= 0.0 {
            return Vec3::ZERO;
        }
        let feet = |t: f32| {
            let g = LocalPose::sample(skeleton, clip, t, true).globals(skeleton, Mat4::IDENTITY);
            self.feet
                .map(|i| g.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate()))
        };
        let (mut sum, mut count) = (Vec3::ZERO, 0_u32);
        let mut prev = feet(0.0);
        for k in 1..=steps {
            let next = feet(k as f32 * dt);
            for (a, b) in prev.iter().zip(&next) {
                if a.y < self.contact_height && b.y < self.contact_height {
                    sum += (*b - *a) / dt;
                    count += 1;
                }
            }
            prev = next;
        }
        if count == 0 {
            return Vec3::ZERO;
        }
        let v = -sum / count as f32;
        let v = Vec3::new(v.x, 0.0, v.z);
        if v.length() < 0.05 { Vec3::ZERO } else { v }
    }

    fn raw_features(
        &self,
        skeleton: &Skeleton,
        clip: &AnimationClip,
        time: f32,
        velocity: Vec3,
    ) -> Features {
        let h = 1.0 / SAMPLE_RATE;
        let at =
            |t: f32| LocalPose::sample(skeleton, clip, t, true).globals(skeleton, Mat4::IDENTITY);
        let (a, b) = (at(time - h * 0.5), at(time + h * 0.5));
        let p = |g: &[Mat4], i: usize| g.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
        let mut f = [0.0; FEATURES];
        for (k, t) in TRAJECTORY_TIMES.iter().enumerate() {
            f[k * 2] = velocity.x * t;
            f[k * 2 + 1] = velocity.z * t;
        }
        for (k, &foot) in self.feet.iter().enumerate() {
            let pos = (p(&a, foot) + p(&b, foot)) * 0.5;
            let vel = (p(&b, foot) - p(&a, foot)) / h + velocity;
            f[6 + k * 3..9 + k * 3].copy_from_slice(&pos.to_array());
            f[12 + k * 3..15 + k * 3].copy_from_slice(&vel.to_array());
        }
        let hip = (p(&b, self.hip) - p(&a, self.hip)) / h + velocity;
        f[18..21].copy_from_slice(&hip.to_array());
        f
    }

    /// Indice du clip `name`.
    #[must_use]
    pub fn clip_index(&self, name: &str) -> Option<usize> {
        self.clips.iter().position(|c| c.name == name)
    }

    /// Pose de la base la plus proche du temps `time` du clip `clip` (en boucle).
    #[must_use]
    pub fn frame_at(&self, clip: usize, time: f32) -> Option<&DbFrame> {
        let c = self.clips.get(clip)?;
        let t = wrap(time, c.duration);
        let k = ((t * SAMPLE_RATE).round() as usize) % c.count;
        self.frames.get(c.first + k)
    }

    /// Coût entre une requête normalisée et une pose (somme des carrés).
    #[must_use]
    pub fn cost(query: &[f32; FEATURES], frame: &DbFrame) -> f32 {
        query
            .iter()
            .zip(&frame.features)
            .map(|(a, b)| (a - b).powi(2))
            .sum()
    }

    /// Requête normalisée : pieds et bassin de la pose `current` (clip, temps), sinon d'une
    /// pose de repos ; trajectoire voulue `trajectory` (repère du personnage, m, (x, z)).
    #[must_use]
    pub fn query(&self, current: Option<(usize, f32)>, trajectory: [Vec2; 3]) -> [f32; FEATURES] {
        let mut q = current
            .and_then(|(c, t)| self.frame_at(c, t))
            .or_else(|| {
                // Repos : le clip le plus lent.
                let slowest = self
                    .clips
                    .iter()
                    .enumerate()
                    .min_by(|a, b| a.1.velocity.length().total_cmp(&b.1.velocity.length()))?;
                self.frame_at(slowest.0, 0.0)
            })
            .map_or([0.0; FEATURES], |f| f.features);
        for (k, p) in trajectory.iter().enumerate() {
            q[k * 2] = p.x * self.scale[k * 2];
            q[k * 2 + 1] = p.y * self.scale[k * 2 + 1];
        }
        q
    }

    /// Meilleure pose pour `query` : (indice dans [`Self::frames`], coût). Parcours complet,
    /// premier minimum gardé : déterministe.
    #[must_use]
    pub fn search(
        &self,
        query: &[f32; FEATURES],
        allowed: &dyn Fn(&DbClip, &DbFrame) -> bool,
    ) -> Option<(usize, f32)> {
        let mut best: Option<(usize, f32)> = None;
        for (i, frame) in self.frames.iter().enumerate() {
            if !self
                .clips
                .get(frame.clip)
                .is_some_and(|c| allowed(c, frame))
            {
                continue;
            }
            let cost = Self::cost(query, frame);
            if best.is_none_or(|(_, b)| cost < b) {
                best = Some((i, cost));
            }
        }
        best
    }
}

/// Cache des bases de mouvements (ressource ECS), par modèle et liste de clips.
#[derive(Resource, Default)]
pub struct MotionDbCache(Mutex<HashMap<String, Arc<MotionDatabase>>>);

impl MotionDbCache {
    /// Base du modèle `model` pour `clips` (vide : [`DEFAULT_CLIPS`] présents dans le
    /// modèle). Construite une fois, puis gardée.
    ///
    /// # Errors
    /// Modèle illisible, clip inconnu, jambes absentes.
    pub fn get(
        &self,
        assets: &AnimAssets,
        model: &str,
        clips: &[String],
    ) -> Result<Arc<MotionDatabase>, AnimError> {
        let key = format!("{model}|{}", clips.join(","));
        if let Ok(cache) = self.0.lock()
            && let Some(db) = cache.get(&key)
        {
            return Ok(db.clone());
        }
        let skeleton = assets.skeleton(model)?;
        let names: Vec<String> = if clips.is_empty() {
            let present: Vec<String> = DEFAULT_CLIPS
                .iter()
                .filter(|c| skeleton.clip_index(c).is_some())
                .map(|c| (*c).to_owned())
                .collect();
            if present.is_empty() {
                skeleton
                    .clip_names()
                    .iter()
                    .map(|c| (*c).to_owned())
                    .collect()
            } else {
                present
            }
        } else {
            clips.to_vec()
        };
        let mut loaded = Vec::new();
        for name in names {
            let clip = assets.clip(model, &name)?;
            loaded.push((name, clip));
        }
        let db = Arc::new(MotionDatabase::build(model, &skeleton, &loaded)?);
        if let Ok(mut cache) = self.0.lock() {
            cache.insert(key, db.clone());
        }
        Ok(db)
    }
}

/// Tête de lecture d'un clip, ancrée sur un tick : temps au tick `t` =
/// `time + (t − tick) × dt × rate`. Ne change qu'aux transitions (peu de réplication).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Playhead {
    /// Clip.
    pub clip: String,
    /// Tick d'ancrage.
    pub tick: u64,
    /// Temps du clip au tick d'ancrage (s).
    pub time: f32,
    /// Vitesse de lecture (1 = normale).
    #[serde(default = "one")]
    pub rate: f32,
}

fn one() -> f32 {
    1.0
}

impl Playhead {
    /// Temps du clip au tick `tick` (fractionnaire), pas fixe `dt`.
    #[must_use]
    pub fn time_at(&self, tick: f64, dt: f32) -> f32 {
        self.time + ((tick - self.tick as f64) as f32) * dt * self.rate
    }
}

/// Clips joués : clip courant et clip quitté pendant le fondu.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AllureTrack {
    /// Clip courant.
    #[serde(default)]
    pub current: Option<Playhead>,
    /// Clip quitté (fondu en cours).
    #[serde(default)]
    pub previous: Option<Playhead>,
    /// Tick de début du fondu.
    #[serde(default)]
    pub blend_tick: u64,
    /// Nombre de transitions depuis le début.
    #[serde(default)]
    pub transitions: u32,
}

fn default_clips() -> Vec<String> {
    Vec::new()
}
fn yes() -> bool {
    true
}
fn default_turn_rate() -> f32 {
    360.0
}
fn default_blend_time() -> f32 {
    0.3
}
fn default_search_every() -> u32 {
    2
}
fn default_tick_dt() -> f32 {
    0.05
}

/// Composant « Allure » : motion matching d'un personnage.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Allure {
    /// Clips de la base (vide : [`DEFAULT_CLIPS`] présents dans le modèle).
    #[serde(default = "default_clips")]
    pub clips: Vec<String>,
    /// Vitesse voulue, repère monde (m/s ; Y ignoré). Utilisée avec `drive_root`.
    #[serde(default)]
    pub velocity: [f32; 3],
    /// Orientation voulue (lacet en degrés) ; absente : le personnage regarde où il va.
    #[serde(default)]
    pub facing: Option<f32>,
    /// `true` : se déplace sans tourner (pas chassés, recul) ; `false` : tourne vers sa
    /// direction de marche et n'utilise pas les clips qui reculent.
    #[serde(default)]
    pub strafe: bool,
    /// `true` (PNJ) : Allure déplace l'entité par le pied d'appui ; `false` (joueurs) : le
    /// jeu la déplace, Allure suit sa vitesse réelle. Un PNJ sans vitesse demandée que la
    /// navigation déplace est suivi de la même façon.
    #[serde(default = "yes")]
    pub drive_root: bool,
    /// Vitesse de rotation maximale (degrés/s).
    #[serde(default = "default_turn_rate")]
    pub turn_rate: f32,
    /// Durée d'un fondu entre deux poses (s).
    #[serde(default = "default_blend_time")]
    pub blend_time: f32,
    /// Recherche tous les N ticks (sur les ticks multiples de N : même instant partout).
    #[serde(default = "default_search_every")]
    pub search_every: u32,
    /// Durée d'un tick de l'autorité (s), recopiée à chaque pas.
    #[serde(default = "default_tick_dt")]
    pub tick_dt: f32,
    /// Clips joués, décidés par l'autorité (répliqués).
    #[serde(default)]
    pub track: AllureTrack,
    /// Chevilles épinglées au sol (position monde, gauche puis droite) : un pied posé
    /// pendant un fondu y reste tenu par IK jusqu'à ce que l'animation le lève. Décidé par
    /// l'autorité, répliqué (ne change qu'à la pose et à la levée du pied).
    #[serde(default)]
    pub locks: [Option<[f32; 3]>; 2],
    /// Tick affiché (local : tick du pas fixe, ou tick serveur affiché chez un client).
    #[serde(default)]
    pub display_tick: f64,
    /// Coût de la dernière recherche (local, outils MCP).
    #[serde(default)]
    pub cost: f32,
    /// Prédiction du joueur local (local au client) : clips et tick prédits.
    #[serde(default)]
    pub predicted: Option<AllureTrack>,
    /// Tick prédit (local au client).
    #[serde(default)]
    pub predicted_tick: f64,
    /// Dernière position vue par la prédiction et son tick (local au client).
    #[serde(default)]
    pub predicted_from: Option<([f32; 3], f64)>,
}

impl Default for Allure {
    fn default() -> Self {
        Self {
            clips: Vec::new(),
            velocity: [0.0; 3],
            facing: None,
            strafe: false,
            drive_root: true,
            turn_rate: default_turn_rate(),
            blend_time: default_blend_time(),
            search_every: default_search_every(),
            tick_dt: default_tick_dt(),
            track: AllureTrack::default(),
            locks: [None; 2],
            display_tick: 0.0,
            cost: 0.0,
            predicted: None,
            predicted_tick: 0.0,
            predicted_from: None,
        }
    }
}

/// Champs d'[`Allure`] propres à chaque machine (jamais répliqués).
pub const ALLURE_LOCAL_FIELDS: &[&str] = &[
    "display_tick",
    "cost",
    "predicted",
    "predicted_tick",
    "predicted_from",
];

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Lacet (rad) d'une direction au sol (x, z) : avant du modèle = −Z.
#[must_use]
pub fn yaw_of(direction: Vec3) -> f32 {
    (-direction.x).atan2(-direction.z)
}

fn rotate(yaw: f32, v: Vec3) -> Vec3 {
    Quat::from_rotation_y(yaw) * v
}

/// Rapproche l'angle `from` de `to` d'au plus `max` (rad), par le plus court chemin.
fn approach_angle(from: f32, to: f32, max: f32) -> f32 {
    let diff =
        (to - from + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    let max = max.max(0.0);
    from + diff.clamp(-max, max)
}

impl Allure {
    /// Clips joués à afficher : prédiction (joueur local) sinon réplique.
    fn shown(&self) -> (&AllureTrack, f64) {
        match &self.predicted {
            Some(p) => (p, self.predicted_tick),
            None => (&self.track, self.display_tick),
        }
    }

    /// Poids du clip courant au tick `tick` (1 hors fondu).
    #[must_use]
    pub fn blend_weight(&self, track: &AllureTrack, tick: f64) -> f32 {
        if track.previous.is_none() || self.blend_time <= 0.0 {
            return 1.0;
        }
        let elapsed = ((tick - track.blend_tick as f64) as f32) * self.tick_dt;
        smoothstep(elapsed / self.blend_time)
    }

    fn track_pose(
        &self,
        track: &AllureTrack,
        tick: f64,
        skeleton: &Skeleton,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) -> LocalPose {
        let sample = |p: &Playhead| {
            clips(&p.clip)
                .map(|c| LocalPose::sample(skeleton, &c, p.time_at(tick, self.tick_dt), true))
        };
        let Some(mut pose) = track.current.as_ref().and_then(sample) else {
            return LocalPose::rest(skeleton);
        };
        let w = self.blend_weight(track, tick);
        if w < 1.0
            && let Some(mut from) = track.previous.as_ref().and_then(sample)
        {
            from.blend(&pose, w);
            pose = from;
        }
        pose
    }

    /// Pose locale affichée. `extra` : avance en secondes depuis le tick affiché
    /// (interpolation du rendu).
    #[must_use]
    pub fn pose(
        &self,
        skeleton: &Skeleton,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
        extra: f32,
    ) -> LocalPose {
        let (track, tick) = self.shown();
        let tick = tick + f64::from(extra / self.tick_dt.max(1e-4));
        self.track_pose(track, tick, skeleton, clips)
    }

    /// Pose locale des clips répliqués au tick `tick` exactement (tests, comparaisons).
    #[must_use]
    pub fn pose_at(
        &self,
        tick: f64,
        skeleton: &Skeleton,
        clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    ) -> LocalPose {
        self.track_pose(&self.track, tick, skeleton, clips)
    }

    /// Nom du clip courant (vide avant la première recherche).
    #[must_use]
    pub fn current_clip(&self) -> &str {
        self.track.current.as_ref().map_or("", |p| p.clip.as_str())
    }
}

/// Entrée d'une recherche.
#[derive(Debug, Clone, Copy)]
pub struct SearchInput {
    /// Tick de la recherche.
    pub tick: u64,
    /// Vitesse actuelle, monde (m/s).
    pub velocity: Vec3,
    /// Vitesse voulue, monde (m/s).
    pub desired: Vec3,
    /// Lacet actuel (rad).
    pub yaw: f32,
    /// Lacet visé (rad), s'il y en a un.
    pub target_yaw: Option<f32>,
    /// Vitesse de lecture imposée par un déplacement externe (m/s réelle), sinon `None`.
    pub external_speed: Option<f32>,
}

/// Trajectoire voulue dans le repère du personnage (ressort critique vers `desired`).
fn trajectory(allure: &Allure, input: &SearchInput) -> [Vec2; 3] {
    let k = TRAJECTORY_STIFFNESS;
    TRAJECTORY_TIMES.map(|t| {
        let p = input.desired * t + (input.velocity - input.desired) * ((1.0 - (-k * t).exp()) / k);
        let yaw = match input.target_yaw {
            Some(target) if !allure.strafe || allure.facing.is_some() => {
                approach_angle(input.yaw, target, allure.turn_rate.to_radians() * t)
            }
            _ => input.yaw,
        };
        let local = rotate(-yaw, p);
        Vec2::new(local.x, local.z)
    })
}

/// Une recherche : garde le clip courant ou passe, par un fondu, à une pose nettement
/// meilleure. Renvoie le coût de la pose retenue. Fonction pure de ses entrées : le serveur
/// et la prédiction du client trouvent la même chose.
pub fn search_step(
    allure: &Allure,
    track: &mut AllureTrack,
    db: &MotionDatabase,
    input: &SearchInput,
) -> f32 {
    let dt = allure.tick_dt;
    let tick = input.tick as f64;
    let rate_for = |clip: usize| {
        input.external_speed.map_or(1.0, |speed| {
            let own = db.clips.get(clip).map_or(0.0, |c| c.velocity.length());
            if own < 0.1 {
                1.0
            } else {
                (speed / own).clamp(0.6, 1.8)
            }
        })
    };
    let current = track
        .current
        .as_ref()
        .and_then(|p| Some((db.clip_index(&p.clip)?, p.time_at(tick, dt))));
    let query = db.query(current, trajectory(allure, input));
    let strafe = allure.strafe;
    // Un pied posé dans la pose actuelle doit, dans la candidate, être posé au même endroit
    // ou bien levé franchement juste au-dessus (sinon le fondu le ferait glisser au sol).
    let planted = current.and_then(|(c, t)| db.frame_at(c, t)).map(|f| f.feet);
    let h = db.contact_height;
    let allowed = |c: &DbClip, frame: &DbFrame| {
        (strafe || c.velocity.z <= 0.05)
            && planted.is_none_or(|cur| {
                cur.iter().zip(&frame.feet).all(|(a, b)| {
                    let d = Vec2::new(a.x - b.x, a.z - b.z).length();
                    a.y >= h || (b.y < h && d < 0.03) || (b.y >= h + 0.04 && d < 0.08)
                })
            })
    };
    let Some((best, best_cost)) = db.search(&query, &allowed) else {
        return 0.0;
    };
    let Some(frame) = db.frames.get(best) else {
        return 0.0;
    };
    let Some(clip) = db.clips.get(frame.clip) else {
        return 0.0;
    };
    let fresh = Playhead {
        clip: clip.name.clone(),
        tick: input.tick,
        time: frame.time,
        rate: rate_for(frame.clip),
    };
    let Some((cur_clip, cur_time)) = current else {
        track.current = Some(fresh);
        track.previous = None;
        return best_cost;
    };
    let cur_cost = db
        .frame_at(cur_clip, cur_time)
        .map_or(f32::MAX, |f| MotionDatabase::cost(&query, f));
    // Fondu fini : on oublie le clip quitté.
    let blending = track.previous.is_some()
        && ((tick - track.blend_tick as f64) as f32) * dt < allure.blend_time;
    if !blending {
        track.previous = None;
    }
    let duration = db.clips.get(cur_clip).map_or(0.0, |c| c.duration);
    let near = frame.clip == cur_clip && {
        let d = (wrap(frame.time, duration) - wrap(cur_time, duration)).abs();
        d.min(duration - d) < 0.25
    };
    if !blending && !near && best_cost < cur_cost * 0.85 - 0.05 {
        track.previous = track.current.take();
        track.current = Some(fresh);
        track.blend_tick = input.tick;
        track.transitions += 1;
        return best_cost;
    }
    // Même clip : vitesse de lecture recalée sur la vitesse réelle (déplacement externe).
    let rate = rate_for(cur_clip);
    if let Some(p) = track.current.as_mut()
        && (p.rate - rate).abs() > 0.05 * rate
    {
        *p = Playhead {
            clip: p.clip.clone(),
            tick: input.tick,
            time: wrap(cur_time, duration),
            rate,
        };
    }
    cur_cost
}

/// État du déplacement par l'appui (autorité seulement).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RootState {
    /// Pied en appui (0 gauche, 1 droit).
    pub contact: Option<usize>,
    /// Position monde du pied en appui (m).
    pub anchor: Vec3,
    /// Vitesse du corps au dernier tick (m/s).
    pub velocity: Vec3,
    /// Vitesse « simulée » : ressort vers la vitesse voulue, indépendant de l'animation
    /// (point de départ de la trajectoire comparée).
    pub simulated: Vec3,
    /// Point du monde d'où sont mesurées ces positions.
    pub origin: DVec3,
    /// Position au dernier tick (déplacement externe : vitesse mesurée).
    pub last: Vec3,
}

impl RootState {
    /// Mesure ces positions depuis `origin`.
    pub(crate) fn measure_from(&mut self, origin: DVec3) {
        let shift = (self.origin - origin).as_vec3();
        self.anchor += shift;
        self.last += shift;
        self.origin = origin;
    }
}

/// États du déplacement par l'appui, par entité (ressource de l'autorité).
#[derive(Resource, Default)]
pub struct AllureRoots(pub HashMap<Entity, RootState>);

fn feet_model(
    db: &MotionDatabase,
    allure: &Allure,
    track: &AllureTrack,
    tick: f64,
    skeleton: &Skeleton,
    clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
) -> [Vec3; 2] {
    let g = allure
        .track_pose(track, tick, skeleton, clips)
        .globals(skeleton, Mat4::IDENTITY);
    db.feet
        .map(|i| g.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate()))
}

/// Résultat d'un pas d'Allure sur l'autorité.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepOutcome {
    /// Nouvelle position (déplacement par l'appui).
    pub translation: Option<Vec3>,
    /// Nouveau lacet (degrés).
    pub yaw_degrees: Option<f32>,
}

/// Contexte d'un pas d'Allure sur l'autorité.
pub struct StepContext<'a> {
    /// Base de mouvements.
    pub db: &'a MotionDatabase,
    /// Squelette.
    pub skeleton: &'a Skeleton,
    /// Clips par nom.
    pub clips: &'a dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    /// Tick de ce pas.
    pub tick: u64,
    /// Pas fixe (s).
    pub dt: f32,
    /// Position et lacet (degrés) de l'entité.
    pub translation: Vec3,
    /// Lacet de l'entité (degrés).
    pub yaw_degrees: f32,
    /// `false` quand le ragdoll actif mène la pose (pas de déplacement).
    pub move_root: bool,
}

/// Un tick d'Allure sur l'autorité : recherche (ticks multiples de `search_every`),
/// rotation et déplacement par le pied d'appui.
pub fn step(allure: &mut Allure, root: &mut RootState, ctx: &StepContext<'_>) -> StepOutcome {
    let dt = ctx.dt.max(1e-4);
    allure.tick_dt = dt;
    let yaw = ctx.yaw_degrees.to_radians();
    let before = allure.track.clone();
    let desired_world = Vec3::new(allure.velocity[0], 0.0, allure.velocity[2]);
    // Déplacé par autre chose (navigation, script) sans vitesse demandée à Allure : elle suit
    // ce déplacement au lieu de ramener le personnage sur son pied d'appui.
    let mut carried = ctx.translation - root.last;
    carried.y = 0.0;
    let carried = desired_world.length_squared() < 1e-6 && carried.length() > 1e-3;
    let drive_root = allure.drive_root && !carried;
    let (velocity, desired, external_speed) = if drive_root {
        let k = 1.0 - (-TRAJECTORY_STIFFNESS * dt).exp();
        root.simulated += (desired_world - root.simulated) * k;
        (root.simulated, desired_world, None)
    } else {
        let mut v = (ctx.translation - root.last) / dt;
        v.y = 0.0;
        // Téléportation (réapparition, transfert) : ignorée.
        if v.length() > 20.0 {
            v = Vec3::ZERO;
        }
        (v, v, Some(v.length()))
    };
    let target_yaw = allure
        .facing
        .map(f32::to_radians)
        .or_else(|| (desired.length() > 0.05 && !allure.strafe).then(|| yaw_of(desired)));
    let every = u64::from(allure.search_every.max(1));
    if ctx.tick.is_multiple_of(every) || allure.track.current.is_none() {
        let input = SearchInput {
            tick: ctx.tick,
            velocity,
            desired,
            yaw,
            target_yaw: if drive_root { target_yaw } else { None },
            external_speed,
        };
        let mut track = allure.track.clone();
        allure.cost = search_step(allure, &mut track, ctx.db, &input);
        allure.track = track;
    }
    allure.display_tick = ctx.tick as f64;
    let mut out = StepOutcome {
        translation: None,
        yaw_degrees: None,
    };
    if !drive_root || !ctx.move_root {
        allure.locks = [None; 2];
        root.velocity = velocity;
        root.simulated = velocity;
        root.contact = None;
        root.last = ctx.translation;
        return out;
    }
    // Rotation vers le lacet visé.
    let new_yaw = target_yaw.map_or(yaw, |t| {
        approach_angle(yaw, t, allure.turn_rate.to_radians() * dt)
    });
    let tick = ctx.tick as f64;
    let old = feet_model(ctx.db, allure, &before, tick - 1.0, ctx.skeleton, ctx.clips);
    let new = feet_model(ctx.db, allure, &allure.track, tick, ctx.skeleton, ctx.clips);
    let h = ctx.db.contact_height;
    // Pied d'appui : posé dans le clip de destination (pas seulement dans le mélange, où un
    // pied qui part en l'air reste bas quelques ticks).
    let destination = AllureTrack {
        previous: None,
        ..allure.track.clone()
    };
    let target = feet_model(ctx.db, allure, &destination, tick, ctx.skeleton, ctx.clips);
    let planted = |i: usize, margin: f32| {
        new.get(i).is_some_and(|f| f.y < h + margin)
            && target.get(i).is_some_and(|f| f.y < h + margin)
    };
    // Le pied d'appui le reste tant qu'il est posé dans la pose affichée (mélange, plus la
    // levée vers la hauteur de la destination, voir [`apply_feet`]).
    let w = allure.blend_weight(&allure.track, tick);
    let shown_y = |i: usize| {
        let (Some(n), Some(t)) = (new.get(i), target.get(i)) else {
            return f32::MAX;
        };
        n.y + (t.y - n.y).max(0.0) * (w * 4.0).min(1.0)
    };
    // … et qu'aucun autre pied posé n'est nettement plus bas (le pied d'appui qui décolle
    // passe la main à celui qui vient de se poser).
    let keep = root.contact.filter(|&c| {
        let y = shown_y(c);
        y < h + 0.005 && !(0..new.len()).any(|i| i != c && planted(i, 0.0) && new[i].y < y - 0.003)
    });
    let chosen = keep.or_else(|| {
        let mut best: Option<usize> = None;
        for (i, f) in target.iter().enumerate() {
            if planted(i, 0.0) && best.is_none_or(|b| f.y < target[b].y - 1e-4) {
                best = Some(i);
            }
        }
        best
    });
    let mut pos = ctx.translation;
    match chosen {
        Some(c) => {
            if root.contact != Some(c) {
                let foot = ctx.translation + rotate(yaw, old[c]);
                root.anchor = Vec3::new(foot.x, 0.0, foot.z);
            }
            let offset = rotate(new_yaw, new[c]);
            pos.x = root.anchor.x - offset.x;
            pos.z = root.anchor.z - offset.z;
        }
        None => {
            // En l'air (course) : vitesse propre des clips joués.
            let w = allure.blend_weight(&allure.track, tick);
            let v_of = |p: &Option<Playhead>| {
                p.as_ref()
                    .and_then(|p| ctx.db.clip_index(&p.clip))
                    .and_then(|c| ctx.db.clips.get(c))
                    .map_or(Vec3::ZERO, |c| c.velocity)
            };
            let local = if allure.track.previous.is_some() && w < 1.0 {
                v_of(&allure.track.previous).lerp(v_of(&allure.track.current), w)
            } else {
                v_of(&allure.track.current)
            };
            pos += rotate(new_yaw, local) * dt;
        }
    }
    root.contact = chosen;
    // Pieds épinglés : un pied posé pendant un fondu (hors pied d'appui, déjà fixe) reste
    // où il s'est posé ; relâché quand l'animation le lève ou qu'il est trop loin.
    let blending = w < 1.0;
    for (i, foot) in new.iter().enumerate() {
        let world = pos + rotate(new_yaw, *foot);
        let lifted = target.get(i).is_none_or(|f| f.y >= h + 0.01);
        let lock = &mut allure.locks[i];
        if let Some(l) = *lock {
            let l = Vec3::from(l);
            let far = Vec2::new(world.x - l.x, world.z - l.z).length() > 0.45;
            if foot.y >= h + 0.01 || lifted || far {
                *lock = None;
            }
        } else if blending && chosen != Some(i) && planted(i, 0.0) {
            *lock = Some(world.to_array());
        }
    }
    let mut v = (pos - ctx.translation) / dt;
    v.y = 0.0;
    root.velocity = v;
    root.last = pos;
    out.translation = Some(pos);
    if (new_yaw - yaw).abs() > 1e-6 {
        out.yaw_degrees = Some(new_yaw.to_degrees());
    }
    out
}

/// Pieds pendant un fondu (après la pose de base, avant l'IK des pieds de la phase 31) :
/// - chevilles épinglées ([`Allure::locks`]) tenues à leur place par IK à deux os ;
/// - un pied en l'air dans le clip de destination prend vite la hauteur de la destination
///   (sinon le mélange le ferait raser le sol en avançant : un glissement).
///
/// Fonction pure des clips joués, du tick affiché et de `root` : même résultat partout.
/// `extra` : avance en secondes depuis le tick affiché.
pub fn apply_feet(
    allure: &Allure,
    skeleton: &Skeleton,
    clips: &dyn Fn(&str) -> Option<Arc<AnimationClip>>,
    pose: &mut LocalPose,
    root: Mat4,
    origin: DVec3,
    extra: f32,
) {
    let (track, tick) = allure.shown();
    let tick = tick + f64::from(extra / allure.tick_dt.max(1e-4));
    let w = allure.blend_weight(track, tick);
    if w >= 1.0 && allure.locks.iter().all(Option::is_none) {
        return;
    }
    let found = legs(skeleton, &[]);
    let globals = pose.globals(skeleton, root);
    let destination = (w < 1.0).then(|| {
        let only = AllureTrack {
            previous: None,
            ..track.clone()
        };
        allure
            .track_pose(&only, tick, skeleton, clips)
            .globals(skeleton, Mat4::IDENTITY)
    });
    let rest = found
        .iter()
        .map(|l| l.ankle_height)
        .fold(f32::MAX, f32::min);
    let forward = root.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
    for (leg, lock) in found.iter().zip(&allure.locks) {
        let p = |i: usize| globals.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
        let ankle = p(leg.chain[2]);
        let target = if let Some(l) = lock {
            (Vec3::from(*l).as_dvec3() - origin).as_vec3()
        } else if let Some(dest) = &destination
            && let Some(d) = dest.get(leg.chain[2])
        {
            // Hauteur au-dessus du sol : repère du modèle.
            let dest_y = d.w_axis.y;
            let model_y = root.inverse().transform_point3(ankle).y;
            if dest_y < rest + CONTACT_MARGIN || dest_y <= model_y {
                continue;
            }
            let lift = (dest_y - model_y) * (w * 4.0).min(1.0);
            ankle + root.transform_vector3(Vec3::Y) * lift
        } else {
            continue;
        };
        two_bone_ik(
            skeleton,
            pose,
            root,
            leg.chain,
            target,
            p(leg.chain[1]) + forward * 0.5,
            1.0,
        );
    }
}

/// Prédiction du joueur local (client) : rejoue la recherche d'Allure sur les ticks prédits
/// avec la vitesse réelle du joueur prédit (déplacement externe), sans attendre le serveur.
/// `now_tick` : tick serveur estimé de la prédiction ; `translation`, `yaw_degrees` : position
/// et lacet prédits. Mêmes entrées que le serveur aux mêmes ticks → mêmes clips.
pub fn predict_allure(
    allure: &mut Allure,
    db: &MotionDatabase,
    translation: Vec3,
    yaw_degrees: f32,
    now_tick: f64,
) {
    let (from, from_tick) = allure
        .predicted_from
        .unwrap_or((translation.to_array(), now_tick.floor() - 1.0));
    let mut track = allure
        .predicted
        .clone()
        .unwrap_or_else(|| allure.track.clone());
    let every = u64::from(allure.search_every.max(1));
    let first = (from_tick.floor() + 1.0).max(0.0) as u64;
    let last = now_tick.floor().max(0.0) as u64;
    let elapsed = ((now_tick - from_tick) as f32 * allure.tick_dt).max(1e-4);
    let mut velocity = (translation - Vec3::from(from)) / elapsed;
    velocity.y = 0.0;
    if velocity.length() > 20.0 {
        velocity = Vec3::ZERO;
    }
    for tick in first..=last {
        if tick.is_multiple_of(every) || track.current.is_none() {
            let input = SearchInput {
                tick,
                velocity,
                desired: velocity,
                yaw: yaw_degrees.to_radians(),
                target_yaw: None,
                external_speed: Some(velocity.length()),
            };
            allure.cost = search_step(allure, &mut track, db, &input);
        }
    }
    if now_tick >= from_tick + 1.0 || last >= first {
        allure.predicted_from = Some((translation.to_array(), now_tick));
    }
    allure.predicted = Some(track);
    allure.predicted_tick = now_tick;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles_take_the_short_way() {
        let a = approach_angle(3.0, -3.0, 0.1);
        assert!(a > 3.0, "{a}");
        assert!((approach_angle(0.0, 1.0, 2.0) - 1.0).abs() < 1e-6);
        // Avant du modèle = −Z : lacet 0 ; +X : −90°.
        assert!(yaw_of(Vec3::new(0.0, 0.0, -1.0)).abs() < 1e-6);
        assert!((yaw_of(Vec3::X).to_degrees() + 90.0).abs() < 1e-4);
        let v = rotate(yaw_of(Vec3::X), Vec3::new(0.0, 0.0, -1.0));
        assert!((v - Vec3::X).length() < 1e-5, "{v}");
    }

    #[test]
    fn playhead_time_is_anchored_on_ticks() {
        let p = Playhead {
            clip: "marche".into(),
            tick: 10,
            time: 0.5,
            rate: 2.0,
        };
        assert!((p.time_at(12.0, 0.05) - 0.7).abs() < 1e-6);
        let a = Allure::default();
        let json = serde_json::to_value(&a).unwrap();
        let back: Allure = serde_json::from_value(json).unwrap();
        assert_eq!(back, a);
        let minimal: Allure = serde_json::from_str("{}").unwrap();
        assert!(minimal.drive_root);
    }
}

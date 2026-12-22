//! Pantin (phase 80) : animer dans l'éditeur.
//!
//! Un clip créé à la main (ou par l'IA) est un fichier texte `.seclip` :
//!
//! ```json
//! {
//!   "version": 1, "name": "salut", "model": "models/personnage.glb",
//!   "duration": 10.0, "looping": false,
//!   "layers": [
//!     {"name": "base", "mode": "override", "weight": 1.0, "mask": [],
//!      "tracks": [{"bone": "tete", "keys": [{"t": 0, "rotation": [0, 0, 0]},
//!                                           {"t": 1.5, "rotation": [-20, 0, 0], "curve": "smooth"}]}],
//!      "ik": [{"end": "main.D", "keys": [{"t": 2, "target": [0.3, 1.9, -0.1], "weight": 1}]}]}
//!   ],
//!   "poses": {"bras_leves": {"bras.D": [0, 0, 150]}}
//! }
//! ```
//!
//! - **Clés sur les os** : rotation (degrés, angles d'Euler XYZ) et translation, relatives à
//!   la pose de repos ; **courbes** par clé (`linear`, `step`, `smooth`, `ease_in`,
//!   `ease_out`, `{"bezier": [x1, y1, x2, y2]}`).
//! - **Couches** : `override` (remplace) ou `additive` (s'ajoute), poids, masque d'os,
//!   coupure (`muted`).
//! - **IK / FK** : pistes IK par chaîne (extrémité + ses deux parents), cible en repère du
//!   modèle et poids animé (0 = FK pur, 1 = IK pur).
//! - **Miroir** ([`AuthoredClip::mirrored`]), **poses enregistrées**
//!   ([`AuthoredClip::save_pose`], [`AuthoredClip::apply_pose`]), **retarget en un clic**
//!   ([`AuthoredClip::retargeted`]), import d'un clip glTF pour le corriger
//!   ([`AuthoredClip::from_clip`]), création depuis un texte ([`from_text`]).
//! - **Jeu** : [`bake`] → [`AnimationClip`] ; un `Animator` dont le clip finit par `.seclip`
//!   le joue directement (voir [`crate::AnimAssets::clip`]) ; [`export_glb`] l'ajoute au
//!   `.glb` du modèle (lu par le GPU, Blender…).
//!
//! Tout est déterministe et sans GPU : l'éditeur, les outils MCP et le serveur partagent ce
//! code.

use std::collections::BTreeMap;

use glam::{EulerRot, Mat4, Quat, Vec3, Vec4};
use serde::{Deserialize, Serialize};

use crate::action::{ClipEvent, RootKey, RootMotion};
use crate::getup::Lying;
use crate::ik::two_bone_ik;
use crate::pose::{BoneMask, LocalPose};
use crate::retarget::{BoneMap, retarget_clip, standard_name};
use crate::skeleton::{AnimChannel, AnimProperty, AnimationClip, Interpolation, Skeleton};

/// Version du format `.seclip`.
pub const CLIP_VERSION: u32 = 1;
/// Extension des clips créés dans l'éditeur.
pub const CLIP_EXTENSION: &str = "seclip";
/// Images par seconde du pré-calcul ([`bake`]) et de l'export.
pub const PANTIN_FPS: f32 = 30.0;
/// Durée maximale d'un clip (secondes).
pub const MAX_DURATION: f32 = 600.0;
/// Écart sous lequel deux clés sont au même instant (secondes).
const SAME_TIME: f32 = 1e-4;

/// Courbe entre une clé et la suivante.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    /// Vitesse constante.
    #[default]
    Linear,
    /// Garde la valeur jusqu'à la clé suivante.
    Step,
    /// Démarre et finit doucement (3x² − 2x³).
    Smooth,
    /// Démarre doucement.
    EaseIn,
    /// Finit doucement.
    EaseOut,
    /// Bézier cubique façon CSS : points de contrôle (x1, y1) et (x2, y2), x dans [0, 1].
    Bezier([f32; 4]),
}

impl Curve {
    /// Noms acceptés (schémas MCP, erreurs).
    pub const NAMES: [&'static str; 6] =
        ["linear", "step", "smooth", "ease_in", "ease_out", "bezier"];

    /// Courbe appliquée à `x` ∈ [0, 1].
    #[must_use]
    pub fn apply(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::Step => 0.0,
            Self::Smooth => x * x * (3.0 - 2.0 * x),
            Self::EaseIn => x * x,
            Self::EaseOut => 1.0 - (1.0 - x) * (1.0 - x),
            Self::Bezier([x1, y1, x2, y2]) => bezier(x, x1, y1, x2, y2),
        }
    }

    pub(crate) fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// Bézier cubique (0,0) (x1,y1) (x2,y2) (1,1) : y pour un x donné (dichotomie, déterministe).
fn bezier(x: f32, x1: f32, y1: f32, x2: f32, y2: f32) -> f32 {
    let x1 = x1.clamp(0.0, 1.0);
    let x2 = x2.clamp(0.0, 1.0);
    let cubic = |a: f32, b: f32, s: f32| {
        let u = 1.0 - s;
        3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
    };
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if cubic(x1, x2, mid) < x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic(y1, y2, 0.5 * (lo + hi))
}

/// Clé d'un os : rotation et translation relatives au repos.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoneKey {
    /// Instant en secondes.
    pub t: f32,
    /// Rotation en degrés (Euler XYZ), relative à la rotation de repos.
    #[serde(default)]
    pub rotation: [f32; 3],
    /// Décalage de position (mètres, repère du parent), relatif au repos.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<[f32; 3]>,
    /// Courbe jusqu'à la clé suivante.
    #[serde(default, skip_serializing_if = "Curve::is_linear")]
    pub curve: Curve,
}

impl BoneKey {
    /// Clé de rotation seule.
    #[must_use]
    pub fn rotation(t: f32, rotation: [f32; 3]) -> Self {
        Self {
            t,
            rotation,
            translation: None,
            curve: Curve::Linear,
        }
    }

    fn quat(&self) -> Quat {
        euler_to_quat(self.rotation)
    }
}

/// Piste d'un os.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoneTrack {
    /// Nom de l'os.
    pub bone: String,
    /// Clés triées par instant.
    pub keys: Vec<BoneKey>,
}

/// Clé IK : cible de l'extrémité d'une chaîne.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IkKey {
    /// Instant en secondes.
    pub t: f32,
    /// Cible de l'extrémité, repère du modèle (mètres).
    pub target: [f32; 3],
    /// Point vers lequel plier le coude / genou (repère du modèle) ; absent = pli actuel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pole: Option<[f32; 3]>,
    /// Mélange FK → IK (0 = FK, 1 = IK).
    #[serde(default = "one")]
    pub weight: f32,
    /// Courbe jusqu'à la clé suivante.
    #[serde(default, skip_serializing_if = "Curve::is_linear")]
    pub curve: Curve,
}

fn one() -> f32 {
    1.0
}

/// Piste IK d'une chaîne à deux os (`end` et ses deux parents).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IkTrack {
    /// Extrémité (ex. `main.D`, `pied.G`).
    pub end: String,
    /// Clés triées par instant.
    pub keys: Vec<IkKey>,
}

/// Mode de mélange d'une couche.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerMode {
    /// Remplace les couches du dessous (selon le poids).
    #[default]
    Override,
    /// S'ajoute aux couches du dessous.
    Additive,
}

/// Couche d'animation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layer {
    /// Nom unique dans le clip.
    pub name: String,
    /// Mode de mélange.
    #[serde(default)]
    pub mode: LayerMode,
    /// Poids 0..1.
    #[serde(default = "one")]
    pub weight: f32,
    /// Os racines touchés (avec leurs descendants) ; vide = tout le corps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mask: Vec<String>,
    /// Couche coupée (ignorée).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    /// Pistes d'os.
    #[serde(default)]
    pub tracks: Vec<BoneTrack>,
    /// Pistes IK.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ik: Vec<IkTrack>,
}

impl Layer {
    /// Couche vide.
    #[must_use]
    pub fn new(name: impl Into<String>, mode: LayerMode) -> Self {
        Self {
            name: name.into(),
            mode,
            weight: 1.0,
            mask: Vec::new(),
            muted: false,
            tracks: Vec::new(),
            ik: Vec::new(),
        }
    }

    /// Nombre total de clés (os + IK).
    #[must_use]
    pub fn key_count(&self) -> usize {
        self.tracks.iter().map(|t| t.keys.len()).sum::<usize>()
            + self.ik.iter().map(|t| t.keys.len()).sum::<usize>()
    }
}

/// Pose enregistrée : os → rotation (degrés, relative au repos).
pub type SavedPose = BTreeMap<String, [f32; 3]>;

/// Clip créé dans l'éditeur (fichier `.seclip`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthoredClip {
    /// Version du format ([`CLIP_VERSION`]).
    pub version: u32,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Modèle `.glb` pour lequel le clip est écrit (squelette de référence).
    pub model: String,
    /// Durée en secondes.
    pub duration: f32,
    /// Rejoue en boucle par défaut.
    #[serde(default)]
    pub looping: bool,
    /// Couches, de la plus basse à la plus haute.
    #[serde(default)]
    pub layers: Vec<Layer>,
    /// Événements de la timeline, triés par instant (phase 125).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<ClipEvent>,
    /// Déplacement porté par le clip (phase 125).
    #[serde(default, skip_serializing_if = "RootMotion::is_empty")]
    pub root: RootMotion,
    /// Poses enregistrées.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub poses: BTreeMap<String, SavedPose>,
}

fn euler_to_quat(deg: [f32; 3]) -> Quat {
    Quat::from_euler(
        EulerRot::XYZ,
        deg[0].to_radians(),
        deg[1].to_radians(),
        deg[2].to_radians(),
    )
}

fn quat_to_euler(q: Quat) -> [f32; 3] {
    let (x, y, z) = q.normalize().to_euler(EulerRot::XYZ);
    let r = |a: f32| (a.to_degrees() * 1000.0).round() / 1000.0;
    [r(x), r(y), r(z)]
}

/// Nom de l'os du côté opposé (`.G` ↔ `.D`, `Left` ↔ `Right`, `.L` ↔ `.R`, `_L` ↔ `_R`).
#[must_use]
pub fn mirror_name(name: &str) -> String {
    for (a, b) in [(".G", ".D"), (".L", ".R"), ("_L", "_R"), ("_G", "_D")] {
        if let Some(stem) = name.strip_suffix(a) {
            return format!("{stem}{b}");
        }
        if let Some(stem) = name.strip_suffix(b) {
            return format!("{stem}{a}");
        }
    }
    if name.contains("Left") {
        return name.replace("Left", "Right");
    }
    if name.contains("Right") {
        return name.replace("Right", "Left");
    }
    name.to_owned()
}

/// Segment de clés autour de `t` : (indice précédent, suivant, facteur 0..1 après courbe).
fn segment<K>(
    keys: &[K],
    time: impl Fn(&K) -> f32,
    curve: impl Fn(&K) -> Curve,
    t: f32,
) -> Option<(usize, usize, f32)> {
    let first = keys.first()?;
    if keys.len() == 1 || t <= time(first) {
        return Some((0, 0, 0.0));
    }
    let last = keys.len() - 1;
    if t >= time(&keys[last]) {
        return Some((last, last, 0.0));
    }
    let next = keys.partition_point(|k| time(k) <= t);
    let prev = next.checked_sub(1)?;
    let span = time(&keys[next]) - time(&keys[prev]);
    let x = if span > 0.0 {
        (t - time(&keys[prev])) / span
    } else {
        0.0
    };
    Some((prev, next, curve(&keys[prev]).apply(x)))
}

impl BoneTrack {
    /// Rotation (relative au repos) et décalage de position à `t`.
    #[must_use]
    pub fn sample(&self, t: f32) -> Option<(Quat, Option<Vec3>)> {
        let (a, b, f) = segment(&self.keys, |k| k.t, |k| k.curve, t)?;
        let (ka, kb) = (self.keys.get(a)?, self.keys.get(b)?);
        let rotation = ka.quat().slerp(kb.quat(), f);
        let translation = match (ka.translation, kb.translation) {
            (Some(x), Some(y)) => Some(Vec3::from(x).lerp(Vec3::from(y), f)),
            (Some(x), None) | (None, Some(x)) => Some(Vec3::from(x)),
            (None, None) => None,
        };
        Some((rotation, translation))
    }
}

impl IkTrack {
    /// Cible, pôle et poids à `t`.
    #[must_use]
    pub fn sample(&self, t: f32) -> Option<(Vec3, Option<Vec3>, f32)> {
        let (a, b, f) = segment(&self.keys, |k| k.t, |k| k.curve, t)?;
        let (ka, kb) = (self.keys.get(a)?, self.keys.get(b)?);
        let target = Vec3::from(ka.target).lerp(Vec3::from(kb.target), f);
        let pole = match (ka.pole, kb.pole) {
            (Some(x), Some(y)) => Some(Vec3::from(x).lerp(Vec3::from(y), f)),
            (Some(x), None) | (None, Some(x)) => Some(Vec3::from(x)),
            (None, None) => None,
        };
        let weight = ka.weight + (kb.weight - ka.weight) * f;
        Some((target, pole, weight.clamp(0.0, 1.0)))
    }
}

fn insert_sorted<K>(keys: &mut Vec<K>, key: K, time: impl Fn(&K) -> f32) {
    let t = time(&key);
    if let Some(existing) = keys.iter_mut().find(|k| (time(k) - t).abs() < SAME_TIME) {
        *existing = key;
    } else {
        keys.push(key);
        keys.sort_by(|a, b| time(a).total_cmp(&time(b)));
    }
}

fn unknown_bone(bone: &str, model: &str, skeleton: &Skeleton) -> String {
    format!(
        "os « {bone} » introuvable dans « {model} » ; os existants : {}",
        skeleton.node_names().join(", ")
    )
}

/// Chaîne IK `[grand-parent, parent, extrémité]` de `end`.
///
/// # Errors
/// Os inconnu ou sans deux parents.
pub fn ik_chain(skeleton: &Skeleton, end: &str, model: &str) -> Result<[usize; 3], String> {
    let c = skeleton
        .node_index(end)
        .ok_or_else(|| unknown_bone(end, model, skeleton))?;
    let b = skeleton.nodes.get(c).and_then(|n| n.parent);
    let a = b.and_then(|b| skeleton.nodes.get(b)).and_then(|n| n.parent);
    match (a, b) {
        (Some(a), Some(b)) => Ok([a, b, c]),
        _ => Err(format!(
            "os « {end} » : une chaîne IK demande deux parents (ex. main.D → avant-bras.D → bras.D)"
        )),
    }
}

impl AuthoredClip {
    /// Clip vide avec une couche « base ».
    ///
    /// # Errors
    /// Durée invalide.
    pub fn new(
        name: impl Into<String>,
        model: impl Into<String>,
        duration: f32,
    ) -> Result<Self, String> {
        let clip = Self {
            version: CLIP_VERSION,
            name: name.into(),
            model: model.into(),
            duration,
            looping: false,
            layers: vec![Layer::new("base", LayerMode::Override)],
            events: Vec::new(),
            root: RootMotion::default(),
            poses: BTreeMap::new(),
        };
        clip.check()?;
        Ok(clip)
    }

    /// Lit un `.seclip` (`file` sert aux messages).
    ///
    /// # Errors
    /// JSON invalide, version inconnue, durée, clés ou noms de couches invalides.
    pub fn from_json(text: &str, file: &str) -> Result<Self, String> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| format!("« {file} » : JSON invalide ({e})"))?;
        let found = value
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0);
        if found != u64::from(CLIP_VERSION) {
            return Err(format!(
                "« {file} » : version {found} inconnue (version attendue : {CLIP_VERSION})"
            ));
        }
        let mut clip: Self =
            serde_json::from_value(value).map_err(|e| format!("« {file} » : {e}"))?;
        clip.check().map_err(|e| format!("« {file} » : {e}"))?;
        clip.events.sort_by(|a, b| a.t.total_cmp(&b.t));
        clip.root.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
        for layer in &mut clip.layers {
            for track in &mut layer.tracks {
                track.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
            }
            for track in &mut layer.ik {
                track.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
            }
        }
        Ok(clip)
    }

    /// JSON lisible, sortie déterministe.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    fn check(&self) -> Result<(), String> {
        if !(self.duration.is_finite() && self.duration > 0.0 && self.duration <= MAX_DURATION) {
            return Err(format!(
                "durée {} s invalide : entre 0 (exclu) et {MAX_DURATION} s",
                self.duration
            ));
        }
        let mut names: Vec<&str> = Vec::new();
        for layer in &self.layers {
            if layer.name.is_empty() || names.contains(&layer.name.as_str()) {
                return Err(format!(
                    "nom de couche « {} » vide ou en double ; couches : {}",
                    layer.name,
                    names.join(", ")
                ));
            }
            names.push(&layer.name);
            if !(0.0..=1.0).contains(&layer.weight) {
                return Err(format!(
                    "couche « {} » : poids {} hors de 0..1",
                    layer.name, layer.weight
                ));
            }
            let times = layer
                .tracks
                .iter()
                .flat_map(|t| t.keys.iter().map(|k| k.t))
                .chain(layer.ik.iter().flat_map(|t| t.keys.iter().map(|k| k.t)));
            for t in times {
                self.check_time(t)?;
            }
        }
        for event in &self.events {
            self.check_time(event.t)?;
            if event.name.trim().is_empty() {
                return Err(format!("événement à {} s sans nom", event.t));
            }
        }
        for key in &self.root.keys {
            self.check_time(key.t)?;
            if !key.is_finite() {
                return Err(format!("déplacement à {} s : nombre invalide", key.t));
            }
        }
        Ok(())
    }

    /// Pose l'événement `name` à l'instant `t` (remplace le même événement au même instant).
    ///
    /// # Errors
    /// Instant hors du clip, nom vide.
    pub fn set_event(&mut self, event: ClipEvent) -> Result<(), String> {
        self.check_time(event.t)?;
        if event.name.trim().is_empty() {
            return Err("événement sans nom".to_owned());
        }
        self.remove_event(&event.name, Some(event.t));
        self.events.push(event);
        self.events.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(())
    }

    /// Retire les événements `name` (à l'instant `t`, ou tous). Renvoie leur nombre.
    pub fn remove_event(&mut self, name: &str, t: Option<f32>) -> usize {
        let before = self.events.len();
        self.events
            .retain(|e| e.name != name || t.is_some_and(|t| (e.t - t).abs() >= SAME_TIME));
        before - self.events.len()
    }

    /// Pose une clé de déplacement (remplace une clé au même instant).
    ///
    /// # Errors
    /// Instant hors du clip, nombre invalide.
    pub fn set_root_key(&mut self, key: RootKey) -> Result<(), String> {
        self.check_time(key.t)?;
        if !key.is_finite() {
            return Err(format!("déplacement à {} s : nombre invalide", key.t));
        }
        insert_sorted(&mut self.root.keys, key, |k| k.t);
        Ok(())
    }

    fn check_time(&self, t: f32) -> Result<(), String> {
        if t.is_finite() && (0.0..=self.duration + SAME_TIME).contains(&t) {
            Ok(())
        } else {
            Err(format!(
                "instant {t} s hors du clip (0 à {} s)",
                self.duration
            ))
        }
    }

    /// Vérifie que tous les os cités existent dans `skeleton`.
    ///
    /// # Errors
    /// Le premier os inconnu, avec la liste des os existants.
    pub fn validate_bones(&self, skeleton: &Skeleton) -> Result<(), String> {
        for layer in &self.layers {
            for bone in layer
                .mask
                .iter()
                .chain(layer.tracks.iter().map(|t| &t.bone))
            {
                if skeleton.node_index(bone).is_none() {
                    return Err(unknown_bone(bone, &self.model, skeleton));
                }
            }
            for track in &layer.ik {
                ik_chain(skeleton, &track.end, &self.model)?;
            }
        }
        if let Some(bone) = &self.root.from_bone
            && skeleton.node_index(bone).is_none()
        {
            return Err(unknown_bone(bone, &self.model, skeleton));
        }
        Ok(())
    }

    /// Couche `name` (créée en override si absente).
    pub fn layer_mut(&mut self, name: &str) -> &mut Layer {
        let index = if let Some(i) = self.layers.iter().position(|l| l.name == name) {
            i
        } else {
            self.layers.push(Layer::new(name, LayerMode::Override));
            self.layers.len() - 1
        };
        &mut self.layers[index]
    }

    /// Noms des couches.
    #[must_use]
    pub fn layer_names(&self) -> Vec<&str> {
        self.layers.iter().map(|l| l.name.as_str()).collect()
    }

    /// Pose une clé sur `bone` dans la couche `layer` (remplace une clé au même instant).
    ///
    /// # Errors
    /// Instant hors du clip.
    pub fn set_key(&mut self, layer: &str, bone: &str, key: BoneKey) -> Result<(), String> {
        self.check_time(key.t)?;
        let layer = self.layer_mut(layer);
        let track = if let Some(i) = layer.tracks.iter().position(|t| t.bone == bone) {
            &mut layer.tracks[i]
        } else {
            layer.tracks.push(BoneTrack {
                bone: bone.to_owned(),
                keys: Vec::new(),
            });
            let last = layer.tracks.len() - 1;
            &mut layer.tracks[last]
        };
        insert_sorted(&mut track.keys, key, |k| k.t);
        Ok(())
    }

    /// Pose une clé IK sur la chaîne qui finit par `end`.
    ///
    /// # Errors
    /// Instant hors du clip, poids hors de 0..1.
    pub fn set_ik_key(&mut self, layer: &str, end: &str, key: IkKey) -> Result<(), String> {
        self.check_time(key.t)?;
        if !(0.0..=1.0).contains(&key.weight) {
            return Err(format!(
                "poids IK {} hors de 0..1 (0 = FK, 1 = IK)",
                key.weight
            ));
        }
        let layer = self.layer_mut(layer);
        let track = if let Some(i) = layer.ik.iter().position(|t| t.end == end) {
            &mut layer.ik[i]
        } else {
            layer.ik.push(IkTrack {
                end: end.to_owned(),
                keys: Vec::new(),
            });
            let last = layer.ik.len() - 1;
            &mut layer.ik[last]
        };
        insert_sorted(&mut track.keys, key, |k| k.t);
        Ok(())
    }

    /// Retire la clé de `bone` (ou de la chaîne IK `bone`) à l'instant `t`. Renvoie `true` si
    /// une clé a été retirée.
    pub fn remove_key(&mut self, layer: &str, bone: &str, t: f32) -> bool {
        let Some(layer) = self.layers.iter_mut().find(|l| l.name == layer) else {
            return false;
        };
        let mut removed = false;
        for track in layer.tracks.iter_mut().filter(|tr| tr.bone == bone) {
            let before = track.keys.len();
            track.keys.retain(|k| (k.t - t).abs() >= SAME_TIME);
            removed |= track.keys.len() != before;
        }
        for track in layer.ik.iter_mut().filter(|tr| tr.end == bone) {
            let before = track.keys.len();
            track.keys.retain(|k| (k.t - t).abs() >= SAME_TIME);
            removed |= track.keys.len() != before;
        }
        layer.tracks.retain(|tr| !tr.keys.is_empty());
        layer.ik.retain(|tr| !tr.keys.is_empty());
        removed
    }

    /// Nombre total de clés.
    #[must_use]
    pub fn key_count(&self) -> usize {
        self.layers.iter().map(Layer::key_count).sum()
    }

    /// Instants de toutes les clés (triés, sans doublon) : la timeline de l'éditeur.
    #[must_use]
    pub fn key_times(&self) -> Vec<f32> {
        let mut times: Vec<f32> = self
            .layers
            .iter()
            .flat_map(|l| {
                l.tracks
                    .iter()
                    .flat_map(|t| t.keys.iter().map(|k| k.t))
                    .chain(l.ik.iter().flat_map(|t| t.keys.iter().map(|k| k.t)))
            })
            .collect();
        times.sort_by(f32::total_cmp);
        times.dedup_by(|a, b| (*a - *b).abs() < SAME_TIME);
        times
    }

    /// Pose locale du squelette à l'instant `t` (couches puis IK, repère du modèle).
    ///
    /// # Errors
    /// Os inconnu.
    pub fn pose_at(&self, skeleton: &Skeleton, t: f32) -> Result<LocalPose, String> {
        let rest = LocalPose::rest(skeleton);
        let mut pose = rest.clone();
        let t = t.clamp(0.0, self.duration);
        for layer in self.layers.iter().filter(|l| !l.muted && l.weight > 0.0) {
            let mask = BoneMask::from_roots(skeleton, &layer.mask, &self.model)
                .map_err(|e| e.to_string())?;
            for track in &layer.tracks {
                let node = skeleton
                    .node_index(&track.bone)
                    .ok_or_else(|| unknown_bone(&track.bone, &self.model, skeleton))?;
                let w = layer.weight * mask.weights.get(node).copied().unwrap_or(0.0);
                let (Some((delta, offset)), Some(slot), Some(base)) = (
                    track.sample(t),
                    pose.nodes.get_mut(node),
                    rest.nodes.get(node),
                ) else {
                    continue;
                };
                match layer.mode {
                    LayerMode::Override => {
                        let target = (base.rotation * delta).normalize();
                        slot.rotation = slot.rotation.slerp(target, w).normalize();
                        if let Some(offset) = offset {
                            slot.translation = slot.translation.lerp(base.translation + offset, w);
                        }
                    }
                    LayerMode::Additive => {
                        slot.rotation =
                            (slot.rotation * Quat::IDENTITY.slerp(delta, w)).normalize();
                        if let Some(offset) = offset {
                            slot.translation += offset * w;
                        }
                    }
                }
            }
            for track in &layer.ik {
                let chain = ik_chain(skeleton, &track.end, &self.model)?;
                let Some((target, pole, weight)) = track.sample(t) else {
                    continue;
                };
                let weight = weight * layer.weight;
                if weight <= 0.0 {
                    continue;
                }
                let pole = pole.unwrap_or_else(|| current_pole(skeleton, &pose, chain));
                // Une main suit son avant-bras (la lame tourne avec le bras) ; un pied garde sa
                // direction, donc reste à plat.
                let wrist = (standard_part(&track.end) == Some(crate::anatomy::BodyPart::Hand))
                    .then(|| pose.nodes[chain[2]].rotation);
                two_bone_ik(
                    skeleton,
                    &mut pose,
                    Mat4::IDENTITY,
                    chain,
                    target,
                    pole,
                    weight,
                );
                if let Some(wrist) = wrist {
                    pose.nodes[chain[2]].rotation = wrist;
                }
            }
        }
        Ok(pose)
    }

    /// Positions (repère du modèle) de chaque os à l'instant `t` : aperçu « fil de fer » de
    /// l'éditeur, vérifications de l'IA.
    ///
    /// # Errors
    /// Os inconnu.
    pub fn joint_positions(
        &self,
        skeleton: &Skeleton,
        t: f32,
    ) -> Result<Vec<(String, Vec3)>, String> {
        let pose = self.pose_at(skeleton, t)?;
        let globals = pose.globals(skeleton, Mat4::IDENTITY);
        Ok(skeleton
            .nodes
            .iter()
            .zip(globals)
            .map(|(n, g)| (n.name.clone(), g.w_axis.truncate()))
            .collect())
    }

    /// Clip miroir : côtés gauche / droite échangés (symétrie par le plan X = 0).
    #[must_use]
    pub fn mirrored(&self) -> Self {
        let mut out = self.clone();
        let mirror_rot = |r: [f32; 3]| [r[0], -r[1], -r[2]];
        let mirror_pos = |p: [f32; 3]| [-p[0], p[1], p[2]];
        for layer in &mut out.layers {
            layer.mask = layer.mask.iter().map(|b| mirror_name(b)).collect();
            for track in &mut layer.tracks {
                track.bone = mirror_name(&track.bone);
                for key in &mut track.keys {
                    key.rotation = mirror_rot(key.rotation);
                    key.translation = key.translation.map(mirror_pos);
                }
            }
            for track in &mut layer.ik {
                track.end = mirror_name(&track.end);
                for key in &mut track.keys {
                    key.target = mirror_pos(key.target);
                    key.pole = key.pole.map(mirror_pos);
                }
            }
        }
        if let Some(bone) = &mut out.root.from_bone {
            *bone = mirror_name(bone);
        }
        for key in &mut out.root.keys {
            key.right = -key.right;
            key.turn = -key.turn;
        }
        for pose in out.poses.values_mut() {
            *pose = pose
                .iter()
                .map(|(b, r)| (mirror_name(b), mirror_rot(*r)))
                .collect();
        }
        out
    }

    /// Enregistre la pose affichée à l'instant `t` (couches et IK compris) sous `name`.
    /// Renvoie le nombre d'os enregistrés.
    ///
    /// # Errors
    /// Os inconnu, nom vide.
    pub fn save_pose(&mut self, name: &str, skeleton: &Skeleton, t: f32) -> Result<usize, String> {
        if name.trim().is_empty() {
            return Err("nom de pose vide".to_owned());
        }
        let pose = self.pose_at(skeleton, t)?;
        let rest = LocalPose::rest(skeleton);
        let mut saved = SavedPose::new();
        for ((node, now), base) in skeleton.nodes.iter().zip(&pose.nodes).zip(&rest.nodes) {
            let delta = (base.rotation.inverse() * now.rotation).normalize();
            if delta.angle_between(Quat::IDENTITY).to_degrees() > 0.05 {
                saved.insert(node.name.clone(), quat_to_euler(delta));
            }
        }
        let count = saved.len();
        self.poses.insert(name.to_owned(), saved);
        Ok(count)
    }

    /// Pose des clés à l'instant `t` dans `layer` pour chaque os de la pose `name`.
    ///
    /// # Errors
    /// Pose inconnue (avec les poses existantes), instant invalide.
    pub fn apply_pose(&mut self, name: &str, layer: &str, t: f32) -> Result<usize, String> {
        let pose = self.poses.get(name).cloned().ok_or_else(|| {
            format!(
                "pose « {name} » inconnue ; poses : {}",
                if self.poses.is_empty() {
                    "aucune".to_owned()
                } else {
                    self.poses.keys().cloned().collect::<Vec<_>>().join(", ")
                }
            )
        })?;
        for (bone, rotation) in &pose {
            self.set_key(layer, bone, BoneKey::rotation(t, *rotation))?;
        }
        Ok(pose.len())
    }

    /// Clip modifiable depuis un clip glTF : une clé par os animé tous les `1 / key_fps` s
    /// (pour corriger une animation existante).
    #[must_use]
    pub fn from_clip(skeleton: &Skeleton, clip: &AnimationClip, model: &str, key_fps: f32) -> Self {
        let duration = clip.duration.max(1.0 / PANTIN_FPS);
        let key_fps = if key_fps > 0.0 { key_fps } else { 10.0 };
        let steps = ((duration * key_fps).round() as usize).max(1);
        let rest = LocalPose::rest(skeleton);
        let mut animated: Vec<usize> = clip.channels.iter().map(|c| c.node).collect();
        animated.sort_unstable();
        animated.dedup();
        let moves: Vec<bool> = (0..skeleton.nodes.len())
            .map(|n| {
                clip.channels
                    .iter()
                    .any(|c| c.node == n && c.property == AnimProperty::Translation)
            })
            .collect();
        let mut layer = Layer::new("base", LayerMode::Override);
        for &node in &animated {
            let (Some(data), Some(base)) = (skeleton.nodes.get(node), rest.nodes.get(node)) else {
                continue;
            };
            let mut keys = Vec::with_capacity(steps + 1);
            for s in 0..=steps {
                let t = duration * s as f32 / steps as f32;
                let pose = LocalPose::sample(skeleton, clip, t, false);
                let Some(now) = pose.nodes.get(node) else {
                    continue;
                };
                let delta = (base.rotation.inverse() * now.rotation).normalize();
                let offset = now.translation - base.translation;
                keys.push(BoneKey {
                    t: (t * 1000.0).round() / 1000.0,
                    rotation: quat_to_euler(delta),
                    translation: moves
                        .get(node)
                        .copied()
                        .unwrap_or(false)
                        .then(|| offset.to_array().map(|v| (v * 10000.0).round() / 10000.0)),
                    curve: Curve::Linear,
                });
            }
            layer.tracks.push(BoneTrack {
                bone: data.name.clone(),
                keys,
            });
        }
        Self {
            version: CLIP_VERSION,
            name: clip.name.clone(),
            model: model.to_owned(),
            duration: (duration * 1000.0).round() / 1000.0,
            looping: false,
            layers: vec![layer],
            events: clip.events.clone(),
            root: clip.root.clone().unwrap_or_default(),
            poses: BTreeMap::new(),
        }
    }

    /// Retarget en un clic : le même mouvement sur un autre squelette (`target`, modèle
    /// `target_model`). Noms d'os Mixamo reconnus, directions d'os et proportions corrigées.
    /// Renvoie le clip et les os de la cible restés sans correspondance.
    ///
    /// # Errors
    /// Os inconnu dans le squelette source.
    pub fn retargeted(
        &self,
        source: &Skeleton,
        target: &Skeleton,
        target_model: &str,
    ) -> Result<(Self, Vec<String>), String> {
        let baked = bake(self, source)?;
        let map = BoneMap::auto(source, target);
        let moved = retarget_clip(source, &baked, target, &map, PANTIN_FPS);
        let mut out = Self::from_clip(target, &moved, target_model, 15.0);
        out.name.clone_from(&self.name);
        out.duration = self.duration;
        out.looping = self.looping;
        Ok((out, map.unmapped_target.clone()))
    }
}

/// Rotation `rotation` (degrés, Euler XYZ autour des axes du **modèle**) de l'os `node`
/// convertie en clé locale (relative au repos) : X = droite, Y = haut, −Z = avant.
#[must_use]
pub fn model_to_local(skeleton: &Skeleton, node: usize, rotation: [f32; 3]) -> [f32; 3] {
    let globals = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    let g = globals.get(node).map_or(Quat::IDENTITY, |m| {
        m.to_scale_rotation_translation().1.normalize()
    });
    quat_to_euler(g.inverse() * euler_to_quat(rotation) * g)
}

/// Pôle par défaut : garde le sens de pli actuel du coude / genou.
fn current_pole(skeleton: &Skeleton, pose: &LocalPose, chain: [usize; 3]) -> Vec3 {
    let globals = pose.globals(skeleton, Mat4::IDENTITY);
    let p = |i: usize| globals.get(i).map_or(Vec3::ZERO, |m| m.w_axis.truncate());
    let (a, b, c) = (p(chain[0]), p(chain[1]), p(chain[2]));
    let bend = b - (a + c) * 0.5;
    let dir = if bend.length_squared() > 1e-8 {
        bend.normalize()
    } else {
        // Membre tendu : le genou plie vers l'avant (−Z), le coude vers l'arrière.
        if c.y < a.y - 0.3 && a.y < 1.2 {
            Vec3::NEG_Z
        } else {
            Vec3::Z
        }
    };
    b + dir * 0.5
}

/// Pré-calcule le clip pour `skeleton` : un [`AnimationClip`] linéaire à [`PANTIN_FPS`]
/// images par seconde (lu par le jeu comme un clip glTF).
///
/// # Errors
/// Os inconnu.
pub fn bake(clip: &AuthoredClip, skeleton: &Skeleton) -> Result<AnimationClip, String> {
    clip.validate_bones(skeleton)?;
    // Os dont le trajet au sol devient le déplacement du personnage.
    let mover = clip
        .root
        .from_bone
        .as_ref()
        .and_then(|b| skeleton.node_index(b));
    let mut start: Option<Vec3> = None;
    let mut travel: Vec<RootKey> = Vec::new();
    let mut touched = vec![false; skeleton.nodes.len()];
    for layer in clip.layers.iter().filter(|l| !l.muted) {
        for track in &layer.tracks {
            if let Some(i) = skeleton.node_index(&track.bone) {
                touched[i] = true;
            }
        }
        for track in &layer.ik {
            for i in ik_chain(skeleton, &track.end, &clip.model)? {
                touched[i] = true;
            }
        }
    }
    if let Some(i) = mover {
        touched[i] = true;
    }
    let frames = ((clip.duration * PANTIN_FPS).ceil() as usize).max(1);
    let times: Vec<f32> = (0..=frames)
        .map(|f| (f as f32 / PANTIN_FPS).min(clip.duration))
        .collect();
    let nodes: Vec<usize> = (0..skeleton.nodes.len()).filter(|i| touched[*i]).collect();
    let mut rotations: Vec<Vec<Vec4>> = vec![Vec::with_capacity(times.len()); nodes.len()];
    let mut translations: Vec<Vec<Vec4>> = vec![Vec::with_capacity(times.len()); nodes.len()];
    for &t in &times {
        let mut pose = clip.pose_at(skeleton, t)?;
        if let Some(node) = mover {
            let moved = take_ground_motion(skeleton, &mut pose, node, &mut start);
            let mut place = clip.root.sample(t);
            // Le trajet de l'os est mesuré dans le repère que les clés font tourner.
            place.offset += Quat::from_rotation_y(place.yaw.to_radians()) * moved;
            travel.push(RootKey {
                turn: place.yaw,
                ..RootKey::from_offset(t, place.offset)
            });
        }
        for (slot, &node) in nodes.iter().enumerate() {
            let (rotation, translation) = pose
                .nodes
                .get(node)
                .map_or((Quat::IDENTITY, Vec3::ZERO), |trs| {
                    (trs.rotation, trs.translation)
                });
            rotations[slot].push(Vec4::from(rotation));
            translations[slot].push(translation.extend(0.0));
        }
    }
    let mut channels = Vec::with_capacity(nodes.len() * 2);
    for (slot, &node) in nodes.iter().enumerate() {
        channels.push(AnimChannel {
            node,
            property: AnimProperty::Rotation,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values: std::mem::take(&mut rotations[slot]),
        });
        channels.push(AnimChannel {
            node,
            property: AnimProperty::Translation,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values: std::mem::take(&mut translations[slot]),
        });
    }
    let root = if mover.is_some() {
        RootMotion {
            from_bone: None,
            keys: travel,
        }
    } else {
        clip.root.clone()
    };
    Ok(AnimationClip {
        name: clip.name.clone(),
        duration: clip.duration,
        channels,
        events: clip.events.clone(),
        root: (!root.is_empty()).then_some(root),
    })
}

/// Retire de la pose le déplacement au sol de l'os `node` depuis `start` et le renvoie
/// (repère du modèle) : la hauteur reste dans la pose.
fn take_ground_motion(
    skeleton: &Skeleton,
    pose: &mut LocalPose,
    node: usize,
    start: &mut Option<Vec3>,
) -> Vec3 {
    let globals = pose.globals(skeleton, Mat4::IDENTITY);
    let Some(at) = globals.get(node).map(|m| m.w_axis.truncate()) else {
        return Vec3::ZERO;
    };
    let moved = (at - *start.get_or_insert(at)) * Vec3::new(1.0, 0.0, 1.0);
    let parent = skeleton
        .nodes
        .get(node)
        .and_then(|n| n.parent)
        .and_then(|p| globals.get(p))
        .copied()
        .unwrap_or(Mat4::IDENTITY);
    if let Some(slot) = pose.nodes.get_mut(node) {
        slot.translation = parent.inverse().transform_point3(at - moved);
    }
    moved
}

// ---------------------------------------------------------------------------------------
// Export glTF
// ---------------------------------------------------------------------------------------

const GLB_MAGIC: u32 = 0x4654_6C67;
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// Ajoute (ou remplace, même nom) le clip `clip` au fichier `.glb` `glb` du modèle.
/// Les nœuds sont retrouvés par leur nom. Renvoie le nouveau `.glb`.
///
/// # Errors
/// Fichier qui n'est pas un `.glb` valide, nœud du clip absent du fichier.
pub fn export_glb(
    glb: &[u8],
    skeleton: &Skeleton,
    clip: &AnimationClip,
) -> Result<Vec<u8>, String> {
    if read_u32(glb, 0) != Some(GLB_MAGIC) {
        return Err("fichier .glb invalide (en-tête « glTF » absent)".to_owned());
    }
    let json_len = read_u32(glb, 12).ok_or("en-tête .glb tronqué")? as usize;
    if read_u32(glb, 16) != Some(CHUNK_JSON) {
        return Err("premier bloc du .glb qui n'est pas du JSON".to_owned());
    }
    let json_bytes = glb.get(20..20 + json_len).ok_or(".glb tronqué (JSON)")?;
    let mut doc: serde_json::Value =
        serde_json::from_slice(json_bytes).map_err(|e| format!("JSON du .glb invalide : {e}"))?;
    let bin_at = 20 + json_len;
    let mut bin: Vec<u8> = match (read_u32(glb, bin_at), read_u32(glb, bin_at + 4)) {
        (Some(len), Some(CHUNK_BIN)) => glb
            .get(bin_at + 8..bin_at + 8 + len as usize)
            .ok_or(".glb tronqué (binaire)")?
            .to_vec(),
        _ => Vec::new(),
    };
    let node_names: Vec<String> = doc["nodes"]
        .as_array()
        .map(|nodes| {
            nodes
                .iter()
                .map(|n| n["name"].as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default();
    let mut views = doc["bufferViews"].as_array().cloned().unwrap_or_default();
    let mut accessors = doc["accessors"].as_array().cloned().unwrap_or_default();
    let mut push_floats = |data: &[f32], kind: &str, minmax: Option<(f32, f32)>| -> usize {
        while !bin.len().is_multiple_of(4) {
            bin.push(0);
        }
        let offset = bin.len();
        for v in data {
            bin.extend_from_slice(&v.to_le_bytes());
        }
        views.push(serde_json::json!({
            "buffer": 0, "byteOffset": offset, "byteLength": data.len() * 4
        }));
        let width = match kind {
            "VEC4" => 4,
            "VEC3" => 3,
            _ => 1,
        };
        let mut accessor = serde_json::json!({
            "bufferView": views.len() - 1, "componentType": 5126,
            "count": data.len() / width, "type": kind
        });
        if let Some((lo, hi)) = minmax {
            accessor["min"] = serde_json::json!([lo]);
            accessor["max"] = serde_json::json!([hi]);
        }
        accessors.push(accessor);
        accessors.len() - 1
    };
    let mut channels = Vec::new();
    let mut samplers = Vec::new();
    let mut time_cache: Vec<(Vec<f32>, usize)> = Vec::new();
    for channel in &clip.channels {
        let name = skeleton
            .nodes
            .get(channel.node)
            .map(|n| n.name.clone())
            .unwrap_or_default();
        let node = node_names.iter().position(|n| *n == name).ok_or_else(|| {
            format!(
                "nœud « {name} » absent du .glb ; nœuds : {}",
                node_names.join(", ")
            )
        })?;
        let input = if let Some((_, i)) = time_cache.iter().find(|(t, _)| *t == channel.times) {
            *i
        } else {
            let lo = channel.times.first().copied().unwrap_or(0.0);
            let hi = channel.times.last().copied().unwrap_or(0.0);
            let i = push_floats(&channel.times, "SCALAR", Some((lo, hi)));
            time_cache.push((channel.times.clone(), i));
            i
        };
        let (path, kind, values): (&str, &str, Vec<f32>) = match channel.property {
            AnimProperty::Rotation => (
                "rotation",
                "VEC4",
                channel.values.iter().flat_map(|v| v.to_array()).collect(),
            ),
            AnimProperty::Translation => (
                "translation",
                "VEC3",
                channel
                    .values
                    .iter()
                    .flat_map(|v| v.truncate().to_array())
                    .collect(),
            ),
            AnimProperty::Scale => (
                "scale",
                "VEC3",
                channel
                    .values
                    .iter()
                    .flat_map(|v| v.truncate().to_array())
                    .collect(),
            ),
        };
        let output = push_floats(&values, kind, None);
        samplers.push(serde_json::json!({
            "input": input, "output": output,
            "interpolation": if channel.interpolation == Interpolation::Step { "STEP" } else { "LINEAR" }
        }));
        channels.push(serde_json::json!({
            "sampler": samplers.len() - 1, "target": { "node": node, "path": path }
        }));
    }
    while !bin.len().is_multiple_of(4) {
        bin.push(0);
    }
    doc["bufferViews"] = serde_json::Value::Array(views);
    doc["accessors"] = serde_json::Value::Array(accessors);
    if doc["buffers"].as_array().is_none_or(Vec::is_empty) {
        doc["buffers"] = serde_json::json!([{}]);
    }
    doc["buffers"][0]["byteLength"] = serde_json::json!(bin.len());
    let mut animations: Vec<serde_json::Value> = doc["animations"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a["name"].as_str() != Some(clip.name.as_str()))
        .collect();
    animations.push(serde_json::json!({
        "name": clip.name, "channels": channels, "samplers": samplers
    }));
    doc["animations"] = serde_json::Value::Array(animations);
    let mut json = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let total = 12 + 8 + json.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    let u32_of = |n: usize| u32::try_from(n).map_err(|_| "fichier .glb trop gros".to_owned());
    out.extend_from_slice(&GLB_MAGIC.to_le_bytes());
    out.extend_from_slice(&2_u32.to_le_bytes());
    out.extend_from_slice(&u32_of(total)?.to_le_bytes());
    out.extend_from_slice(&u32_of(json.len())?.to_le_bytes());
    out.extend_from_slice(&CHUNK_JSON.to_le_bytes());
    out.extend_from_slice(&json);
    out.extend_from_slice(&u32_of(bin.len())?.to_le_bytes());
    out.extend_from_slice(&CHUNK_BIN.to_le_bytes());
    out.extend_from_slice(&bin);
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Création depuis un texte
// ---------------------------------------------------------------------------------------

/// Relevés depuis le dos et depuis le ventre (phase 127).
const GETUP_BACK: &str = "releve_dos";
const GETUP_FRONT: &str = "releve_ventre";

/// Gestes reconnus par [`from_text`] : (nom, mots-clés).
///
/// `coup_epee` agit : il avance d'un pas et porte l'événement `hit` à l'image de l'impact.
pub const TEXT_GESTURES: &[(&str, &[&str])] = &[
    (
        GETUP_FRONT,
        &[
            "se relève du ventre",
            "se releve du ventre",
            "se relève à quatre pattes",
            "se releve a quatre pattes",
        ],
    ),
    (
        GETUP_BACK,
        &[
            "se relève",
            "se releve",
            "se remet debout",
            "se remet sur pied",
            "gets up",
            "get up",
        ],
    ),
    (
        "salut",
        &[
            "salue de la main",
            "salut",
            "coucou",
            "bonjour",
            "wave",
            "hello",
            "au revoir",
            "salue",
        ],
    ),
    (
        "reverence",
        &["révérence", "reverence", "s'incline", "incline", "bow"],
    ),
    ("oui", &["hoche", "acquiesce", "dit oui", "nod", "oui"]),
    (
        "non",
        &["secoue la tête", "dit non", "refuse", "shake", "non"],
    ),
    ("saut", &["saute", "saut", "bondit", "jump"]),
    (
        "applaudit",
        &["applaudit", "applaudir", "applaudissements", "clap"],
    ),
    (
        "pointe",
        &["pointe", "montre du doigt", "désigne", "designe", "point"],
    ),
    (
        "regarde",
        &["regarde autour", "cherche", "look around", "regarde"],
    ),
    (
        "victoire",
        &[
            "victoire",
            "bras levés",
            "bras leves",
            "hourra",
            "cheer",
            "lève les bras",
            "leve les bras",
        ],
    ),
    ("danse", &["danse", "dance"]),
    (
        STRIKE,
        &[
            "coup d'épée",
            "coup d'epee",
            "coup d’épée",
            "coups d'épée",
            "donne un coup",
            "frappe",
            "attaque",
            "sword",
            "slash",
        ],
    ),
    (
        "etire",
        &["s'étire", "s'etire", "étire", "etire", "stretch"],
    ),
];

/// Geste d'attaque : le seul qui blesse et avance.
const STRIKE: &str = "coup_epee";
/// Longueur du pas d'un coup d'épée (m).
const STRIKE_STEP: f32 = 0.9;
/// Fraction du geste où la lame touche.
const STRIKE_HIT: f32 = 0.5;

/// Avancée du corps pendant un coup d'épée, à la fraction `f` du geste (0 → 1).
fn strike_advance(f: f32) -> f32 {
    // Fente jusqu'à l'impact, puis le corps finit de passer au-dessus du pied avant.
    let ramp = |a: f32, b: f32| Curve::Smooth.apply(((f - a) / (b - a)).clamp(0.0, 1.0));
    0.65 * ramp(0.24, STRIKE_HIT) + 0.35 * ramp(0.6, 0.92)
}

/// Pas d'un coup d'épée entre les fractions `from` et `to` du geste : avancée du pied dans
/// le monde (0 → 1) et hauteur levée (m).
fn strike_foot(f: f32, from: f32, to: f32) -> (f32, f32) {
    let x = ((f - from) / (to - from)).clamp(0.0, 1.0);
    let lift = 0.09 * (std::f32::consts::PI * x).sin();
    (Curve::Smooth.apply(x), lift)
}

/// Repère des os standard d'un squelette (noms du moteur ou Mixamo). « .D » y est toujours le
/// côté droit du personnage (+X, il regarde −Z) : les modèles du moteur nomment « .D » leur
/// côté gauche, un geste de la main droite doit pourtant partir de celle qui tient l'épée.
struct Rig<'a> {
    skeleton: &'a Skeleton,
    globals: Vec<Mat4>,
    swapped: bool,
}

impl<'a> Rig<'a> {
    fn new(skeleton: &'a Skeleton) -> Self {
        let globals = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
        let mut rig = Self {
            skeleton,
            globals,
            swapped: false,
        };
        rig.swapped = rig.pos("main.D").is_some_and(|p| p.x < 0.0);
        rig
    }

    /// Nom réel de l'os standard `standard` (ex. `main.D`).
    fn bone(&self, standard: &str) -> Option<String> {
        let mirrored = match (self.swapped, standard.strip_suffix(".D")) {
            (false, _) => None,
            (true, Some(base)) => Some(format!("{base}.G")),
            (true, None) => standard.strip_suffix(".G").map(|b| format!("{b}.D")),
        };
        let standard = mirrored.as_deref().unwrap_or(standard);
        self.skeleton
            .nodes
            .iter()
            .find(|n| n.name == standard || standard_name(&n.name) == Some(standard))
            .map(|n| n.name.clone())
    }

    fn pos(&self, standard: &str) -> Option<Vec3> {
        let name = self.bone(standard)?;
        let i = self.skeleton.node_index(&name)?;
        self.globals.get(i).map(|m| m.w_axis.truncate())
    }

    /// Rotation `rotation` exprimée dans le repère du modèle → clé locale (Euler, degrés).
    fn model_rotation(&self, standard: &str, rotation: Quat) -> Option<(String, [f32; 3])> {
        let name = self.bone(standard)?;
        let i = self.skeleton.node_index(&name)?;
        let g = self
            .globals
            .get(i)?
            .to_scale_rotation_translation()
            .1
            .normalize();
        Some((name, quat_to_euler(g.inverse() * rotation * g)))
    }
}

/// Écrit les clés d'un geste dans `[start, end]`.
struct Writer<'a, 'b> {
    clip: &'b mut AuthoredClip,
    rig: &'b Rig<'a>,
    start: f32,
    end: f32,
}

impl Writer<'_, '_> {
    fn at(&self, f: f32) -> f32 {
        let t = self.start + (self.end - self.start) * f.clamp(0.0, 1.0);
        (t * 1000.0).round() / 1000.0
    }

    /// Rotation en repère modèle (axe, degrés) de l'os standard aux fractions données.
    fn rotate(&mut self, standard: &str, axis: Vec3, keys: &[(f32, f32)]) {
        for &(f, deg) in keys {
            let q = Quat::from_axis_angle(axis, deg.to_radians());
            if let Some((bone, rot)) = self.rig.model_rotation(standard, q) {
                let t = self.at(f);
                let _ = self.clip.set_key(
                    "base",
                    &bone,
                    BoneKey {
                        t,
                        rotation: rot,
                        translation: None,
                        curve: Curve::Smooth,
                    },
                );
            }
        }
    }

    fn translate(&mut self, standard: &str, keys: &[(f32, Vec3)]) {
        if let Some(bone) = self.rig.bone(standard) {
            for &(f, offset) in keys {
                let t = self.at(f);
                let _ = self.clip.set_key(
                    "base",
                    &bone,
                    BoneKey {
                        t,
                        rotation: [0.0; 3],
                        translation: Some(offset.to_array()),
                        curve: Curve::Smooth,
                    },
                );
            }
        }
    }

    /// Cibles IK de l'extrémité standard : (fraction, cible, poids).
    fn reach(&mut self, standard: &str, keys: &[(f32, Vec3, f32)]) {
        self.reach_curve(standard, keys, Curve::Smooth);
    }

    fn reach_curve(&mut self, standard: &str, keys: &[(f32, Vec3, f32)], curve: Curve) {
        if let Some(bone) = self.rig.bone(standard) {
            for &(f, target, weight) in keys {
                let t = self.at(f);
                let _ = self.clip.set_ik_key(
                    "ik",
                    &bone,
                    IkKey {
                        t,
                        target: target.to_array(),
                        pole: None,
                        weight,
                        curve,
                    },
                );
            }
        }
    }
}

fn gesture(w: &mut Writer<'_, '_>, name: &str) {
    let rig = w.rig;
    let hand_r = rig.pos("main.D").unwrap_or(Vec3::new(0.3, 0.9, 0.0));
    let hand_l = rig.pos("main.G").unwrap_or(Vec3::new(-0.3, 0.9, 0.0));
    let shoulder_r = rig.pos("bras.D").unwrap_or(Vec3::new(0.2, 1.45, 0.0));
    let shoulder_l = rig.pos("bras.G").unwrap_or(Vec3::new(-0.2, 1.45, 0.0));
    let side_r = (shoulder_r.x - shoulder_l.x).signum();
    let out_r = Vec3::X * side_r;
    let forward = Vec3::NEG_Z;
    match name {
        "salut" => {
            let up = shoulder_r + out_r * 0.25 + Vec3::Y * 0.42 + forward * 0.08;
            let mut keys = vec![(0.0, up, 0.0), (0.18, up, 1.0)];
            for i in 0..6 {
                let f = 0.24 + i as f32 * 0.1;
                let swing = if i % 2 == 0 { 0.12 } else { -0.12 };
                keys.push((f, up + out_r * swing, 1.0));
            }
            keys.push((0.88, up, 1.0));
            keys.push((1.0, up, 0.0));
            w.reach("main.D", &keys);
        }
        "reverence" => {
            w.rotate(
                "torse",
                Vec3::X,
                &[(0.0, 0.0), (0.4, -38.0), (0.65, -38.0), (1.0, 0.0)],
            );
            w.rotate(
                "tete",
                Vec3::X,
                &[(0.0, 0.0), (0.4, -15.0), (0.65, -15.0), (1.0, 0.0)],
            );
        }
        "oui" => {
            let mut keys = vec![(0.0, 0.0)];
            for i in 0..4 {
                keys.push((0.12 + i as f32 * 0.2, -18.0));
                keys.push((0.22 + i as f32 * 0.2, 4.0));
            }
            keys.push((1.0, 0.0));
            w.rotate("tete", Vec3::X, &keys);
        }
        "non" => {
            let mut keys = vec![(0.0, 0.0)];
            for i in 0..4 {
                keys.push((0.12 + i as f32 * 0.2, 28.0));
                keys.push((0.22 + i as f32 * 0.2, -28.0));
            }
            keys.push((1.0, 0.0));
            w.rotate("tete", Vec3::Y, &keys);
        }
        "saut" => {
            let foot_r = rig.pos("pied.D").unwrap_or(Vec3::new(0.1, 0.1, 0.0));
            let foot_l = rig.pos("pied.G").unwrap_or(Vec3::new(-0.1, 0.1, 0.0));
            let crouch = Vec3::Y * -0.16;
            let air = Vec3::Y * 0.35;
            w.translate(
                "bassin",
                &[
                    (0.0, Vec3::ZERO),
                    (0.3, crouch),
                    (0.5, air),
                    (0.7, crouch),
                    (1.0, Vec3::ZERO),
                ],
            );
            for foot in [("pied.D", foot_r), ("pied.G", foot_l)] {
                w.reach(
                    foot.0,
                    &[
                        (0.0, foot.1, 0.0),
                        (0.1, foot.1, 1.0),
                        (0.38, foot.1, 1.0),
                        (0.48, foot.1, 0.0),
                        (0.62, foot.1, 0.0),
                        (0.7, foot.1, 1.0),
                        (0.9, foot.1, 1.0),
                        (1.0, foot.1, 0.0),
                    ],
                );
            }
        }
        "applaudit" => {
            let center = (shoulder_r + shoulder_l) * 0.5 + Vec3::Y * -0.2 + forward * 0.32;
            let mut r = vec![
                (0.0, center + out_r * 0.2, 0.0),
                (0.12, center + out_r * 0.2, 1.0),
            ];
            let mut l = vec![
                (0.0, center - out_r * 0.2, 0.0),
                (0.12, center - out_r * 0.2, 1.0),
            ];
            for i in 0..6 {
                let f = 0.18 + i as f32 * 0.11;
                let gap = if i % 2 == 0 { 0.06 } else { 0.2 };
                r.push((f, center + out_r * gap, 1.0));
                l.push((f, center - out_r * gap, 1.0));
            }
            r.push((1.0, center + out_r * 0.2, 0.0));
            l.push((1.0, center - out_r * 0.2, 0.0));
            w.reach("main.D", &r);
            w.reach("main.G", &l);
        }
        "pointe" => {
            let aim = shoulder_r + forward * 0.62 + out_r * 0.08;
            w.reach(
                "main.D",
                &[
                    (0.0, aim, 0.0),
                    (0.25, aim, 1.0),
                    (0.8, aim, 1.0),
                    (1.0, aim, 0.0),
                ],
            );
            w.rotate(
                "tete",
                Vec3::Y,
                &[
                    (0.0, 0.0),
                    (0.25, -10.0 * side_r),
                    (0.8, -10.0 * side_r),
                    (1.0, 0.0),
                ],
            );
        }
        "regarde" => {
            w.rotate(
                "tete",
                Vec3::Y,
                &[
                    (0.0, 0.0),
                    (0.25, 45.0),
                    (0.5, 45.0),
                    (0.75, -45.0),
                    (1.0, 0.0),
                ],
            );
            w.rotate(
                "torse",
                Vec3::Y,
                &[
                    (0.0, 0.0),
                    (0.25, 12.0),
                    (0.5, 12.0),
                    (0.75, -12.0),
                    (1.0, 0.0),
                ],
            );
        }
        "victoire" => {
            let r_up = shoulder_r + out_r * 0.18 + Vec3::Y * 0.55;
            let l_up = shoulder_l - out_r * 0.18 + Vec3::Y * 0.55;
            w.reach(
                "main.D",
                &[
                    (0.0, r_up, 0.0),
                    (0.2, r_up, 1.0),
                    (0.5, r_up + Vec3::Y * 0.04, 1.0),
                    (0.85, r_up, 1.0),
                    (1.0, r_up, 0.0),
                ],
            );
            w.reach(
                "main.G",
                &[
                    (0.0, l_up, 0.0),
                    (0.2, l_up, 1.0),
                    (0.5, l_up + Vec3::Y * 0.04, 1.0),
                    (0.85, l_up, 1.0),
                    (1.0, l_up, 0.0),
                ],
            );
        }
        "danse" => {
            let mut hips = vec![(0.0, Vec3::ZERO)];
            let mut torso = vec![(0.0, 0.0)];
            for i in 0..8 {
                let f = 0.06 + i as f32 * 0.115;
                let s = if i % 2 == 0 { 1.0 } else { -1.0 };
                hips.push((f, out_r * 0.07 * s + Vec3::Y * -0.03));
                torso.push((f, 10.0 * s));
            }
            hips.push((1.0, Vec3::ZERO));
            torso.push((1.0, 0.0));
            w.translate("bassin", &hips);
            w.rotate("torse", Vec3::Z, &torso);
            let r_up = shoulder_r + out_r * 0.2 + Vec3::Y * 0.4;
            let l_up = shoulder_l - out_r * 0.2 + Vec3::Y * 0.4;
            w.reach(
                "main.D",
                &[
                    (0.0, r_up, 0.0),
                    (0.15, r_up, 1.0),
                    (0.5, hand_r, 0.0),
                    (0.85, r_up, 1.0),
                    (1.0, r_up, 0.0),
                ],
            );
            w.reach(
                "main.G",
                &[
                    (0.0, l_up, 0.0),
                    (0.3, hand_l, 0.0),
                    (0.6, l_up, 1.0),
                    (0.9, l_up, 1.0),
                    (1.0, l_up, 0.0),
                ],
            );
        }
        "etire" => {
            let r_up = shoulder_r + out_r * 0.05 + Vec3::Y * 0.6;
            let l_up = shoulder_l - out_r * 0.05 + Vec3::Y * 0.6;
            w.reach(
                "main.D",
                &[
                    (0.0, r_up, 0.0),
                    (0.3, r_up, 1.0),
                    (0.75, r_up, 1.0),
                    (1.0, r_up, 0.0),
                ],
            );
            w.reach(
                "main.G",
                &[
                    (0.0, l_up, 0.0),
                    (0.3, l_up, 1.0),
                    (0.75, l_up, 1.0),
                    (1.0, l_up, 0.0),
                ],
            );
            w.rotate(
                "torse",
                Vec3::X,
                &[(0.0, 0.0), (0.35, 10.0), (0.75, 10.0), (1.0, 0.0)],
            );
        }
        STRIKE => strike(w, hand_r, shoulder_r, out_r),
        GETUP_BACK => get_up(w, Lying::Back),
        GETUP_FRONT => get_up(w, Lying::Front),
        _ => {}
    }
}

/// Relevé (phase 127) : le geste du ragdoll, posé sur un sol plat, en clés de tous les os.
fn get_up(w: &mut Writer<'_, '_>, from: Lying) {
    let skeleton = w.rig.skeleton;
    let steps = ((w.end - w.start) * 20.0).round().max(8.0) as usize;
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        let Some(pose) = crate::getup::getup_pose(skeleton, from, f, &|_, _| 0.0) else {
            return;
        };
        let t = w.at(f);
        for (node, now) in skeleton.nodes.iter().zip(&pose.nodes) {
            if standard_part(&node.name).is_none() {
                continue;
            }
            let moved = now.translation - node.translation;
            let _ = w.clip.set_key(
                "base",
                &node.name,
                BoneKey {
                    t,
                    rotation: quat_to_euler(node.rotation.inverse() * now.rotation),
                    translation: (moved.length() > 1e-5).then(|| moved.to_array()),
                    curve: Curve::Linear,
                },
            );
        }
    }
}

/// Membre d'un os du moteur ou Mixamo.
fn standard_part(name: &str) -> Option<crate::anatomy::BodyPart> {
    crate::anatomy::BodyPart::of_bone(name).or_else(|| {
        crate::retarget::standard_name(name).and_then(crate::anatomy::BodyPart::of_bone)
    })
}

/// Coup d'épée : armer derrière l'épaule, fente avant, coupe en diagonale, retour. Le
/// personnage avance vraiment ([`STRIKE_STEP`]) : chaque pied posé reste à sa place dans le
/// monde, le corps passe au-dessus.
fn strike(w: &mut Writer<'_, '_>, hand: Vec3, shoulder: Vec3, out: Vec3) {
    let rig = w.rig;
    let forward = Vec3::NEG_Z;
    let start = w.clip.root.sample(w.start).offset;
    let foot_r = rig.pos("pied.D").unwrap_or(Vec3::new(0.1, 0.1, 0.0));
    let foot_l = rig.pos("pied.G").unwrap_or(Vec3::new(-0.1, 0.1, 0.0));
    // Une clé tous les quarantièmes du geste : le pied posé suit le corps.
    let steps = 40;
    let (mut keys_l, mut keys_r) = (Vec::new(), Vec::new());
    for i in 0..=steps {
        let f = i as f32 / steps as f32;
        let body = strike_advance(f);
        let weight = (f / 0.1).min((1.0 - f) / 0.04).clamp(0.0, 1.0);
        for (keys, rest, (moved, lift)) in [
            (&mut keys_l, foot_l, strike_foot(f, 0.22, 0.46)),
            (&mut keys_r, foot_r, strike_foot(f, 0.62, 0.92)),
        ] {
            let target = rest + forward * (STRIKE_STEP * (moved - body)) + Vec3::Y * lift;
            keys.push((f, target, weight));
        }
        let key = RootKey::from_offset(w.at(f), start + forward * (STRIKE_STEP * body));
        let _ = w.clip.set_root_key(key);
    }
    w.reach_curve("pied.G", &keys_l, Curve::Linear);
    w.reach_curve("pied.D", &keys_r, Curve::Linear);
    let down = |y: f32| Vec3::Y * y;
    w.translate(
        "bassin",
        &[
            (0.0, Vec3::ZERO),
            (0.22, down(-0.04)),
            (STRIKE_HIT, down(-0.14)),
            (0.62, down(-0.13)),
            (0.92, down(-0.02)),
            (1.0, Vec3::ZERO),
        ],
    );
    let side = out.x.signum();
    w.rotate(
        "torse",
        Vec3::Y,
        &[
            (0.0, 0.0),
            (0.24, -32.0 * side),
            (STRIKE_HIT, 18.0 * side),
            (0.6, 32.0 * side),
            (1.0, 0.0),
        ],
    );
    let raised = shoulder + out * 0.16 + Vec3::Y * 0.3 - forward * 0.12;
    let hit = shoulder - out * 0.06 + Vec3::Y * -0.24 + forward * 0.6;
    let low = shoulder - out * 0.42 + Vec3::Y * -0.5 + forward * 0.3;
    w.reach(
        "main.D",
        &[
            (0.0, hand, 0.0),
            (0.24, raised, 1.0),
            (0.36, raised, 1.0),
            (STRIKE_HIT, hit, 1.0),
            (0.6, low, 1.0),
            (0.72, low, 1.0),
            (1.0, hand, 0.0),
        ],
    );
    // Le poignet jette la lame vers l'avant à l'impact, dans le prolongement du bras.
    w.rotate(
        "main.D",
        Vec3::X,
        &[
            (0.0, 0.0),
            (0.36, 0.0),
            (STRIKE_HIT, -28.0),
            (0.6, -28.0),
            (1.0, 0.0),
        ],
    );
    let _ = w.clip.set_event(ClipEvent {
        t: w.at(STRIKE_HIT),
        name: "hit".to_owned(),
        data: serde_json::json!({ "damage": 25, "reach": 1.6, "arc": 100 }),
    });
}

/// Gestes reconnus dans un texte, dans l'ordre du texte.
fn gestures_in(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    let mut found: Vec<(usize, &'static str)> = Vec::new();
    let mut taken: Vec<(usize, usize)> = Vec::new();
    for (gesture, words) in TEXT_GESTURES {
        for word in *words {
            let mut from = 0;
            while let Some(pos) = lower[from..].find(word) {
                let at = from + pos;
                let end = at + word.len();
                from = end;
                if taken.iter().any(|(a, b)| at < *b && end > *a) {
                    continue;
                }
                taken.push((at, end));
                found.push((at, gesture));
            }
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, g)| g).collect()
}

/// Durée naturelle d'un texte (s) : celle des coups et des relevés s'il n'y a qu'eux, sinon 10.
#[must_use]
pub fn text_duration(text: &str) -> f32 {
    let gestures = gestures_in(text);
    // Un geste qui agit garde sa vraie durée ; un seul geste d'expression, et 10 s conviennent.
    gestures
        .iter()
        .map(|g| match *g {
            STRIKE => Some(1.0),
            GETUP_BACK => Some(Lying::Back.seconds()),
            GETUP_FRONT => Some(Lying::Front.seconds()),
            _ => None,
        })
        .sum::<Option<f32>>()
        .filter(|s| *s > 0.0)
        .unwrap_or(10.0)
}

/// Crée un clip depuis un texte (« salue de la main puis fait une révérence ») : les gestes
/// reconnus ([`TEXT_GESTURES`]) sont enchaînés dans l'ordre du texte et se partagent la
/// durée. Les gestes sont calculés depuis la géométrie du squelette (repère du modèle, IK
/// pour les mains et les pieds) : ils marchent sur n'importe quel personnage humanoïde.
///
/// # Errors
/// Aucun geste reconnu (avec la liste des gestes), durée invalide.
pub fn from_text(
    text: &str,
    skeleton: &Skeleton,
    model: &str,
    name: &str,
    duration: f32,
) -> Result<(AuthoredClip, Vec<&'static str>), String> {
    let gestures = gestures_in(text);
    if gestures.is_empty() {
        return Err(format!(
            "aucun geste reconnu dans « {text} » ; gestes : {}",
            TEXT_GESTURES
                .iter()
                .map(|(g, w)| format!("{g} ({})", w.join(" / ")))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    let mut clip = AuthoredClip::new(name, model, duration)?;
    clip.layers.push(Layer::new("ik", LayerMode::Override));
    let rig = Rig::new(skeleton);
    let span = duration / gestures.len() as f32;
    for (i, g) in gestures.iter().enumerate() {
        let start = span * i as f32;
        let mut w = Writer {
            clip: &mut clip,
            rig: &rig,
            start,
            end: start + span,
        };
        gesture(&mut w, g);
    }
    clip.layers
        .retain(|l| l.key_count() > 0 || l.name == "base");
    Ok((clip, gestures))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::skeleton::NodeData;

    /// Bras simple : épaule → coude → main, le long de +X.
    fn arm() -> Skeleton {
        let node = |name: &str, parent: Option<usize>, x: f32| NodeData {
            name: name.to_owned(),
            parent,
            translation: Vec3::new(x, 0.0, 0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        };
        Skeleton {
            nodes: vec![
                node("torse", None, 0.0),
                node("bras.D", Some(0), 0.2),
                node("avant-bras.D", Some(1), 0.3),
                node("main.D", Some(2), 0.3),
                node("bras.G", Some(0), -0.2),
            ],
            ..Skeleton::default()
        }
    }

    #[test]
    fn curves_hit_their_ends() {
        for c in [
            Curve::Linear,
            Curve::Smooth,
            Curve::EaseIn,
            Curve::EaseOut,
            Curve::Bezier([0.4, 0.0, 0.2, 1.0]),
        ] {
            assert!(c.apply(0.0).abs() < 1e-3, "{c:?}");
            assert!((c.apply(1.0) - 1.0).abs() < 1e-3, "{c:?}");
        }
        assert!(Curve::EaseIn.apply(0.5) < 0.5);
        assert_eq!(Curve::Step.apply(0.9), 0.0);
    }

    #[test]
    fn keys_interpolate_and_round_trip() {
        let skel = arm();
        let mut clip = AuthoredClip::new("t", "m.glb", 2.0).unwrap();
        clip.set_key("base", "bras.D", BoneKey::rotation(0.0, [0.0; 3]))
            .unwrap();
        clip.set_key("base", "bras.D", BoneKey::rotation(2.0, [0.0, 0.0, 90.0]))
            .unwrap();
        let pose = clip.pose_at(&skel, 1.0).unwrap();
        let (_, _, z) = pose.nodes[1].rotation.to_euler(EulerRot::XYZ);
        assert!((z.to_degrees() - 45.0).abs() < 0.5);
        let back = AuthoredClip::from_json(&clip.to_json(), "t.seclip").unwrap();
        assert_eq!(back, clip);
        assert!(
            clip.set_key("base", "bras.D", BoneKey::rotation(3.0, [0.0; 3]))
                .is_err()
        );
        assert!(clip.remove_key("base", "bras.D", 2.0));
        assert_eq!(clip.key_count(), 1);
    }

    #[test]
    fn ik_reaches_target_and_fk_ignores_it() {
        let skel = arm();
        let mut clip = AuthoredClip::new("t", "m.glb", 1.0).unwrap();
        let target = Vec3::new(0.4, 0.3, 0.0);
        clip.set_ik_key(
            "base",
            "main.D",
            IkKey {
                t: 0.0,
                target: target.to_array(),
                pole: Some([0.4, 0.0, -1.0]),
                weight: 1.0,
                curve: Curve::Linear,
            },
        )
        .unwrap();
        let hand = |clip: &AuthoredClip| {
            clip.joint_positions(&skel, 0.0)
                .unwrap()
                .into_iter()
                .find(|(n, _)| n == "main.D")
                .unwrap()
                .1
        };
        assert!((hand(&clip) - target).length() < 1e-3, "{}", hand(&clip));
        clip.layers[0].ik[0].keys[0].weight = 0.0;
        assert!((hand(&clip) - Vec3::new(0.8, 0.0, 0.0)).length() < 1e-4);
    }

    #[test]
    fn mirror_swaps_sides() {
        let mut clip = AuthoredClip::new("t", "m.glb", 1.0).unwrap();
        clip.set_key("base", "bras.D", BoneKey::rotation(0.5, [10.0, 20.0, 30.0]))
            .unwrap();
        let m = clip.mirrored();
        assert_eq!(m.layers[0].tracks[0].bone, "bras.G");
        assert_eq!(m.layers[0].tracks[0].keys[0].rotation, [10.0, -20.0, -30.0]);
        assert_eq!(m.mirrored(), clip);
        assert_eq!(mirror_name("mixamorig:LeftArm"), "mixamorig:RightArm");
    }

    #[test]
    fn additive_layer_and_mask() {
        let skel = arm();
        let mut clip = AuthoredClip::new("t", "m.glb", 1.0).unwrap();
        clip.set_key("base", "bras.D", BoneKey::rotation(0.0, [0.0, 0.0, 30.0]))
            .unwrap();
        let add = clip.layer_mut("plus");
        add.mode = LayerMode::Additive;
        add.weight = 0.5;
        clip.set_key("plus", "bras.D", BoneKey::rotation(0.0, [0.0, 0.0, 20.0]))
            .unwrap();
        let z = clip.pose_at(&skel, 0.0).unwrap().nodes[1]
            .rotation
            .to_euler(EulerRot::XYZ)
            .2;
        assert!((z.to_degrees() - 40.0).abs() < 0.1);
        clip.layer_mut("plus").mask = vec!["bras.G".into()];
        let z = clip.pose_at(&skel, 0.0).unwrap().nodes[1]
            .rotation
            .to_euler(EulerRot::XYZ)
            .2;
        assert!((z.to_degrees() - 30.0).abs() < 0.1);
    }

    #[test]
    fn poses_save_and_apply() {
        let skel = arm();
        let mut clip = AuthoredClip::new("t", "m.glb", 2.0).unwrap();
        clip.set_key("base", "bras.D", BoneKey::rotation(0.0, [0.0, 0.0, 45.0]))
            .unwrap();
        assert_eq!(clip.save_pose("leve", &skel, 0.0).unwrap(), 1);
        clip.layers[0].tracks.clear();
        assert_eq!(clip.apply_pose("leve", "base", 1.5).unwrap(), 1);
        let z = clip.pose_at(&skel, 1.5).unwrap().nodes[1]
            .rotation
            .to_euler(EulerRot::XYZ)
            .2;
        assert!((z.to_degrees() - 45.0).abs() < 0.1);
        assert!(
            clip.apply_pose("absente", "base", 0.0)
                .unwrap_err()
                .contains("leve")
        );
    }

    #[test]
    fn bake_matches_pose() {
        let skel = arm();
        let mut clip = AuthoredClip::new("t", "m.glb", 1.0).unwrap();
        clip.set_key("base", "bras.D", BoneKey::rotation(0.0, [0.0; 3]))
            .unwrap();
        clip.set_key(
            "base",
            "bras.D",
            BoneKey {
                t: 1.0,
                rotation: [0.0, 0.0, 80.0],
                translation: None,
                curve: Curve::EaseIn,
            },
        )
        .unwrap();
        let baked = bake(&clip, &skel).unwrap();
        let sampled = LocalPose::sample(&skel, &baked, 0.5, false);
        let direct = clip.pose_at(&skel, 0.5).unwrap();
        assert!(
            sampled.nodes[1]
                .rotation
                .angle_between(direct.nodes[1].rotation)
                < 1e-3
        );
        clip.set_key("base", "inconnu", BoneKey::rotation(0.0, [0.0; 3]))
            .unwrap();
        assert!(bake(&clip, &skel).unwrap_err().contains("os existants"));
    }

    #[test]
    fn text_gestures_in_order() {
        let skel = arm();
        let (clip, gestures) =
            from_text("Il salue puis applaudit", &skel, "m.glb", "x", 4.0).unwrap();
        assert_eq!(gestures, vec!["salut", "applaudit"]);
        assert!(clip.key_count() > 0);
        assert!(
            from_text("rien du tout", &skel, "m.glb", "x", 4.0)
                .unwrap_err()
                .contains("salut")
        );
    }
}

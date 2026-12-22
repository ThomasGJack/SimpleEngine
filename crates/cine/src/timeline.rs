//! Cinématiques `.secine` : pistes de clés, courbes, caméra et événements.
//!
//! ```json
//! {
//!   "version": 1, "name": "survol", "duration": 30.0, "fps": 24,
//!   "tracks": [
//!     {"target": "camera", "component": "Transform3d", "field": "translation",
//!      "keys": [{"t": 0, "value": [11, 7.5, 13]}, {"t": 30, "value": [-11, 5, 13], "ease": "ease_in_out"}]}
//!   ],
//!   "camera": {"look_at": [{"t": 0, "value": [0, 0.8, 0]}]},
//!   "events": [{"t": 12.5, "text": "la porte s'ouvre"}]
//! }
//! ```
//!
//! L'évaluation à l'instant `t` est une fonction pure du fichier et du monde : elle produit
//! des [`Command::SetComponent`] (l'état vit dans l'ECS, jamais dans la cinématique).

use std::collections::BTreeMap;

use bevy_ecs::world::World;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{ComponentRegistry, Name};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::CineError;

/// Version du format `.secine`.
pub const CINE_VERSION: u32 = 1;
/// Extension des cinématiques.
pub const CINE_EXTENSION: &str = "secine";
/// Champs de la caméra de capture : 2D (`center`, `view_height`) ou 3D (`eye`, `look_at`).
pub const CAMERA_FIELDS: [&str; 4] = ["center", "view_height", "eye", "look_at"];

/// Courbe appliquée entre une clé et la suivante.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ease {
    /// Vitesse constante.
    #[default]
    Linear,
    /// Démarre doucement.
    EaseIn,
    /// Finit doucement.
    EaseOut,
    /// Démarre et finit doucement.
    EaseInOut,
    /// Courbe de Hermite (3x² − 2x³).
    Smoothstep,
    /// Garde la valeur de la clé jusqu'à la suivante (coupe franche).
    Constant,
}

impl Ease {
    /// Applique la courbe à `x` ∈ [0, 1].
    #[must_use]
    pub fn apply(self, x: f64) -> f64 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::EaseIn => x * x,
            Self::EaseOut => 1.0 - (1.0 - x) * (1.0 - x),
            Self::EaseInOut => {
                if x < 0.5 {
                    2.0 * x * x
                } else {
                    1.0 - (-2.0 * x + 2.0).powi(2) / 2.0
                }
            }
            Self::Smoothstep => x * x * (3.0 - 2.0 * x),
            Self::Constant => 0.0,
        }
    }

    /// Noms acceptés (messages d'erreur, schémas MCP).
    #[must_use]
    pub fn names() -> &'static [&'static str] {
        &[
            "linear",
            "ease_in",
            "ease_out",
            "ease_in_out",
            "smoothstep",
            "constant",
        ]
    }

    fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// Une clé : valeur à l'instant `t` (secondes), courbe vers la clé suivante.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// Instant en secondes depuis le début.
    pub t: f64,
    /// Valeur : nombre, tableau de nombres (interpolés) ou autre JSON (coupe franche).
    pub value: Value,
    /// Courbe jusqu'à la clé suivante.
    #[serde(default, skip_serializing_if = "Ease::is_linear")]
    pub ease: Ease,
}

/// Entité visée : par ID stable ou par nom (composant `Name`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    /// ID stable (`EntityId`).
    Id(u64),
    /// Nom (`Name`).
    Name(String),
}

impl std::fmt::Display for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Id(id) => write!(f, "{id}"),
            Self::Name(name) => write!(f, "« {name} »"),
        }
    }
}

/// Piste : un champ d'un composant d'une entité, animé par des clés.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    /// Entité visée.
    pub target: Target,
    /// Composant (nom du registre), ex. `Transform3d`.
    pub component: String,
    /// Champ, chemin pointé : `translation`, `color.3`, `target` ; vide = composant entier.
    #[serde(default)]
    pub field: String,
    /// Clés triées par instant.
    pub keys: Vec<Key>,
}

impl Track {
    fn label(&self) -> String {
        if self.field.is_empty() {
            format!("{} {}", self.target, self.component)
        } else {
            format!("{} {}.{}", self.target, self.component, self.field)
        }
    }
}

/// Événement texte (sous-titre, déclencheur pour un script, note pour l'IA).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CineEvent {
    /// Instant en secondes.
    pub t: f64,
    /// Texte.
    pub text: String,
}

/// Pose de la caméra de capture à un instant (champs absents = cadrage par défaut).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CameraPose {
    /// 2D : centre de la vue en mètres.
    pub center: Option<[f32; 2]>,
    /// 2D : hauteur visible en mètres.
    pub view_height: Option<f32>,
    /// 3D : position de l'œil.
    pub eye: Option<[f32; 3]>,
    /// 3D : point regardé.
    pub look_at: Option<[f32; 3]>,
}

fn default_fps() -> u32 {
    24
}

/// Une cinématique (fichier `.secine`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cinematic {
    /// Version du format ([`CINE_VERSION`]).
    pub version: u32,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Durée en secondes.
    pub duration: f64,
    /// Images par seconde de l'export vidéo.
    #[serde(default = "default_fps")]
    pub fps: u32,
    /// Pistes de composants.
    #[serde(default)]
    pub tracks: Vec<Track>,
    /// Caméra de capture : champ ([`CAMERA_FIELDS`]) → clés.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub camera: BTreeMap<String, Vec<Key>>,
    /// Événements texte.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<CineEvent>,
}

impl Cinematic {
    /// Cinématique vide.
    ///
    /// # Errors
    /// Durée ou cadence invalide.
    pub fn new(name: impl Into<String>, duration: f64, fps: u32) -> Result<Self, CineError> {
        let cine = Self {
            version: CINE_VERSION,
            name: name.into(),
            duration,
            fps,
            tracks: Vec::new(),
            camera: BTreeMap::new(),
            events: Vec::new(),
        };
        cine.validate()?;
        Ok(cine)
    }

    /// Lit une cinématique depuis du JSON (`file` sert aux messages d'erreur).
    ///
    /// # Errors
    /// JSON invalide, version inconnue, durée ou champ de caméra invalide.
    pub fn from_json(text: &str, file: &str) -> Result<Self, CineError> {
        let text = text.trim_start_matches('\u{feff}');
        let value: Value = serde_json::from_str(text).map_err(|e| CineError::Parse {
            file: file.to_owned(),
            message: e.to_string(),
        })?;
        let found = value.get("version").and_then(Value::as_u64).unwrap_or(0);
        if found != u64::from(CINE_VERSION) {
            return Err(CineError::Version {
                file: file.to_owned(),
                found: u32::try_from(found).unwrap_or(u32::MAX),
                expected: CINE_VERSION,
            });
        }
        let mut cine: Self = serde_json::from_value(value).map_err(|e| CineError::Parse {
            file: file.to_owned(),
            message: e.to_string(),
        })?;
        cine.validate()?;
        for track in &mut cine.tracks {
            sort_keys(&mut track.keys);
        }
        for keys in cine.camera.values_mut() {
            sort_keys(keys);
        }
        Ok(cine)
    }

    /// JSON lisible, sortie déterministe.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    fn validate(&self) -> Result<(), CineError> {
        if !(self.duration.is_finite() && self.duration > 0.0 && self.duration <= 3600.0) {
            return Err(CineError::Invalid(format!(
                "durée {} s invalide : entre 0 (exclu) et 3600 s",
                self.duration
            )));
        }
        if !(1..=120).contains(&self.fps) {
            return Err(CineError::Invalid(format!(
                "cadence {} i/s invalide : entre 1 et 120",
                self.fps
            )));
        }
        for field in self.camera.keys() {
            check_camera_field(field)?;
        }
        Ok(())
    }

    /// Nombre d'images de l'export à `fps` images par seconde.
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn frame_count(&self, fps: u32) -> u32 {
        (self.duration * f64::from(fps)).round().max(1.0) as u32
    }

    /// Ajoute (ou remplace, au même instant) une clé sur la piste `component.field` de
    /// `target`, créée si besoin.
    ///
    /// # Errors
    /// Instant hors de la cinématique, composant vide.
    pub fn add_key(
        &mut self,
        target: Target,
        component: &str,
        field: &str,
        key: Key,
    ) -> Result<(), CineError> {
        self.check_time(key.t)?;
        if component.is_empty() {
            return Err(CineError::Invalid(
                "composant vide : donnez un nom du registre, ex. Transform3d".into(),
            ));
        }
        let index = self
            .tracks
            .iter()
            .position(|t| t.target == target && t.component == component && t.field == field);
        let track = if let Some(i) = index {
            &mut self.tracks[i]
        } else {
            self.tracks.push(Track {
                target,
                component: component.to_owned(),
                field: field.to_owned(),
                keys: Vec::new(),
            });
            let last = self.tracks.len() - 1;
            &mut self.tracks[last]
        };
        insert_key(&mut track.keys, key);
        Ok(())
    }

    /// Timeline unifiée (phase 80, Pantin) : place le clip d'animation `clip` (`.seclip`
    /// créé dans l'éditeur ou clip du `.glb`) sur `target` à partir de `start` secondes, joué
    /// à la vitesse `speed`. Écrit les pistes `Animator.clip` (coupe franche), `Animator.time`
    /// (linéaire) et `Animator.speed` (0 : la cinématique pilote le temps).
    ///
    /// # Errors
    /// Instant hors de la cinématique, vitesse invalide, clip vide.
    pub fn add_anim_clip(
        &mut self,
        target: Target,
        clip: &str,
        start: f64,
        speed: f64,
    ) -> Result<(), CineError> {
        self.check_time(start)?;
        if clip.trim().is_empty() {
            return Err(CineError::Invalid(
                "clip vide : donnez un .seclip ou le nom d'un clip du modèle".into(),
            ));
        }
        if !(speed.is_finite() && speed > 0.0 && speed <= 10.0) {
            return Err(CineError::Invalid(format!(
                "vitesse {speed} invalide : entre 0 (exclu) et 10"
            )));
        }
        let key = |t: f64, value: Value, ease: Ease| Key { t, value, ease };
        // Un clip déjà placé plus tôt garde son temps jusqu'au début du nouveau.
        let before = self
            .tracks
            .iter()
            .find(|tr| tr.target == target && tr.component == "Animator" && tr.field == "time")
            .and_then(|tr| sample(&tr.keys, start).map(|v| (tr.keys[0].t, v)));
        if let Some((first, value)) = before
            && start - 1e-3 > first
        {
            self.add_key(
                target.clone(),
                "Animator",
                "time",
                key(start - 1e-3, value, Ease::Linear),
            )?;
        }
        self.add_key(
            target.clone(),
            "Animator",
            "clip",
            key(start, Value::from(clip), Ease::Constant),
        )?;
        self.add_key(
            target.clone(),
            "Animator",
            "speed",
            key(start, Value::from(0.0), Ease::Constant),
        )?;
        self.add_key(
            target.clone(),
            "Animator",
            "time",
            key(start, Value::from(0.0), Ease::Linear),
        )?;
        let end = self.duration;
        self.add_key(
            target,
            "Animator",
            "time",
            key(end, Value::from((end - start) * speed), Ease::Linear),
        )
    }

    /// Ajoute une clé à la caméra de capture.
    ///
    /// # Errors
    /// Champ inconnu, instant invalide, valeur de mauvaise forme.
    pub fn add_camera_key(&mut self, field: &str, key: Key) -> Result<(), CineError> {
        check_camera_field(field)?;
        self.check_time(key.t)?;
        let expected = match field {
            "center" => 2,
            "view_height" => 1,
            _ => 3,
        };
        let ok = if expected == 1 {
            key.value.is_number()
        } else {
            key.value
                .as_array()
                .is_some_and(|a| a.len() == expected && a.iter().all(Value::is_number))
        };
        if !ok {
            return Err(CineError::Invalid(format!(
                "caméra « {field} » : valeur {} invalide ({} attendu)",
                key.value,
                if expected == 1 {
                    "un nombre".to_owned()
                } else {
                    format!("un tableau de {expected} nombres")
                }
            )));
        }
        insert_key(self.camera.entry(field.to_owned()).or_default(), key);
        Ok(())
    }

    /// Ajoute un événement texte.
    ///
    /// # Errors
    /// Instant hors de la cinématique.
    pub fn add_event(&mut self, t: f64, text: impl Into<String>) -> Result<(), CineError> {
        self.check_time(t)?;
        self.events.push(CineEvent {
            t,
            text: text.into(),
        });
        self.events.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(())
    }

    fn check_time(&self, t: f64) -> Result<(), CineError> {
        if t.is_finite() && (0.0..=self.duration).contains(&t) {
            Ok(())
        } else {
            Err(CineError::Invalid(format!(
                "instant {t} s hors de la cinématique (0 à {} s)",
                self.duration
            )))
        }
    }

    /// Pose de la caméra de capture à l'instant `t`.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn camera_at(&self, t: f64) -> CameraPose {
        let get = |field: &str| self.camera.get(field).and_then(|k| sample(k, t));
        let arr = |v: Option<Value>| -> Option<Vec<f32>> {
            v?.as_array()?
                .iter()
                .map(|n| n.as_f64().map(|n| n as f32))
                .collect()
        };
        CameraPose {
            center: arr(get("center")).and_then(|a| Some([*a.first()?, *a.get(1)?])),
            view_height: get("view_height")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32),
            eye: arr(get("eye")).and_then(|a| Some([*a.first()?, *a.get(1)?, *a.get(2)?])),
            look_at: arr(get("look_at")).and_then(|a| Some([*a.first()?, *a.get(1)?, *a.get(2)?])),
        }
    }

    /// Événements dont l'instant est dans `]from, to]` (début inclus si `from < 0`).
    pub fn events_between(&self, from: f64, to: f64) -> impl Iterator<Item = &CineEvent> {
        self.events.iter().filter(move |e| e.t > from && e.t <= to)
    }

    /// Valeur de chaque piste à l'instant `t` (clés hors bornes : première/dernière valeur).
    #[must_use]
    pub fn sample_tracks(&self, t: f64) -> Vec<(&Track, Value)> {
        self.tracks
            .iter()
            .filter_map(|track| sample(&track.keys, t).map(|v| (track, v)))
            .collect()
    }

    /// Commandes qui mettent le monde dans l'état de la cinématique à l'instant `t`.
    /// Plusieurs pistes sur le même composant d'une entité donnent une seule commande.
    ///
    /// # Errors
    /// Entité introuvable, composant inconnu, champ invalide.
    pub fn commands_at(
        &self,
        world: &mut World,
        registry: &ComponentRegistry,
        t: f64,
    ) -> Result<Vec<Command>, CineError> {
        let names = named_entities(world);
        let mut groups: Vec<(EntityId, String, Value)> = Vec::new();
        for (track, value) in self.sample_tracks(t) {
            let id = match &track.target {
                Target::Id(id) => EntityId(*id),
                Target::Name(name) => *names.get(name).ok_or_else(|| CineError::Target {
                    track: track.label(),
                    target: track.target.to_string(),
                    known: known_names(&names),
                })?,
            };
            let entity = entity_by_id(world, id).map_err(|_| CineError::Target {
                track: track.label(),
                target: track.target.to_string(),
                known: known_names(&names),
            })?;
            let slot = if let Some(i) = groups
                .iter()
                .position(|(gid, comp, _)| *gid == id && *comp == track.component)
            {
                i
            } else {
                let current = registry
                    .get(world, entity, &track.component)
                    .map_err(se_command::CommandError::from)?
                    .unwrap_or_else(|| Value::Object(Map::new()));
                groups.push((id, track.component.clone(), current));
                groups.len() - 1
            };
            set_path(&mut groups[slot].2, &track.field, value).map_err(|message| {
                CineError::Invalid(format!("piste {} : {message}", track.label()))
            })?;
        }
        Ok(groups
            .into_iter()
            .map(|(id, name, value)| Command::SetComponent { id, name, value })
            .collect())
    }
}

/// Applique la cinématique à l'instant `t` sur le monde. Renvoie les commandes inverses
/// (à passer à [`restore`] pour revenir à l'état d'avant). Tout ou rien.
///
/// # Errors
/// Voir [`Cinematic::commands_at`].
pub fn apply_at(
    cine: &Cinematic,
    world: &mut World,
    registry: &ComponentRegistry,
    t: f64,
) -> Result<Vec<Command>, CineError> {
    let commands = cine.commands_at(world, registry, t)?;
    let mut inverses = Vec::with_capacity(commands.len());
    for command in commands {
        match command.apply(world, registry) {
            Ok((_, inverse)) => inverses.push(inverse),
            Err(e) => {
                let _ = restore(world, registry, inverses);
                return Err(e.into());
            }
        }
    }
    inverses.reverse();
    Ok(inverses)
}

/// Rejoue des commandes inverses renvoyées par [`apply_at`].
///
/// # Errors
/// Commande impossible (entité supprimée entre-temps…).
pub fn restore(
    world: &mut World,
    registry: &ComponentRegistry,
    inverses: Vec<Command>,
) -> Result<(), CineError> {
    for command in inverses {
        command.apply(world, registry)?;
    }
    Ok(())
}

fn check_camera_field(field: &str) -> Result<(), CineError> {
    if CAMERA_FIELDS.contains(&field) {
        Ok(())
    } else {
        Err(CineError::Invalid(format!(
            "champ de caméra « {field} » inconnu ; champs : {}",
            CAMERA_FIELDS.join(", ")
        )))
    }
}

fn sort_keys(keys: &mut [Key]) {
    keys.sort_by(|a, b| a.t.total_cmp(&b.t));
}

fn insert_key(keys: &mut Vec<Key>, key: Key) {
    if let Some(existing) = keys.iter_mut().find(|k| (k.t - key.t).abs() < 1e-6) {
        *existing = key;
    } else {
        keys.push(key);
        sort_keys(keys);
    }
}

fn named_entities(world: &mut World) -> BTreeMap<String, EntityId> {
    let mut query = world.query::<(&Name, &EntityId)>();
    let mut out = BTreeMap::new();
    for (name, id) in query.iter(world) {
        // Premier ID gagnant : déterministe même si deux entités ont le même nom.
        out.entry(name.0.clone())
            .and_modify(|e: &mut EntityId| *e = (*e).min(*id))
            .or_insert(*id);
    }
    out
}

fn known_names(names: &BTreeMap<String, EntityId>) -> String {
    if names.is_empty() {
        "aucune".to_owned()
    } else {
        names
            .iter()
            .map(|(n, id)| format!("{n} ({})", id.0))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Valeur interpolée des clés à l'instant `t`.
fn sample(keys: &[Key], t: f64) -> Option<Value> {
    let first = keys.first()?;
    if t <= first.t || keys.len() == 1 {
        return Some(first.value.clone());
    }
    let last = keys.last()?;
    if t >= last.t {
        return Some(last.value.clone());
    }
    let i = keys.windows(2).position(|w| t >= w[0].t && t < w[1].t)?;
    let (a, b) = (&keys[i], &keys[i + 1]);
    let span = b.t - a.t;
    let x = if span > 0.0 { (t - a.t) / span } else { 1.0 };
    Some(lerp_value(&a.value, &b.value, a.ease.apply(x), a.ease))
}

fn lerp_value(a: &Value, b: &Value, x: f64, ease: Ease) -> Value {
    if ease == Ease::Constant {
        return a.clone();
    }
    match (a, b) {
        (Value::Number(_), Value::Number(_)) => {
            let (Some(p), Some(q)) = (a.as_f64(), b.as_f64()) else {
                return a.clone();
            };
            number(p + (q - p) * x)
        }
        (Value::Array(p), Value::Array(q)) if p.len() == q.len() => Value::Array(
            p.iter()
                .zip(q)
                .map(|(p, q)| lerp_value(p, q, x, ease))
                .collect(),
        ),
        _ => a.clone(),
    }
}

/// Nombre JSON arrondi au millionième (fichiers et journaux lisibles, sortie stable).
fn number(v: f64) -> Value {
    let rounded = (v * 1e6).round() / 1e6;
    serde_json::Number::from_f64(rounded).map_or(Value::Null, Value::Number)
}

/// Remplace `path` (segments séparés par des points ; entier = indice de tableau) dans `root`.
fn set_path(root: &mut Value, path: &str, new: Value) -> Result<(), String> {
    if path.is_empty() {
        *root = new;
        return Ok(());
    }
    let mut cur = root;
    let segments: Vec<&str> = path.split('.').collect();
    for (i, seg) in segments.iter().enumerate() {
        let last = i + 1 == segments.len();
        if let Ok(index) = seg.parse::<usize>()
            && let Value::Array(items) = cur
        {
            let len = items.len();
            let slot = items.get_mut(index).ok_or_else(|| {
                format!("indice {index} hors du tableau « {path} » ({len} éléments)")
            })?;
            if last {
                *slot = new;
                return Ok(());
            }
            cur = slot;
            continue;
        }
        if cur.is_null() {
            *cur = Value::Object(Map::new());
        }
        let Value::Object(map) = cur else {
            return Err(format!(
                "« {seg} » : le champ parent n'est pas un objet dans « {path} »"
            ));
        };
        if last {
            map.insert((*seg).to_owned(), new);
            return Ok(());
        }
        cur = map.entry((*seg).to_owned()).or_insert(Value::Null);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(t: f64, value: Value, ease: Ease) -> Key {
        Key { t, value, ease }
    }

    #[test]
    fn anim_clips_share_the_timeline() {
        let mut cine = Cinematic::new("c", 10.0, 24).unwrap();
        let hero = Target::Name("heros".into());
        cine.add_anim_clip(hero.clone(), "anim/salut.seclip", 1.0, 1.0)
            .unwrap();
        cine.add_anim_clip(hero.clone(), "anim/danse.seclip", 6.0, 2.0)
            .unwrap();
        let at = |t: f64, field: &str| {
            cine.sample_tracks(t)
                .into_iter()
                .find(|(tr, _)| tr.field == field)
                .map(|(_, v)| v)
                .unwrap()
        };
        assert_eq!(at(3.0, "clip"), json!("anim/salut.seclip"));
        assert!((at(3.0, "time").as_f64().unwrap() - 2.0).abs() < 1e-3);
        assert!((at(5.9, "time").as_f64().unwrap() - 4.9).abs() < 1e-2);
        assert_eq!(at(7.0, "clip"), json!("anim/danse.seclip"));
        assert!((at(7.0, "time").as_f64().unwrap() - 2.0).abs() < 1e-3);
        assert!(cine.add_anim_clip(hero, "x", 11.0, 1.0).is_err());
    }

    #[test]
    fn eases_hit_their_ends() {
        for name in Ease::names() {
            let ease: Ease = serde_json::from_value(json!(name)).unwrap();
            if ease != Ease::Constant {
                assert!((ease.apply(0.0)).abs() < 1e-9);
                assert!((ease.apply(1.0) - 1.0).abs() < 1e-9, "{name}");
            }
        }
        assert!((Ease::EaseInOut.apply(0.5) - 0.5).abs() < 1e-9);
        assert!(Ease::EaseIn.apply(0.25) < 0.25);
    }

    #[test]
    fn sampling_interpolates_arrays_and_clamps() {
        let keys = vec![
            key(0.0, json!([0.0, 10.0]), Ease::Linear),
            key(10.0, json!([10.0, 0.0]), Ease::Constant),
            key(20.0, json!([0.0, 0.0]), Ease::Linear),
        ];
        assert_eq!(sample(&keys, -1.0), Some(json!([0.0, 10.0])));
        assert_eq!(sample(&keys, 5.0), Some(json!([5.0, 5.0])));
        assert_eq!(sample(&keys, 15.0), Some(json!([10.0, 0.0])));
        assert_eq!(sample(&keys, 99.0), Some(json!([0.0, 0.0])));
    }

    #[test]
    fn round_trip_and_readable_errors() {
        let mut cine = Cinematic::new("test", 30.0, 24).unwrap();
        cine.add_key(
            Target::Name("camera".into()),
            "Transform3d",
            "translation",
            key(0.0, json!([1, 2, 3]), Ease::Linear),
        )
        .unwrap();
        cine.add_camera_key("look_at", key(5.0, json!([0, 0, 0]), Ease::Smoothstep))
            .unwrap();
        cine.add_event(12.0, "boum").unwrap();
        let back = Cinematic::from_json(&cine.to_json(), "t.secine").unwrap();
        assert_eq!(back, cine);
        assert_eq!(cine.frame_count(12), 360);

        let err = cine.add_camera_key("zoom", key(0.0, json!(1), Ease::Linear));
        assert!(
            err.unwrap_err()
                .to_string()
                .contains("center, view_height, eye, look_at")
        );
        let err = cine.add_event(31.0, "trop tard").unwrap_err();
        assert!(err.to_string().contains("0 à 30 s"), "{err}");
        let err = Cinematic::from_json(r#"{"version": 9, "duration": 1}"#, "x.secine");
        assert!(err.unwrap_err().to_string().contains("version 9"));
    }

    #[test]
    fn set_path_patches_nested_fields() {
        let mut v = json!({"color": [1, 1, 1, 1], "size": [1, 1]});
        set_path(&mut v, "color.3", json!(0.5)).unwrap();
        set_path(&mut v, "extra.depth", json!(2)).unwrap();
        assert_eq!(v["color"], json!([1, 1, 1, 0.5]));
        assert_eq!(v["extra"]["depth"], json!(2));
        assert!(set_path(&mut v, "color.9", json!(0)).is_err());
    }
}

//! Prefabs `.seprefab` (phase 60) : modèles d'entités réutilisables, imbriqués et variantes.
//!
//! Format JSON (champ `version` obligatoire) :
//!
//! ```json
//! {
//!   "version": 3,
//!   "base": "maisons/maison.seprefab",
//!   "overrides": { "toit": { "Sprite": { "color": [0.8, 0.2, 0.1, 1.0] } } },
//!   "entities": [
//!     { "name": "corps", "components": { "Sprite": { "image": "maison.png", "size": [2, 2] } } },
//!     { "name": "porte", "prefab": "porte.seprefab",
//!       "transform": { "translation": [0.0, -0.5] },
//!       "overrides": { "poignee": { "Sprite": { "color": [1, 0.8, 0, 1] } } } }
//!   ]
//! }
//! ```
//!
//! - **Imbrication** : une entité peut pointer vers un autre prefab (`prefab`), placé par son
//!   `transform` local (2D `Transform` ou 3D `Transform3d`). Ses entités prennent le nom
//!   `porte/poignee`.
//! - **Variante** : `base` reprend toutes les entités d'un autre prefab, puis `overrides`
//!   modifie leurs composants par nom (fusion JSON : un objet fusionne, `null` retire le
//!   composant ou le champ) et `entities` en ajoute.
//! - **Attache** (phase 110) : `parent` donne le nom de l'entité à suivre dans ce prefab
//!   (`corps`, `porte/poignee`) et `local` la place dans le repère du parent. Sans `local`,
//!   l'entité est attachée là où son transform la place. Sur une entité `prefab`, le lien
//!   s'applique à toutes les racines du prefab imbriqué.
//! - **Réglages** : `settings` donne un nom simple aux champs qu'on change d'un objet posé à
//!   l'autre (« vitesse » : champ `Data.vitesse` de l'entité `corps`). `description` dit à
//!   quoi sert l'objet. Une variante reprend les réglages de sa base.
//! - **Liens entre parties** : là où un composant attend le numéro d'une entité (charnière,
//!   câble), `"@part:porte/poignee"` désigne une partie du prefab ([`PART_REF`]).
//! - Les cycles (`a` → `b` → `a`) sont détectés avec une erreur qui donne le chemin complet.
//!
//! [`resolve_prefab`] aplatit un prefab en une liste d'entités prêtes à créer (le moteur les
//! crée ensuite par une `Command::Batch`, donc annulable).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use glam::{EulerRot, Mat4, Quat, Vec2, Vec3};
use se_ecs::{LocalTransform, SerializedComponents, Transform, Transform3d};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::CoreError;

/// Version actuelle du format `.seprefab`.
///
/// - 1 : entités, base, imbrications, modifications ;
/// - 2 (phase 110) : champs `parent` et `local` (objets attachés) ;
/// - 3 : champs `description` et `settings`, liens `@part:` entre les parties.
pub const PREFAB_VERSION: u32 = 3;
/// Début d'un lien vers une partie du même prefab, à la place d'un numéro d'entité.
pub const PART_REF: &str = "@part:";
/// Extension des prefabs (sans le point).
pub const PREFAB_EXTENSION: &str = "seprefab";
/// Profondeur maximale d'imbrication (garde-fou en plus de la détection de cycles).
const MAX_DEPTH: usize = 32;

/// Contenu d'un fichier `.seprefab`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabFile {
    /// Version du format ([`PREFAB_VERSION`]).
    pub version: u32,
    /// Prefab de base (cette fiche est alors une variante), relatif au dossier des assets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    /// À quoi sert l'objet, en une phrase.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Réglages proposés sur chaque objet posé, par nom.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, PrefabSetting>,
    /// Modifications des entités de la base, par nom : composant → fusion JSON.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, Map<String, Value>>,
    /// Entités propres (ajoutées après celles de la base).
    #[serde(default)]
    pub entities: Vec<PrefabEntity>,
}

/// Un réglage proposé sur chaque objet posé.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabSetting {
    /// Partie du prefab qui porte le champ ; absente : l'objet lui-même.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// Composant puis champ, séparés par des points : `Data.vitesse`, `PointLight.range`.
    pub field: String,
    /// Texte affiché ; absent : le nom du réglage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Plus petite valeur proposée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// Plus grande valeur proposée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// Une entité de prefab : des composants, ou une instance d'un autre prefab.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrefabEntity {
    /// Nom local, unique dans le prefab (sert aux `overrides` et au composant `Name`).
    pub name: String,
    /// Composants (noms du registre). Ignorés si `prefab` est donné, sauf fusion.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: SerializedComponents,
    /// Prefab imbriqué, relatif au dossier des assets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prefab: Option<String>,
    /// Placement local du prefab imbriqué (`Transform` 2D ou `Transform3d`, JSON).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<Value>,
    /// Nom de l'entité du prefab à laquelle celle-ci est attachée (phase 110).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Placement dans le repère du parent ; absent = là où l'entité se trouve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local: Option<LocalTransform>,
    /// Modifications des entités du prefab imbriqué, par nom local.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub overrides: BTreeMap<String, Map<String, Value>>,
}

/// Entité aplatie, prête à être créée.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedEntity {
    /// Nom complet (`porte/poignee`).
    pub name: String,
    /// Composants finaux (avec `Name`, sans `Parent`).
    pub components: SerializedComponents,
    /// Nom complet de l'entité parente, dans la même liste.
    pub parent: Option<String>,
    /// Placement dans le repère du parent.
    pub local: Option<LocalTransform>,
}

impl PrefabFile {
    /// Lit un prefab depuis du texte. `origin` sert aux messages d'erreur.
    ///
    /// # Errors
    /// JSON invalide, version inconnue, noms vides ou en double.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CoreError> {
        let text = text.trim_start_matches('\u{feff}');
        let mut value: Value =
            serde_json::from_str(text).map_err(|e| prefab_err(origin, e.to_string()))?;
        crate::upgrade(crate::FileKind::Prefab, &mut value, origin)?;
        let file: Self =
            serde_json::from_value(value).map_err(|e| prefab_err(origin, e.to_string()))?;
        let mut seen = Vec::new();
        for e in &file.entities {
            if e.name.is_empty() || e.name.contains('/') {
                return Err(prefab_err(
                    origin,
                    format!(
                        "nom d'entité « {} » invalide (non vide, sans « / »)",
                        e.name
                    ),
                ));
            }
            if seen.contains(&e.name) {
                return Err(prefab_err(
                    origin,
                    format!("nom d'entité « {} » en double", e.name),
                ));
            }
            let hint = if e.components.contains_key(se_ecs::PARENT) {
                Some(
                    "composant « Parent » refusé dans un prefab : donner le nom du parent dans le champ « parent » de l'entité",
                )
            } else if e.parent.is_none() && e.local.is_some() {
                Some("« local » sans « parent » : donner aussi le nom de l'entité parente")
            } else if e.prefab.is_some() && e.local.is_some() {
                Some(
                    "« local » ne s'applique pas à un prefab imbriqué : le placer avec « transform »",
                )
            } else {
                None
            };
            if let Some(hint) = hint {
                return Err(prefab_err(
                    origin,
                    format!("entité « {} » : {hint}", e.name),
                ));
            }
            seen.push(e.name.clone());
        }
        for (name, setting) in &file.settings {
            let mut path = setting.field.split('.');
            if path.clone().count() < 2 || path.any(str::is_empty) {
                return Err(prefab_err(
                    origin,
                    format!(
                        "réglage « {name} » : « field » vaut « {} » ; attendu : composant, point, champ, ex. « Data.vitesse »",
                        setting.field
                    ),
                ));
            }
        }
        Ok(file)
    }

    /// Texte JSON du prefab (indenté, ordre stable).
    ///
    /// # Errors
    /// Ne devrait pas arriver (structure toujours sérialisable).
    pub fn to_json(&self) -> Result<String, CoreError> {
        serde_json::to_value(self)
            .map(|value| crate::scene::json_text(&value))
            .map_err(|e| prefab_err("(écriture)", e.to_string()))
    }
}

fn prefab_err(origin: &str, reason: String) -> CoreError {
    CoreError::Prefab {
        origin: origin.to_owned(),
        reason,
    }
}

/// Fusion JSON (RFC 7386) : un objet fusionne récursivement, `null` supprime, le reste remplace.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t), Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else if let Some(existing) = t.get_mut(k) {
                    merge_patch(existing, v);
                } else {
                    t.insert(k.clone(), v.clone());
                }
            }
        }
        (t, p) => *t = p.clone(),
    }
}

fn apply_overrides(
    entities: &mut [ResolvedEntity],
    overrides: &BTreeMap<String, Map<String, Value>>,
    prefix: &str,
    origin: &str,
) -> Result<(), CoreError> {
    for (name, patch) in overrides {
        let full = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let Some(target) = entities.iter_mut().find(|e| e.name == full) else {
            let names: Vec<&str> = entities.iter().map(|e| e.name.as_str()).collect();
            return Err(prefab_err(
                origin,
                format!(
                    "override de l'entité « {name} » introuvable ; entités disponibles : {}",
                    names.join(", ")
                ),
            ));
        };
        for (component, value) in patch {
            if value.is_null() {
                target.components.remove(component);
            } else if let Some(existing) = target.components.get_mut(component) {
                merge_patch(existing, value);
            } else {
                target.components.insert(component.clone(), value.clone());
            }
        }
    }
    Ok(())
}

/// Placement (2D ou 3D) appliqué à un composant de transformation enfant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Placement {
    /// Transformation 2D.
    D2(Transform),
    /// Transformation 3D.
    D3(Transform3d),
}

impl Placement {
    /// Lit un placement JSON : objet `Transform` 2D (translation à 2 composantes) ou
    /// `Transform3d` (translation à 3 composantes).
    ///
    /// # Errors
    /// Message lisible si le JSON ne correspond à aucun des deux.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let dims = value
            .get("translation")
            .and_then(Value::as_array)
            .map_or(2, Vec::len);
        let mut full = value.clone();
        if dims == 3 {
            let base = serde_json::to_value(Transform3d::IDENTITY).map_err(|e| e.to_string())?;
            let mut t = base;
            merge_patch(&mut t, &full);
            serde_json::from_value(t)
                .map(Self::D3)
                .map_err(|e| format!("transform 3D invalide : {e}"))
        } else {
            let mut t = serde_json::to_value(Transform::IDENTITY).map_err(|e| e.to_string())?;
            merge_patch(&mut t, &full);
            full = t;
            serde_json::from_value(full)
                .map(Self::D2)
                .map_err(|e| format!("transform 2D invalide : {e}"))
        }
    }
}

fn compose2(parent: &Transform, child: &Transform) -> Transform {
    let scaled = child.translation * parent.scale;
    let rotated = Vec2::from_angle(parent.rotation).rotate(scaled);
    Transform {
        translation: parent.translation + rotated,
        rotation: parent.rotation + child.rotation,
        scale: parent.scale * child.scale,
    }
}

fn compose3(parent: &Transform3d, child: &Transform3d) -> Transform3d {
    let m: Mat4 = parent.matrix() * child.matrix();
    let (scale, rot, translation): (Vec3, Quat, Vec3) = m.to_scale_rotation_translation();
    let (y, x, z) = rot.to_euler(EulerRot::YXZ);
    Transform3d {
        translation,
        rotation: Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees()),
        scale,
        ..Transform3d::IDENTITY
    }
}

/// Applique `placement` au transform de l'entité (créé s'il manque, de la même dimension).
///
/// # Errors
/// Composant `Transform`/`Transform3d` illisible.
pub fn place(components: &mut SerializedComponents, placement: &Placement) -> Result<(), String> {
    match placement {
        Placement::D2(p) => {
            let child: Transform = match components.get("Transform") {
                Some(v) => serde_json::from_value(v.clone())
                    .map_err(|e| format!("Transform invalide : {e}"))?,
                None => Transform::IDENTITY,
            };
            let value = serde_json::to_value(compose2(p, &child)).map_err(|e| e.to_string())?;
            components.insert("Transform".to_owned(), value);
        }
        Placement::D3(p) => {
            let child: Transform3d = match components.get("Transform3d") {
                Some(v) => serde_json::from_value(v.clone())
                    .map_err(|e| format!("Transform3d invalide : {e}"))?,
                None => Transform3d::IDENTITY,
            };
            let value = serde_json::to_value(compose3(p, &child)).map_err(|e| e.to_string())?;
            components.insert("Transform3d".to_owned(), value);
        }
    }
    Ok(())
}

/// Aplatit le prefab `rel` (relatif à `assets`) : base, overrides, imbrications. Les noms
/// des entités sont préfixés par `instance` s'il n'est pas vide (`maison_1/porte`).
///
/// # Errors
/// Fichier absent ou invalide, cycle, override vers une entité inexistante.
pub fn resolve_prefab(
    assets: &Path,
    rel: &str,
    instance: &str,
) -> Result<Vec<ResolvedEntity>, CoreError> {
    let file = load_prefab(assets, rel)?;
    resolve_prefab_file(assets, rel, &file, instance)
}

/// Comme [`resolve_prefab`] pour un prefab déjà en mémoire (pas encore écrit), nommé `rel`
/// (ses bases et prefabs imbriqués sont lus dans `assets`).
///
/// # Errors
/// Voir [`resolve_prefab`].
pub fn resolve_prefab_file(
    assets: &Path,
    rel: &str,
    file: &PrefabFile,
    instance: &str,
) -> Result<Vec<ResolvedEntity>, CoreError> {
    resolve_with(assets, (rel, file), rel, instance)
}

/// Comme [`resolve_prefab`], en lisant le prefab `edited.0` dans `edited.1` au lieu de son
/// fichier : ce que donneront une base ou un prefab imbriqué une fois écrits.
///
/// # Errors
/// Voir [`resolve_prefab`].
pub fn resolve_with(
    assets: &Path,
    edited: (&str, &PrefabFile),
    rel: &str,
    instance: &str,
) -> Result<Vec<ResolvedEntity>, CoreError> {
    let source = Source { assets, edited };
    let mut out = resolve_inner(&source, rel, &mut Vec::new())?;
    check_parents(&out, rel)?;
    for e in &mut out {
        if !instance.is_empty() {
            e.name = format!("{instance}/{}", e.name);
            e.parent = e.parent.take().map(|p| format!("{instance}/{p}"));
        }
        e.components
            .insert("Name".to_owned(), Value::String(e.name.clone()));
    }
    Ok(out)
}

/// Prefabs du dossier des assets, chemins triés.
#[must_use]
pub fn prefab_files(assets: &Path) -> Vec<String> {
    let mut out = Vec::new();
    list_prefabs(assets, assets, &mut out);
    out.sort();
    out
}

/// Réglages de `file` et de ses bases (les siens gagnent).
///
/// # Errors
/// Base introuvable ou invalide.
pub fn prefab_settings(
    assets: &Path,
    file: &PrefabFile,
) -> Result<BTreeMap<String, PrefabSetting>, CoreError> {
    let mut settings = file.settings.clone();
    let mut base = file.base.clone();
    for _ in 0..MAX_DEPTH {
        let Some(rel) = base else { break };
        let file = load_prefab(assets, &rel)?;
        for (name, setting) in file.settings {
            settings.entry(name).or_insert(setting);
        }
        base = file.base;
    }
    Ok(settings)
}

/// Les liens d'un prefab imbriqué désignent ses propres parties, sous leur nouveau nom.
fn prefix_part_refs(value: &mut Value, prefix: &str) {
    match value {
        Value::String(s) => {
            if let Some(part) = s.strip_prefix(PART_REF) {
                *s = format!("{PART_REF}{prefix}/{part}");
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|v| prefix_part_refs(v, prefix)),
        Value::Object(map) => map.values_mut().for_each(|v| prefix_part_refs(v, prefix)),
        _ => {}
    }
}

/// Vérifie que chaque parent existe et qu'aucun lien ne forme une boucle.
fn check_parents(entities: &[ResolvedEntity], origin: &str) -> Result<(), CoreError> {
    let parents: BTreeMap<&str, Option<&str>> = entities
        .iter()
        .map(|e| (e.name.as_str(), e.parent.as_deref()))
        .collect();
    for e in entities {
        let mut current = e.parent.as_deref();
        let mut steps = 0;
        while let Some(parent) = current {
            let Some(next) = parents.get(parent) else {
                let names: Vec<&str> = parents.keys().copied().collect();
                return Err(prefab_err(
                    origin,
                    format!(
                        "entité « {} » : parent « {parent} » introuvable ; entités disponibles : {}",
                        e.name,
                        names.join(", ")
                    ),
                ));
            };
            steps += 1;
            if parent == e.name || steps > entities.len() {
                return Err(prefab_err(
                    origin,
                    format!("entité « {} » : les parents forment une boucle", e.name),
                ));
            }
            current = *next;
        }
    }
    Ok(())
}

/// Lit un fichier prefab relatif au dossier des assets.
///
/// # Errors
/// Fichier absent (avec la liste des prefabs du dossier) ou invalide.
pub fn load_prefab(assets: &Path, rel: &str) -> Result<PrefabFile, CoreError> {
    let path: PathBuf = crate::asset_path(assets, rel);
    let text = std::fs::read_to_string(&path).map_err(|e| {
        let known = prefab_files(assets);
        prefab_err(
            rel,
            format!(
                "lecture impossible ({e}) ; prefabs existants : {}",
                if known.is_empty() {
                    "aucun".to_owned()
                } else {
                    known.join(", ")
                }
            ),
        )
    })?;
    PrefabFile::from_json(&text, rel)
}

fn list_prefabs(base: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            list_prefabs(base, &path, out);
        } else if path.extension().is_some_and(|e| e == PREFAB_EXTENSION)
            && let Ok(rel) = path.strip_prefix(base)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Où lire les prefabs : le dossier des assets, sauf un, déjà en mémoire.
struct Source<'a> {
    assets: &'a Path,
    edited: (&'a str, &'a PrefabFile),
}

fn resolve_inner(
    source: &Source<'_>,
    rel: &str,
    stack: &mut Vec<String>,
) -> Result<Vec<ResolvedEntity>, CoreError> {
    if let Some(pos) = stack.iter().position(|p| p == rel) {
        let mut cycle: Vec<&str> = stack[pos..].iter().map(String::as_str).collect();
        cycle.push(rel);
        return Err(prefab_err(
            rel,
            format!("cycle de prefabs : {}", cycle.join(" → ")),
        ));
    }
    if stack.len() >= MAX_DEPTH {
        return Err(prefab_err(
            rel,
            format!("imbrication trop profonde (plus de {MAX_DEPTH} niveaux)"),
        ));
    }
    stack.push(rel.to_owned());
    let out = if rel == source.edited.0 {
        resolve_loaded(source, rel, source.edited.1, stack)?
    } else {
        resolve_loaded(source, rel, &load_prefab(source.assets, rel)?, stack)?
    };
    stack.pop();
    Ok(out)
}

fn resolve_loaded(
    source: &Source<'_>,
    rel: &str,
    file: &PrefabFile,
    stack: &mut Vec<String>,
) -> Result<Vec<ResolvedEntity>, CoreError> {
    let mut out = match &file.base {
        Some(base) => resolve_inner(source, base, stack)?,
        None => Vec::new(),
    };
    apply_overrides(&mut out, &file.overrides, "", rel)?;
    for entity in &file.entities {
        if out.iter().any(|e| e.name == entity.name) {
            return Err(prefab_err(
                rel,
                format!("l'entité « {} » existe déjà dans la base", entity.name),
            ));
        }
        match &entity.prefab {
            Some(child) => {
                let mut nested = resolve_inner(source, child, stack)?;
                for n in &mut nested {
                    n.name = format!("{}/{}", entity.name, n.name);
                    for value in n.components.values_mut() {
                        prefix_part_refs(value, &entity.name);
                    }
                    n.parent = match n.parent.take() {
                        Some(p) => Some(format!("{}/{p}", entity.name)),
                        None => entity.parent.clone(),
                    };
                }
                apply_overrides(&mut nested, &entity.overrides, &entity.name, rel)?;
                if let Some(t) = &entity.transform {
                    let placement = Placement::from_json(t).map_err(|e| {
                        prefab_err(rel, format!("entité « {} » : {e}", entity.name))
                    })?;
                    for n in &mut nested {
                        place(&mut n.components, &placement)
                            .map_err(|e| prefab_err(rel, format!("entité « {} » : {e}", n.name)))?;
                    }
                }
                out.extend(nested);
            }
            None => out.push(ResolvedEntity {
                name: entity.name.clone(),
                components: entity.components.clone(),
                parent: entity.parent.clone(),
                local: entity.local,
            }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    fn write(dir: &Path, rel: &str, value: &Value) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_string_pretty(value).unwrap()).unwrap();
    }

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se_prefab_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn nested_variant_and_placement() {
        let dir = tmp("nested");
        write(
            &dir,
            "roue.seprefab",
            &json!({"version": 1, "entities": [
                {"name": "jante", "components": {"Sprite": {"image": "roue.png", "size": [1, 1]},
                 "Transform": {"translation": [1.0, 0.0], "rotation": 0.0, "scale": [1.0, 1.0]}}}
            ]}),
        );
        write(
            &dir,
            "chariot.seprefab",
            &json!({"version": 1, "entities": [
                {"name": "caisse", "components": {"Sprite": {"image": "caisse.png", "size": [2, 1], "color": [1, 1, 1, 1]}}},
                {"name": "roue", "prefab": "roue.seprefab",
                 "transform": {"translation": [10.0, 0.0], "rotation": std::f32::consts::FRAC_PI_2, "scale": [2.0, 2.0]}}
            ]}),
        );
        write(
            &dir,
            "chariot_rouge.seprefab",
            &json!({"version": 1, "base": "chariot.seprefab",
            "overrides": {"caisse": {"Sprite": {"color": [1, 0, 0, 1]}}, "roue/jante": {"Sprite": null}},
            "entities": [{"name": "drapeau", "components": {}}]}),
        );
        let flat = resolve_prefab(&dir, "chariot_rouge.seprefab", "c1").unwrap();
        let names: Vec<&str> = flat.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["c1/caisse", "c1/roue/jante", "c1/drapeau"]);
        assert_eq!(flat[0].components["Sprite"]["color"], json!([1, 0, 0, 1]));
        assert_eq!(flat[0].components["Sprite"]["image"], json!("caisse.png"));
        assert!(!flat[1].components.contains_key("Sprite"));
        let t: Transform = serde_json::from_value(flat[1].components["Transform"].clone()).unwrap();
        // (1, 0) × 2 tourné de 90° → (0, 2), + (10, 0).
        assert!(
            (t.translation - Vec2::new(10.0, 2.0)).length() < 1e-4,
            "{t:?}"
        );
        assert_eq!(flat[2].components["Name"], json!("c1/drapeau"));
    }

    #[test]
    fn cycle_and_missing_override_are_readable() {
        let dir = tmp("cycle");
        write(
            &dir,
            "a.seprefab",
            &json!({"version": 1, "entities": [{"name": "x", "prefab": "b.seprefab"}]}),
        );
        write(
            &dir,
            "b.seprefab",
            &json!({"version": 1, "entities": [{"name": "y", "prefab": "a.seprefab"}]}),
        );
        let e = resolve_prefab(&dir, "a.seprefab", "")
            .unwrap_err()
            .to_string();
        assert!(e.contains("a.seprefab → b.seprefab → a.seprefab"), "{e}");
        write(
            &dir,
            "c.seprefab",
            &json!({"version": 1, "base": "d.seprefab", "overrides": {"zzz": {}}}),
        );
        write(
            &dir,
            "d.seprefab",
            &json!({"version": 1, "entities": [{"name": "w", "components": {}}]}),
        );
        let e = resolve_prefab(&dir, "c.seprefab", "")
            .unwrap_err()
            .to_string();
        assert!(e.contains("« zzz » introuvable") && e.contains("w"), "{e}");
        let e = resolve_prefab(&dir, "absent.seprefab", "")
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("prefabs existants") && e.contains("a.seprefab"),
            "{e}"
        );
    }

    #[test]
    fn attached_entities_keep_their_parent_name() {
        let dir = tmp("attach");
        write(
            &dir,
            "roue.seprefab",
            &json!({"version": 2, "entities": [
                {"name": "pneu", "components": {}},
                {"name": "jante", "components": {}, "parent": "pneu", "local": {"translation": [0, 0, 0.1]}}
            ]}),
        );
        write(
            &dir,
            "voiture.seprefab",
            &json!({"version": 2, "entities": [
                {"name": "corps", "components": {}},
                {"name": "roue", "prefab": "roue.seprefab", "parent": "corps",
                 "transform": {"translation": [1.0, 0.3, 2.0]}}
            ]}),
        );
        let flat = resolve_prefab(&dir, "voiture.seprefab", "v1").unwrap();
        let links: Vec<_> = flat
            .iter()
            .map(|e| (e.name.as_str(), e.parent.as_deref()))
            .collect();
        assert_eq!(
            links,
            [
                ("v1/corps", None),
                ("v1/roue/pneu", Some("v1/corps")),
                ("v1/roue/jante", Some("v1/roue/pneu"))
            ]
        );
        let fail = |entities: Value| {
            write(
                &dir,
                "x.seprefab",
                &json!({"version": 2, "entities": entities}),
            );
            resolve_prefab(&dir, "x.seprefab", "")
                .unwrap_err()
                .to_string()
        };
        let e = fail(json!([{"name": "a", "parent": "z"}, {"name": "b"}]));
        assert!(e.contains("« z » introuvable") && e.contains("a, b"), "{e}");
        let e = fail(json!([{"name": "a", "parent": "b"}, {"name": "b", "parent": "a"}]));
        assert!(e.contains("boucle"), "{e}");
        let e = fail(json!([{"name": "a", "components": {"Parent": {"id": 1}}}]));
        assert!(e.contains("champ « parent »"), "{e}");
    }

    #[test]
    fn placement_3d() {
        let p = Placement::from_json(
            &json!({"translation": [0.0, 1.0, 0.0], "rotation": [0.0, 90.0, 0.0]}),
        )
        .unwrap();
        let mut comps = SerializedComponents::new();
        comps.insert(
            "Transform3d".into(),
            json!({"translation": [0.0, 0.0, -1.0]}),
        );
        place(&mut comps, &p).unwrap();
        let t: Transform3d = serde_json::from_value(comps["Transform3d"].clone()).unwrap();
        assert!(
            (t.translation - Vec3::new(-1.0, 1.0, 0.0)).length() < 1e-4,
            "{t:?}"
        );
        assert!((t.rotation.y - 90.0).abs() < 1e-3);
    }
}

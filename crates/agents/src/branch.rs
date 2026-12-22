//! Branches de scène : chaque agent travaille sur sa copie de la scène, puis on compare et
//! on fusionne (fusion à trois voies, entité par entité et composant par composant).
//!
//! Disposition sur disque (`.simpleengine/branches/` par défaut) :
//! `<branche>.sescene` (état actuel) et `<branche>.base.sescene` (état au moment où la
//! branche a quitté sa branche parente, référence de la fusion).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use se_core::{SCENE_VERSION, SceneEntity, SceneFile};
use se_ecs::PARENT;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::AgentError;

/// Branche principale.
pub const MAIN_BRANCH: &str = "main";

/// Clé d'une entité : son `Name` s'il existe (unique dans la scène), sinon son rang.
#[must_use]
pub fn entity_key(index: usize, entity: &SceneEntity) -> String {
    match entity.components.get("Name").and_then(Value::as_str) {
        Some(name) => name.to_owned(),
        None => format!("#{index}"),
    }
}

fn keyed(scene: &SceneFile) -> BTreeMap<String, &SceneEntity> {
    scene
        .entities
        .iter()
        .enumerate()
        .map(|(i, e)| (entity_key(i, e), e))
        .collect()
}

/// Scène dont les liens parent / enfant citent la clé du parent au lieu de l'`id` du fichier.
/// Ces `id` sont renumérotés à chaque sauvegarde : comparés tels quels, deux branches qui
/// attachent chacune un objet sembleraient se contredire.
fn with_named_links(scene: &SceneFile) -> SceneFile {
    let keys: BTreeMap<u64, String> = scene
        .entities
        .iter()
        .enumerate()
        .filter_map(|(i, e)| Some((e.id?, entity_key(i, e))))
        .collect();
    let mut out = scene.clone();
    for entity in &mut out.entities {
        entity.id = None;
        if let Some(key) = se_core::parent_id(&entity.components).and_then(|id| keys.get(&id))
            && let Some(parent) = entity
                .components
                .get_mut(PARENT)
                .and_then(Value::as_object_mut)
        {
            parent.insert("id".to_owned(), Value::String(key.clone()));
        }
    }
    out
}

/// Inverse de [`with_named_links`]. Un enfant dont le parent a disparu est détaché sur place.
fn with_file_ids(mut entities: Vec<SceneEntity>) -> Vec<SceneEntity> {
    let parent_key = |e: &SceneEntity| {
        let id = e.components.get(PARENT)?.get("id")?;
        id.as_str().map(str::to_owned)
    };
    let wanted: std::collections::BTreeSet<String> =
        entities.iter().filter_map(parent_key).collect();
    let mut ids: BTreeMap<String, u64> = BTreeMap::new();
    for (i, entity) in entities.iter_mut().enumerate() {
        let key = entity_key(i, entity);
        if wanted.contains(&key) && !ids.contains_key(&key) {
            let id = ids.len() as u64 + 1;
            entity.id = Some(id);
            ids.insert(key, id);
        }
    }
    for entity in &mut entities {
        if entity.components.contains_key(PARENT) {
            let id = parent_key(entity).and_then(|k| ids.get(&k).copied());
            se_core::set_parent_id(&mut entity.components, id);
        }
    }
    entities
}

/// Différences entre deux scènes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneDiff {
    /// Entités ajoutées.
    pub added: Vec<String>,
    /// Entités retirées.
    pub removed: Vec<String>,
    /// Entités modifiées, avec les composants changés.
    pub changed: BTreeMap<String, Vec<String>>,
}

impl SceneDiff {
    /// `true` si les scènes sont identiques.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.removed.is_empty() && self.changed.is_empty()
    }

    /// Résumé lisible (« 2 ajoutée(s), 1 modifiée(s)… »).
    #[must_use]
    pub fn summary(&self) -> String {
        format!(
            "{} ajoutée(s), {} retirée(s), {} modifiée(s)",
            self.added.len(),
            self.removed.len(),
            self.changed.len()
        )
    }
}

/// Compare `from` à `to`.
#[must_use]
pub fn diff_scenes(from: &SceneFile, to: &SceneFile) -> SceneDiff {
    let (from, to) = (with_named_links(from), with_named_links(to));
    let a = keyed(&from);
    let b = keyed(&to);
    let mut diff = SceneDiff::default();
    for (key, eb) in &b {
        match a.get(key) {
            None => diff.added.push(key.clone()),
            Some(ea) if ea != eb => {
                let mut names: Vec<String> = ea
                    .components
                    .keys()
                    .chain(eb.components.keys())
                    .filter(|n| ea.components.get(*n) != eb.components.get(*n))
                    .cloned()
                    .collect();
                names.sort();
                names.dedup();
                diff.changed.insert(key.clone(), names);
            }
            Some(_) => {}
        }
    }
    diff.removed = a.keys().filter(|k| !b.contains_key(*k)).cloned().collect();
    diff
}

/// Fusion à trois voies : `base` (ancêtre commun), `ours` (cible), `theirs` (branche).
///
/// # Errors
/// Liste des conflits (même composant modifié différemment des deux côtés, ou entité
/// modifiée d'un côté et supprimée de l'autre).
pub fn merge_scenes(
    base: &SceneFile,
    ours: &SceneFile,
    theirs: &SceneFile,
) -> Result<SceneFile, Vec<String>> {
    let (base, ours, theirs) = (
        with_named_links(base),
        with_named_links(ours),
        with_named_links(theirs),
    );
    let kb = keyed(&base);
    let kt = keyed(&theirs);
    let mut conflicts = Vec::new();
    let mut out = Vec::new();
    for (i, eo) in ours.entities.iter().enumerate() {
        let key = entity_key(i, eo);
        match (kb.get(&key), kt.get(&key)) {
            // Créée de notre côté seulement, ou absente des deux autres.
            (None, None) => out.push(eo.clone()),
            (None, Some(et)) => {
                if *et == eo {
                    out.push(eo.clone());
                } else {
                    conflicts.push(format!("« {key} » ajoutée différemment des deux côtés"));
                }
            }
            (Some(eb), None) => {
                // Supprimée chez eux : on la retire si on n'y a pas touché.
                if *eb != eo {
                    conflicts.push(format!(
                        "« {key} » modifiée ici mais supprimée dans la branche"
                    ));
                    out.push(eo.clone());
                }
            }
            (Some(eb), Some(et)) => {
                let mut merged = eo.clone();
                let names: std::collections::BTreeSet<&String> = eb
                    .components
                    .keys()
                    .chain(eo.components.keys())
                    .chain(et.components.keys())
                    .collect();
                for name in names {
                    let b = eb.components.get(name);
                    let o = eo.components.get(name);
                    let t = et.components.get(name);
                    if t == b || t == o {
                        continue;
                    }
                    if o == b {
                        match t {
                            Some(v) => {
                                merged.components.insert(name.clone(), v.clone());
                            }
                            None => {
                                merged.components.remove(name);
                            }
                        }
                    } else {
                        conflicts.push(format!("« {key} ».{name} modifié des deux côtés"));
                    }
                }
                out.push(merged);
            }
        }
    }
    let ko: BTreeMap<String, ()> = ours
        .entities
        .iter()
        .enumerate()
        .map(|(i, e)| (entity_key(i, e), ()))
        .collect();
    for (i, et) in theirs.entities.iter().enumerate() {
        let key = entity_key(i, et);
        if ko.contains_key(&key) {
            continue;
        }
        match kb.get(&key) {
            None => out.push(et.clone()),
            Some(eb) if *eb != et => {
                conflicts.push(format!(
                    "« {key} » supprimée ici mais modifiée dans la branche"
                ));
            }
            Some(_) => {}
        }
    }
    if conflicts.is_empty() {
        Ok(SceneFile {
            version: SCENE_VERSION,
            entities: with_file_ids(out),
        })
    } else {
        Err(conflicts)
    }
}

/// Bilan d'une fusion réussie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeReport {
    /// Branche fusionnée.
    pub from: String,
    /// Branche cible.
    pub into: String,
    /// Changements apportés à la cible.
    pub diff: SceneDiff,
}

/// Ensemble des branches d'un projet.
#[derive(Debug, Clone)]
pub struct SceneBranches {
    root: PathBuf,
}

fn check_name(name: &str) -> Result<(), AgentError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(AgentError::InvalidName {
            name: name.to_owned(),
            reason: "lettres, chiffres, « - » et « _ » uniquement (64 au plus)".to_owned(),
        })
    }
}

fn read_scene(path: &Path) -> Result<SceneFile, AgentError> {
    let text = std::fs::read_to_string(path).map_err(|e| AgentError::io(path, &e))?;
    serde_json::from_str(&text).map_err(|e| AgentError::format(path, e))
}

fn write_scene(path: &Path, scene: &SceneFile) -> Result<(), AgentError> {
    let text = serde_json::to_string_pretty(scene).map_err(|e| AgentError::format(path, e))?;
    std::fs::write(path, text + "\n").map_err(|e| AgentError::io(path, &e))
}

impl SceneBranches {
    /// Ouvre (et crée si besoin) le dossier des branches. Si `main` n'existe pas, elle est
    /// créée avec `initial`.
    ///
    /// # Errors
    /// [`AgentError::Io`] si le dossier ne peut être créé.
    pub fn open(root: impl Into<PathBuf>, initial: &SceneFile) -> Result<Self, AgentError> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(|e| AgentError::io(&root, &e))?;
        let branches = Self { root };
        if !branches.scene_path(MAIN_BRANCH).exists() {
            write_scene(&branches.scene_path(MAIN_BRANCH), initial)?;
            write_scene(&branches.base_path(MAIN_BRANCH), initial)?;
        }
        Ok(branches)
    }

    fn scene_path(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}.sescene"))
    }

    fn base_path(&self, name: &str) -> PathBuf {
        self.root.join(format!("{name}.base.sescene"))
    }

    /// Dossier des branches.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Noms des branches, triés.
    #[must_use]
    pub fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                name.strip_suffix(".sescene")
                    .filter(|n| !n.ends_with(".base"))
                    .map(str::to_owned)
            })
            .collect();
        names.sort();
        names
    }

    fn require(&self, name: &str) -> Result<(), AgentError> {
        if self.scene_path(name).exists() {
            Ok(())
        } else {
            Err(AgentError::UnknownBranch {
                name: name.to_owned(),
                existing: self.list().join(", "),
            })
        }
    }

    /// Crée `name` à partir de l'état actuel de `parent` (remplace une branche du même nom).
    ///
    /// # Errors
    /// Nom invalide ou parent introuvable.
    pub fn create(&self, name: &str, parent: &str) -> Result<SceneFile, AgentError> {
        check_name(name)?;
        let scene = self.load(parent)?;
        write_scene(&self.scene_path(name), &scene)?;
        write_scene(&self.base_path(name), &scene)?;
        Ok(scene)
    }

    /// Scène actuelle de `name`.
    ///
    /// # Errors
    /// Branche introuvable ou illisible.
    pub fn load(&self, name: &str) -> Result<SceneFile, AgentError> {
        self.require(name)?;
        read_scene(&self.scene_path(name))
    }

    /// Enregistre l'état de `name`.
    ///
    /// # Errors
    /// Branche introuvable ou écriture impossible.
    pub fn save(&self, name: &str, scene: &SceneFile) -> Result<(), AgentError> {
        self.require(name)?;
        write_scene(&self.scene_path(name), scene)
    }

    /// Changements de `name` depuis sa création.
    ///
    /// # Errors
    /// Branche introuvable ou illisible.
    pub fn changes(&self, name: &str) -> Result<SceneDiff, AgentError> {
        let current = self.load(name)?;
        let base = read_scene(&self.base_path(name))?;
        Ok(diff_scenes(&base, &current))
    }

    /// Fusionne `from` dans `into`. Rien n'est écrit en cas de conflit.
    ///
    /// # Errors
    /// [`AgentError::MergeConflict`] avec la liste des conflits.
    pub fn merge(&self, from: &str, into: &str) -> Result<MergeReport, AgentError> {
        let theirs = self.load(from)?;
        let ours = self.load(into)?;
        let base = read_scene(&self.base_path(from))?;
        let merged =
            merge_scenes(&base, &ours, &theirs).map_err(|c| AgentError::MergeConflict {
                ours: into.to_owned(),
                theirs: from.to_owned(),
                count: c.len(),
                details: c.join(" ; "),
            })?;
        let diff = diff_scenes(&ours, &merged);
        write_scene(&self.scene_path(into), &merged)?;
        // La branche repart de l'état fusionné.
        write_scene(&self.base_path(from), &theirs)?;
        Ok(MergeReport {
            from: from.to_owned(),
            into: into.to_owned(),
            diff,
        })
    }

    /// Supprime la branche `name` (jamais `main`).
    ///
    /// # Errors
    /// Branche introuvable, `main`, ou suppression impossible.
    pub fn delete(&self, name: &str) -> Result<(), AgentError> {
        if name == MAIN_BRANCH {
            return Err(AgentError::InvalidName {
                name: name.to_owned(),
                reason: "la branche principale ne se supprime pas".to_owned(),
            });
        }
        self.require(name)?;
        for p in [self.scene_path(name), self.base_path(name)] {
            std::fs::remove_file(&p).map_err(|e| AgentError::io(&p, &e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn ent(v: Value) -> SceneEntity {
        serde_json::from_value(json!({ "components": v })).unwrap()
    }

    fn scene(entities: Vec<SceneEntity>) -> SceneFile {
        SceneFile {
            version: SCENE_VERSION,
            entities,
        }
    }

    #[test]
    fn both_sides_can_attach_objects() {
        let full = |v: Value| serde_json::from_value::<SceneEntity>(v).unwrap();
        let named = |n: &str| ent(json!({ "Name": n }));
        let parent = |n: &str| full(json!({ "id": 1, "components": { "Name": n } }));
        let child = |n: &str| full(json!({ "components": { "Name": n, "Parent": { "id": 1 } } }));
        let base = scene(vec![named("voiture"), named("maison")]);
        let ours = scene(vec![parent("voiture"), named("maison"), child("roue")]);
        let theirs = scene(vec![named("voiture"), parent("maison"), child("porte")]);
        let merged = merge_scenes(&base, &ours, &theirs).unwrap();
        let links: Vec<_> = merged
            .entities
            .iter()
            .map(|e| (e.id, se_core::parent_id(&e.components)))
            .collect();
        assert_eq!(
            links,
            [
                (Some(1), None),
                (Some(2), None),
                (None, Some(1)),
                (None, Some(2))
            ]
        );
    }

    #[test]
    fn three_way_merge_keeps_both_sides_and_reports_conflicts() {
        let base = scene(vec![
            ent(json!({"Name": "a", "Transform": {"translation": [0, 0]}})),
            ent(json!({"Name": "b", "Transform": {"translation": [1, 0]}})),
        ]);
        let mut ours = base.clone();
        ours.entities[0]
            .components
            .insert("Transform".into(), json!({"translation": [5, 0]}));
        ours.entities.push(ent(json!({"Name": "c"})));
        let mut theirs = base.clone();
        theirs.entities[1]
            .components
            .insert("Transform".into(), json!({"translation": [9, 9]}));
        theirs.entities.push(ent(json!({"Name": "d"})));
        let merged = merge_scenes(&base, &ours, &theirs).unwrap();
        let names: Vec<_> = merged
            .entities
            .iter()
            .enumerate()
            .map(|(i, e)| entity_key(i, e))
            .collect();
        assert_eq!(names, ["a", "b", "c", "d"]);
        assert_eq!(
            merged.entities[1].components["Transform"],
            json!({"translation": [9, 9]})
        );
        assert_eq!(
            merged.entities[0].components["Transform"],
            json!({"translation": [5, 0]})
        );

        let mut clash = base.clone();
        clash.entities[0]
            .components
            .insert("Transform".into(), json!({"translation": [7, 7]}));
        let err = merge_scenes(&base, &ours, &clash).unwrap_err();
        assert_eq!(err, ["« a ».Transform modifié des deux côtés"]);
        let d = diff_scenes(&base, &ours);
        assert_eq!(d.summary(), "1 ajoutée(s), 0 retirée(s), 1 modifiée(s)");
    }
}

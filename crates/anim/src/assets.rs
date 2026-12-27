//! Cache partagé des squelettes, clips et graphes (ressource ECS [`AnimAssets`]).
//!
//! Lecture seule depuis le monde (`&AnimAssets`) : le rendu et les systèmes l'utilisent en
//! même temps ; le chargement paresseux passe par des verrous internes.
//!
//! Clip `chemin.glb#nom` : clip d'un autre modèle (ex. export Mixamo), reciblé
//! automatiquement sur le squelette de l'entité (noms d'os Mixamo reconnus).
//!
//! Clip `anim/x.seclip` (phase 80, Pantin) : clip créé dans l'éditeur, pré-calculé pour le
//! squelette de l'entité (reciblé si le clip a été écrit pour un autre modèle) et relu à
//! chaud quand le fichier change.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::SystemTime;

use se_ecs::resource::Resource;

use crate::AnimError;
use crate::clip_store;
use crate::gait::{Sole, sole_of_glb};
use crate::graph::AnimGraphAsset;
use crate::pantin::{AuthoredClip, bake};
use crate::retarget::{BoneMap, retarget_clip};
use crate::skeleton::{AnimationClip, Skeleton, load_skeleton_glb};

type GraphEntry = (Option<SystemTime>, Result<Arc<AnimGraphAsset>, AnimError>);
type SkeletonCache = HashMap<String, Result<Arc<Skeleton>, AnimError>>;
type ClipCache = HashMap<(String, String), Result<Arc<AnimationClip>, AnimError>>;

/// Cache des données d'animation (chemins relatifs au dossier d'assets).
#[derive(Resource, Default)]
pub struct AnimAssets {
    root: PathBuf,
    skeletons: Arc<RwLock<SkeletonCache>>,
    /// Modèles déjà demandés à [`Self::read_ahead`].
    ahead: RwLock<HashSet<String>>,
    clips: RwLock<ClipCache>,
    soles: RwLock<HashMap<String, Option<Sole>>>,
    graphs: RwLock<HashMap<String, GraphEntry>>,
    authored: RwLock<HashMap<String, Option<SystemTime>>>,
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Un animal intégré ou inventé n'a pas de fichier : ses os viennent de ses mesures.
fn read_skeleton(root: &Path, model: &str) -> Result<Arc<Skeleton>, AnimError> {
    match crate::beast::BeastShape::of(model) {
        Some(shape) => Ok(crate::beast::BeastBones::new(shape).skeleton()),
        None => load_skeleton_glb(&se_core::asset_path(root, model)),
    }
    .map(Arc::new)
}

impl AnimAssets {
    /// Cache vide ; fichiers cherchés dans `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            ..Self::default()
        }
    }

    /// Dossier d'assets.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Ajoute un squelette sans fichier (tests, modèles générés).
    pub fn insert_skeleton(&self, path: &str, skeleton: Skeleton) {
        if let Ok(mut map) = self.skeletons.write() {
            map.insert(path.to_owned(), Ok(Arc::new(skeleton)));
        }
        if let Ok(mut clips) = self.clips.write() {
            clips.retain(|(model, _), _| model != path);
        }
    }

    /// Ajoute un graphe sans fichier (tests).
    pub fn insert_graph(&self, path: &str, graph: AnimGraphAsset) {
        if let Ok(mut map) = self.graphs.write() {
            map.insert(path.to_owned(), (None, Ok(Arc::new(graph))));
        }
    }

    /// Squelette du modèle `model` (`.glb`), lu une fois.
    ///
    /// # Errors
    /// Fichier absent ou invalide (l'erreur est gardée : pas de relecture à chaque tick).
    pub fn skeleton(&self, model: &str) -> Result<Arc<Skeleton>, AnimError> {
        if let Some(found) = self
            .skeletons
            .read()
            .ok()
            .and_then(|m| m.get(model).cloned())
        {
            return found;
        }
        let loaded = read_skeleton(&self.root, model);
        if let Ok(mut map) = self.skeletons.write() {
            map.insert(model.to_owned(), loaded.clone());
        }
        loaded
    }

    /// Lit le squelette de `model` dans un fil à part, pour que [`Self::skeleton`] le trouve prêt.
    /// Sans effet s'il est déjà lu ou demandé, et dans un navigateur, qui n'a pas de fils.
    pub fn read_ahead(&self, model: &str) {
        let known = |m: &SkeletonCache| m.contains_key(model);
        let asked = self.ahead.read().is_ok_and(|a| a.contains(model));
        if cfg!(target_arch = "wasm32") || asked || self.skeletons.read().is_ok_and(|m| known(&m)) {
            return;
        }
        if let Ok(mut ahead) = self.ahead.write() {
            ahead.insert(model.to_owned());
        }
        let (skeletons, root) = (self.skeletons.clone(), self.root.clone());
        let model = model.to_owned();
        std::thread::spawn(move || {
            let loaded = read_skeleton(&root, &model);
            if let Ok(mut map) = skeletons.write() {
                map.entry(model).or_insert(loaded);
            }
        });
    }

    /// Semelle mesurée sur le modèle `model` (phase 190), lue une fois ; `None` sans pieds
    /// habillés d'une peau.
    #[must_use]
    pub fn sole(&self, model: &str) -> Option<Sole> {
        if let Some(found) = self.soles.read().ok().and_then(|m| m.get(model).copied()) {
            return found;
        }
        let skeleton = self.skeleton(model).ok()?;
        let sole = std::fs::read(se_core::asset_path(&self.root, model))
            .ok()
            .and_then(|bytes| sole_of_glb(&bytes, &skeleton).ok().flatten());
        if let Ok(mut map) = self.soles.write() {
            map.insert(model.to_owned(), sole);
        }
        sole
    }

    /// Clip `name` pour le modèle `model` : un clip du modèle, ou `autre.glb#clip`
    /// (reciblé automatiquement).
    ///
    /// # Errors
    /// Clip ou modèle inconnu (avec les clips existants).
    pub fn clip(&self, model: &str, name: &str) -> Result<Arc<AnimationClip>, AnimError> {
        let key = (model.to_owned(), name.to_owned());
        if let Some(found) = self.clips.read().ok().and_then(|m| m.get(&key).cloned()) {
            return found;
        }
        let resolved = self.resolve_clip(model, name);
        if let Ok(mut map) = self.clips.write() {
            // Au-delà du budget, les clips fabriqués ici (reciblés, `.seclip`) et plus joués
            // sont oubliés : ils seront refaits si on les redemande.
            if clip_store::over_budget() {
                map.retain(|_, clip| !clip.as_ref().is_ok_and(|c| c.keys.is_idle()));
            }
            map.insert(key, resolved.clone());
        }
        resolved
    }

    fn resolve_clip(&self, model: &str, name: &str) -> Result<Arc<AnimationClip>, AnimError> {
        let target = self.skeleton(model)?;
        if crate::eval::is_authored_clip(name) {
            return self.authored_clip(model, &target, name);
        }
        if let Some((source_path, clip_name)) = name.split_once('#') {
            let source = self.skeleton(source_path)?;
            let index = source
                .clip_index(clip_name)
                .ok_or_else(|| AnimError::UnknownClip {
                    clip: clip_name.to_owned(),
                    model: source_path.to_owned(),
                    known: source.clip_names().join(", "),
                })?;
            let map = BoneMap::auto(&source, &target);
            let clip = source
                .clips
                .get(index)
                .ok_or_else(|| AnimError::UnknownClip {
                    clip: clip_name.to_owned(),
                    model: source_path.to_owned(),
                    known: source.clip_names().join(", "),
                })?;
            let mut out = retarget_clip(&source, clip, &target, &map, 30.0);
            out.name = name.to_owned();
            out.compress(&target);
            return Ok(Arc::new(out));
        }
        target
            .clip_index(name)
            .and_then(|i| target.clips.get(i))
            .map(|c| Arc::new(c.clone()))
            .ok_or_else(|| AnimError::UnknownClip {
                clip: name.to_owned(),
                model: model.to_owned(),
                known: target.clip_names().join(", "),
            })
    }

    fn authored_clip(
        &self,
        model: &str,
        target: &Skeleton,
        path: &str,
    ) -> Result<Arc<AnimationClip>, AnimError> {
        let full = se_core::asset_path(&self.root, path);
        if let Ok(mut stamps) = self.authored.write() {
            stamps.insert(path.to_owned(), modified(&full));
        }
        let fail = |reason: String| AnimError::Graph {
            path: path.to_owned(),
            reason,
        };
        let text =
            std::fs::read_to_string(&full).map_err(|e| fail(format!("fichier illisible ({e})")))?;
        let clip = AuthoredClip::from_json(&text, path).map_err(fail)?;
        let mut baked = if clip.model == model || clip.model.is_empty() {
            bake(&clip, target).map_err(fail)?
        } else {
            let source = self.skeleton(&clip.model)?;
            let (moved, _) = clip.retargeted(&source, target, model).map_err(fail)?;
            bake(&moved, target).map_err(fail)?
        };
        path.clone_into(&mut baked.name);
        baked.compress(target);
        Ok(Arc::new(baked))
    }

    /// Graphe `.seanimgraph` (relu si le fichier a changé depuis [`AnimAssets::refresh`]).
    ///
    /// # Errors
    /// Fichier absent ou graphe invalide.
    pub fn graph(&self, path: &str) -> Result<Arc<AnimGraphAsset>, AnimError> {
        if let Some((_, found)) = self.graphs.read().ok().and_then(|m| m.get(path).cloned()) {
            return found;
        }
        let full = se_core::asset_path(&self.root, path);
        let stamp = modified(&full);
        let loaded = std::fs::read_to_string(&full)
            .map_err(|e| format!("fichier illisible ({e})"))
            .and_then(|text| AnimGraphAsset::from_json(&text))
            .map(Arc::new)
            .map_err(|reason| AnimError::Graph {
                path: path.to_owned(),
                reason,
            });
        if let Ok(mut map) = self.graphs.write() {
            map.insert(path.to_owned(), (stamp, loaded.clone()));
        }
        loaded
    }

    /// Oublie les graphes modifiés sur le disque (rechargement à chaud, appelé à chaque tick).
    pub fn refresh(&self) {
        self.refresh_authored();
        let Ok(mut map) = self.graphs.write() else {
            return;
        };
        let root = &self.root;
        map.retain(|path, (stamp, loaded)| match stamp {
            // Graphe inséré en mémoire : gardé ; fichier absent : réessayé au prochain accès.
            None => loaded.is_ok(),
            Some(_) => modified(&se_core::asset_path(root, path)) == *stamp,
        });
    }

    fn refresh_authored(&self) {
        let changed: Vec<String> = match self.authored.read() {
            Ok(stamps) => stamps
                .iter()
                .filter(|(path, stamp)| modified(&se_core::asset_path(&self.root, path)) != **stamp)
                .map(|(path, _)| path.clone())
                .collect(),
            Err(_) => return,
        };
        if changed.is_empty() {
            return;
        }
        if let Ok(mut clips) = self.clips.write() {
            clips.retain(|(_, name), _| !changed.contains(name));
        }
        if let Ok(mut stamps) = self.authored.write() {
            for path in &changed {
                stamps.remove(path);
            }
        }
    }

    /// Oublie tout (ex. modèle réexporté).
    pub fn clear(&self) {
        if let Ok(mut m) = self.skeletons.write() {
            m.clear();
        }
        if let Ok(mut m) = self.clips.write() {
            m.clear();
        }
        if let Ok(mut m) = self.graphs.write() {
            m.clear();
        }
        if let Ok(mut m) = self.authored.write() {
            m.clear();
        }
    }
}

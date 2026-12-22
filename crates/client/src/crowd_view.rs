//! Foules côté client (phase 33) : les entités `Model3d` riggées avec un `Animator` passent
//! par le chemin foule du moteur de rendu (animation sur GPU, LOD, imposteurs, équipements
//! fusionnés, priorité aux amis). Réglages : `assets/crowd.toml`, relu à chaud.
//!
//! Convention des niveaux de détail : un modèle `x_lod0.glb` utilise `x_lod1.glb` et
//! `x_lod2.glb` s'ils existent (générés par `tools/blender/foule.py`) ; sinon les niveaux
//! manquants sont simplifiés au chargement.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime};

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::{
    Animator, CROWD_SETTINGS_FILE, CrowdLook, CrowdOutfit, CrowdPriority, CrowdSettings,
    CrowdStats, Model3d,
};
use se_render::{CrowdAgent, CrowdConfig, CrowdModelId, GpuContext, ModelData, Renderer3d};

/// Ce que le cache sait d'un modèle (avec ses pièces).
#[derive(Debug, Clone)]
enum CrowdEntry {
    /// Chargé dans le chemin foule.
    Crowd(CrowdModelId),
    /// Pas de squelette ou erreur : chemin classique (message gardé pour `crowd_stats`).
    Classic(String),
}

/// Réglages, cache des modèles de foule et dernières statistiques.
pub struct CrowdView {
    asset_root: PathBuf,
    settings: CrowdSettings,
    settings_error: Option<String>,
    settings_stamp: Option<SystemTime>,
    last_check: Option<Instant>,
    entries: HashMap<String, CrowdEntry>,
}

/// Convertit les réglages du fichier en réglages du moteur de rendu.
#[must_use]
pub fn to_config(settings: &CrowdSettings) -> CrowdConfig {
    CrowdConfig {
        lod_distances: settings.lod_distances,
        impostor_distance: settings.impostor_distance,
        impostors: settings.impostors,
        hysteresis: settings.hysteresis,
        fade_band: settings.fade_band,
        detailed_budget: settings.detailed_budget,
        anim_rates: settings.anim_rates,
        max_distance: settings.max_distance,
        shadows: settings.shadows,
        debug_colors: settings.debug_colors,
    }
}

/// Chemins des niveaux de détail d'un modèle (`x_lod0.glb` → `x_lod1.glb`, `x_lod2.glb`
/// s'ils existent sous `root`).
#[must_use]
pub fn lod_paths(root: &Path, model: &str) -> Vec<String> {
    let mut paths = vec![model.to_owned()];
    if let Some(stem) = model.strip_suffix("_lod0.glb") {
        for level in 1..3 {
            let path = format!("{stem}_lod{level}.glb");
            if se_core::asset_path(root, &path).is_file() {
                paths.push(path);
            } else {
                break;
            }
        }
    }
    paths
}

impl CrowdView {
    /// Lit `crowd.toml` dans `asset_root` (réglages par défaut s'il n'existe pas).
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        let mut view = Self {
            asset_root: asset_root.into(),
            settings: CrowdSettings::default(),
            settings_error: None,
            settings_stamp: None,
            last_check: None,
            entries: HashMap::new(),
        };
        view.reload_settings();
        view
    }

    /// Réglages en vigueur.
    #[must_use]
    pub fn settings(&self) -> &CrowdSettings {
        &self.settings
    }

    /// Dernière erreur de lecture de `crowd.toml` (les réglages précédents restent actifs).
    #[must_use]
    pub fn settings_error(&self) -> Option<&str> {
        self.settings_error.as_deref()
    }

    fn reload_settings(&mut self) {
        let path = self.asset_root.join(CROWD_SETTINGS_FILE);
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if stamp == self.settings_stamp {
            return;
        }
        self.settings_stamp = stamp;
        if stamp.is_none() {
            self.settings = CrowdSettings::default();
            self.settings_error = None;
            return;
        }
        match std::fs::read_to_string(&path)
            .map_err(|e| format!("{} illisible : {e}", path.display()))
            .and_then(|text| CrowdSettings::from_toml(&text))
        {
            Ok(settings) => {
                self.settings = settings;
                self.settings_error = None;
            }
            Err(err) => self.settings_error = Some(err),
        }
    }

    /// Relit `crowd.toml` s'il a changé (au plus une fois par seconde).
    pub fn poll_settings(&mut self) {
        if self
            .last_check
            .is_some_and(|t| t.elapsed().as_secs_f32() < 1.0)
        {
            return;
        }
        self.last_check = Some(Instant::now());
        self.reload_settings();
    }

    /// Remplace les réglages (outil MCP, tests).
    pub fn set_settings(&mut self, settings: CrowdSettings) {
        self.settings = settings;
    }

    fn entry_key(model: &str, parts: &[String]) -> String {
        if parts.is_empty() {
            model.to_owned()
        } else {
            format!("{model} + {}", parts.join(" + "))
        }
    }

    fn load_entry(
        &mut self,
        gpu: &GpuContext,
        three: &mut Renderer3d,
        model: &str,
        parts: &[String],
    ) -> CrowdEntry {
        // Le nom seul suffit sans équipement : rien à fabriquer pour chaque passant.
        if parts.is_empty()
            && let Some(entry) = self.entries.get(model)
        {
            return entry.clone();
        }
        let key = Self::entry_key(model, parts);
        if let Some(entry) = self.entries.get(&key) {
            return entry.clone();
        }
        let root = self.asset_root.clone();
        let load = |path: &str| ModelData::from_glb_file(se_core::asset_path(&root, path));
        let result = (|| -> Result<CrowdEntry, String> {
            let full = load(model).map_err(|e| e.to_string())?;
            if !full.is_skinned() {
                return Ok(CrowdEntry::Classic(format!(
                    "« {model} » n'a pas de squelette : chemin classique"
                )));
            }
            let pieces = parts
                .iter()
                .map(|p| load(p))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            let mut lods = vec![full.merge_parts(&pieces).map_err(|e| e.to_string())?];
            for path in lod_paths(&root, model).iter().skip(1) {
                let lod = load(path).map_err(|e| e.to_string())?;
                lods.push(lod.merge_parts(&pieces).map_err(|e| e.to_string())?);
            }
            three
                .load_crowd_model(gpu, &key, &lods)
                .map(CrowdEntry::Crowd)
                .map_err(|e| e.to_string())
        })();
        let entry = result.unwrap_or_else(CrowdEntry::Classic);
        self.entries.insert(key, entry.clone());
        entry
    }

    /// Retire de `scene` les personnages animés et les renvoie en agents de foule.
    /// Les autres instances (décor, modèles sans squelette, palettes d'os explicites) restent
    /// sur le chemin classique. Rien n'est retiré si le chemin foule est désactivé.
    pub fn extract(
        &mut self,
        scene: &mut crate::view3d::Scene3d,
        world: &World,
        gpu: &GpuContext,
        three: &mut Renderer3d,
    ) -> Vec<CrowdAgent> {
        self.poll_settings();
        if !self.settings.enabled {
            if let Some(crowd) = three.crowd_mut() {
                crowd.set_config(to_config(&self.settings));
            }
            return Vec::new();
        }
        if scene.animations.is_empty() {
            // Rien ne peut rejoindre la foule : inutile de recopier toute la scène (phase 146).
            scene.crowd_bounds = None;
            if let Some(crowd) = three.crowd_mut() {
                crowd.set_config(to_config(&self.settings));
            }
            return Vec::new();
        }
        // Les modèles animés suivent la liste du décor : lui n'est ni relu ni recopié.
        let mut animations = std::mem::take(&mut scene.animations);
        animations.sort_by_key(|a| a.0);
        let first = animations.first().map_or(0, |a| a.0);
        let mut animations = animations.into_iter().peekable();
        let mut agents = Vec::with_capacity(animations.len());
        let mut kept_animations = Vec::new();
        // Nouvel indice de chaque instance gardée (les pièces de personnage, phase 32).
        let mut remap: Vec<Option<usize>> = Vec::new();
        let mut next = first;
        let count = scene.instances.len().min(scene.entities.len());
        for index in first..count {
            let (instance, entity) = (&scene.instances[index], &scene.entities[index]);
            let animation = animations.next_if(|a| a.0 == index);
            let crowd_agent = animation.as_ref().and_then(|(_, clip, time, looping)| {
                if instance.joints.is_some() {
                    return None;
                }
                let entity_ref = world.get_entity(*entity).ok()?;
                entity_ref.get::<Animator>()?;
                let model = entity_ref.get::<Model3d>()?;
                let parts = entity_ref
                    .get::<CrowdOutfit>()
                    .map_or(&[][..], |o| &o.parts);
                let CrowdEntry::Crowd(id) = self.load_entry(gpu, three, &model.model, parts) else {
                    return None;
                };
                let crowd = three.crowd()?;
                let key = entity_ref
                    .get::<EntityId>()
                    .map_or_else(|| entity.to_bits(), |id| id.0);
                // Phase 81 (Cohue) : apparence propre (couleurs par pièce, taille, carrure).
                let look = entity_ref.get::<CrowdLook>();
                let transform = look.map_or(instance.transform, |l| {
                    instance.transform
                        * glam::Mat4::from_scale(glam::Vec3::new(l.build, l.height, l.build))
                });
                let colors = look.map_or([0; 4], |l| {
                    l.slots().map(|c| c.map_or(0, se_render::pack_look_color))
                });
                Some(CrowdAgent {
                    model: id,
                    key,
                    transform,
                    colors,
                    tint: instance.tint,
                    clip: crowd.clip_index(id, clip).ok(),
                    time: *time,
                    looping: *looping,
                    priority: entity_ref.contains::<CrowdPriority>(),
                })
            });
            if let Some(agent) = crowd_agent {
                agents.push(agent);
                remap.push(None);
                continue;
            }
            if let Some((_, clip, time, looping)) = animation {
                kept_animations.push((next, clip, time, looping));
            }
            remap.push(Some(next));
            scene.instances.swap(next, index);
            scene.entities.swap(next, index);
            next += 1;
        }
        scene.instances.truncate(next);
        scene.entities.truncate(next);
        scene.crowd_bounds = agents.iter().fold(None, |acc, a| {
            let p = a.transform.w_axis.truncate();
            let (lo, hi) = (
                p - glam::Vec3::new(0.5, 0.0, 0.5),
                p + glam::Vec3::new(0.5, 1.9, 0.5),
            );
            Some(acc.map_or((lo, hi), |(a, b): (glam::Vec3, glam::Vec3)| {
                (a.min(lo), b.max(hi))
            }))
        });
        for character in &mut scene.characters {
            let place = character.first.checked_sub(first);
            if let Some(place) = place.and_then(|i| remap.get(i).copied().flatten()) {
                character.first = place;
            }
        }
        scene.animations = kept_animations;
        if let Some(crowd) = three.crowd_mut() {
            crowd.set_config(to_config(&self.settings));
        }
        agents
    }

    /// Statistiques à ranger dans le monde (outil MCP `crowd_stats`).
    #[must_use]
    pub fn stats(&self, three: &Renderer3d, gpu_ms: Option<f32>) -> CrowdStats {
        let mut stats = CrowdStats {
            gpu_ms,
            ..CrowdStats::default()
        };
        if let Some(crowd) = three.crowd() {
            let s = crowd.stats();
            stats.total = s.total;
            stats.culled = s.culled;
            stats.per_level = s.per_level;
            stats.friends = s.friends;
            stats.over_budget = s.over_budget;
            stats.draw_calls = s.draw_calls;
            stats.triangles = s.triangles;
            stats.cpu_pose_samples = s.cpu_pose_samples;
            stats.cpu_ms = s.cpu_ms;
        }
        for (key, entry) in &self.entries {
            if let CrowdEntry::Crowd(id) = entry {
                stats.models.insert(key.clone(), id.0);
            }
        }
        stats
    }

    /// Modèles restés sur le chemin classique et pourquoi.
    #[must_use]
    pub fn classic_reasons(&self) -> Vec<String> {
        self.entries
            .values()
            .filter_map(|e| match e {
                CrowdEntry::Classic(reason) => Some(reason.clone()),
                CrowdEntry::Crowd(_) => None,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lod_files_follow_the_naming_convention() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        assert_eq!(
            lod_paths(&root, "models/personnage_lod0.glb"),
            [
                "models/personnage_lod0.glb",
                "models/personnage_lod1.glb",
                "models/personnage_lod2.glb"
            ]
        );
        assert_eq!(
            lod_paths(&root, "models/personnage.glb"),
            ["models/personnage.glb"]
        );
    }

    #[test]
    fn settings_file_drives_the_render_config() {
        let dir = std::env::temp_dir().join(format!("se_crowd_view_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(CROWD_SETTINGS_FILE);
        let _ = std::fs::remove_file(&path);
        let mut view = CrowdView::new(&dir);
        assert_eq!(view.settings(), &CrowdSettings::default());
        let settings = CrowdSettings {
            detailed_budget: 7,
            impostors: false,
            ..CrowdSettings::default()
        };
        std::fs::write(&path, settings.to_toml()).unwrap();
        view.reload_settings();
        assert_eq!(to_config(view.settings()).detailed_budget, 7);
        std::fs::write(&path, "version = 1\nbudget = 3").unwrap();
        // Horodatage différent garanti : on force la relecture.
        view.settings_stamp = None;
        view.reload_settings();
        assert!(view.settings_error().unwrap().contains("detailed_budget"));
        assert_eq!(
            view.settings().detailed_budget,
            7,
            "réglages précédents gardés"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

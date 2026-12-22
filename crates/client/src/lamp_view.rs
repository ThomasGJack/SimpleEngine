//! Phase 121 — Lampes de la scène (conversion : `se_look::lamp`), profils IES chargés par chemin et relus à chaud.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

pub use se_look::{lamp, push_surface};
use se_render::{CANDELA_PER_UNIT, LightProfile, LightProfileId, PointLight};

use crate::effects3d::ShaderHost;

/// Lampe dont le profil reste à charger.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileRequest {
    /// Indice dans `Scene3d::point_lights`.
    pub light: usize,
    /// Fichier IES, relatif aux assets.
    pub path: String,
    /// Flux demandé ; `None` : celui du fichier.
    pub lumens: Option<f32>,
}

struct CachedProfile {
    modified: Option<SystemTime>,
    id: Option<LightProfileId>,
    error: Option<String>,
}

/// Profils IES par chemin (relatif aux assets), relus quand le fichier change.
pub struct ProfileCache {
    root: PathBuf,
    entries: HashMap<String, CachedProfile>,
}

impl ProfileCache {
    /// Cache vide ; les fichiers sont cherchés dans `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            entries: HashMap::new(),
        }
    }

    /// Lit `rel` si besoin ; renvoie son numéro dans le moteur 3D.
    fn load(&mut self, host: &mut dyn ShaderHost, rel: &str) -> Result<LightProfileId, String> {
        let path = se_core::asset_path(&self.root, rel);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let old = self.entries.get(rel);
        let previous = old.and_then(|e| e.id);
        if let Some(entry) = old.filter(|e| e.modified == modified) {
            return match (&entry.error, entry.id) {
                (Some(e), _) => Err(e.clone()),
                (None, Some(id)) => Ok(id),
                (None, None) => Err(format!("profil « {rel} » non chargé")),
            };
        }
        let result = std::fs::read(&path)
            .map_err(|e| {
                format!(
                    "profil de lampe « {rel} » illisible ({}) : {e}",
                    path.display()
                )
            })
            .and_then(|bytes| {
                LightProfile::parse(&String::from_utf8_lossy(&bytes))
                    .map_err(|e| format!("profil de lampe « {rel} » : {e}"))
            })
            .and_then(|profile| {
                let (gpu, three) = host.gpu_and_3d().map_err(|e| e.to_string())?;
                if let Some(id) = previous {
                    three.set_light_profile(gpu, id, profile);
                    return Ok(id);
                }
                three.add_light_profile(gpu, profile).ok_or_else(|| {
                    format!(
                        "profil de lampe « {rel} » ignoré : {} profils au plus",
                        se_render::MAX_PROFILES
                    )
                })
            });
        self.entries.insert(
            rel.to_owned(),
            CachedProfile {
                modified,
                id: result.as_ref().ok().copied().or(previous),
                error: result.as_ref().err().cloned(),
            },
        );
        result
    }

    /// Donne leur profil aux lampes qui en demandent un. Une lampe dont le fichier manque ou est
    /// invalide éclaire comme une ampoule ordinaire ; la raison est ajoutée à `errors`.
    pub fn resolve(
        &mut self,
        host: &mut dyn ShaderHost,
        lights: &mut [PointLight],
        requests: Vec<ProfileRequest>,
        errors: &mut Vec<String>,
    ) {
        for request in requests {
            let Some(light) = lights.get_mut(request.light) else {
                continue;
            };
            let id = match self.load(host, &request.path) {
                Ok(id) => id,
                Err(e) => {
                    errors.push(e);
                    continue;
                }
            };
            light.shape.profile = Some(id);
            let Ok((_, three)) = host.gpu_and_3d() else {
                continue;
            };
            if let Some(profile) = three.light_profile(id) {
                light.intensity = match request.lumens {
                    Some(l) => light.shape.intensity_from_lumens(l.max(0.0), Some(profile)),
                    None => profile.candela / CANDELA_PER_UNIT,
                };
            }
        }
    }
}

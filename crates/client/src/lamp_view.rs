//! Phase 121 — Lampes de la scène : composant `PointLight` → lampe du moteur de rendu, surface
//! lumineuse des panneaux et des tubes, profils IES chargés par chemin et relus à chaud.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use anyhow::Result;
use glam::{Mat4, Quat, Vec3};
use se_ecs::{LampKind, Transform3d};
use se_render::{
    CANDELA_PER_UNIT, LampShape, LightProfile, LightProfileId, MaterialOverride, ModelId,
    ModelInstance, PointLight,
};

use crate::effects3d::ShaderHost;

/// Épaisseur du boîtier derrière un panneau (m).
const HOUSING_DEPTH: f32 = 0.03;
/// Écart entre le boîtier et la surface lumineuse (m) : elles ne se confondent pas de loin.
const HOUSING_GAP: f32 = 0.004;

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

/// Lampe du moteur de rendu pour le composant `light` placé en `transform`.
#[must_use]
pub fn lamp(light: &se_ecs::PointLight, transform: &Transform3d) -> PointLight {
    let [a, b] = light.size_or_default();
    let shape = match light.kind {
        LampKind::Point => LampShape {
            axis: Vec3::NEG_Z,
            ..LampShape::default()
        },
        // Un luminaire mesuré décrit déjà son cône.
        LampKind::Spot if !light.ies.is_empty() => LampShape {
            axis: Vec3::NEG_Z,
            ..LampShape::default()
        },
        LampKind::Spot => LampShape::spot(
            light.angle * (1.0 - light.blend.clamp(0.0, 1.0)),
            light.angle,
        ),
        LampKind::Panel => LampShape::panel(a, b),
        LampKind::Tube => LampShape::tube(a, b * 0.5),
    }
    .oriented(transform.quat());
    PointLight {
        position: transform.translation,
        color: Vec3::from(light.color),
        intensity: light.lumens.map_or(light.intensity, |l| {
            shape.intensity_from_lumens(l.max(0.0), None)
        }),
        range: light.range,
        shadows: light.shadows,
        shape,
        modelled: light.visible && shape.is_area() && light.range > 0.0,
    }
}

/// Ajoute aux instances la surface lumineuse d'un panneau (et son boîtier) ou d'un tube.
///
/// # Errors
/// Modèle intégré impossible à charger.
pub fn push_surface(
    instances: &mut Vec<ModelInstance>,
    lamp: &PointLight,
    transform: &Transform3d,
    load: &mut impl FnMut(&str) -> Result<ModelId>,
) -> Result<()> {
    let place = Mat4::from_rotation_translation(transform.quat(), transform.translation);
    let radiance = lamp.color * lamp.shape.radiance(lamp.intensity.max(0.0));
    let glow = MaterialOverride {
        base_color: [0.0, 0.0, 0.0, 1.0],
        roughness: 1.0,
        emissive: radiance.to_array(),
        lamp: true,
        ..MaterialOverride::default()
    };
    let half_length = lamp.shape.side.length();
    if lamp.shape.half_height > 0.0 {
        let (width, height) = (half_length * 2.0, lamp.shape.half_height * 2.0);
        // `@plan` regarde vers +Y : tourné vers −Z.
        let face = place
            * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(width, 1.0, height));
        instances.push(ModelInstance {
            material: Some(glow),
            ..ModelInstance::new(load("@plan")?, face)
        });
        let housing = place
            * Mat4::from_translation(Vec3::Z * (HOUSING_GAP + HOUSING_DEPTH * 0.5))
            * Mat4::from_scale(Vec3::new(width + 0.02, height + 0.02, HOUSING_DEPTH));
        instances.push(ModelInstance::new(load("@cube")?, housing));
    } else {
        let diameter = lamp.shape.radius * 2.0;
        // `@cylindre` est vertical : couché le long de X.
        let tube = place
            * Mat4::from_quat(Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2))
            * Mat4::from_scale(Vec3::new(diameter, half_length * 2.0, diameter));
        instances.push(ModelInstance {
            material: Some(glow),
            ..ModelInstance::new(load("@cylindre")?, tube)
        });
    }
    Ok(())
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

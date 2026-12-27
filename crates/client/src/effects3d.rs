//! Phase 23 : composants de matériaux et d'effets → moteur de rendu.
//!
//! Conversions communes avec le navigateur : `se_look`. Ici, ce qui dépend du bureau : chaleur
//! des objets selon leur forme solide, et [`ShaderCache`] : shaders WGSL de matériaux relus à chaud (date du fichier).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use se_look::{
    decal_instance, material_override, particle_system, style_settings, surface_layers,
};
use se_render::{
    HEAT_POINTS, HeatLook, MaterialOverride, OffscreenRenderer, RenderError, ShaderId,
    WindowRenderer,
};

/// Phase 154 : aspect d'un objet chaud ou noirci ; `None` s'il n'y a rien à voir.
#[must_use]
pub fn heat_look(
    transform: &se_ecs::Transform3d,
    collider: Option<&se_physics::Collider3d>,
    heat: &se_ecs::Heat,
) -> Option<HeatLook> {
    /// En dessous (K), aucune lumière visible, même dans le noir.
    const DARK: f32 = 700.0;
    let hottest = heat
        .profile
        .iter()
        .copied()
        .fold(heat.temperature, f32::max);
    if hottest < DARK && heat.char <= 0.0 {
        return None;
    }
    let last = heat.profile.len().saturating_sub(1);
    let kelvin = std::array::from_fn(|i| {
        if heat.profile.is_empty() {
            return heat.temperature;
        }
        // Le profil peut avoir moins de points.
        let at = i as f32 * last as f32 / (HEAT_POINTS - 1) as f32;
        let low = (at as usize).min(last);
        let (a, b) = (heat.profile[low], heat.profile[(low + 1).min(last)]);
        a + (b - a) * (at - low as f32)
    });
    Some(HeatLook {
        axis: se_heat::long_axis(transform, collider),
        kelvin,
        char: heat.char,
    })
}

/// Matériau d'instance (et son shader) d'un objet, chaleur et usure comprises. Un objet chaud ou
/// usé sans matériau garde les couleurs de son modèle.
#[must_use]
pub fn hot_material(
    material: Option<&se_ecs::Material3d>,
    heat: Option<HeatLook>,
    wear: Option<u32>,
) -> Option<(MaterialOverride, Option<String>)> {
    let own_colors = || MaterialOverride {
        base_color: [1.0; 4],
        keep_model_color: true,
        ..MaterialOverride::default()
    };
    let (mut look, shader) = match material {
        // Phase 172 : le modèle est déjà habillé, il garde le chemin rapide des modèles simples.
        Some(m) if heat.is_none() && m.only_patine() => {
            wear?;
            (own_colors(), None)
        }
        Some(m) => (material_override(m), m.shader.clone()),
        None => {
            if heat.is_none() && wear.is_none() {
                return None;
            }
            (own_colors(), None)
        }
    };
    look.heat = heat;
    look.wear = wear;
    Some((look, shader))
}

/// `AdvancedRendering` → réglage d'agrandissement ; `dynamic_scale` remplace l'échelle fixe.
#[must_use]
pub fn upscaling(
    q: &se_ecs::AdvancedRendering,
    dynamic_scale: Option<f32>,
) -> se_render::Upscaling {
    let mode = match q.upscaler {
        se_ecs::Upscaler::Off => se_render::UpscaleMode::Off,
        se_ecs::Upscaler::Bilinear => se_render::UpscaleMode::Bilinear,
        se_ecs::Upscaler::Fsr => se_render::UpscaleMode::Fsr1,
        se_ecs::Upscaler::Temporal => se_render::UpscaleMode::Temporal,
    };
    se_render::Upscaling {
        mode,
        scale: dynamic_scale.unwrap_or(q.render_scale),
        sharpness: q.sharpness,
    }
}

/// Moteur de rendu qui accepte des shaders de matériaux (fenêtre ou hors écran).
pub trait ShaderHost {
    /// Charge ou recharge un shader.
    ///
    /// # Errors
    /// WGSL invalide (ligne et colonne), erreur GPU.
    fn set_material_shader(&mut self, name: &str, source: &str) -> Result<ShaderId, RenderError>;

    /// Moteur 3D et GPU, pour les profils de lampes (phase 121).
    ///
    /// # Errors
    /// Moteur 3D impossible à créer.
    fn gpu_and_3d(
        &mut self,
    ) -> Result<(&se_render::GpuContext, &mut se_render::Renderer3d), RenderError>;
}

impl ShaderHost for WindowRenderer {
    fn set_material_shader(&mut self, name: &str, source: &str) -> Result<ShaderId, RenderError> {
        WindowRenderer::set_material_shader(self, name, source)
    }

    fn gpu_and_3d(
        &mut self,
    ) -> Result<(&se_render::GpuContext, &mut se_render::Renderer3d), RenderError> {
        WindowRenderer::gpu_and_renderer_3d(self)
    }
}

impl ShaderHost for OffscreenRenderer {
    fn set_material_shader(&mut self, name: &str, source: &str) -> Result<ShaderId, RenderError> {
        OffscreenRenderer::set_material_shader(self, name, source)
    }

    fn gpu_and_3d(
        &mut self,
    ) -> Result<(&se_render::GpuContext, &mut se_render::Renderer3d), RenderError> {
        OffscreenRenderer::gpu_and_renderer_3d(self)
    }
}

struct CachedShader {
    modified: Option<SystemTime>,
    result: Result<ShaderId, String>,
}

/// Shaders de matériaux par chemin (relatif aux assets), relus quand le fichier change.
pub struct ShaderCache {
    root: PathBuf,
    entries: HashMap<String, CachedShader>,
}

impl ShaderCache {
    /// Cache vide ; les fichiers sont cherchés dans `root`.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            entries: HashMap::new(),
        }
    }

    fn modified(path: &Path) -> Option<SystemTime> {
        std::fs::metadata(path).and_then(|m| m.modified()).ok()
    }

    /// Identifiant du shader `rel` (chargé, ou rechargé si le fichier a changé).
    ///
    /// # Errors
    /// Fichier illisible ou WGSL invalide : message avec le chemin, la ligne et la colonne.
    /// Si une version précédente était valide, elle reste en service.
    pub fn resolve(&mut self, host: &mut dyn ShaderHost, rel: &str) -> Result<ShaderId, String> {
        let path = se_core::asset_path(&self.root, rel);
        let modified = Self::modified(&path);
        if let Some(entry) = self.entries.get(rel)
            && entry.modified == modified
        {
            return entry.result.clone();
        }
        let previous = self.entries.get(rel).and_then(|e| e.result.clone().ok());
        let result = std::fs::read_to_string(&path)
            .map_err(|e| format!("shader « {rel} » illisible ({}) : {e}", path.display()))
            .and_then(|source| {
                host.set_material_shader(rel, &source)
                    .map_err(|e| e.to_string())
            });
        let kept = match (&result, previous) {
            (Err(_), Some(id)) => Ok(id),
            _ => result.clone(),
        };
        self.entries.insert(
            rel.to_owned(),
            CachedShader {
                modified,
                result: kept,
            },
        );
        result
    }
}

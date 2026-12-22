//! Phase 23 : composants de matériaux et d'effets → moteur de rendu.
//!
//! `Material3d` → [`MaterialOverride`], `ParticleEmitter` → [`ParticleSystem`],
//! `Decal3d` → [`DecalInstance`], `RenderStyle` → [`StyleSettings`], et
//! [`ShaderCache`] : shaders WGSL de matériaux relus à chaud (date du fichier).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glam::{Mat4, Vec3};
use se_ecs::{
    DecalShape, EmitterShape, LayerKind, LayerMask, MaterialStyle, ParticleBlend, Pattern, Shading,
    Style,
};
use se_render::{
    DecalInstance, DecalKind, EmitterKind, HEAT_POINTS, HeatLook, MAX_SURFACE_LAYERS,
    MaterialOverride, NprStyle, OffscreenRenderer, ParticleParams, ParticleSystem, RenderError,
    ShaderId, ShadingModel, StyleMode, StyleSettings, SurfaceLayer, SurfaceLayerKind,
    SurfaceLayerMask, SurfacePattern, WindowRenderer,
};

/// Matériau du moteur de rendu (sans shader personnalisé : voir [`ShaderCache`]).
#[must_use]
pub fn material_override(m: &se_ecs::Material3d) -> MaterialOverride {
    MaterialOverride {
        shading: match m.shading {
            Shading::Standard => ShadingModel::Standard,
            Shading::Subsurface => ShadingModel::Subsurface,
            Shading::Cloth => ShadingModel::Cloth,
            Shading::Hair => ShadingModel::Hair,
            Shading::Glass => ShadingModel::Glass,
            Shading::Unlit => ShadingModel::Unlit,
        },
        base_color: m.base_color,
        metallic: m.metallic.clamp(0.0, 1.0),
        roughness: m.roughness.clamp(0.0, 1.0),
        emissive: m.emissive,
        subsurface_color: m.subsurface_color,
        subsurface: m.subsurface.clamp(0.0, 1.0),
        opacity: m.opacity.clamp(0.0, 1.0),
        ior: m.ior.clamp(1.0, 3.0),
        pattern: match m.pattern {
            Pattern::None => SurfacePattern::None,
            Pattern::Rust => SurfacePattern::Rust,
            Pattern::Noise => SurfacePattern::Noise,
            Pattern::Scratches => SurfacePattern::Scratches,
            Pattern::Stripes => SurfacePattern::Stripes,
            Pattern::Checker => SurfacePattern::Checker,
            Pattern::Wood => SurfacePattern::Wood,
            Pattern::Marble => SurfacePattern::Marble,
        },
        pattern_color: m.pattern_color,
        pattern_scale: m.pattern_scale.clamp(1e-3, 1000.0),
        pattern_amount: m.pattern_amount.clamp(0.0, 1.0),
        toon: m.style == MaterialStyle::Toon,
        npr: match m.style {
            MaterialStyle::Pbr | MaterialStyle::Toon => NprStyle::None,
            MaterialStyle::Hatching => NprStyle::Hatching,
            MaterialStyle::Watercolor => NprStyle::Watercolor,
            MaterialStyle::Ink => NprStyle::Ink,
            MaterialStyle::Ps1 => NprStyle::Ps1,
            MaterialStyle::Painted => NprStyle::Painted,
        },
        npr_color: m.style_color,
        npr_scale: m.style_scale.clamp(0.1, 10.0),
        npr_amount: m.style_amount.clamp(0.0, 1.0),
        keep_model_color: m.keep_model_color,
        outline: m.outline.clamp(0.0, 1.0),
        outline_color: m.outline_color,
        shader: None,
        layers: surface_layers(&m.layers),
        heat: None,
        lamp: false,
    }
}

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

/// Matériau d'instance (et son shader) d'un objet, chaleur comprise. Un objet chaud sans
/// matériau garde les couleurs de son modèle.
#[must_use]
pub fn hot_material(
    material: Option<&se_ecs::Material3d>,
    heat: Option<HeatLook>,
) -> Option<(MaterialOverride, Option<String>)> {
    let (mut look, shader) = match material {
        Some(m) => (material_override(m), m.shader.clone()),
        None => {
            heat?;
            let look = MaterialOverride {
                base_color: [1.0; 4],
                keep_model_color: true,
                ..MaterialOverride::default()
            };
            (look, None)
        }
    };
    look.heat = heat;
    Some((look, shader))
}

/// Phase 74 : couches de l'ECS → couches du rendu (les couches en trop sont ignorées).
#[must_use]
pub fn surface_layers(
    layers: &[se_ecs::MaterialLayer],
) -> [Option<SurfaceLayer>; MAX_SURFACE_LAYERS] {
    let mut out = [None; MAX_SURFACE_LAYERS];
    for (slot, l) in out.iter_mut().zip(layers) {
        *slot = Some(SurfaceLayer {
            kind: match l.kind {
                LayerKind::Paint => SurfaceLayerKind::Paint,
                LayerKind::Varnish => SurfaceLayerKind::Varnish,
                LayerKind::Rust => SurfaceLayerKind::Rust,
                LayerKind::Dust => SurfaceLayerKind::Dust,
                LayerKind::Snow => SurfaceLayerKind::Snow,
                LayerKind::ChippedPaint => SurfaceLayerKind::ChippedPaint,
                LayerKind::Wet => SurfaceLayerKind::Wet,
                LayerKind::Dirt => SurfaceLayerKind::Dirt,
            },
            color: l.effective_color(),
            amount: l.amount.clamp(0.0, 1.0),
            mask: match l.mask {
                LayerMask::Uniform => SurfaceLayerMask::Uniform,
                LayerMask::Bottom => SurfaceLayerMask::Bottom,
                LayerMask::Top => SurfaceLayerMask::Top,
                LayerMask::Noise => SurfaceLayerMask::Noise,
                LayerMask::Edges => SurfaceLayerMask::Edges,
                LayerMask::Above => SurfaceLayerMask::Above,
            },
            scale: l.scale.clamp(1e-3, 1000.0),
            softness: l.softness.clamp(0.0, 1.0),
        });
    }
    out
}

/// Émetteur du moteur de rendu ; `key` = identifiant stable de l'entité.
#[must_use]
pub fn particle_system(key: u64, transform: Mat4, p: &se_ecs::ParticleEmitter) -> ParticleSystem {
    ParticleSystem {
        key,
        transform,
        params: ParticleParams {
            enabled: p.enabled,
            max_particles: p
                .max_particles
                .clamp(1, se_ecs::ParticleEmitter::MAX_PARTICLES),
            rate: p.rate.max(0.0),
            lifetime: [
                p.lifetime[0].max(0.01),
                p.lifetime[1].max(p.lifetime[0]).max(0.01),
            ],
            speed: p.speed,
            direction: Vec3::from(p.direction),
            spread: p.spread,
            gravity: Vec3::from(p.gravity),
            drag: p.drag,
            wind: Vec3::ZERO,
            wind_above: Vec3::ZERO,
            turbulence: p.turbulence,
            shape: match p.shape {
                EmitterShape::Point => EmitterKind::Point,
                EmitterShape::Sphere => EmitterKind::Sphere,
                EmitterShape::Disk => EmitterKind::Disk,
            },
            radius: p.radius,
            size: p.size,
            color_start: p.color_start,
            color_end: p.color_end,
            intensity: p.intensity,
            additive: p.blend == ParticleBlend::Additive,
            seed: p.seed,
            burst: p.burst,
            start: 0.0,
            repeat: p.repeat,
            collide: p.collide,
            bounce: p.bounce.clamp(0.0, 1.0),
            friction: p.friction.max(0.0),
            lit: p.lit,
            streak: p.streak.clamp(0.0, 1.0),
            soft: p.soft.max(0.0),
        },
    }
}

/// Décal du moteur de rendu : la boîte de taille `size` placée par `transform`.
#[must_use]
pub fn decal_instance(transform: Mat4, d: &se_ecs::Decal3d) -> DecalInstance {
    DecalInstance {
        transform: transform * Mat4::from_scale(Vec3::from(d.size)),
        color: d.color,
        shape: match d.shape {
            DecalShape::Square => DecalKind::Square,
            DecalShape::Circle => DecalKind::Circle,
            DecalShape::Splat => DecalKind::Splat,
            DecalShape::Cracks => DecalKind::Cracks,
            DecalShape::Scorch => DecalKind::Scorch,
        },
        seed: d.seed,
    }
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

/// Style de l'image.
#[must_use]
pub fn style_settings(s: &se_ecs::RenderStyle) -> StyleSettings {
    StyleSettings {
        mode: match s.style {
            Style::Realistic => StyleMode::Realistic,
            Style::Toon => StyleMode::Toon,
            Style::Ps1 => StyleMode::Ps1,
            Style::Painted => StyleMode::Painted,
        },
        outline: s.outline,
        outline_color: s.outline_color,
        pixel_size: s.pixel_size,
        color_levels: s.color_levels,
        brush: s.brush,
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

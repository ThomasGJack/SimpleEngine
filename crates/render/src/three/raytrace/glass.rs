//! Phase 121 : ce que reflètent les vitres. La vitre la plus proche de chaque pixel est dessinée à
//! part (profondeur, normale, rugosité), puis un seul rayon par pixel part dans la direction du
//! miroir. `pbr.wgsl` y lit le reflet du verre au lieu de l'image d'ambiance, qui montre la scène
//! vue d'un autre endroit.

use super::hybrid::storage_texture;
use crate::GpuContext;

/// Profondeur de la vitre la plus proche.
const GLASS_DEPTH: wgpu::TextureFormat = crate::three::renderer::DEPTH_FORMAT;
/// Normale tournée vers la caméra (xyz) et rugosité (w), puis reflet et distance.
pub(crate) const GLASS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

struct Targets {
    size: (u32, u32),
    depth: wgpu::TextureView,
    normal: wgpu::TextureView,
    seen: wgpu::TextureView,
}

/// Textures des reflets du verre, créées à la première vitre affichée.
pub(crate) struct GlassMirror {
    targets: Option<Targets>,
    /// Un pixel nul : aucun reflet tracé.
    none: wgpu::TextureView,
    /// Vrai si les vitres de cette image ont leurs reflets.
    live: bool,
}

/// Textures écrites et lues par le tracé : profondeur, normale, reflet.
pub(crate) type GlassViews<'a> = [&'a wgpu::TextureView; 3];

impl GlassMirror {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            targets: None,
            none: storage_texture(device, "se_render.glass_none", (1, 1), GLASS_FORMAT),
            live: false,
        }
    }

    /// Prépare l'image : `size` si des vitres sont à tracer, `None` sinon.
    pub(crate) fn prepare(&mut self, gpu: &GpuContext, size: Option<(u32, u32)>) {
        self.live = size.is_some();
        let Some(size) = size else {
            return;
        };
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let drawn = |label: &str, format| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0.max(1),
                        height: size.1.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        self.targets = Some(Targets {
            size,
            depth: drawn("se_render.glass_depth", GLASS_DEPTH),
            normal: drawn("se_render.glass_normal", GLASS_FORMAT),
            seen: storage_texture(&gpu.device, "se_render.glass_seen", size, GLASS_FORMAT),
        });
    }

    /// Textures à remplir, si des vitres sont à tracer.
    pub(crate) fn views(&self) -> Option<GlassViews<'_>> {
        let t = self.targets.as_ref().filter(|_| self.live)?;
        Some([&t.depth, &t.normal, &t.seen])
    }

    /// Reflets lus par le verre (rgb) et distance de la vitre (a, 0 : pas de reflet tracé).
    pub(crate) fn seen(&self) -> &wgpu::TextureView {
        self.views().map_or(&self.none, |[_, _, seen]| seen)
    }

    /// Cible inutilisée du tracé (occlusion).
    pub(crate) fn none(&self) -> &wgpu::TextureView {
        &self.none
    }
}

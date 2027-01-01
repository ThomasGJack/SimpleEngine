//! Lumière précalculée sur la carte graphique : une texture, et le choix de s'en servir.

use glam::Vec3;

use super::{BakedLight, LightKey, WIDTH};
use crate::GpuContext;
use crate::three::{Frame3d, PostSettings};

/// Ce qu'une image fait de la lumière précalculée.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BakedStatus {
    /// Vrai si l'image la lit.
    pub active: bool,
    /// Pourquoi.
    pub reason: String,
    /// Mémoire vidéo occupée (octets).
    pub bytes: u64,
}

/// Texture de la lumière précalculée.
#[derive(Default)]
pub(crate) struct BakedGpu {
    held: Option<(u64, wgpu::TextureView)>,
    pub(crate) status: BakedStatus,
}

impl BakedGpu {
    /// Décide pour cette image. Renvoie vrai si les groupes de liaison sont à refaire.
    pub(crate) fn choose(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        traced: bool,
    ) -> bool {
        let before = self.status.active;
        let refused = match frame.baked {
            None => Some("aucune lumière précalculée dans cette scène"),
            Some(_) if !settings.baked_light => {
                Some("réglage « baked_light » coupé : lumière calculée en direct")
            }
            Some(_) if traced => {
                Some("les rayons de ce niveau de qualité donnent déjà la lumière indirecte")
            }
            Some(b) if b.rows() > gpu.max_texture_size() || WIDTH > gpu.max_texture_size() => {
                Some("texture trop grande pour cette carte graphique")
            }
            // Revenir demande d'être plus près que partir : pas de bascule d'une image à l'autre.
            Some(b) => b
                .key
                .differs(&frame.light_key(), if before { 1.0 } else { 0.7 }),
        };
        let mut changed = false;
        if let (None, Some(baked)) = (refused, frame.baked)
            && self.held.as_ref().is_none_or(|(id, _)| *id != baked.id)
        {
            self.held = Some((baked.id, upload(gpu, baked)));
            changed = true;
        }
        if frame.baked.is_none() && self.held.take().is_some() {
            changed = true;
        }
        self.status.active = refused.is_none();
        let reason = refused.unwrap_or("la scène est celle du calcul");
        if self.status.reason != reason {
            reason.clone_into(&mut self.status.reason);
        }
        self.status.bytes = if self.held.is_some() {
            frame.baked.map_or(0, BakedLight::bytes)
        } else {
            0
        };
        changed || before != self.status.active
    }

    /// Texture à lire, si l'image s'en sert.
    pub(crate) fn view(&self) -> Option<&wgpu::TextureView> {
        (self.held.as_ref().filter(|_| self.status.active)).map(|(_, view)| view)
    }
}

fn upload(gpu: &GpuContext, baked: &BakedLight) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let mut texels = baked.texels.clone();
    texels.resize((baked.rows() * WIDTH) as usize, 0);
    let texture = gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some("se_render.baked_light"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: baked.rows(),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgb9e5Ufloat,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytemuck::cast_slice(&texels),
    );
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

impl Frame3d<'_> {
    /// Lumière de l'image, à comparer à celle d'un calcul ([`BakedLight::key`]).
    #[must_use]
    pub fn light_key(&self) -> LightKey {
        let sky = self.sky.as_ref().map_or_else(
            || {
                let [r, g, b, _] = self.clear_color;
                Vec3::new(r as f32, g as f32, b as f32)
            },
            |s| s.diffuse_light(),
        );
        LightKey::new(&self.light, sky, self.point_lights, self.origin)
    }
}

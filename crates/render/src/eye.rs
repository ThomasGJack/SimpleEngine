//! Phase 84 : image d'un œil d'un rendu stéréo (casque VR réel ou simulé).

use crate::offscreen::{OFFSCREEN_FORMAT, finish_readback, record_readback};
use crate::{GpuContext, ImageData, RenderError};

/// Texture où le moteur dessine un œil : celle d'un casque réel, ou une texture ordinaire
/// pour le casque simulé.
#[derive(Clone)]
pub struct EyeImage {
    /// Vue à dessiner (format [`Self::FORMAT`]).
    pub view: wgpu::TextureView,
    /// La texture.
    pub texture: wgpu::Texture,
}

impl EyeImage {
    /// Format des images : celui de tout le rendu hors écran.
    pub const FORMAT: wgpu::TextureFormat = OFFSCREEN_FORMAT;

    /// Texture d'un œil simulé, de `size` pixels.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] pour une taille nulle ou trop grande.
    pub fn new(gpu: &GpuContext, size: (u32, u32)) -> Result<Self, RenderError> {
        let (width, height) = size;
        let max = gpu.max_texture_size();
        if width == 0 || height == 0 || width > max || height > max {
            return Err(RenderError::InvalidImageSize { width, height, max });
        }
        Ok(Self::from_texture(gpu.device.create_texture(
            &wgpu::TextureDescriptor {
                label: Some("se_render.eye"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: Self::FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            },
        )))
    }

    /// Image d'une texture existante, au format [`Self::FORMAT`].
    #[must_use]
    pub fn from_texture(texture: wgpu::Texture) -> Self {
        Self {
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
        }
    }

    /// Taille en pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.texture.width(), self.texture.height())
    }

    /// Relit les pixels (captures, tests). Attend la fin du GPU.
    ///
    /// # Errors
    /// [`RenderError::Readback`].
    pub fn read(&self, gpu: &GpuContext) -> Result<ImageData, RenderError> {
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.eye_readback"),
            });
        let buffer = record_readback(gpu, &mut encoder, &self.texture);
        gpu.queue.submit([encoder.finish()]);
        finish_readback(gpu, &buffer, self.size())
    }
}

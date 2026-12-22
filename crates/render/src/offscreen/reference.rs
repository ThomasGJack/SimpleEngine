//! Phase 149 : image de référence d'une scène et comparaison avec le rendu temps réel.

use super::OffscreenRenderer;
use crate::compare::{CompareSettings, Comparison, HdrImage, compare_images};
use crate::{Frame3d, ImageData, PathTraceSettings, ReferenceStats, RenderError};

/// Images dessinées avant de juger le rendu temps réel : ce que voit un joueur immobile, une
/// fois les historiques remplis (TAA, reflets, éclairage global).
const SETTLE_FRAMES: u32 = 32;

/// Image de référence et ses valeurs exactes.
#[derive(Debug, Clone)]
pub struct ReferenceImage {
    /// Image finale (même exposition et même tone mapping que le rendu temps réel).
    pub image: ImageData,
    /// Lumière reçue par chaque pixel, avant exposition.
    pub hdr: HdrImage,
    /// Échantillons par pixel accumulés.
    pub samples: u32,
    /// Exposition appliquée, en EV (automatique : calculée sur la référence).
    pub exposure_ev: f32,
    /// Contenu de la scène tracée.
    pub stats: ReferenceStats,
}

/// Rendu temps réel comparé à la référence, à la même exposition.
#[derive(Debug, Clone)]
pub struct ReferenceReport {
    /// Image de référence.
    pub reference: ReferenceImage,
    /// Image du rendu temps réel.
    pub realtime: ImageData,
    /// Écarts entre les deux.
    pub comparison: Comparison,
}

impl OffscreenRenderer {
    /// Phase 24 : rend une image 3D en path tracing (GPU à ray tracing matériel seulement).
    ///
    /// # Errors
    /// Voir [`Self::render_reference`].
    pub fn render_3d_path_traced(
        &mut self,
        frame: &Frame3d<'_>,
        settings: PathTraceSettings,
    ) -> Result<ImageData, RenderError> {
        self.render_reference(frame, settings).map(|r| r.image)
    }

    /// Image de référence de `frame` (path tracing complet), avec la même exposition et le
    /// même tone mapping que [`Self::render_3d`], et ses valeurs HDR.
    ///
    /// # Errors
    /// [`RenderError::RayTracingUnavailable`] (avec la raison) sur un GPU sans ray tracing,
    /// [`RenderError::Reference`] si la scène est vide ou trop grande.
    pub fn render_reference(
        &mut self,
        frame: &Frame3d<'_>,
        settings: PathTraceSettings,
    ) -> Result<ReferenceImage, RenderError> {
        let support = self.gpu.ray_tracing();
        if !support.ray_query {
            return Err(RenderError::RayTracingUnavailable(support.reason));
        }
        let mut frame = Frame3d {
            post: crate::three::reference_post(&frame.post, settings),
            continuous: false,
            upscaling: crate::Upscaling::default(),
            ray_traced_shadows: false,
            ..frame.clone()
        };
        self.renderer_3d()?.hold_reference(true);
        let result = self.accumulate_reference(&mut frame);
        self.renderer_3d()?.hold_reference(false);
        result
    }

    /// Rend `frame` des deux façons, à l'exposition de la référence, et mesure l'écart.
    ///
    /// Le rendu temps réel est jugé tel qu'un joueur immobile le voit : une demi-seconde
    /// d'images continues, avec les réglages de `frame`.
    ///
    /// # Errors
    /// Celles de [`Self::render_reference`] et de [`Self::render_3d`].
    pub fn compare_with_reference(
        &mut self,
        frame: &Frame3d<'_>,
        settings: PathTraceSettings,
        compare: CompareSettings,
    ) -> Result<ReferenceReport, RenderError> {
        let reference = self.render_reference(frame, settings)?;
        let mut frame = frame.clone();
        frame.post.exposure.auto = false;
        frame.post.exposure.compensation = reference.exposure_ev;
        frame.dt = 1.0 / 60.0;
        // Première image isolée : aucun reste de l'image de référence dans les historiques.
        frame.continuous = false;
        self.draw_3d(&frame)?;
        frame.continuous = true;
        for _ in 2..SETTLE_FRAMES {
            self.draw_3d(&frame)?;
            self.gpu.wait_idle()?;
        }
        let realtime = self.render_3d(&frame)?;
        let comparison = compare_images(&reference.image, &realtime, compare)?;
        Ok(ReferenceReport {
            reference,
            realtime,
            comparison,
        })
    }

    /// Premier dessin (scène et premiers échantillons), envois successifs, puis dessin final
    /// qui reprend l'accumulation et applique le post-traitement.
    fn accumulate_reference(
        &mut self,
        frame: &mut Frame3d<'_>,
    ) -> Result<ReferenceImage, RenderError> {
        self.draw_3d(frame)?;
        let batch = crate::three::reference_batch((self.width, self.height));
        loop {
            let mut encoder =
                self.gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("se_render.offscreen_reference"),
                    });
            let more = self
                .three
                .as_mut()
                .is_some_and(|t| t.accumulate_reference(&self.gpu, &mut encoder, batch));
            self.gpu.queue.submit([encoder.finish()]);
            // Attendre chaque envoi : le GPU reste disponible pour les autres programmes.
            self.gpu.wait_idle()?;
            if !more {
                break;
            }
        }
        let three = self.renderer_3d()?;
        let stats = three.reference_stats().map_err(RenderError::Reference)?;
        let texture = three
            .reference_texture()
            .cloned()
            .ok_or_else(|| RenderError::Reference("scène vide".to_owned()))?;
        let hdr = self.read_hdr(&texture)?;
        let exposure = &mut frame.post.exposure;
        if exposure.auto {
            exposure.compensation += auto_exposure(&hdr, exposure.min_ev, exposure.max_ev);
            exposure.auto = false;
        }
        let exposure_ev = frame.post.exposure.compensation;
        let image = self.render_3d(frame)?;
        let samples = self.renderer_3d()?.ray_tracing_stats().path_samples;
        Ok(ReferenceImage {
            image,
            hdr,
            samples,
            exposure_ev,
            stats,
        })
    }

    /// Phase 159 : ciel vivant de `frame` seul, en lumière (avant exposition).
    ///
    /// # Errors
    /// [`RenderError::Reference`] si l'image n'a pas de ciel vivant.
    pub fn render_sky(
        &mut self,
        frame: &Frame3d<'_>,
        how: crate::SkyRender,
    ) -> Result<HdrImage, RenderError> {
        let size = (self.width, self.height);
        let texture = self.gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.sky_alone"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (gpu, three) = self.gpu_and_renderer_3d()?;
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        if !three.draw_sky_alone(gpu, &mut encoder, (&view, size), frame, how) {
            return Err(RenderError::Reference("aucun ciel vivant".to_owned()));
        }
        gpu.queue.submit([encoder.finish()]);
        self.read_hdr(&texture)
    }

    /// Relit une texture RGBA32F.
    fn read_hdr(&self, texture: &wgpu::Texture) -> Result<HdrImage, RenderError> {
        let (width, height) = (texture.width(), texture.height());
        let unpadded = width * 16;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.hdr_readback"),
            size: u64::from(padded) * u64::from(height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(height),
                },
            },
            texture.size(),
        );
        self.gpu.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = sender.send(result);
        });
        self.gpu.wait_idle()?;
        receiver
            .recv()
            .map_err(|e| RenderError::Readback(e.to_string()))?
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for row in mapped.chunks_exact(padded as usize) {
            for p in row[..unpadded as usize].as_chunks::<16>().0 {
                let v = |i: usize| f32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
                pixels.push([v(0), v(4), v(8)]);
            }
        }
        Ok(HdrImage {
            width,
            height,
            pixels,
        })
    }
}

/// Exposition automatique d'une image, en EV : même règle que `post/exposure.wgsl` (moyenne
/// géométrique, le centre compte plus), calculée sur tous les pixels.
fn auto_exposure(hdr: &HdrImage, min_ev: f32, max_ev: f32) -> f32 {
    const KEY: f32 = 0.45;
    let (mut sum, mut weight) = (0.0f64, 0.0f64);
    for (i, p) in hdr.pixels.iter().enumerate() {
        let (x, y) = (i as u32 % hdr.width, i as u32 / hdr.width);
        let u = (x as f32 + 0.5) / hdr.width as f32 - 0.5;
        let v = (y as f32 + 0.5) / hdr.height as f32 - 0.5;
        let w = f64::from(1.0 - 0.6 * u.hypot(v));
        let l = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        sum += f64::from(l.max(1e-4).log2()) * w;
        weight += w;
    }
    let average = (sum / weight.max(1e-6)) as f32;
    let key = KEY.log2();
    key - average.clamp(min_ev + key, (max_ev + key).max(min_ev + key))
}

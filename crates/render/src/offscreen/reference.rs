//! Phase 149 : image de référence d'une scène et comparaison avec le rendu temps réel.

use super::OffscreenRenderer;
use crate::compare::{CompareSettings, Comparison, HdrImage, compare_images};
use crate::three::{LightProbe, ProbeLight, meter};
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

/// Réglages d'une mesure de lumière.
#[derive(Debug, Clone, Copy)]
pub struct MeterSettings<'a> {
    /// Nombres de rebonds à mesurer, chacun à part ; 0 : lumière directe seule.
    pub bounces: &'a [u32],
    /// Erreur type visée, en part de la valeur.
    pub precision: f32,
    /// Tirages par point au plus.
    pub max_samples: u32,
}

impl Default for MeterSettings<'_> {
    fn default() -> Self {
        Self {
            bounces: &[0, 32],
            precision: 0.005,
            max_samples: 1 << 20,
        }
    }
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

    /// Phase 186 : mesure la lumière de `frame` en `probes`, après chacun des nombres de rebonds
    /// de `bounces` (0 : lumière directe seule). Une rangée de résultats par nombre de rebonds.
    ///
    /// Les tirages continuent jusqu'à une erreur type de `precision` (0,005 : 0,5 %) ou
    /// [`MeterSettings::max_samples`].
    ///
    /// # Errors
    /// Celles de [`Self::render_reference`].
    pub fn measure_light(
        &mut self,
        frame: &Frame3d<'_>,
        probes: &[LightProbe],
        settings: &MeterSettings<'_>,
    ) -> Result<Vec<Vec<ProbeLight>>, RenderError> {
        self.hold_scene(frame)?;
        let mut out = Vec::with_capacity(settings.bounces.len());
        for bounces in settings.bounces {
            let mut row = Vec::with_capacity(probes.len());
            for some in probes.chunks(meter::MAX_PROBES) {
                row.extend(self.measure_some(some, *bounces, settings, 16)?);
            }
            out.push(row);
        }
        Ok(out)
    }

    /// Range la scène de `frame` pour des mesures de lumière.
    pub(super) fn hold_scene(&mut self, frame: &Frame3d<'_>) -> Result<(), RenderError> {
        let support = self.gpu.ray_tracing();
        if !support.ray_query {
            return Err(RenderError::RayTracingUnavailable(support.reason));
        }
        let path = PathTraceSettings {
            samples: 1,
            bounces: 0,
        };
        let frame = Frame3d {
            post: crate::three::reference_post(&frame.post, path),
            continuous: false,
            upscaling: crate::Upscaling::default(),
            ray_traced_shadows: false,
            ..frame.clone()
        };
        self.renderer_3d()?.hold_reference(true);
        let drawn = self.draw_3d(&frame);
        self.renderer_3d()?.hold_reference(false);
        drawn?;
        (self.renderer_3d()?)
            .reference_stats()
            .map_err(RenderError::Reference)?;
        Ok(())
    }

    /// Phase 186 : place et normale de ce que `eye` voit vers `toward` ; `None` si c'est le ciel.
    ///
    /// # Errors
    /// Celles de [`Self::measure_light`].
    pub fn aim(
        &mut self,
        frame: &Frame3d<'_>,
        eye: glam::Vec3,
        toward: glam::Vec3,
    ) -> Result<Option<(glam::Vec3, glam::Vec3)>, RenderError> {
        let probes = [
            LightProbe::Hit { toward, eye },
            LightProbe::HitNormal { toward, eye },
        ];
        let once = MeterSettings {
            bounces: &[0],
            max_samples: 1,
            ..MeterSettings::default()
        };
        let read = self.measure_light(frame, &probes, &once)?;
        let Some([place, normal]) = read.first().map(Vec::as_slice) else {
            return Ok(None);
        };
        let normal = glam::Vec3::from(normal.color).try_normalize();
        Ok(normal.map(|n| (eye + glam::Vec3::from(place.color), n)))
    }

    pub(super) fn measure_some(
        &mut self,
        probes: &[LightProbe],
        bounces: u32,
        settings: &MeterSettings<'_>,
        // Tirages par texel à chaque envoi, au plus.
        batch: u32,
    ) -> Result<Vec<ProbeLight>, RenderError> {
        let size = meter::target_size(probes.len() as u32);
        let device = &self.gpu.device;
        let read = |some: &[LightProbe]| {
            meter::probe_texture(&self.gpu.device, &self.gpu.queue, some)
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let mut input = read(probes);
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.meter"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let samples = crate::three::reference_batch(size).min(batch);
        let texels = meter::TILE * meter::TILE;
        // Un capteur mat reçoit π fois la luminance moyenne ; vue de l'œil, elle est déjà juste.
        let scale = |p: &LightProbe| match p {
            LightProbe::Received { .. } | LightProbe::Bounced { .. } => std::f64::consts::PI,
            _ => 1.0,
        };
        let photons = self.three.as_ref().is_some_and(|t| t.measures_photons());
        let mut tallies = vec![meter::Tally::default(); probes.len()];
        // Une mesure déjà assez sûre laisse sa place : le calcul va aux points difficiles.
        let mut left: Vec<usize> = (0..probes.len()).collect();
        let mut done = 0;
        while !left.is_empty() {
            let count = left.len() as u32;
            let mut encoder =
                self.gpu
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("se_render.meter"),
                    });
            let sent = self.three.as_ref().is_some_and(|t| {
                let how = (done, samples, bounces);
                t.measure_probes(&self.gpu, &mut encoder, (&input, count), how, &view)
            });
            if !sent {
                return Err(RenderError::Reference("scène vide".to_owned()));
            }
            self.gpu.queue.submit([encoder.finish()]);
            let pixels = self.read_hdr(&target)?.pixels;
            for (slot, probe) in left.iter().enumerate() {
                tallies[*probe].add(slot as u32, &pixels, size.0);
            }
            done += samples;
            if done * texels >= settings.max_samples {
                break;
            }
            left.retain(|probe| {
                let light = tallies[*probe].light(1.0);
                light.error > light.value() * settings.precision
                    || (photons && !tallies[*probe].repeated())
            });
            if !left.is_empty() && left.len() < count as usize {
                let some: Vec<LightProbe> = left.iter().map(|probe| probes[*probe]).collect();
                input = read(&some);
            }
        }
        Ok(tallies
            .iter()
            .zip(probes)
            .map(|(t, p)| t.light(scale(p)))
            .collect())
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
            let eye = frame.post.light_scale == crate::LightScale::Real;
            exposure.compensation += auto_exposure(&hdr, exposure.min_ev, exposure.max_ev, eye);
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
fn auto_exposure(hdr: &HdrImage, min_ev: f32, max_ev: f32, eye: bool) -> f32 {
    const KEY: f32 = 0.45;
    let floor = if eye { 1e-6 } else { 1e-4 };
    let (mut sum, mut weight) = (0.0f64, 0.0f64);
    for (i, p) in hdr.pixels.iter().enumerate() {
        let (x, y) = (i as u32 % hdr.width, i as u32 / hdr.width);
        let u = (x as f32 + 0.5) / hdr.width as f32 - 0.5;
        let v = (y as f32 + 0.5) / hdr.height as f32 - 0.5;
        let w = f64::from(1.0 - 0.6 * u.hypot(v));
        let l = 0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2];
        sum += f64::from(l.max(floor).log2()) * w;
        weight += w;
    }
    let average = (sum / weight.max(1e-6)) as f32;
    let key = KEY.log2();
    let average = average.clamp(min_ev + key, (max_ev + key).max(min_ev + key));
    if eye {
        let nits = average.exp2() * crate::CANDELA_PER_UNIT;
        (KEY * (1.03 - 2.0 / (2.0 + (nits + 1.0).log10())) / 0.679).log2() - average
    } else {
        key - average
    }
}

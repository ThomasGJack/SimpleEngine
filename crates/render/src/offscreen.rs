//! Rendu hors écran : sans fenêtre, avec relecture des pixels (tests, serveur, captures).

use crate::{
    Camera2d, Frame3d, GpuContext, GpuTimer, HdrImage, ImageData, ModelData, ModelId, RenderError,
    Renderer3d, Sprite, SpriteRenderer,
};

/// Phase 149 : image de référence et ses valeurs exactes.
#[derive(Debug, Clone)]
pub struct ReferenceImage {
    /// Image finale (même exposition et même tone mapping que le rendu temps réel).
    pub image: ImageData,
    /// Lumière reçue par chaque pixel, avant exposition.
    pub hdr: HdrImage,
    /// Échantillons par pixel accumulés.
    pub samples: u32,
    /// Contenu de la scène tracée.
    pub stats: crate::ReferenceStats,
}

/// Format de la cible hors écran (sRGB, comme une fenêtre classique).
const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Rend des sprites dans une texture et relit le résultat en [`ImageData`].
pub struct OffscreenRenderer {
    gpu: GpuContext,
    sprites: SpriteRenderer,
    three: Option<Renderer3d>,
    timer: Option<GpuTimer>,
    target: wgpu::Texture,
    width: u32,
    height: u32,
}

impl OffscreenRenderer {
    /// Crée un contexte GPU sans fenêtre et une cible de `width` × `height` pixels.
    ///
    /// # Errors
    /// [`RenderError::NoAdapter`] / [`RenderError::RequestDevice`] sans GPU utilisable,
    /// [`RenderError::InvalidImageSize`] pour une taille nulle ou trop grande.
    pub fn new(width: u32, height: u32) -> Result<Self, RenderError> {
        let gpu = GpuContext::new_headless()?;
        let max = gpu.max_texture_size();
        if width == 0 || height == 0 || width > max || height > max {
            return Err(RenderError::InvalidImageSize { width, height, max });
        }
        let sprites = SpriteRenderer::new(&gpu, OFFSCREEN_FORMAT);
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.offscreen_target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let timer = GpuTimer::new(&gpu);
        Ok(Self {
            gpu,
            sprites,
            three: None,
            timer,
            target,
            width,
            height,
        })
    }

    /// Temps GPU (ms) du dernier rendu, si l'adaptateur sait horodater (phase 63).
    #[must_use]
    pub fn gpu_frame_ms(&self) -> Option<f64> {
        self.timer.as_ref().and_then(GpuTimer::last_ms)
    }

    /// `true` si les temps GPU sont mesurables sur cet adaptateur.
    #[must_use]
    pub fn gpu_timing_supported(&self) -> bool {
        self.timer.is_some()
    }

    /// Contexte GPU (pour charger des textures).
    #[must_use]
    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    /// Moteur de sprites (textures, filtrage par défaut, couleur de fond).
    pub fn sprites_mut(&mut self) -> &mut SpriteRenderer {
        &mut self.sprites
    }

    /// Charge une image comme texture de sprite.
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::load_texture`].
    pub fn load_texture(&mut self, image: &ImageData) -> Result<crate::TextureId, RenderError> {
        self.sprites.load_texture(&self.gpu, image)
    }

    /// Remplace le contenu de la texture `id` (même identifiant).
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::replace_texture`].
    pub fn replace_texture(
        &mut self,
        id: crate::TextureId,
        image: &ImageData,
    ) -> Result<(), RenderError> {
        self.sprites.replace_texture(&self.gpu, id, image)
    }

    /// Rend `sprites` vu par `camera` et renvoie l'image obtenue.
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] ou [`RenderError::Readback`].
    pub fn render(
        &mut self,
        camera: &Camera2d,
        sprites: &[Sprite],
    ) -> Result<ImageData, RenderError> {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.offscreen_encoder"),
            });
        if let Some(timer) = &self.timer {
            timer.begin(&mut encoder);
        }
        self.sprites.draw(
            &self.gpu,
            &mut encoder,
            &view,
            (self.width, self.height),
            camera,
            sprites,
        )?;
        self.read_back(encoder)
    }

    /// Contexte GPU et moteur 3D à la fois (calculs GPU qui écrivent dans les maillages,
    /// ex. tissu simulé de la phase 32).
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn gpu_and_3d(&mut self) -> Result<(&GpuContext, &mut Renderer3d), RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => Ok((&self.gpu, three)),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Format de la cible (pour créer un pipeline externe, ex. `se_render2d`).
    #[must_use]
    pub fn format(&self) -> wgpu::TextureFormat {
        OFFSCREEN_FORMAT
    }

    /// Taille de la cible en pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Rend une image dessinée par `draw` (encodeur, vue de la cible, taille) et relit les
    /// pixels.
    ///
    /// # Errors
    /// Erreur renvoyée par `draw`, ou [`RenderError::Readback`].
    pub fn render_custom(
        &mut self,
        draw: &mut crate::CustomDraw<'_>,
    ) -> Result<ImageData, RenderError> {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.offscreen_encoder_custom"),
            });
        draw(&self.gpu, &mut encoder, &view, (self.width, self.height))?;
        self.read_back(encoder)
    }

    /// Moteur 3D, créé à la première demande.
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn renderer_3d(&mut self) -> Result<&mut Renderer3d, RenderError> {
        if self.three.is_none() {
            self.three = Some(Renderer3d::new(&self.gpu, OFFSCREEN_FORMAT)?);
        }
        self.three
            .as_mut()
            .ok_or_else(|| RenderError::Readback("moteur 3D indisponible".to_owned()))
    }

    /// Contexte GPU et moteur 3D (créé à la première demande), empruntés ensemble.
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn gpu_and_renderer_3d(&mut self) -> Result<(&GpuContext, &mut Renderer3d), RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => Ok((&self.gpu, three)),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Ajoute un champ d'occurrences massif (phase 21).
    ///
    /// # Errors
    /// Voir [`Renderer3d::add_field`].
    pub fn add_field(
        &mut self,
        model: &ModelData,
        instances: Vec<crate::ScatterInstance>,
        settings: crate::FieldSettings,
    ) -> Result<crate::FieldId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.add_field(&self.gpu, model, instances, settings),
            None => Err(RenderError::Readback("moteur 3D indisponible".to_owned())),
        }
    }

    /// Occurrences dessinées à la dernière image, par champ (relecture GPU bloquante).
    ///
    /// # Errors
    /// [`RenderError::Readback`] si la relecture échoue.
    pub fn massive_visible_counts(
        &mut self,
    ) -> Result<Vec<(crate::FieldId, [u32; 3])>, RenderError> {
        match self.three.as_ref() {
            Some(three) => three.massive().visible_counts(&self.gpu),
            None => Ok(Vec::new()),
        }
    }

    /// Charge ou recharge à chaud un shader de matériau (phase 23).
    ///
    /// # Errors
    /// Voir [`Renderer3d::set_material_shader`].
    pub fn set_material_shader(
        &mut self,
        name: &str,
        source: &str,
    ) -> Result<crate::ShaderId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.set_material_shader(&self.gpu, name, source),
            None => Err(RenderError::Readback("moteur 3D indisponible".to_owned())),
        }
    }

    /// Charge un modèle 3D sur le GPU.
    ///
    /// # Errors
    /// Voir [`Renderer3d::load_model`].
    pub fn load_model(&mut self, model: &ModelData) -> Result<ModelId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.load_model(&self.gpu, model),
            None => Err(RenderError::Readback("moteur 3D indisponible".to_owned())),
        }
    }

    /// Rend une image 3D et renvoie les pixels.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] ou [`RenderError::Readback`].
    pub fn render_3d(&mut self, frame: &Frame3d<'_>) -> Result<ImageData, RenderError> {
        self.renderer_3d()?;
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.offscreen_encoder_3d"),
            });
        if let Some(timer) = &self.timer {
            timer.begin(&mut encoder);
        }
        if let Some(three) = self.three.as_mut() {
            three.draw(
                &self.gpu,
                &mut encoder,
                &view,
                (self.width, self.height),
                frame,
            )?;
        }
        let image = self.read_back(encoder)?;
        // Phase 91 : la relecture a déjà attendu le GPU ; les temps de cette capture sont
        // prêts, on les range tout de suite dans le profil (sinon deux images de retard).
        if let Some(three) = self.three.as_mut() {
            three.collect_profile(&self.gpu);
        }
        Ok(image)
    }

    /// Phase 24 : rend une image 3D en path tracing (GPU à ray tracing matériel seulement).
    ///
    /// # Errors
    /// Voir [`Self::render_reference`].
    pub fn render_3d_path_traced(
        &mut self,
        frame: &Frame3d<'_>,
        settings: crate::PathTraceSettings,
    ) -> Result<ImageData, RenderError> {
        self.render_reference(frame, settings).map(|r| r.image)
    }

    /// Phase 149 : image de référence de `frame` (path tracing complet), avec la même
    /// exposition et le même tone mapping que [`Self::render_3d`], et ses valeurs HDR.
    ///
    /// # Errors
    /// [`RenderError::RayTracingUnavailable`] (avec la raison) sur un GPU sans ray tracing,
    /// [`RenderError::Reference`] si la scène est vide ou trop grande.
    pub fn render_reference(
        &mut self,
        frame: &Frame3d<'_>,
        settings: crate::PathTraceSettings,
    ) -> Result<ReferenceImage, RenderError> {
        let support = self.gpu.ray_tracing();
        if !support.ray_query {
            return Err(RenderError::RayTracingUnavailable(support.reason));
        }
        let frame = Frame3d {
            post: crate::three::reference_post(&frame.post, settings),
            continuous: false,
            upscaling: crate::Upscaling::default(),
            ray_traced_shadows: false,
            ..frame.clone()
        };
        self.renderer_3d()?.hold_reference(true);
        let result = self.accumulate_reference(&frame);
        self.renderer_3d()?.hold_reference(false);
        result
    }

    /// Premier dessin (scène et premiers échantillons), envois successifs, puis dessin final
    /// qui reprend l'accumulation et applique le post-traitement.
    fn accumulate_reference(&mut self, frame: &Frame3d<'_>) -> Result<ReferenceImage, RenderError> {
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
        let image = self.render_3d(frame)?;
        let three = self.renderer_3d()?;
        let stats = three.reference_stats().map_err(RenderError::Reference)?;
        let samples = three.ray_tracing_stats().path_samples;
        let texture = three
            .reference_texture()
            .cloned()
            .ok_or_else(|| RenderError::Reference("scène vide".to_owned()))?;
        let hdr = self.read_hdr(&texture)?;
        Ok(ReferenceImage {
            image,
            hdr,
            samples,
            stats,
        })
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
            for p in row[..unpadded as usize].chunks_exact(16) {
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

    /// Rend une image 3D et la soumet au GPU sans relire les pixels (mesures de
    /// performance : `GpuContext::wait_idle` pour attendre la fin du rendu).
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`].
    pub fn draw_3d(&mut self, frame: &Frame3d<'_>) -> Result<(), RenderError> {
        self.renderer_3d()?;
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.offscreen_encoder_3d"),
            });
        if let Some(three) = self.three.as_mut() {
            three.draw(
                &self.gpu,
                &mut encoder,
                &view,
                (self.width, self.height),
                frame,
            )?;
        }
        self.gpu.queue.submit([encoder.finish()]);
        Ok(())
    }

    /// Rend une image 3D sans relire les pixels et attend la fin du GPU (mesure de
    /// performance : le temps de cet appel ≈ temps GPU d'une image).
    ///
    /// # Errors
    /// Voir [`Self::render_3d`].
    pub fn render_3d_wait(&mut self, frame: &Frame3d<'_>) -> Result<(), RenderError> {
        self.draw_3d(frame)?;
        self.gpu.wait_idle()
    }

    /// Copie la cible dans un tampon, soumet `encoder` et relit les pixels.
    fn read_back(&mut self, mut encoder: wgpu::CommandEncoder) -> Result<ImageData, RenderError> {
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        // Les lignes copiées doivent être alignées sur 256 octets.
        let unpadded = self.width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded = unpadded.div_ceil(align) * align;
        let buffer = self.gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.offscreen_readback"),
            size: u64::from(padded) * u64::from(self.height),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.target,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: Some(self.height),
                },
            },
            wgpu::Extent3d {
                width: self.width,
                height: self.height,
                depth_or_array_layers: 1,
            },
        );
        self.gpu.queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }

        let (sender, receiver) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            // Le récepteur peut avoir disparu si on a déjà abandonné : rien à faire.
            let _ = sender.send(result);
        });
        self.gpu
            .device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        if let Some(timer) = self.timer.as_mut() {
            timer.poll(&self.gpu, true);
        }
        receiver
            .recv()
            .map_err(|e| RenderError::Readback(e.to_string()))?
            .map_err(|e| RenderError::Readback(e.to_string()))?;

        let mapped = buffer
            .get_mapped_range(..)
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        let mut rgba = Vec::with_capacity((unpadded * self.height) as usize);
        for row in mapped.chunks(padded as usize).take(self.height as usize) {
            rgba.extend_from_slice(row.get(..unpadded as usize).unwrap_or(row));
        }
        drop(mapped);
        buffer.unmap();
        ImageData::from_rgba(self.width, self.height, rgba)
    }
}

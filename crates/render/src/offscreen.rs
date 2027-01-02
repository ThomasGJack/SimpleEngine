//! Rendu hors écran : sans fenêtre, avec relecture des pixels (tests, serveur, captures).

mod baked;
mod reference;

pub use reference::{MeterSettings, ReferenceImage, ReferenceReport};

use crate::{
    Camera2d, Frame3d, GpuContext, GpuTimer, ImageData, ModelData, ModelId, RenderError,
    Renderer3d, SplitDraw, Sprite, SpriteRenderer, ViewRect, split::SplitScreen,
};

/// Format de la cible hors écran (sRGB, comme une fenêtre classique).
pub(crate) const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Rend des sprites dans une texture et relit le résultat en [`ImageData`].
pub struct OffscreenRenderer {
    gpu: GpuContext,
    sprites: SpriteRenderer,
    three: Option<Box<Renderer3d>>,
    /// Écran partagé (phase 131).
    split: Option<SplitScreen>,
    /// Interface dessinée par-dessus la prochaine image (comme `WindowRenderer`).
    overlay: Option<(Camera2d, Vec<Sprite>)>,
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
        Self::with_gpu(GpuContext::new_headless()?, width, height)
    }

    /// Comme [`Self::new`], sur un contexte GPU déjà ouvert (celui d'un casque VR, phase 84).
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] pour une taille nulle ou trop grande.
    pub fn with_gpu(gpu: GpuContext, width: u32, height: u32) -> Result<Self, RenderError> {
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
            split: None,
            overlay: None,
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
        self.read_back(encoder, false)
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
        self.draw_overlay(&mut encoder, &view)?;
        self.read_back(encoder, false)
    }

    /// Moteur 3D, créé à la première demande.
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn renderer_3d(&mut self) -> Result<&mut Renderer3d, RenderError> {
        if self.three.is_none() {
            let mut three = Renderer3d::boxed(&self.gpu, OFFSCREEN_FORMAT)?;
            three.patient = true;
            self.three = Some(three);
        }
        self.three
            .as_deref_mut()
            .ok_or_else(|| RenderError::Readback("moteur 3D indisponible".to_owned()))
    }

    /// Crée aussi des images entre deux vraies, à lire avec [`Self::created_image`].
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn set_frame_creation(&mut self, on: bool) -> Result<(), RenderError> {
        self.renderer_3d()?;
        if let Some(three) = self.three.as_mut() {
            three.set_frame_creation(&self.gpu, on);
        }
        Ok(())
    }

    /// Image créée au milieu des deux dernières de [`Self::render_3d`] ; `None` si elles ne se
    /// suivent pas, ou sans [`Self::set_frame_creation`].
    ///
    /// # Errors
    /// Relecture de l'image impossible.
    pub fn created_image(&mut self) -> Result<Option<ImageData>, RenderError> {
        let Some(three) = &self.three else {
            return Ok(None);
        };
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.created_encoder"),
            });
        if !three.draw_created(&self.gpu, &mut encoder, &view) {
            return Ok(None);
        }
        self.read_back(encoder, false).map(Some)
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

    /// Charge une chevelure ou une barbe (phase 193).
    ///
    /// # Errors
    /// Voir [`Renderer3d::load_hair`].
    pub fn load_hair(&mut self, hair: &crate::HairModel) -> Result<ModelId, RenderError> {
        self.renderer_3d()?;
        let Some(three) = self.three.as_mut() else {
            return Err(RenderError::Readback("moteur 3D indisponible".to_owned()));
        };
        three.load_hair(&self.gpu, hair, None)
    }

    /// Dessine le contenu d'un panneau placé dans la scène (phase 144).
    ///
    /// # Errors
    /// Voir [`Renderer3d::update_panel`].
    pub fn update_panel(
        &mut self,
        id: Option<crate::PanelId>,
        size: (u32, u32),
        content: (&Camera2d, &[Sprite]),
    ) -> Result<crate::PanelId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.update_panel(&self.gpu, &mut self.sprites, id, size, content),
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
            let size = (self.width, self.height);
            three.select_view(0, 1);
            match three.real_target(&self.gpu, size) {
                Some(real) => {
                    three.draw(&self.gpu, &mut encoder, &real, size, frame)?;
                    three.draw_real(&self.gpu, &mut encoder, &view);
                }
                None => three.draw(&self.gpu, &mut encoder, &view, size, frame)?,
            }
        }
        self.draw_overlay(&mut encoder, &view)?;
        let image = self.read_back(encoder, true)?;
        // Phase 91 : la relecture a déjà attendu le GPU ; les temps de cette capture sont
        // prêts, on les range tout de suite dans le profil (sinon deux images de retard).
        if let Some(three) = self.three.as_mut() {
            three.collect_profile(&self.gpu);
        }
        Ok(image)
    }

    /// Interface (HUD, menus) à dessiner par-dessus la **prochaine** image 3D, partagée ou
    /// [`Self::render_custom`].
    pub fn set_overlay(&mut self, camera: Camera2d, sprites: Vec<Sprite>) {
        self.overlay = Some((camera, sprites));
    }

    fn draw_overlay(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> Result<(), RenderError> {
        let size = (self.width, self.height);
        match self.overlay.take() {
            Some((camera, sprites)) => self
                .sprites
                .draw_over(&self.gpu, encoder, view, size, &camera, &sprites),
            None => Ok(()),
        }
    }

    /// Écran partagé (phase 131) : `draw` dessine chaque vue de `rects`, puis l'interface de
    /// [`Self::set_overlay`] passe par-dessus l'ensemble ; renvoie les pixels.
    ///
    /// # Errors
    /// Erreur renvoyée par `draw`, ou [`RenderError::Readback`].
    pub fn render_split(
        &mut self,
        rects: &[ViewRect],
        draw: &mut SplitDraw<'_>,
    ) -> Result<ImageData, RenderError> {
        let view = self
            .target
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.offscreen_encoder_split"),
            });
        if let Some(timer) = &self.timer {
            timer.begin(&mut encoder);
        }
        let size = (self.width, self.height);
        self.split
            .get_or_insert_with(|| SplitScreen::new(&self.gpu, OFFSCREEN_FORMAT))
            .draw(
                &self.gpu,
                &mut self.sprites,
                self.three.as_deref_mut(),
                &mut encoder,
                (&view, size),
                rects,
                draw,
            )?;
        self.draw_overlay(&mut encoder, &view)?;
        self.read_back(encoder, false)
    }

    /// Écran partagé 3D : une image par rectangle (mêmes modèles, caméras différentes).
    ///
    /// # Errors
    /// Voir [`Self::render_3d`].
    pub fn render_split_3d(
        &mut self,
        rects: &[ViewRect],
        frames: &[Frame3d<'_>],
    ) -> Result<ImageData, RenderError> {
        self.renderer_3d()?;
        self.render_split(rects, &mut |view| crate::split::draw_frame(view, frames))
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
            three.select_view(0, 1);
            three.draw(
                &self.gpu,
                &mut encoder,
                &view,
                (self.width, self.height),
                frame,
            )?;
            three.submit(&self.gpu, encoder);
        }
        Ok(())
    }

    /// Phase 84 : rend une image 3D dans l'image d'un œil d'un casque VR et la soumet au GPU. Un
    /// lot de commandes par œil.
    ///
    /// # Errors
    /// Voir [`Self::render_3d`].
    pub fn draw_3d_into(
        &mut self,
        eye: &crate::EyeImage,
        frame: &Frame3d<'_>,
    ) -> Result<(), RenderError> {
        self.renderer_3d()?;
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.eye_encoder"),
            });
        if let Some(three) = self.three.as_mut() {
            three.draw(&self.gpu, &mut encoder, &eye.view, eye.size(), frame)?;
            three.submit(&self.gpu, encoder);
        }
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

    /// Copie la cible dans un tampon, soumet `encoder` et relit les pixels. `scene_3d` : il
    /// porte une image du moteur 3D, dont le profil compte le temps d'envoi.
    fn read_back(
        &mut self,
        mut encoder: wgpu::CommandEncoder,
        scene_3d: bool,
    ) -> Result<ImageData, RenderError> {
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        let buffer = record_readback(&self.gpu, &mut encoder, &self.target);
        match self.three.as_mut().filter(|_| scene_3d) {
            Some(three) => three.submit(&self.gpu, encoder),
            None => {
                self.gpu.queue.submit([encoder.finish()]);
            }
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        let image = finish_readback(&self.gpu, &buffer, (self.width, self.height))?;
        if let Some(timer) = self.timer.as_mut() {
            timer.poll(&self.gpu, true);
        }
        Ok(image)
    }
}

/// Octets par ligne copiée : les lignes doivent être alignées sur 256 octets.
fn padded_row(width: u32) -> u32 {
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    (width * 4).div_ceil(align) * align
}

/// Ajoute à `encoder` la copie de `texture` (RGBA 8 bits) dans un tampon lisible.
pub(crate) fn record_readback(
    gpu: &GpuContext,
    encoder: &mut wgpu::CommandEncoder,
    texture: &wgpu::Texture,
) -> wgpu::Buffer {
    let (width, height) = (texture.width(), texture.height());
    let padded = padded_row(width);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.offscreen_readback"),
        size: u64::from(padded) * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    buffer
}

/// Lit les pixels d'une texture RGBA 8 bits créée avec `COPY_SRC` (attend le GPU).
///
/// # Errors
/// GPU perdu ou lecture impossible.
pub fn read_texture(gpu: &GpuContext, texture: &wgpu::Texture) -> Result<ImageData, RenderError> {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("se_render.read_texture"),
        });
    let buffer = record_readback(gpu, &mut encoder, texture);
    gpu.queue.submit([encoder.finish()]);
    finish_readback(gpu, &buffer, (texture.width(), texture.height()))
}

/// Attend la copie soumise et rend les pixels de `buffer` (voir [`record_readback`]).
pub(crate) fn finish_readback(
    gpu: &GpuContext,
    buffer: &wgpu::Buffer,
    (width, height): (u32, u32),
) -> Result<ImageData, RenderError> {
    let copy = TextureCopy::mapping(buffer.clone(), (width, height));
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| RenderError::Readback(e.to_string()))?;
    copy.mapped
        .recv()
        .map_err(|e| RenderError::Readback(e.to_string()))?
        .map_err(|e| RenderError::Readback(e.to_string()))?;
    copy.into_image()
}

/// Copie d'une texture vers la mémoire, sans attendre le GPU : la fenêtre continue de tourner
/// pendant ce temps (phase 220).
pub struct TextureCopy {
    buffer: wgpu::Buffer,
    size: (u32, u32),
    /// Bleu avant rouge : le format de beaucoup de fenêtres.
    bgra: bool,
    mapped: std::sync::mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>,
}

impl TextureCopy {
    /// Demande la copie d'une texture RGBA ou BGRA 8 bits créée avec `COPY_SRC`, dans l'état où elle est
    /// après les commandes déjà envoyées.
    #[must_use]
    pub fn start(gpu: &GpuContext, texture: &wgpu::Texture) -> Self {
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.texture_copy"),
            });
        let buffer = record_readback(gpu, &mut encoder, texture);
        gpu.queue.submit([encoder.finish()]);
        let bgra = matches!(
            texture.format(),
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        Self {
            bgra,
            ..Self::mapping(buffer, (texture.width(), texture.height()))
        }
    }

    fn mapping(buffer: wgpu::Buffer, size: (u32, u32)) -> Self {
        let (sender, mapped) = std::sync::mpsc::channel();
        buffer.map_async(wgpu::MapMode::Read, .., move |result| {
            // Le récepteur peut avoir disparu si on a déjà abandonné : rien à faire.
            let _ = sender.send(result);
        });
        Self {
            buffer,
            size,
            bgra: false,
            mapped,
        }
    }

    /// `true` quand [`Self::into_image`] peut être appelé. Ne bloque pas.
    ///
    /// # Errors
    /// GPU perdu ou lecture impossible.
    pub fn is_ready(&self, gpu: &GpuContext) -> Result<bool, RenderError> {
        gpu.device
            .poll(wgpu::PollType::Poll)
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        match self.mapped.try_recv() {
            Ok(result) => result
                .map(|()| true)
                .map_err(|e| RenderError::Readback(e.to_string())),
            Err(std::sync::mpsc::TryRecvError::Empty) => Ok(false),
            Err(e) => Err(RenderError::Readback(e.to_string())),
        }
    }

    /// Les pixels, une fois la copie prête ([`Self::is_ready`]). Peut se faire dans un autre fil.
    ///
    /// # Errors
    /// Copie pas encore prête, ou GPU perdu.
    pub fn into_image(self) -> Result<ImageData, RenderError> {
        let (width, height) = self.size;
        let mapped = self
            .buffer
            .get_mapped_range(..)
            .map_err(|e| RenderError::Readback(e.to_string()))?;
        let row_bytes = (width * 4) as usize;
        let mut rgba = Vec::with_capacity(row_bytes * height as usize);
        for row in mapped
            .chunks(padded_row(width) as usize)
            .take(height as usize)
        {
            rgba.extend_from_slice(row.get(..row_bytes).unwrap_or(row));
        }
        drop(mapped);
        self.buffer.unmap();
        if self.bgra {
            for pixel in rgba.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2);
            }
        }
        ImageData::from_rgba(width, height, rgba)
    }
}

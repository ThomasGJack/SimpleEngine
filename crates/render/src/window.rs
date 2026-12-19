//! Rendu dans une fenêtre `winit` : surface wgpu, redimensionnement, présentation.

use std::sync::Arc;

use winit::window::Window;

use crate::{Camera2d, GpuContext, RenderError, Sprite, SpriteRenderer};

/// Résultat d'une tentative de rendu d'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameStatus {
    /// L'image a été rendue et présentée.
    Presented,
    /// Image sautée (fenêtre minimisée, cachée ou surface en cours de reconfiguration).
    Skipped,
}

/// Rendu de sprites dans une fenêtre.
pub struct WindowRenderer {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    gpu: GpuContext,
    sprites: SpriteRenderer,
    /// Taille demandée par la fenêtre (peut être 0 × 0 si minimisée).
    requested_size: (u32, u32),
}

impl WindowRenderer {
    /// Initialise wgpu pour `window` (bloquant).
    ///
    /// # Errors
    /// Création de surface, d'adaptateur ou de périphérique impossible.
    pub fn new(window: Arc<Window>) -> Result<Self, RenderError> {
        pollster::block_on(Self::new_async(window))
    }

    async fn new_async(window: Arc<Window>) -> Result<Self, RenderError> {
        let instance = GpuContext::create_instance();
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| RenderError::CreateSurface(e.to_string()))?;
        let gpu = GpuContext::from_instance(instance, Some(&surface)).await?;

        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        let mut config = surface
            .get_default_config(&gpu.adapter, width, height)
            .ok_or(RenderError::UnsupportedSurface)?;
        // Préférer un format sRGB : les couleurs des PNG s'affichent telles quelles.
        let caps = surface.get_capabilities(&gpu.adapter);
        if let Some(srgb) = caps
            .formats
            .iter()
            .copied()
            .find(wgpu::TextureFormat::has_srgb_suffix)
        {
            config.format = srgb;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&gpu.device, &config);

        let sprites = SpriteRenderer::new(&gpu, config.format);
        Ok(Self {
            window,
            surface,
            config,
            gpu,
            sprites,
            requested_size: (size.width, size.height),
        })
    }

    /// Contexte GPU.
    #[must_use]
    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    /// Moteur de sprites (textures, filtrage par défaut, couleur de fond).
    #[must_use]
    pub fn sprites(&self) -> &SpriteRenderer {
        &self.sprites
    }

    /// Moteur de sprites, modifiable.
    pub fn sprites_mut(&mut self) -> &mut SpriteRenderer {
        &mut self.sprites
    }

    /// Charge un PNG comme texture de sprite.
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::load_png_file`].
    pub fn load_png_file(
        &mut self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<crate::TextureId, RenderError> {
        self.sprites.load_png_file(&self.gpu, path)
    }

    /// Envoie une image déjà décodée au GPU (texte rastérisé, UI, images générées).
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::load_texture`].
    pub fn load_texture(
        &mut self,
        image: &crate::ImageData,
    ) -> Result<crate::TextureId, RenderError> {
        self.sprites.load_texture(&self.gpu, image)
    }

    /// Taille actuelle de la surface en pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Active (`true`, défaut) ou coupe la synchronisation verticale.
    pub fn set_vsync(&mut self, vsync: bool) {
        self.config.present_mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        self.reconfigure();
    }

    /// À appeler sur `WindowEvent::Resized`. Une taille nulle (fenêtre minimisée) est ignorée
    /// jusqu'au prochain redimensionnement valide.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.requested_size = (width, height);
        if width == 0 || height == 0 {
            return;
        }
        let max = self.gpu.max_texture_size();
        self.config.width = width.min(max);
        self.config.height = height.min(max);
        self.reconfigure();
    }

    fn reconfigure(&self) {
        if self.is_minimized() {
            return;
        }
        self.surface.configure(&self.gpu.device, &self.config);
    }

    fn is_minimized(&self) -> bool {
        self.requested_size.0 == 0 || self.requested_size.1 == 0
    }

    /// Rend et présente une image.
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si un sprite référence une texture non chargée,
    /// [`RenderError::SurfaceLost`] si la surface est perdue.
    pub fn render(
        &mut self,
        camera: &Camera2d,
        sprites: &[Sprite],
    ) -> Result<FrameStatus, RenderError> {
        if self.is_minimized() {
            return Ok(FrameStatus::Skipped);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                // On affiche quand même cette image, puis on reconfigure pour la suivante.
                let status = self.draw_and_present(frame, camera, sprites);
                self.reconfigure();
                return status;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.reconfigure();
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.recreate_surface()?;
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RenderError::SurfaceLost(
                    "erreur de validation wgpu à l'acquisition de l'image".to_owned(),
                ));
            }
        };
        self.draw_and_present(frame, camera, sprites)
    }

    fn draw_and_present(
        &mut self,
        frame: wgpu::SurfaceTexture,
        camera: &Camera2d,
        sprites: &[Sprite],
    ) -> Result<FrameStatus, RenderError> {
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.frame_encoder"),
            });
        self.sprites.draw(
            &self.gpu,
            &mut encoder,
            &view,
            (self.config.width, self.config.height),
            camera,
            sprites,
        )?;
        self.gpu.queue.submit([encoder.finish()]);
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        Ok(FrameStatus::Presented)
    }

    fn recreate_surface(&mut self) -> Result<(), RenderError> {
        self.surface = self
            .gpu
            .instance
            .create_surface(self.window.clone())
            .map_err(|e| RenderError::SurfaceLost(e.to_string()))?;
        self.reconfigure();
        Ok(())
    }
}

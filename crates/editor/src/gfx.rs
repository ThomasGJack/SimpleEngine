//! Fenêtre de l'éditeur : surface wgpu + egui (egui-winit, egui-wgpu).

use std::sync::Arc;

use anyhow::{Context, Result};
use se_render::GpuContext;
use winit::window::Window;

/// Une fenêtre du système : surface wgpu et intégration egui (contexte egui propre).
///
/// La fenêtre principale et chaque panneau détaché sur un autre écran (phase 57) en ont une ;
/// toutes partagent le même [`GpuContext`].
pub struct WindowGfx {
    /// Fenêtre.
    pub window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// Contexte egui de cette fenêtre.
    pub egui: egui::Context,
    /// Entrées winit → egui.
    pub egui_state: egui_winit::State,
    /// Rendu egui.
    pub renderer: egui_wgpu::Renderer,
}

/// GPU partagé et fenêtre principale de l'éditeur.
pub struct Gfx {
    /// Contexte GPU partagé avec le viewport et les fenêtres détachées.
    pub gpu: GpuContext,
    /// Fenêtre principale.
    pub main: WindowGfx,
}

impl Gfx {
    /// Initialise wgpu et egui pour `window`.
    ///
    /// # Errors
    /// Surface, adaptateur ou périphérique indisponible.
    pub fn new(window: Arc<Window>) -> Result<Self> {
        let instance = GpuContext::create_instance();
        let surface = instance
            .create_surface(window.clone())
            .context("création de la surface impossible")?;
        let gpu = pollster::block_on(GpuContext::from_instance(instance, Some(&surface)))?;
        let main = WindowGfx::with_surface(window, surface, &gpu)?;
        Ok(Self { gpu, main })
    }

    /// Ouvre une fenêtre de plus sur le même GPU (panneau détaché).
    ///
    /// # Errors
    /// Surface impossible à créer ou non prise en charge par le GPU.
    pub fn open_window(&self, window: Arc<Window>) -> Result<WindowGfx> {
        let surface = self
            .gpu
            .instance
            .create_surface(window.clone())
            .context("création de la surface impossible")?;
        WindowGfx::with_surface(window, surface, &self.gpu)
    }
}

impl WindowGfx {
    fn with_surface(
        window: Arc<Window>,
        surface: wgpu::Surface<'static>,
        gpu: &GpuContext,
    ) -> Result<Self> {
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .context("surface non prise en charge par le GPU")?;
        // egui attend une cible non-sRGB pour des couleurs exactes.
        let caps = surface.get_capabilities(&gpu.adapter);
        if let Some(linear) = caps.formats.iter().copied().find(|f| !f.is_srgb()) {
            config.format = linear;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        surface.configure(&gpu.device, &config);
        let egui = egui::Context::default();
        crate::theme::apply(&egui);
        let egui_state = egui_winit::State::new(
            egui.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            Some(gpu.max_texture_size() as usize),
        );
        let renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            config.format,
            egui_wgpu::RendererOptions::default(),
        );
        Ok(Self {
            window,
            surface,
            config,
            egui,
            egui_state,
            renderer,
        })
    }

    /// Redimensionne la surface.
    pub fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&gpu.device, &self.config);
    }

    /// Dessine la sortie d'egui et présente l'image.
    pub fn paint(&mut self, gpu: &GpuContext, mut output: egui::FullOutput) {
        self.egui_state
            .handle_platform_output(&self.window, std::mem::take(&mut output.platform_output));
        let ppp = output.pixels_per_point;
        let jobs = self
            .egui
            .tessellate(std::mem::take(&mut output.shapes), ppp);
        let to_free = update_textures(gpu, &mut self.renderer, &mut output.textures_delta);
        self.draw(gpu, &jobs, ppp);
        for id in &to_free {
            self.renderer.free_texture(id);
        }
    }

    fn draw(&mut self, gpu: &GpuContext, jobs: &[egui::ClippedPrimitive], ppp: f32) {
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f)
            | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&gpu.device, &self.config);
                return;
            }
            _ => return,
        };
        let view = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point: ppp,
        };
        draw_egui(gpu, &mut self.renderer, &view, jobs, &screen);
        self.window.pre_present_notify();
        gpu.queue.present(frame);
    }
}

/// Envoie au GPU les textures d'egui changées ; rend celles à libérer après le dessin.
pub(crate) fn update_textures(
    gpu: &GpuContext,
    renderer: &mut egui_wgpu::Renderer,
    delta: &mut egui::TexturesDelta,
) -> Vec<egui::TextureId> {
    for (id, deltas) in delta.set.drain() {
        for delta in &deltas {
            renderer.update_texture(&gpu.device, &gpu.queue, id, delta);
        }
    }
    delta.free.drain().collect()
}

/// Dessine l'interface dans `view`, sur le fond de l'éditeur.
pub(crate) fn draw_egui(
    gpu: &GpuContext,
    renderer: &mut egui_wgpu::Renderer,
    view: &wgpu::TextureView,
    jobs: &[egui::ClippedPrimitive],
    screen: &egui_wgpu::ScreenDescriptor,
) {
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("editor.egui"),
        });
    let extra = renderer.update_buffers(&gpu.device, &gpu.queue, &mut encoder, jobs, screen);
    {
        let bg = crate::theme::color::APP_BG;
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("editor.egui_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: f64::from(bg.r()) / 255.0,
                        g: f64::from(bg.g()) / 255.0,
                        b: f64::from(bg.b()) / 255.0,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let mut pass = pass.forget_lifetime();
        renderer.render(&mut pass, jobs, screen);
    }
    gpu.queue
        .submit(extra.into_iter().chain([encoder.finish()]));
}

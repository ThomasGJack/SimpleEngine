//! Fenêtre de l'éditeur : surface wgpu + egui (egui-winit, egui-wgpu).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use se_render::GpuContext;
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use crate::reader::ReaderLink;
use crate::shot::Shots;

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
    /// Attente de l'écran avant la dernière image (ms).
    pub surface_wait_ms: f64,
    /// Lecteur d'écran du système (phase 165).
    reader: Option<ReaderLink>,
    /// Copie des textures d'egui (police, aperçus) : egui ne les envoie qu'une fois, il faut
    /// pouvoir les redonner à un nouveau GPU (phase 120).
    textures: HashMap<egui::TextureId, egui::epaint::ImageDelta>,
}

/// Ce qui survit à une perte du GPU dans une fenêtre (phase 120).
pub struct KeptWindow {
    window: Arc<Window>,
    egui: egui::Context,
    egui_state: egui_winit::State,
    reader: Option<ReaderLink>,
    textures: HashMap<egui::TextureId, egui::epaint::ImageDelta>,
}

/// Délai pendant lequel on attend le retour du pilote.
const REOPEN_FOR: Duration = Duration::from_secs(30);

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

    /// Rouvre la fenêtre principale sur un nouveau périphérique après une perte du GPU
    /// (phase 120). Réessaie pendant 30 s : un pilote qui redémarre met une à deux secondes.
    ///
    /// # Errors
    /// Aucun GPU utilisable à la fin du délai.
    pub fn reopen(main: KeptWindow) -> Result<Self> {
        let start = Instant::now();
        let (gpu, surface) = loop {
            let instance = GpuContext::create_instance();
            let opened = instance
                .create_surface(main.window.clone())
                .context("création de la surface impossible")
                .and_then(|surface| {
                    let gpu =
                        pollster::block_on(GpuContext::from_instance(instance, Some(&surface)))?;
                    Ok((gpu, surface))
                });
            match opened {
                Ok(pair) => break pair,
                Err(e) if start.elapsed() > REOPEN_FOR => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        };
        let main = main.open(surface, &gpu)?;
        Ok(Self { gpu, main })
    }

    /// Rouvre une fenêtre détachée après une perte du GPU.
    ///
    /// # Errors
    /// Surface impossible à créer.
    pub fn reopen_window(&self, kept: KeptWindow) -> Result<WindowGfx> {
        let surface = self
            .gpu
            .instance
            .create_surface(kept.window.clone())
            .context("création de la surface impossible")?;
        kept.open(surface, &self.gpu)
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

impl KeptWindow {
    fn open(self, surface: wgpu::Surface<'static>, gpu: &GpuContext) -> Result<WindowGfx> {
        let mut gfx = WindowGfx::with_surface(self.window, surface, gpu)?;
        gfx.egui = self.egui;
        gfx.egui_state = self.egui_state;
        gfx.reader = self.reader;
        for (id, image) in &self.textures {
            gfx.renderer
                .update_texture(&gpu.device, &gpu.queue, *id, image);
        }
        gfx.textures = self.textures;
        Ok(gfx)
    }
}

/// Reporte `delta` sur la copie : image entière, ou rectangle d'une image déjà connue.
fn mirror_texture(
    textures: &mut HashMap<egui::TextureId, egui::epaint::ImageDelta>,
    id: egui::TextureId,
    delta: &egui::epaint::ImageDelta,
) {
    let Some([x0, y0]) = delta.pos else {
        textures.insert(id, delta.clone());
        return;
    };
    let Some(kept) = textures.get_mut(&id) else {
        return;
    };
    let egui::ImageData::Color(part) = &delta.image;
    let egui::ImageData::Color(whole) = &mut kept.image;
    let whole = Arc::make_mut(whole);
    let (width, part_width) = (whole.resolution()[0], part.resolution()[0]);
    if part_width == 0 || x0 + part_width > width {
        return;
    }
    for (row, pixels) in part.pixels().chunks_exact(part_width).enumerate() {
        let start = (y0 + row) * width + x0;
        if let Some(target) = whole.pixels_mut().get_mut(start..start + part_width) {
            target.copy_from_slice(pixels);
        }
    }
}

impl WindowGfx {
    /// Libère ce qui dépend du GPU et garde la fenêtre, l'état de l'interface et ses images.
    #[must_use]
    pub fn keep(self) -> KeptWindow {
        KeptWindow {
            window: self.window,
            egui: self.egui,
            egui_state: self.egui_state,
            reader: self.reader,
            textures: self.textures,
        }
    }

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
            reader: None,
            surface_wait_ms: 0.0,
            textures: HashMap::new(),
        })
    }

    /// Relie la fenêtre (créée cachée) au lecteur d'écran du système, puis la montre.
    pub fn attach_reader(&mut self, event_loop: &ActiveEventLoop) {
        self.reader = Some(ReaderLink::attach(
            event_loop,
            &self.window,
            &self.egui,
            &mut self.egui_state,
        ));
    }

    /// Entrées de l'image : fenêtre et demandes du lecteur d'écran.
    pub fn take_input(&mut self) -> egui::RawInput {
        if let Some(reader) = &self.reader {
            reader.obey(&mut self.egui_state);
        }
        self.egui_state.take_egui_input(&self.window)
    }

    /// La fenêtre attend le rafraîchissement de son écran, ou non (une autre donne le rythme).
    pub fn set_vsync(&mut self, gpu: &GpuContext, on: bool) {
        let mode = if on {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.surface.configure(&gpu.device, &self.config);
        }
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
    ///
    /// `shots` : captures de toute la fenêtre à servir au passage.
    pub fn paint(
        &mut self,
        gpu: &GpuContext,
        mut output: egui::FullOutput,
        shots: Option<&mut Shots>,
    ) {
        if let Some(update) = &mut output.platform_output.accesskit_update {
            crate::reader::name_controls(update);
        }
        self.egui_state
            .handle_platform_output(&self.window, std::mem::take(&mut output.platform_output));
        let ppp = output.pixels_per_point;
        let jobs = self
            .egui
            .tessellate(std::mem::take(&mut output.shapes), ppp);
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                mirror_texture(&mut self.textures, *id, delta);
            }
        }
        let to_free = update_textures(gpu, &mut self.renderer, &mut output.textures_delta);
        self.draw(gpu, &jobs, ppp);
        if let Some(shots) = shots.filter(|s| s.wants_window()) {
            let screen = egui_wgpu::ScreenDescriptor {
                size_in_pixels: [self.config.width, self.config.height],
                pixels_per_point: ppp,
            };
            let texture =
                window_texture(gpu, &mut self.renderer, self.config.format, &jobs, &screen);
            shots.window_drawn(gpu, &texture);
        }
        for id in &to_free {
            self.renderer.free_texture(id);
            self.textures.remove(id);
        }
    }

    fn draw(&mut self, gpu: &GpuContext, jobs: &[egui::ClippedPrimitive], ppp: f32) {
        let asked = Instant::now();
        let got = self.surface.get_current_texture();
        self.surface_wait_ms = asked.elapsed().as_secs_f64() * 1000.0;
        let frame = match got {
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

/// Image de toute une fenêtre, à copier.
pub(crate) fn window_texture(
    gpu: &GpuContext,
    renderer: &mut egui_wgpu::Renderer,
    format: wgpu::TextureFormat,
    jobs: &[egui::ClippedPrimitive],
    screen: &egui_wgpu::ScreenDescriptor,
) -> wgpu::Texture {
    let [width, height] = screen.size_in_pixels;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("editor.window_shot"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    draw_egui(gpu, renderer, &view, jobs, screen);
    texture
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
        let bg = crate::theme::color::app_bg();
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

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Color32, ColorImage, TextureId, TextureOptions, epaint::ImageDelta};

    #[test]
    fn mirror_follows_partial_updates() {
        let id = TextureId::Managed(0);
        let mut textures = HashMap::new();
        let whole = ColorImage::filled([4, 3], Color32::BLACK);
        mirror_texture(
            &mut textures,
            id,
            &ImageDelta::full(whole, TextureOptions::LINEAR),
        );
        let part = ColorImage::filled([2, 1], Color32::RED);
        mirror_texture(
            &mut textures,
            id,
            &ImageDelta::partial([1, 2], part, TextureOptions::LINEAR),
        );
        let egui::ImageData::Color(image) = &textures[&id].image;
        let red: Vec<usize> = image
            .pixels()
            .iter()
            .enumerate()
            .filter(|(_, c)| **c == Color32::RED)
            .map(|(i, _)| i)
            .collect();
        assert_eq!(red, vec![9, 10]);
    }
}

//! Compteur de performances en surimpression : FPS, millisecondes par image (moyenne et pire
//! image), GPU, résolution et préréglage de qualité, dessinés en haut à gauche de la fenêtre.
//!
//! Pensé pour filmer les démos et bancs d'essai : aucune démo n'a besoin d'être modifiée,
//! la variable d'environnement [`ENV_VAR`] suffit (`SE_FPS_OVERLAY=1`, ou un texte qui sert
//! de titre : `SE_FPS_OVERLAY="Lueur — éclairage global dynamique"`). Par le code :
//! [`crate::WindowRenderer::set_perf_overlay`] et [`crate::WindowRenderer::perf_overlay_mut`].
//!
//! Le texte est rastérisé sur le CPU (police Manrope intégrée au binaire) quatre fois par
//! seconde au plus, puis recopié tel quel par une petite passe GPU : le coût par image est
//! négligeable devant celui des scènes mesurées.

use std::time::{Duration, Instant};

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont, VariableFont};

use crate::{GpuContext, RenderError};

/// Image RGBA (sRGB, alpha non prémultiplié) du compteur rastérisé.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverlayImage {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Pixels, ligne du haut en premier.
    pub rgba: Vec<u8>,
}

/// Variable d'environnement qui active le compteur dans toute fenêtre [`crate::WindowRenderer`].
pub const ENV_VAR: &str = "SE_FPS_OVERLAY";

/// Durée de la fenêtre de mesure : FPS et ms affichés sont la moyenne sur cette durée.
const MEASURE_WINDOW: Duration = Duration::from_millis(500);

/// Intervalle minimal entre deux rastérisations du texte.
const TEXT_REFRESH: Duration = Duration::from_millis(250);

/// Police intégrée (licence OFL, `assets/fonts/OFL.txt`).
static FONT_BYTES: &[u8] = include_bytes!("../../../assets/fonts/Manrope.ttf");

/// Mesures de la dernière fenêtre de [`MEASURE_WINDOW`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PerfSample {
    /// Images par seconde (moyenne).
    pub fps: f64,
    /// Temps moyen d'une image, en millisecondes.
    pub frame_ms: f64,
    /// Pire image de la fenêtre, en millisecondes.
    pub worst_ms: f64,
}

/// Mesure du rythme d'images, indépendante du GPU (testable).
#[derive(Debug, Clone, Default)]
pub struct FrameClock {
    last: Option<Instant>,
    window_start: Option<Instant>,
    frames: u32,
    worst: Duration,
    sample: Option<PerfSample>,
}

impl FrameClock {
    /// Note une image présentée à `now`. Renvoie `true` quand une nouvelle mesure est prête.
    pub fn tick(&mut self, now: Instant) -> bool {
        let Some(last) = self.last.replace(now) else {
            self.window_start = Some(now);
            return false;
        };
        let start = *self.window_start.get_or_insert(last);
        self.frames += 1;
        self.worst = self.worst.max(now.saturating_duration_since(last));
        let elapsed = now.saturating_duration_since(start);
        if elapsed < MEASURE_WINDOW || self.frames == 0 {
            return false;
        }
        let seconds = elapsed.as_secs_f64();
        self.sample = Some(PerfSample {
            fps: f64::from(self.frames) / seconds,
            frame_ms: seconds * 1000.0 / f64::from(self.frames),
            worst_ms: self.worst.as_secs_f64() * 1000.0,
        });
        self.window_start = Some(now);
        self.frames = 0;
        self.worst = Duration::ZERO;
        true
    }

    /// Dernière mesure complète (aucune pendant la première demi-seconde).
    #[must_use]
    pub fn sample(&self) -> Option<PerfSample> {
        self.sample
    }
}

/// Nom français d'un préréglage de qualité (`low` → « Bas »…), sinon le nom tel quel.
#[must_use]
pub fn preset_label(name: &str) -> String {
    match name {
        "low" => "Bas".to_owned(),
        "medium" => "Moyen".to_owned(),
        "high" => "Élevé".to_owned(),
        "ultra" => "Ultra".to_owned(),
        other => other.to_owned(),
    }
}

/// Lignes affichées par le compteur (sans dessin, testable).
#[must_use]
pub fn overlay_lines(
    title: Option<&str>,
    sample: Option<PerfSample>,
    gpu_ms: Option<f64>,
    gpu: &str,
    size: (u32, u32),
    preset: &str,
    extra: &[String],
) -> Vec<String> {
    let mut lines = Vec::with_capacity(4 + extra.len());
    if let Some(title) = title.filter(|t| !t.trim().is_empty()) {
        lines.push(title.trim().to_owned());
    }
    lines.push(match sample {
        Some(s) => format!(
            "{:.0} FPS  ·  {:.2} ms / image  ·  pire {:.1} ms",
            s.fps, s.frame_ms, s.worst_ms
        ),
        None => "… FPS  ·  mesure en cours".to_owned(),
    });
    lines.push(match gpu_ms {
        Some(ms) => format!("GPU : {gpu}  ·  {ms:.2} ms GPU"),
        None => format!("GPU : {gpu}"),
    });
    lines.push(format!("{} × {}  ·  préréglage : {preset}", size.0, size.1));
    lines.extend(extra.iter().filter(|l| !l.is_empty()).cloned());
    lines
}

/// Rastérise `lines` (taille `size_px`) sur un fond sombre translucide.
///
/// La première ligne est en couleur d'accent si `accent_first` (titre).
#[must_use]
pub fn rasterize_lines(
    font: &FontVec,
    lines: &[String],
    size_px: f32,
    accent_first: bool,
) -> OverlayImage {
    let scale = PxScale::from(size_px.max(6.0));
    let scaled = font.as_scaled(scale);
    let line_height = (scaled.ascent() - scaled.descent() + scaled.line_gap()).ceil();
    let pad = (size_px * 0.6).ceil();
    let width_of = |text: &str| -> f32 {
        let mut w = 0.0;
        let mut previous = None;
        for c in text.chars() {
            let id = font.glyph_id(c);
            if let Some(p) = previous {
                w += scaled.kern(p, id);
            }
            w += scaled.h_advance(id);
            previous = Some(id);
        }
        w
    };
    let text_w = lines.iter().map(|l| width_of(l)).fold(0.0_f32, f32::max);
    let width = (text_w + pad * 2.0).ceil().max(1.0) as u32;
    let height = (line_height * lines.len() as f32 + pad * 2.0)
        .ceil()
        .max(1.0) as u32;

    // Fond : noir à 62 % d'opacité, coins arrondis.
    let mut rgba = vec![0_u8; (width * height * 4) as usize];
    let radius = pad;
    for y in 0..height {
        for x in 0..width {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let dx = (radius - fx).max(fx - (width as f32 - radius)).max(0.0);
            let dy = (radius - fy).max(fy - (height as f32 - radius)).max(0.0);
            let inside = (radius - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0);
            let i = ((y * width + x) * 4) as usize;
            rgba[i + 3] = (158.0 * inside) as u8;
        }
    }

    for (row, line) in lines.iter().enumerate() {
        let color: [f32; 3] = if accent_first && row == 0 {
            [1.0, 0.80, 0.35]
        } else if row == usize::from(accent_first) {
            [0.55, 1.0, 0.55]
        } else {
            [0.95, 0.95, 0.95]
        };
        let baseline = pad + line_height * row as f32 + scaled.ascent();
        let mut x = pad;
        let mut previous = None;
        for c in line.chars() {
            let id = font.glyph_id(c);
            if let Some(p) = previous {
                x += scaled.kern(p, id);
            }
            let glyph = id.with_scale_and_position(scale, ab_glyph::point(x, baseline));
            x += scaled.h_advance(id);
            previous = Some(id);
            let Some(outlined) = font.outline_glyph(glyph) else {
                continue;
            };
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i64 + i64::from(gx);
                let py = bounds.min.y as i64 + i64::from(gy);
                if px < 0 || py < 0 || px >= i64::from(width) || py >= i64::from(height) {
                    return;
                }
                let i = ((py as u32 * width + px as u32) * 4) as usize;
                let a = coverage.clamp(0.0, 1.0);
                let back_a = f32::from(rgba[i + 3]) / 255.0;
                let out_a = a + back_a * (1.0 - a);
                if out_a <= 0.0 {
                    return;
                }
                for (k, c) in color.iter().enumerate() {
                    let back = f32::from(rgba[i + k]) / 255.0;
                    let v = (c * a + back * back_a * (1.0 - a)) / out_a;
                    rgba[i + k] = (v * 255.0).round().clamp(0.0, 255.0) as u8;
                }
                rgba[i + 3] = (out_a * 255.0).round() as u8;
            });
        }
    }
    OverlayImage {
        width,
        height,
        rgba,
    }
}

/// Police du compteur (Manrope intégrée, graisse 700).
///
/// # Errors
/// [`RenderError::Readback`] si la police intégrée est illisible (binaire corrompu).
pub fn overlay_font() -> Result<FontVec, RenderError> {
    let mut font = FontVec::try_from_vec(FONT_BYTES.to_vec())
        .map_err(|e| RenderError::Readback(format!("police du compteur FPS illisible : {e}")))?;
    font.set_variation(b"wght", 700.0);
    Ok(font)
}

struct OverlayTexture {
    texture: wgpu::Texture,
    group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

struct OverlayGpu {
    format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    uniform: wgpu::Buffer,
    texture: Option<OverlayTexture>,
}

impl OverlayGpu {
    fn new(gpu: &GpuContext, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.perf_overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("perf_overlay.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.perf_overlay_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.perf_overlay_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("se_render.perf_overlay_pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.perf_overlay_uniform"),
            size: 32,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            format,
            pipeline,
            layout,
            uniform,
            texture: None,
        }
    }

    fn upload(&mut self, gpu: &GpuContext, image: &OverlayImage) {
        let reuse = self
            .texture
            .as_ref()
            .is_some_and(|t| t.width == image.width && t.height == image.height);
        if !reuse {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("se_render.perf_overlay_texture"),
                size: wgpu::Extent3d {
                    width: image.width,
                    height: image.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.perf_overlay_group"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                ],
            });
            self.texture = Some(OverlayTexture {
                texture,
                group,
                width: image.width,
                height: image.height,
            });
        }
        if let Some(t) = &self.texture {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &t.texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &image.rgba,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * image.width),
                    rows_per_image: Some(image.height),
                },
                wgpu::Extent3d {
                    width: image.width,
                    height: image.height,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
}

/// Compteur de performances en surimpression d'une fenêtre.
pub struct PerfOverlay {
    title: Option<String>,
    preset: Option<String>,
    lines: Vec<String>,
    clock: FrameClock,
    font: Option<FontVec>,
    last_text: Option<Instant>,
    gpu: Option<OverlayGpu>,
    /// Somme et nombre des temps GPU de la fenêtre de mesure en cours.
    gpu_sum: (f64, u32),
    /// Temps GPU moyen de la dernière fenêtre de mesure.
    gpu_avg: Option<f64>,
}

impl Default for PerfOverlay {
    fn default() -> Self {
        Self::new()
    }
}

impl PerfOverlay {
    /// Compteur sans titre ; préréglage déduit de la scène 3D (sinon « 2D »).
    #[must_use]
    pub fn new() -> Self {
        Self {
            title: None,
            preset: None,
            lines: Vec::new(),
            clock: FrameClock::default(),
            font: None,
            last_text: None,
            gpu: None,
            gpu_sum: (0.0, 0),
            gpu_avg: None,
        }
    }

    /// Compteur demandé par la variable [`ENV_VAR`] (`None` si absente, vide, `0` ou `off`).
    #[must_use]
    pub fn from_env() -> Option<Self> {
        let value = std::env::var(ENV_VAR).ok()?;
        Self::from_env_value(&value)
    }

    /// Interprète la valeur de [`ENV_VAR`] : `1` / `on` / `true` = activé sans titre, tout
    /// autre texte non vide = activé avec ce titre.
    #[must_use]
    pub fn from_env_value(value: &str) -> Option<Self> {
        let value = value.trim();
        match value.to_ascii_lowercase().as_str() {
            "" | "0" | "off" | "false" | "non" => None,
            "1" | "on" | "true" | "oui" => Some(Self::new()),
            _ => {
                let mut overlay = Self::new();
                overlay.set_title(Some(value.to_owned()));
                Some(overlay)
            }
        }
    }

    /// Titre affiché en première ligne (nom de la démo).
    pub fn set_title(&mut self, title: Option<String>) {
        self.title = title;
        self.last_text = None;
    }

    /// Titre courant.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Préréglage affiché à la place de celui déduit de la scène (ex. « Lueur matérielle »).
    pub fn set_preset(&mut self, preset: Option<String>) {
        self.preset = preset;
        self.last_text = None;
    }

    /// Lignes libres ajoutées sous les mesures (ex. « 1 000 000 arbres »).
    pub fn set_lines(&mut self, lines: Vec<String>) {
        self.lines = lines;
        self.last_text = None;
    }

    /// Dernière mesure (FPS, ms par image, pire image).
    #[must_use]
    pub fn sample(&self) -> Option<PerfSample> {
        self.clock.sample()
    }

    /// Note une image et dessine le compteur dans `target` (après la scène, même encodeur).
    ///
    /// `auto_preset` est le préréglage de la scène (nom anglais `low`…`ultra`, ou « 2D ») ;
    /// `gpu_ms` le temps GPU mesuré par [`crate::GpuTimer`] (phase 63) s'il est disponible.
    ///
    /// # Errors
    /// [`RenderError::Readback`] si la police intégrée est illisible.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        auto_preset: &str,
        gpu_ms: Option<f64>,
    ) -> Result<(), RenderError> {
        let now = Instant::now();
        let fresh = self.clock.tick(now);
        // Temps GPU moyenné sur la même fenêtre que les FPS (une seule image est trop bruitée).
        if let Some(ms) = gpu_ms {
            self.gpu_sum.0 += ms;
            self.gpu_sum.1 += 1;
        }
        if fresh {
            self.gpu_avg = (self.gpu_sum.1 > 0).then(|| self.gpu_sum.0 / f64::from(self.gpu_sum.1));
            self.gpu_sum = (0.0, 0);
        }
        if self.gpu.as_ref().is_none_or(|g| g.format != format) {
            self.gpu = Some(OverlayGpu::new(gpu, format));
            self.last_text = None;
        }
        let due = self
            .last_text
            .is_none_or(|t| fresh && now.saturating_duration_since(t) >= TEXT_REFRESH);
        if due {
            if self.font.is_none() {
                self.font = Some(overlay_font()?);
            }
            let info = gpu.adapter.get_info();
            let gpu_name = format!("{} ({:?})", info.name.trim(), info.backend);
            let preset = self
                .preset
                .clone()
                .unwrap_or_else(|| preset_label(auto_preset));
            let lines = overlay_lines(
                self.title.as_deref(),
                self.clock.sample(),
                self.gpu_avg,
                &gpu_name,
                size,
                &preset,
                &self.lines,
            );
            // Taille du texte proportionnelle à la hauteur : 27 px en 1080p (lisible en vidéo).
            let size_px = (size.1 as f32 / 40.0).clamp(14.0, 48.0);
            if let (Some(font), Some(g)) = (self.font.as_ref(), self.gpu.as_mut()) {
                let image = rasterize_lines(font, &lines, size_px, self.title.is_some());
                g.upload(gpu, &image);
            }
            self.last_text = Some(now);
        }
        let Some(g) = self.gpu.as_ref() else {
            return Ok(());
        };
        let Some(t) = g.texture.as_ref() else {
            return Ok(());
        };
        let margin = (size.1 as f32 / 60.0).round();
        let uniform: [f32; 8] = [
            margin,
            margin,
            t.width as f32,
            t.height as f32,
            size.0.max(1) as f32,
            size.1.max(1) as f32,
            0.0,
            0.0,
        ];
        gpu.queue
            .write_buffer(&g.uniform, 0, bytemuck::cast_slice(&uniform));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.perf_overlay_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&g.pipeline);
        pass.set_bind_group(0, &t.group, &[]);
        pass.draw(0..6, 0..1);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_measures_fps_over_half_a_second() {
        let mut clock = FrameClock::default();
        let start = Instant::now();
        assert!(!clock.tick(start));
        let mut ready = false;
        // 60 images à 10 ms, une à 25 ms.
        for i in 1..=60 {
            ready |= clock.tick(start + Duration::from_millis(10 * i));
        }
        ready |= clock.tick(start + Duration::from_millis(625));
        assert!(ready);
        let s = clock.sample().unwrap_or_default();
        assert!((s.fps - 100.0).abs() < 10.0, "fps {}", s.fps);
        assert!(s.frame_ms > 9.0 && s.frame_ms < 11.0, "ms {}", s.frame_ms);
        assert!(s.worst_ms >= 9.9, "pire {}", s.worst_ms);
    }

    #[test]
    fn env_value_enables_and_titles() {
        assert!(PerfOverlay::from_env_value("").is_none());
        assert!(PerfOverlay::from_env_value("0").is_none());
        assert!(PerfOverlay::from_env_value("off").is_none());
        let plain = PerfOverlay::from_env_value("1");
        assert!(plain.as_ref().is_some_and(|o| o.title().is_none()));
        let titled = PerfOverlay::from_env_value("Lueur — éclairage global");
        assert_eq!(
            titled.as_ref().and_then(|o| o.title()),
            Some("Lueur — éclairage global")
        );
    }

    #[test]
    fn lines_show_fps_gpu_resolution_and_preset() {
        let sample = PerfSample {
            fps: 143.4,
            frame_ms: 6.97,
            worst_ms: 9.1,
        };
        let lines = overlay_lines(
            Some("Forêt"),
            Some(sample),
            Some(1.84),
            "NVIDIA GeForce RTX 5070 Ti (Vulkan)",
            (1920, 1080),
            &preset_label("high"),
            &["1 000 000 arbres".to_owned()],
        );
        assert_eq!(lines[0], "Forêt");
        assert!(lines[1].starts_with("143 FPS"), "{}", lines[1]);
        assert!(lines[1].contains("6.97 ms"));
        assert!(lines[2].contains("RTX 5070 Ti"));
        assert!(lines[2].ends_with("1.84 ms GPU"), "{}", lines[2]);
        assert_eq!(lines[3], "1920 × 1080  ·  préréglage : Élevé");
        assert_eq!(lines[4], "1 000 000 arbres");
        let waiting = overlay_lines(None, None, None, "gpu", (1280, 720), "2D", &[]);
        assert_eq!(waiting.len(), 3);
    }

    #[test]
    fn text_is_rasterized_on_translucent_background() {
        let font = match overlay_font() {
            Ok(f) => f,
            Err(e) => panic!("{e}"),
        };
        let lines = vec!["144 FPS".to_owned(), "GPU : test".to_owned()];
        let image = rasterize_lines(&font, &lines, 20.0, false);
        assert!(image.width > 60 && image.height > 40);
        let alphas: Vec<u8> = image.rgba.iter().skip(3).step_by(4).copied().collect();
        // Fond translucide et texte opaque.
        assert!(alphas.contains(&158));
        assert!(alphas.iter().any(|&a| a > 250));
        // Coin arrondi transparent.
        assert_eq!(alphas[0], 0);
    }
}

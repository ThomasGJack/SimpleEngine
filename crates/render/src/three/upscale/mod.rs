//! Phase 24 : rendu à résolution réduite puis agrandi (FSR 1 : EASU + RCAS) et résolution
//! dynamique.
//!
//! La scène 3D est dessinée dans une image plus petite ([`Upscaling::scale`]), puis
//! agrandie à la taille de sortie. [`DynamicResolution`] ajuste l'échelle d'image en image
//! pour tenir un temps de rendu cible. Fonctionne sur tout GPU (Vulkan, DX12, Metal) : pas
//! d'extension propriétaire.

use crate::GpuContext;
use crate::three::pipelines::RenderPipeline;

/// Méthode d'agrandissement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UpscaleMode {
    /// Pas d'agrandissement : rendu à la taille de sortie.
    #[default]
    Off,
    /// Filtrage bilinéaire simple (référence, le moins coûteux).
    Bilinear,
    /// AMD FidelityFX Super Resolution 1 : EASU (agrandissement attentif aux contours) puis
    /// RCAS (affûtage adaptatif au contraste).
    Fsr1,
    /// Phase 96 : upscaling temporel maison (TAAU) : la TAA accumule les images décalées
    /// d'une scène rendue plus petite et sort directement à la taille de l'écran. Active la
    /// TAA ; plus fidèle que FSR 1 au même rapport, surtout de 50 à 67 %.
    Temporal,
}

/// Réglage de l'agrandissement pour une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Upscaling {
    pub mode: UpscaleMode,
    /// Échelle de rendu par axe (0.25 à 1) ; 0.67 ≈ « qualité » FSR, 0.5 = « performance ».
    pub scale: f32,
    /// Netteté RCAS de 0 (aucune) à 1 (maximum).
    pub sharpness: f32,
}

impl Default for Upscaling {
    fn default() -> Self {
        Self {
            mode: UpscaleMode::Off,
            scale: 1.0,
            sharpness: 0.8,
        }
    }
}

impl Upscaling {
    /// Échelle minimale acceptée.
    pub const MIN_SCALE: f32 = 0.25;

    /// Upscaling temporel (TAAU) à l'échelle donnée (phase 96).
    #[must_use]
    pub fn temporal(scale: f32) -> Self {
        Self {
            mode: UpscaleMode::Temporal,
            scale,
            ..Self::default()
        }
    }

    /// FSR 1 à l'échelle donnée.
    #[must_use]
    pub fn fsr(scale: f32) -> Self {
        Self {
            mode: UpscaleMode::Fsr1,
            scale,
            ..Self::default()
        }
    }

    /// Vrai si l'image est rendue plus petite puis agrandie.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.mode != UpscaleMode::Off && self.clamped_scale() < 0.999
    }

    fn clamped_scale(&self) -> f32 {
        if self.scale.is_finite() {
            self.scale.clamp(Self::MIN_SCALE, 1.0)
        } else {
            1.0
        }
    }

    /// Taille de rendu pour une sortie `output`.
    #[must_use]
    pub fn render_size(&self, output: (u32, u32)) -> (u32, u32) {
        if !self.is_active() {
            return output;
        }
        let s = self.clamped_scale();
        (
            ((output.0 as f32 * s).round() as u32).max(1),
            ((output.1 as f32 * s).round() as u32).max(1),
        )
    }
}

/// Résolution dynamique : ajuste l'échelle de rendu pour tenir `target_ms` par image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicResolution {
    /// Temps de rendu visé (ms), ex. 16.6 pour 60 FPS.
    pub target_ms: f32,
    pub min_scale: f32,
    pub max_scale: f32,
    /// Échelle courante.
    pub scale: f32,
    smoothed_ms: f32,
}

impl DynamicResolution {
    /// Contrôleur pour `fps` images par seconde, entre 50 % et 100 % de la résolution.
    #[must_use]
    pub fn for_fps(fps: f32) -> Self {
        Self {
            target_ms: 1000.0 / fps.max(1.0),
            min_scale: 0.5,
            max_scale: 1.0,
            scale: 1.0,
            smoothed_ms: 0.0,
        }
    }

    /// Prend le temps de la dernière image et renvoie l'échelle à utiliser pour la suivante.
    /// Le coût du rendu suit à peu près le nombre de pixels (échelle²) : on vise
    /// `échelle² × temps / échelle_actuelle² = cible`, avec une marge et un lissage pour ne
    /// pas osciller.
    pub fn update(&mut self, frame_ms: f32) -> f32 {
        if !frame_ms.is_finite() || frame_ms <= 0.0 {
            return self.scale;
        }
        self.smoothed_ms = if self.smoothed_ms <= 0.0 {
            frame_ms
        } else {
            self.smoothed_ms * 0.8 + frame_ms * 0.2
        };
        let ratio = (self.target_ms * 0.95) / self.smoothed_ms;
        let ideal = self.scale * ratio.sqrt();
        // Pas maximal de 5 % par image.
        let step = (ideal - self.scale).clamp(-0.05, 0.05);
        self.scale = (self.scale + step).clamp(self.min_scale, self.max_scale);
        self.scale
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    sizes: [f32; 4],
    options: [f32; 4],
}

struct Target {
    size: (u32, u32),
    view: wgpu::TextureView,
}

fn color_target(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    Target {
        size,
        view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
    }
}

/// Passes d'agrandissement (EASU/bilinéaire puis RCAS) et leurs images intermédiaires.
pub struct Upscaler {
    format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    easu: RenderPipeline,
    rcas: RenderPipeline,
    sampler: wgpu::Sampler,
    easu_params: wgpu::Buffer,
    rcas_params: wgpu::Buffer,
    /// Image rendue (petite).
    scene: Option<Target>,
    /// Image agrandie avant affûtage (taille de sortie).
    upscaled: Option<Target>,
}

impl Upscaler {
    /// Pipelines pour une sortie au format `format`.
    #[must_use]
    pub fn new(gpu: &GpuContext, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.fsr1"),
            source: wgpu::ShaderSource::Wgsl(include_str!("fsr1.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.fsr1_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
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
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.fsr1_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |label: &str, entry: &str| {
            crate::three::pipelines::render(
                device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("vs_full"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let params = |label: &str| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            format,
            easu: pipeline("se_render.fsr1_easu", "fs_easu"),
            rcas: pipeline("se_render.fsr1_rcas", "fs_rcas"),
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render.fsr1_sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            easu_params: params("se_render.fsr1_easu_params"),
            rcas_params: params("se_render.fsr1_rcas_params"),
            scene: None,
            upscaled: None,
        }
    }

    /// Image où dessiner la scène à la taille de rendu `size` (recréée si elle change).
    pub fn scene_target(&mut self, gpu: &GpuContext, size: (u32, u32)) -> &wgpu::TextureView {
        if self.scene.as_ref().is_some_and(|t| t.size != size) {
            self.scene = None;
        }
        let format = self.format;
        &self
            .scene
            .get_or_insert_with(|| {
                color_target(&gpu.device, "se_render.upscale_scene", size, format)
            })
            .view
    }

    /// Image de scène déjà créée par [`Self::scene_target`].
    #[must_use]
    pub fn scene_view(&self) -> Option<&wgpu::TextureView> {
        self.scene.as_ref().map(|t| &t.view)
    }

    fn pass(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (pipeline, params): (&RenderPipeline, &wgpu::Buffer),
        source: &wgpu::TextureView,
        target: &wgpu::TextureView,
    ) {
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.fsr1_group"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(source),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.fsr1_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Agrandit l'image de [`Self::scene_target`] (taille `render`) vers `target` (`output`).
    pub fn upscale(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        (render, output): ((u32, u32), (u32, u32)),
        settings: &Upscaling,
    ) {
        if self.upscaled.as_ref().is_none_or(|t| t.size != output) {
            self.upscaled = Some(color_target(
                &gpu.device,
                "se_render.upscale_output",
                output,
                self.format,
            ));
        }
        let (Some(scene), Some(upscaled)) = (&self.scene, &self.upscaled) else {
            return;
        };
        let sizes = [
            render.0 as f32,
            render.1 as f32,
            output.0 as f32,
            output.1 as f32,
        ];
        let fsr = settings.mode == UpscaleMode::Fsr1;
        let sharpness = if fsr {
            settings.sharpness.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let write = |buffer: &wgpu::Buffer, mode: f32| {
            gpu.queue.write_buffer(
                buffer,
                0,
                bytemuck::bytes_of(&Params {
                    sizes,
                    options: [sharpness, mode, 0.0, 0.0],
                }),
            );
        };
        write(&self.easu_params, if fsr { 1.0 } else { 0.0 });
        write(&self.rcas_params, 1.0);
        self.pass(
            gpu,
            encoder,
            (&self.easu, &self.easu_params),
            &scene.view,
            &upscaled.view,
        );
        self.pass(
            gpu,
            encoder,
            (&self.rcas, &self.rcas_params),
            &upscaled.view,
            target,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_size_follows_scale() {
        let off = Upscaling::default();
        assert_eq!(off.render_size((1920, 1080)), (1920, 1080));
        let fsr = Upscaling::fsr(0.5);
        assert!(fsr.is_active());
        assert_eq!(fsr.render_size((1920, 1080)), (960, 540));
        assert_eq!(Upscaling::fsr(0.01).render_size((100, 100)), (25, 25));
        assert!(!Upscaling::fsr(1.0).is_active());
        assert!(!Upscaling::fsr(f32::NAN).is_active());
    }

    #[test]
    fn dynamic_resolution_converges() {
        // Rendu simulé : 30 ms à pleine résolution, proportionnel aux pixels.
        let mut dr = DynamicResolution::for_fps(60.0);
        for _ in 0..200 {
            let ms = 30.0 * dr.scale * dr.scale;
            dr.update(ms);
        }
        let ms = 30.0 * dr.scale * dr.scale;
        assert!(
            ms <= dr.target_ms * 1.02,
            "{ms} ms à l'échelle {}",
            dr.scale
        );
        assert!(dr.scale > 0.6, "échelle trop basse : {}", dr.scale);
        // Scène légère : remonte à 100 %.
        for _ in 0..200 {
            dr.update(5.0);
        }
        assert_eq!(dr.scale, 1.0);
    }

    #[test]
    fn fsr_shader_validates() {
        let src = include_str!("fsr1.wgsl");
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    }
}

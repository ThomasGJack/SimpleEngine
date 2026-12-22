//! Phase 84 : miroir du casque VR dans une fenêtre du PC (les deux yeux côte à côte).

use std::sync::Arc;

use winit::window::Window;

use crate::{EyeImage, FrameStatus, GpuContext, RenderError};

const SHADER: &str = "
@group(0) @binding(0) var eye: texture_2d<f32>;
@group(0) @binding(1) var eye_sampler: sampler;

struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs(@builtin(vertex_index) i: u32) -> Out {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Out(vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0), uv);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    return vec4<f32>(textureSampleLevel(eye, eye_sampler, in.uv, 0.0).rgb, 1.0);
}
";

/// Fenêtre qui montre ce que voit le joueur en casque. Elle n'attend jamais la
/// synchronisation verticale de l'écran : c'est le casque qui donne le rythme.
pub struct MirrorWindow {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
}

impl MirrorWindow {
    /// Ouvre le miroir dans `window`, sur le GPU du casque.
    ///
    /// # Errors
    /// [`RenderError::CreateSurface`] ou [`RenderError::UnsupportedSurface`] : le GPU du
    /// casque ne sait pas afficher dans cette fenêtre.
    pub fn new(gpu: &GpuContext, window: Arc<Window>) -> Result<Self, RenderError> {
        let surface = gpu
            .instance
            .create_surface(window.clone())
            .map_err(|e| RenderError::CreateSurface(e.to_string()))?;
        let size = window.inner_size();
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or(RenderError::UnsupportedSurface)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        if let Some(srgb) = caps.formats.iter().copied().find(|f| f.is_srgb()) {
            config.format = srgb;
        }
        config.present_mode = wgpu::PresentMode::AutoNoVsync;
        surface.configure(&gpu.device, &config);

        let device = &gpu.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.mirror_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.mirror"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.mirror"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("se_render.mirror"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(config.format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.mirror"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Ok(Self {
            window,
            surface,
            config,
            pipeline,
            layout,
            sampler,
        })
    }

    /// Nouvelle taille de la fenêtre.
    pub fn resize(&mut self, gpu: &GpuContext, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.config.width = width;
            self.config.height = height;
            self.surface.configure(&gpu.device, &self.config);
        }
    }

    /// Affiche les deux yeux (gauche, droit) côte à côte, sans déformation.
    ///
    /// # Errors
    /// Surface perdue sans pouvoir être recréée.
    pub fn show(
        &mut self,
        gpu: &GpuContext,
        eyes: &[EyeImage; 2],
    ) -> Result<FrameStatus, RenderError> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(FrameStatus::Skipped);
        }
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&gpu.device, &self.config);
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.surface = gpu
                    .instance
                    .create_surface(self.window.clone())
                    .map_err(|e| RenderError::CreateSurface(e.to_string()))?;
                self.surface.configure(&gpu.device, &self.config);
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RenderError::SurfaceLost(
                    "erreur de validation wgpu à l'acquisition du miroir".to_owned(),
                ));
            }
        };
        let target = frame
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.mirror"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.mirror"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target,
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
            pass.set_pipeline(&self.pipeline);
            let half = self.config.width as f32 * 0.5;
            for (i, eye) in eyes.iter().enumerate() {
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.mirror"),
                    layout: &self.layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::TextureView(&eye.view),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Sampler(&self.sampler),
                        },
                    ],
                });
                let (x, y, w, h) = fit((half, self.config.height as f32), eye.size());
                pass.set_viewport(half * i as f32 + x, y, w, h, 0.0, 1.0);
                pass.set_bind_group(0, &group, &[]);
                pass.draw(0..3, 0..1);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        gpu.queue.present(frame);
        Ok(FrameStatus::Presented)
    }
}

/// Plus grand rectangle (x, y, largeur, hauteur) au rapport de `image`, centré dans `area`.
fn fit(area: (f32, f32), image: (u32, u32)) -> (f32, f32, f32, f32) {
    let (iw, ih) = (image.0.max(1) as f32, image.1.max(1) as f32);
    let scale = (area.0 / iw).min(area.1 / ih);
    let (w, h) = ((iw * scale).max(1.0), (ih * scale).max(1.0));
    ((area.0 - w) * 0.5, (area.1 - h) * 0.5, w, h)
}

#[cfg(test)]
mod tests {
    use super::fit;

    #[test]
    fn eyes_keep_their_shape_and_are_centered() {
        assert_eq!(fit((800.0, 600.0), (100, 100)), (100.0, 0.0, 600.0, 600.0));
        assert_eq!(fit((400.0, 600.0), (100, 100)), (0.0, 100.0, 400.0, 400.0));
    }
}

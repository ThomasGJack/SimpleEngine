//! Pipelines des volumes : simulation, éclairage, affichage.

use super::super::effects::effect_pipeline;
use super::super::pipelines;
use super::super::vitrail::oit_pipeline;
use super::gas;
use crate::GpuContext;
use crate::three::pipelines::{ComputePipeline, RenderPipeline};

/// Taille d'un emplacement d'uniforme (un pas de simulation).
pub(super) const SLOT: u64 = 512;

/// `ViewParams` de `draw.wgsl`.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ViewUniform {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) inv_view_proj: [[f32; 4]; 4],
    pub(super) eye: [f32; 4],
    pub(super) sun_dir: [f32; 4],
    pub(super) sun_color: [f32; 4],
    pub(super) target_size: [f32; 4],
}

/// Étapes de la simulation.
pub(super) struct SimPipelines {
    pub(super) init: ComputePipeline,
    pub(super) inherit: ComputePipeline,
    pub(super) settle: ComputePipeline,
    pub(super) obstacles: ComputePipeline,
    pub(super) force: ComputePipeline,
    pub(super) divergence: ComputePipeline,
    pub(super) red: ComputePipeline,
    pub(super) black: ComputePipeline,
    pub(super) project: ComputePipeline,
    pub(super) advect: ComputePipeline,
    pub(super) correct: ComputePipeline,
    pub(super) total_before: ComputePipeline,
    pub(super) total_after: ComputePipeline,
    pub(super) total_ratio: ComputePipeline,
    pub(super) reduce: ComputePipeline,
    pub(super) light: ComputePipeline,
}

pub(super) struct Pipelines {
    pub(super) sim: SimPipelines,
    /// Module du relevé d'un feu, compilé au premier essai.
    profile_module: wgpu::ShaderModule,
    pub(super) data_layout: wgpu::BindGroupLayout,
    pub(super) grid_layout: wgpu::BindGroupLayout,
    pub(super) light_layout: wgpu::BindGroupLayout,
    pub(super) draw_layout: wgpu::BindGroupLayout,
    depth_layout: wgpu::BindGroupLayout,
    draw_module: wgpu::ShaderModule,
    draw_pipeline_layout: wgpu::PipelineLayout,
    /// Volumes parcourus en demi-résolution, sans verre ni particules dans l'image.
    pub(super) half: RenderPipeline,
    pub(super) half_target: Option<HalfTarget>,
    join_layout: wgpu::BindGroupLayout,
    join_pipeline_layout: wgpu::PipelineLayout,
    direct: Vec<(u32, Direct)>,
    pub(super) oit: RenderPipeline,
    pub(super) depth_group: Option<wgpu::BindGroup>,
    pub(super) view: wgpu::Buffer,
    pub(super) planck: wgpu::Buffer,
    pub(super) linear: wgpu::Sampler,
    pub(super) shadow: wgpu::Sampler,
}

/// Image des volumes en demi-résolution.
pub(super) struct HalfTarget {
    pub(super) view: wgpu::TextureView,
    size: (u32, u32),
    /// Profondeur de la scène et cette image, lues pour la remettre à la taille de l'image.
    pub(super) group: wgpu::BindGroup,
}

/// Pose de l'image en demi-résolution sur la scène.
pub(super) struct Direct {
    pub(super) join: RenderPipeline,
    /// Rayons des pixels au bord des objets.
    pub(super) edge: RenderPipeline,
}

/// Couleur déjà multipliée par l'opacité.
fn over() -> wgpu::BlendState {
    let premultiplied = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    };
    wgpu::BlendState {
        color: premultiplied,
        alpha: premultiplied,
    }
}

/// Sources WGSL des volumes (validées hors GPU par un test).
pub(crate) fn sources() -> [(&'static str, String); 4] {
    let common = include_str!("common.wgsl");
    let emission = include_str!("emission.wgsl");
    let sim = include_str!("sim.wgsl").replacen(
        "//#obstacles",
        include_str!("../effects/obstacles.wgsl"),
        1,
    );
    let draw = include_str!("draw.wgsl");
    [
        ("volume_sim", format!("{common}\n{sim}\n{emission}")),
        (
            "volume_light",
            format!(
                "{common}\n{sim}\n{emission}\n{}\n{}",
                super::super::effects::lights_source(),
                include_str!("light.wgsl")
            ),
        ),
        (
            "volume_profile",
            format!(
                "{common}\n{sim}\n{emission}\n{}",
                include_str!("profile.wgsl")
            ),
        ),
        (
            "volume_draw",
            format!(
                "{common}\n{emission}\n{draw}\n{}\n{}",
                include_str!("../vitrail/oit.wgsl"),
                include_str!("draw_oit.wgsl")
            ),
        ),
    ]
}

fn entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

fn uniform(dynamic: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: dynamic,
        min_binding_size: None,
    }
}

fn storage(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn texture(
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type,
        view_dimension,
        multisampled: false,
    }
}

fn storage_3d() -> wgpu::BindingType {
    wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format: wgpu::TextureFormat::Rgba16Float,
        view_dimension: wgpu::TextureViewDimension::D3,
    }
}

impl Pipelines {
    #[allow(clippy::too_many_lines)]
    pub(super) fn new(gpu: &GpuContext, glass_layout: &wgpu::BindGroupLayout) -> Self {
        use wgpu::ShaderStages as S;
        let device = &gpu.device;
        let [sim, light, profile, draw] = sources().map(|(name, source)| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(name),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            })
        });
        let layout = |label: &str, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let volume = texture(
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D3,
        );
        let depth_array = texture(
            wgpu::TextureSampleType::Depth,
            wgpu::TextureViewDimension::D2Array,
        );
        let filtering = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let data_layout = layout(
            "se_render.volume_data",
            &[
                entry(0, S::COMPUTE, uniform(true)),
                entry(1, S::COMPUTE, filtering),
                entry(2, S::COMPUTE, storage(false)),
                entry(3, S::COMPUTE, storage(false)),
                entry(4, S::COMPUTE, storage(false)),
                entry(5, S::COMPUTE, storage(true)),
                entry(6, S::COMPUTE, storage(false)),
                entry(7, S::COMPUTE, uniform(false)),
                entry(8, S::COMPUTE, storage(false)),
            ],
        );
        let grid_layout = layout(
            "se_render.volume_grid",
            &[
                entry(0, S::COMPUTE, volume),
                entry(1, S::COMPUTE, volume),
                entry(2, S::COMPUTE, volume),
                entry(3, S::COMPUTE, storage_3d()),
                entry(4, S::COMPUTE, storage_3d()),
                entry(5, S::COMPUTE, volume),
            ],
        );
        let light_layout = layout(
            "se_render.volume_light",
            &[
                entry(0, S::COMPUTE, uniform(false)),
                entry(1, S::COMPUTE, depth_array),
                entry(2, S::COMPUTE, depth_array),
                entry(
                    3,
                    S::COMPUTE,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
                entry(4, S::COMPUTE, storage_3d()),
                entry(5, S::COMPUTE, storage(false)),
            ],
        );
        let draw_layout = layout(
            "se_render.volume_draw",
            &[
                entry(0, S::VERTEX_FRAGMENT, uniform(false)),
                entry(1, S::VERTEX_FRAGMENT, uniform(false)),
                entry(2, S::FRAGMENT, uniform(false)),
                entry(3, S::FRAGMENT, filtering),
                entry(4, S::FRAGMENT, volume),
                entry(5, S::FRAGMENT, volume),
                entry(6, S::FRAGMENT, volume),
                entry(7, S::VERTEX_FRAGMENT, storage(true)),
            ],
        );
        let depth_layout = layout(
            "se_render.volume_depth",
            &[entry(
                0,
                S::FRAGMENT,
                texture(
                    wgpu::TextureSampleType::Float { filterable: false },
                    wgpu::TextureViewDimension::D2,
                ),
            )],
        );
        let flat = |filterable| {
            texture(
                wgpu::TextureSampleType::Float { filterable },
                wgpu::TextureViewDimension::D2,
            )
        };
        let join_layout = layout(
            "se_render.volume_join",
            &[
                entry(0, S::FRAGMENT, flat(false)),
                entry(1, S::FRAGMENT, flat(true)),
            ],
        );
        let pipeline_layout = |label: &str, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let sim_layout = pipeline_layout(
            "se_render.volume_sim",
            &[Some(&data_layout), Some(&grid_layout)],
        );
        let light_pipeline_layout = pipeline_layout(
            "se_render.volume_light",
            &[Some(&data_layout), Some(&grid_layout), Some(&light_layout)],
        );
        let draw_pipeline_layout = pipeline_layout(
            "se_render.volume_draw",
            &[Some(&draw_layout), Some(&depth_layout)],
        );
        let join_pipeline_layout = pipeline_layout(
            "se_render.volume_join",
            &[Some(&draw_layout), Some(&join_layout)],
        );
        let half = effect_pipeline(
            device,
            ("se_render.volume_half", &draw_pipeline_layout),
            (&draw, "vs_volume", "fs_volume_half"),
            None,
            Some(over()),
            // Faces arrière : le volume reste visible quand la caméra est dedans.
            Some(wgpu::Face::Front),
            super::super::post::HDR_FORMAT,
            None,
        );
        let oit_layout = pipeline_layout(
            "se_render.volume_oit",
            &[Some(&draw_layout), Some(&depth_layout), Some(glass_layout)],
        );
        let compute = |module: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, entry: &str| {
            pipelines::compute(
                device,
                &wgpu::ComputePipelineDescriptor {
                    label: Some(entry),
                    layout: Some(layout),
                    module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                },
            )
        };
        let step = |entry: &str| compute(&sim, &sim_layout, entry);
        let sim_pipelines = SimPipelines {
            init: step("cs_init"),
            inherit: step("cs_inherit"),
            settle: step("cs_settle"),
            obstacles: step("cs_obstacles"),
            force: step("cs_force"),
            divergence: step("cs_divergence"),
            red: step("cs_pressure_red"),
            black: step("cs_pressure_black"),
            project: step("cs_project"),
            advect: step("cs_advect"),
            correct: step("cs_correct"),
            total_before: step("cs_total_before"),
            total_after: step("cs_total_after"),
            total_ratio: step("cs_total_ratio"),
            reduce: step("cs_reduce"),
            light: compute(&light, &light_pipeline_layout, "cs_light"),
        };
        let oit = oit_pipeline(
            device,
            "se_render.volume_oit",
            &oit_layout,
            (&draw, "vs_volume", "fs_volume_oit"),
            Some(wgpu::Face::Front),
        );
        let planck = gas::planck_table();
        let buffer = |label: &str, size: u64| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let planck_buffer = buffer("se_render.planck", std::mem::size_of_val(&planck) as u64);
        gpu.queue
            .write_buffer(&planck_buffer, 0, bytemuck::cast_slice(&planck));
        let linear = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.volume_linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let shadow = super::super::effects::medium_shadow_sampler(device);
        let mut out = Self {
            sim: sim_pipelines,
            profile_module: profile,
            data_layout,
            grid_layout,
            light_layout,
            draw_layout,
            depth_layout,
            draw_module: draw,
            draw_pipeline_layout,
            half,
            half_target: None,
            join_layout,
            join_pipeline_layout,
            direct: Vec::new(),
            oit,
            depth_group: None,
            view: buffer(
                "se_render.volume_view",
                std::mem::size_of::<ViewUniform>() as u64,
            ),
            planck: planck_buffer,
            linear,
            shadow,
        };
        out.ensure_samples(device, 1);
        out
    }

    /// Relevé d'un feu : son calcul, et le groupe qui range les lignes dans `trace`.
    pub(super) fn profile(
        &self,
        gpu: &GpuContext,
        trace: &wgpu::Buffer,
    ) -> (ComputePipeline, wgpu::BindGroup) {
        let device = &gpu.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.volume_profile"),
            entries: &[entry(0, wgpu::ShaderStages::COMPUTE, storage(false))],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.volume_profile"),
            bind_group_layouts: &[
                Some(&self.data_layout),
                Some(&self.grid_layout),
                Some(&layout),
            ],
            immediate_size: 0,
        });
        let pipeline = pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("cs_profile"),
                layout: Some(&pipeline_layout),
                module: &self.profile_module,
                entry_point: Some("cs_profile"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_profile"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: trace.as_entire_binding(),
            }],
        });
        (pipeline, group)
    }

    /// Textures lues et écrites par une étape de la simulation.
    pub(super) fn grid_group(
        &self,
        gpu: &GpuContext,
        views: [&wgpu::TextureView; 6],
    ) -> wgpu::BindGroup {
        let entries: Vec<_> = views
            .iter()
            .enumerate()
            .map(|(i, v)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: wgpu::BindingResource::TextureView(v),
            })
            .collect();
        gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_grid"),
            layout: &self.grid_layout,
            entries: &entries,
        })
    }

    pub(super) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if self.direct.iter().any(|(s, _)| *s == samples) {
            return;
        }
        let pipeline = |label: &str, layout, vs, fs, cull| {
            effect_pipeline(
                device,
                (label, layout),
                (&self.draw_module, vs, fs),
                Some(super::super::effects::read_depth(
                    wgpu::CompareFunction::Always,
                )),
                Some(over()),
                cull,
                super::super::post::HDR_FORMAT,
                Some(samples),
            )
        };
        let direct = Direct {
            join: pipeline(
                "se_render.volume_join",
                &self.join_pipeline_layout,
                "vs_join",
                "fs_join",
                None,
            ),
            edge: pipeline(
                "se_render.volume_edge",
                &self.draw_pipeline_layout,
                "vs_volume",
                "fs_volume_edge",
                Some(wgpu::Face::Front),
            ),
        };
        self.direct.push((samples, direct));
    }

    pub(super) fn direct(&self, samples: u32) -> Option<&Direct> {
        self.direct
            .iter()
            .find(|(s, _)| *s == samples)
            .map(|(_, p)| p)
    }

    pub(super) fn write_view(
        &mut self,
        gpu: &GpuContext,
        view: &ViewUniform,
        depth: &wgpu::TextureView,
        size: (u32, u32),
    ) {
        gpu.queue
            .write_buffer(&self.view, 0, bytemuck::bytes_of(view));
        self.depth_group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_depth"),
            layout: &self.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        }));
        let half = (size.0.div_ceil(2), size.1.div_ceil(2));
        let view = match self.half_target.take() {
            Some(target) if target.size == half => target.view,
            _ => gpu
                .device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("se_render.volume_half"),
                    size: wgpu::Extent3d {
                        width: half.0,
                        height: half.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: super::super::post::HDR_FORMAT,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default()),
        };
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.volume_join"),
            layout: &self.join_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(depth),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
            ],
        });
        self.half_target = Some(HalfTarget {
            view,
            size: half,
            group,
        });
    }
}

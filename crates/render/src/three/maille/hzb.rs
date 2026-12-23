//! Maille : pyramide de profondeur (HZB) de l'image précédente, pour éliminer les nœuds et
//! clusters cachés derrière ce qui a déjà été dessiné (forêts denses, phase 73).
//!
//! La pyramide est construite juste après la passe principale, à partir de la profondeur de
//! la scène, et sert à l'image suivante avec la matrice de vue de l'image où elle a été faite :
//! un objet immobile est testé là où il était. Un objet qui sort de derrière un autre apparaît
//! donc avec une image de retard ; la pyramide est invalidée dès que la scène Maille change.

use crate::three::pipelines::ComputePipeline;

/// Format de chaque niveau.
const HZB_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

/// Niveaux de la pyramide pour une taille de profondeur donnée.
struct Levels {
    /// Taille de la profondeur source.
    source: (u32, u32),
    /// Une vue par niveau.
    mips: Vec<wgpu::TextureView>,
    /// Niveau i - 1 → niveau i (i ≥ 1).
    down: Vec<wgpu::BindGroup>,
    /// Groupe du parcours (groupe 1).
    cull_group: wgpu::BindGroup,
}

/// Construction et lecture de la pyramide.
pub(super) struct Hzb {
    depth_layout: wgpu::BindGroupLayout,
    float_layout: wgpu::BindGroupLayout,
    /// Groupe 1 du parcours : la pyramide.
    pub(super) cull_layout: wgpu::BindGroupLayout,
    first_depth: ComputePipeline,
    first_float: ComputePipeline,
    /// Groupe du parcours sans pyramide (texture 1×1).
    dummy_group: wgpu::BindGroup,
    levels: Option<Levels>,
    /// La pyramide décrit la scène actuelle (faux après un changement de modèles).
    valid: bool,
    /// Matrice de vue-projection de l'image qui a produit la pyramide.
    pub(super) view_proj: glam::Mat4,
}

fn source_entry(sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn reduce_layout(
    device: &wgpu::Device,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.maille_hzb_layout"),
        entries: &[
            source_entry(sample_type),
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: HZB_FORMAT,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            },
        ],
    })
}

fn reduce_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    src_type: &str,
    load: &str,
) -> ComputePipeline {
    let source = include_str!("hzb.wgsl")
        .replace("SRC_TYPE", src_type)
        .replace("LOAD", load);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("se_render.maille_hzb"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("se_render.maille_hzb_pipeline_layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    crate::three::pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some("se_render.maille_hzb_reduce"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("reduce_main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    )
}

fn hzb_texture(device: &wgpu::Device, size: (u32, u32), mips: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.maille_hzb"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: HZB_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn cull_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.maille_hzb_cull_group"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(view),
        }],
    })
}

impl Hzb {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let depth_layout = reduce_layout(device, wgpu::TextureSampleType::Depth);
        let float_layout = reduce_layout(device, float);
        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.maille_hzb_cull_layout"),
            entries: &[source_entry(float)],
        });
        let load = "textureLoad(src, vec2<u32>(x, y), 0)";
        let first_depth = reduce_pipeline(device, &depth_layout, "texture_depth_2d", load);
        let first_float = reduce_pipeline(
            device,
            &float_layout,
            "texture_2d<f32>",
            "textureLoad(src, vec2<u32>(x, y), 0).x",
        );
        let dummy = hzb_texture(device, (1, 1), 1);
        let dummy_group = cull_group(
            device,
            &cull_layout,
            &dummy.create_view(&wgpu::TextureViewDescriptor::default()),
        );
        Self {
            depth_layout,
            float_layout,
            cull_layout,
            first_depth,
            first_float,
            dummy_group,
            levels: None,
            valid: false,
            view_proj: glam::Mat4::IDENTITY,
        }
    }

    /// La scène a changé : la pyramide n'est plus fiable jusqu'à la prochaine construction.
    pub(super) fn invalidate(&mut self) {
        self.valid = false;
    }

    /// Groupe du parcours et nombre de niveaux utilisables (0 = pas d'élimination).
    pub(super) fn cull_binding(&self) -> (&wgpu::BindGroup, u32) {
        match &self.levels {
            Some(levels) if self.valid => (&levels.cull_group, levels.mips.len() as u32),
            _ => (&self.dummy_group, 0),
        }
    }

    /// Construit la pyramide depuis `depth` (profondeur de la passe principale : texture de
    /// profondeur, ou copie R32Float si `float`), vue avec `view_proj`.
    pub(super) fn build(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        (depth, float, source): (&wgpu::TextureView, bool, (u32, u32)),
        view_proj: glam::Mat4,
    ) {
        if self.levels.as_ref().map(|l| l.source) != Some(source) {
            let size = (source.0.div_ceil(2).max(1), source.1.div_ceil(2).max(1));
            let mips = 32 - size.0.max(size.1).leading_zeros();
            let texture = hzb_texture(device, size, mips);
            let mips: Vec<wgpu::TextureView> = (0..mips)
                .map(|level| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            let down = (1..mips.len())
                .map(|i| self.reduce_group(device, &self.float_layout, &mips[i - 1], &mips[i]))
                .collect();
            let full = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let cull_group = cull_group(device, &self.cull_layout, &full);
            self.levels = Some(Levels {
                source,
                mips,
                down,
                cull_group,
            });
        }
        let Some(levels) = &self.levels else {
            return;
        };
        let (layout, first) = if float {
            (&self.float_layout, &self.first_float)
        } else {
            (&self.depth_layout, &self.first_depth)
        };
        let first_group = self.reduce_group(device, layout, depth, &levels.mips[0]);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.maille_hzb_pass"),
            timestamp_writes: None,
        });
        let mut size = (source.0.div_ceil(2).max(1), source.1.div_ceil(2).max(1));
        pass.set_pipeline(first);
        pass.set_bind_group(0, &first_group, &[]);
        pass.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
        pass.set_pipeline(&self.first_float);
        for group in &levels.down {
            size = (size.0.div_ceil(2).max(1), size.1.div_ceil(2).max(1));
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(size.0.div_ceil(8), size.1.div_ceil(8), 1);
        }
        drop(pass);
        self.view_proj = view_proj;
        self.valid = true;
    }

    fn reduce_group(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        src: &wgpu::TextureView,
        dst: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.maille_hzb_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(dst),
                },
            ],
        })
    }
}

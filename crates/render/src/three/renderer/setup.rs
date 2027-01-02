//! Création du moteur de rendu et préparation des pipelines.

use super::*;
use crate::three::brdf::FLESH_WGSL;
use crate::three::caustics::{CausticScreen, WATER_ROWS};
use crate::three::lamp_grid::LampGrid;
use crate::three::panes::MOST_PANES;
use crate::three::pipelines::both;
use crate::three::raytrace::{MEMORY_ROWS, ShadowMemory};

/// Biais des cartes d'ombre.
pub(super) const SHADOW_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: 2,
    slope_scale: 2.0,
    clamp: 0.0,
};

/// Liaisons du groupe 1 : la matière et ses quatre images.
pub(super) fn material_entries() -> [wgpu::BindGroupLayoutEntry; 6] {
    [
        uniform_entry(0, wgpu::ShaderStages::FRAGMENT),
        material_map_entry(1),
        sampler_entry(2, wgpu::SamplerBindingType::Filtering),
        // Relief, surface (occlusion, rugosité, métal) et émission des modèles glTF.
        material_map_entry(3),
        material_map_entry(4),
        material_map_entry(5),
    ]
}

fn material_map_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    texture_entry(
        binding,
        wgpu::TextureSampleType::Float { filterable: true },
        wgpu::TextureViewDimension::D2,
    )
}

impl Renderer3d {
    /// Comme [`Self::new`], sur le tas : le moteur pèse des dizaines de kilo-octets, et le déplacer
    /// de fonction en fonction remplirait la pile du fil principal (1 Mo sous Windows).
    ///
    /// # Errors
    /// Voir [`Self::new`].
    #[inline(never)]
    pub fn boxed(
        gpu: &GpuContext,
        target_format: wgpu::TextureFormat,
    ) -> Result<Box<Self>, RenderError> {
        Self::new(gpu, target_format).map(Box::new)
    }

    /// Crée les pipelines pour une cible de couleur au format `target_format`.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] seulement si le GPU ne peut pas créer une texture 1×1
    /// (ne devrait jamais arriver).
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Result<Self, RenderError> {
        let device = &gpu.device;
        let shader = pbr_module(device, "se_render.pbr_shader", None);
        let shadow_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.shadow_shader"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../shadow.wgsl")
                    .replacen("//#flesh", FLESH_WGSL, 1)
                    .into(),
            ),
        });

        let gi_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.gi_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../gi.wgsl").into()),
        });
        let env_mip_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.env_mip_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../env_mip.wgsl").into()),
        });
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.scene3d_layout"),
            entries: &scene_entries(),
        });
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.material_layout"),
            entries: &material_entries(),
        });
        let morph_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.morph_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
                storage_entry(1),
            ],
        });
        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.shadow_layout"),
            entries: &[
                dynamic_entry(0, wgpu::ShaderStages::VERTEX, 64),
                storage_entry(1),
                storage_entry(2),
                storage_entry(3),
            ],
        });
        let gi_project_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.gi_project_layout"),
            entries: &[
                dynamic_entry(0, wgpu::ShaderStages::FRAGMENT, 16),
                texture_entry(
                    1,
                    wgpu::TextureSampleType::Float { filterable: false },
                    wgpu::TextureViewDimension::D2Array,
                ),
                texture_entry(
                    2,
                    wgpu::TextureSampleType::Depth,
                    wgpu::TextureViewDimension::D2Array,
                ),
            ],
        });
        let env_mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.env_mip_layout"),
            entries: &[
                texture_entry(
                    0,
                    wgpu::TextureSampleType::Float { filterable: true },
                    wgpu::TextureViewDimension::D2,
                ),
                sampler_entry(1, wgpu::SamplerBindingType::Filtering),
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.pbr_pipeline_layout"),
            bind_group_layouts: &[Some(&scene_layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let morph_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.pbr_morph_pipeline_layout"),
                bind_group_layouts: &[
                    Some(&scene_layout),
                    Some(&material_layout),
                    Some(&morph_layout),
                ],
                immediate_size: 0,
            });
        let vitrail = crate::three::vitrail::Vitrail::new(device);
        let glass_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.pbr_glass_pipeline_layout"),
                bind_group_layouts: &[
                    Some(&scene_layout),
                    Some(&material_layout),
                    Some(vitrail.glass_layout()),
                ],
                immediate_size: 0,
            });
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.shadow_pipeline_layout"),
                bind_group_layouts: &[Some(&shadow_layout)],
                immediate_size: 0,
            });
        let shadow_pipeline = make_pipeline(
            device,
            "se_render.shadow_pipeline",
            &shadow_pipeline_layout,
            (&shadow_shader, "vs_shadow"),
            (false, 1),
            None,
            (SHADOW_BIAS, true, None),
        );
        let skinned_shadow_pipeline = make_pipeline(
            device,
            "se_render.shadow_skinned_pipeline",
            &shadow_pipeline_layout,
            (&shadow_shader, "vs_shadow_skinned"),
            (true, 1),
            None,
            (SHADOW_BIAS, true, None),
        );
        let morph_shadow_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.shadow_morph_layout"),
            bind_group_layouts: &[Some(&shadow_layout), Some(&morph_layout)],
            immediate_size: 0,
        });
        let morph_shadow_pipelines = [
            ("vs_shadow_morph", false),
            ("vs_shadow_morph_skinned", true),
        ]
        .map(|(entry, skinned)| {
            make_pipeline(
                device,
                "se_render.shadow_morph",
                &morph_shadow_layout,
                (&shadow_shader, entry),
                (skinned, 1),
                None,
                (SHADOW_BIAS, true, None),
            )
        });
        // Teinte du soleil : produit des faces traversées, profondeur de la plus proche du soleil.
        let sun_tint_target = [Some(wgpu::ColorTargetState {
            format: SUN_TINT_FORMAT,
            blend: Some(wgpu::BlendState {
                color: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::Dst,
                    dst_factor: wgpu::BlendFactor::Zero,
                    operation: wgpu::BlendOperation::Add,
                },
                alpha: wgpu::BlendComponent {
                    src_factor: wgpu::BlendFactor::One,
                    dst_factor: wgpu::BlendFactor::One,
                    operation: wgpu::BlendOperation::Min,
                },
            }),
            write_mask: wgpu::ColorWrites::ALL,
        })];
        let sun_tint_pipelines = ["vs_tint", "vs_tint_skinned"].map(|entry| {
            let skinned = entry.ends_with("skinned");
            crate::three::pipelines::render(
                device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some("se_render.sun_tint_pipeline"),
                    layout: Some(&shadow_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shadow_shader,
                        entry_point: Some(entry),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &vertex_buffers(skinned, false),
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: wgpu::MultisampleState::default(),
                    fragment: Some(wgpu::FragmentState {
                        module: &shadow_shader,
                        entry_point: Some("fs_tint"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &sun_tint_target,
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        });
        let shadow_wipes = [
            (None, Some(wgpu::CompareFunction::Always)),
            (Some(SUN_TINT_FORMAT), None),
        ]
        .map(|(color, depth)| {
            let target = [color.map(|format| wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })];
            crate::three::pipelines::render(
                device,
                &wgpu::RenderPipelineDescriptor {
                    label: Some("se_render.shadow_wipe"),
                    layout: Some(&shadow_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &shadow_shader,
                        entry_point: Some("vs_wipe"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        buffers: &[],
                    },
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: depth.map(|compare| wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(compare),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    fragment: color.map(|_| wgpu::FragmentState {
                        module: &shadow_shader,
                        entry_point: Some("fs_wipe"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &target,
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        });
        // Hystérésis : nouvelle valeur × (1 − h) + ancienne × h, h = constante de mélange.
        let hysteresis = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::OneMinusConstant,
            dst_factor: wgpu::BlendFactor::Constant,
            operation: wgpu::BlendOperation::Add,
        };
        let gi_project = fullscreen_pipeline(
            device,
            "se_render.gi_project",
            &gi_project_layout,
            (&gi_shader, "fs_project"),
            wgpu::ColorTargetState {
                format: SH_FORMAT,
                blend: Some(wgpu::BlendState {
                    color: hysteresis,
                    alpha: hysteresis,
                }),
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let env_mip = fullscreen_pipeline(
            device,
            "se_render.env_mip",
            &env_mip_layout,
            (&env_mip_shader, "fs_downsample"),
            wgpu::ColorTargetState {
                format: HDR_FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
        );
        let view_buffer = slot_buffer(device, "se_render.views3d", VIEW_SLOTS);
        // Avec la pré-passe des occulteurs (phase 93), l'abri et les morceaux de cascades.
        let shadow_buffer = slot_buffer(device, "se_render.shadow_views", ALL_SHADOW_SLOTS);
        let gi_params = slot_buffer(device, "se_render.gi_params", MAX_GI_PROBES / GI_CHUNK);
        let lights_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.lights3d"),
            size: std::mem::size_of::<LightsUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sun_shadows = DepthArray::new(device, SUN_SHADOWS, 1, 1);
        let sun_tint = TintArray::new(device, 1, 1);
        let point_shadows = DepthArray::new(device, POINT_SHADOWS, 1, 6);
        let cover = CoverMap::new(device);
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.shadow_sampler"),
            // Les cartes du soleil se referment sur elles-mêmes (`sun_map_uv`).
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.env_sampler"),
            // La carte des vitres teintées se referme sur elle-même, comme celles des ombres.
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let (sh_texture, sh_view) = sh_texture(device);
        let (dummy_cube_texture, dummy_cube) = dummy_cube(device);
        let joints = joint_buffer(device, 1);
        let override_capacity = 64;
        let overrides = override_buffer(device, override_capacity);
        let morph_weight_capacity = 1024;
        let morph_weights = weight_buffer(device, morph_weight_capacity);
        let clouds = CloudRenderer::new(gpu);
        // Phase 151 : chaque famille de pipelines se crée sur son cœur.
        let wind = WindBuffer::new(device);
        let variant = PbrVariant {
            samples: 1,
            layers_and_style: false,
            detail: false,
            living: false,
            relief: false,
        };
        let ray_traced = || {
            let support = gpu.ray_tracing();
            support.ray_query.then(|| {
                let mut entries = scene_entries();
                for binding in [RT_TLAS_BINDING, RT_TLAS_MOVING_BINDING] {
                    entries.push(wgpu::BindGroupLayoutEntry {
                        binding,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::AccelerationStructure {
                            vertex_return: false,
                        },
                        count: None,
                    });
                }
                entries.push(storage_entry_for(
                    RT_MATERIALS_BINDING,
                    wgpu::ShaderStages::FRAGMENT,
                ));
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: RT_SHADOW_PARAMS_BINDING,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                });
                entries.push(wgpu::BindGroupLayoutEntry {
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ..texture_entry(
                        RT_GLASS_BINDING,
                        wgpu::TextureSampleType::Float { filterable: false },
                        wgpu::TextureViewDimension::D2,
                    )
                });
                entries.push(wgpu::BindGroupLayoutEntry {
                    binding: RT_SHADOW_NOTES_BINDING,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                });
                let rt_scene = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("se_render.scene3d_rt_layout"),
                    entries: &entries,
                });
                let layout = |label: &str, group2: Option<&wgpu::BindGroupLayout>| {
                    let mut groups = vec![Some(&rt_scene), Some(&material_layout)];
                    if let Some(g) = group2 {
                        groups.push(Some(g));
                    }
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &groups,
                        immediate_size: 0,
                    })
                };
                let plain = layout("se_render.pbr_rt_layout", None);
                let morph = layout("se_render.pbr_rt_morph_layout", Some(&morph_layout));
                let glass = layout(
                    "se_render.pbr_rt_glass_layout",
                    Some(vitrail.glass_layout()),
                );
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("se_render.pbr_rt_shader"),
                    source: wgpu::ShaderSource::Wgsl(
                        noted_source(ShadowMemory::possible(device)).into(),
                    ),
                });
                RtState {
                    tracer: RayTracer::new(device.clone(), support.vertex_return),
                    module,
                    layouts: (plain, morph, glass),
                    pipelines: Vec::new(),
                    pane_pipelines: Vec::new(),
                    scene_layout: rt_scene,
                    reference: None,
                    programs: TracePrograms::new(device, DEPTH_FORMAT),
                    sky: SkyTable::new(device),
                    hybrid: HybridTracer::new(gpu, support.vertex_return, HDR_FORMAT),
                    lamp_grid: LampGrid::default(),
                    light: None,
                    caustics: None,
                    glass: crate::three::raytrace::GlassMirror::new(device),
                    glass_front: rays::glass_front_pipelines(device, &pipeline_layout, &shader),
                    shadow_params: device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("se_render.rt_shadow_params"),
                        size: (4 + WATER_ROWS + 8 * MOST_PANES + MEMORY_ROWS) as u64 * 16,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    memory: ShadowMemory::default(),
                    noted: false,
                    can_note: ShadowMemory::possible(device),
                }
            })
        };
        let pbr = || {
            let layouts = (
                &pipeline_layout,
                &morph_pipeline_layout,
                &glass_pipeline_layout,
            );
            let mut base = PbrSets::new();
            add_pbr_set(&mut base, device, layouts, (&shader, false, false), variant);
            (
                base,
                outline_set(device, &pipeline_layout, &shader, 1),
                capture_set(device, &pipeline_layout, &shader),
            )
        };
        let ((lueur, rt), ((base, outlines, capture_pipelines), others)) = both(
            || {
                both(
                    || LueurRenderer::new(gpu, gpu.ray_tracing().ray_query),
                    ray_traced,
                )
            },
            || {
                both(pbr, || {
                    both(
                        || {
                            both(
                                || PostProcessor::new(gpu, target_format),
                                || EffectsRenderer::new(gpu, target_format, vitrail.glass_layout()),
                            )
                        },
                        || {
                            both(
                                || {
                                    both(
                                        || {
                                            MailleRenderer::new(
                                                gpu,
                                                &scene_layout,
                                                &shadow_layout,
                                                wind.buffer(),
                                            )
                                        },
                                        || {
                                            MassiveRenderer::new(
                                                gpu,
                                                clouds.shared().0,
                                                wind.buffer(),
                                            )
                                        },
                                    )
                                },
                                || {
                                    both(
                                        || {
                                            NatureRenderer::new(
                                                gpu,
                                                clouds.shared().0,
                                                wind.buffer(),
                                            )
                                        },
                                        || {
                                            both(
                                                || Upscaler::new(gpu, target_format),
                                                || {
                                                    crate::three::volume::VolumeRenderer::new(
                                                        gpu,
                                                        vitrail.glass_layout(),
                                                    )
                                                },
                                            )
                                        },
                                    )
                                },
                            )
                        },
                    )
                })
            },
        );
        let ((post, effects), ((maille, massive), (nature, (upscaler, volumes)))) = others;
        let post = post?;
        let outlines = vec![(1, outlines)];
        let myriade = MyriadeGpu::new(device);
        myriade.write_lobes(&gpu.queue);
        let groups = make_groups(
            device,
            &GroupInputs {
                scene_layout: &scene_layout,
                shadow_layout: &shadow_layout,
                view_buffer: &view_buffer,
                lights_buffer: &lights_buffer,
                shadow_buffer: &shadow_buffer,
                joints: &joints,
                morph_weights: &morph_weights,
                overrides: &overrides,
                sun_shadows: &sun_shadows,
                sun_tint: &sun_tint.view,
                point_shadows: &point_shadows.view,
                shadow_sampler: &shadow_sampler,
                sh: &sh_view,
                env: &dummy_cube,
                dummy_cube: &dummy_cube,
                env_sampler: &env_sampler,
                lueur: lueur.bindings(),
                myriade: &myriade,
                clouds: clouds.shade(),
                cover: cover.bindings(),
            },
        );
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.material_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // Matières à cartes : images réduites lues à la bonne taille, même en biais.
        let map_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.map_sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let white_texture = upload_color(
            gpu,
            "se_render.white",
            &ImageData::from_rgba(1, 1, vec![255; 4])?,
        )?;
        let white = white_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let instance_capacity = 64;
        let instances = Self::create_instance_buffer(device, instance_capacity);
        let vault = Vault::new(gpu, nature.shared().0, clouds.shared().0);
        Ok(Self {
            cut_shadow: None,
            detail_used: false,
            living_used: false,
            relief_used: false,
            relief_on: false,
            map_sampler,
            base_module: shader,
            base,
            outlines,
            post,
            detected: Quality::detect(&gpu.adapter.get_info()),
            pbr_layout: pipeline_layout,
            target_format,
            custom: HashMap::new(),
            overrides,
            override_capacity,
            wear: super::super::wear::WearArena::default(),
            effects,
            style_target: None,
            panels: None,
            feed_histories: Vec::new(),
            upscaler,
            shadow_pipeline,
            skinned_shadow_pipeline,
            morph_shadow_pipelines,
            pbr_morph_layout: morph_pipeline_layout,
            pbr_glass_layout: glass_pipeline_layout,
            volumes,
            volume_lights: Vec::new(),
            vitrail,
            morph_layout,
            morph_weights,
            morph_weight_capacity,
            scene_layout,
            shadow_layout,
            shadow_sampler,
            joints,
            flesh: flesh_cache::FleshCache::default(),
            material_layout,
            view_buffer,
            lights_buffer,
            shadow_buffer,
            groups,
            groups_dirty: false,
            sun_shadows,
            sun_tint,
            sun_tint_pipelines,
            shadow_wipes,
            sun_cascades: 1,
            point_shadows,
            cover,
            rain: RainRenderer::default(),
            sh_view,
            baked: crate::three::baked::BakedGpu::default(),
            _sh_texture: sh_texture,
            env: None,
            dummy_cube,
            _dummy_cube_texture: dummy_cube_texture,
            env_sampler,
            capture_pipelines,
            gi_capture: None,
            gi_project,
            gi_project_layout,
            gi_params,
            env_mip,
            env_mip_layout,
            gi_grid: None,
            lamp_shapes: Vec::new(),
            light_profiles: Vec::new(),
            gi_cursor: 0,
            env_position: None,
            env_wanted: Vec3::ZERO,
            env_boxes: 0,
            env_cursor: 0,
            sampler,
            white,
            _white_texture: white_texture,
            instances,
            instance_capacity,
            models: Vec::new(),
            crowd: None,
            swarm: None,
            grains: None,
            rubble: None,
            rt,
            rt_used: false,
            rt_stats: RayTracingStats::default(),
            reference_hold: false,
            reference_error: None,
            path_covers: false,
            unseen: None,
            early_submitted: false,
            massive,
            maille,
            maille_proxies: BTreeMap::new(),
            parcel: None,
            ranks_dirty: false,
            hlod: HlodCache::default(),
            instance_scratch: InstanceScratch::default(),
            steady: steady::Steady::default(),
            hlod_stats: (0, 0),
            patient: false,
            show_when_ready: false,
            objects_wait: false,
            scale_cap: None,
            fit_light_now: false,
            nature,
            clouds,
            vault,
            wind,
            liquid: None,
            lueur,
            timer: GpuTimer::new(&gpu.device, &gpu.queue),
            profile: RenderProfile::default(),
            cull_grid: CullGrid::default(),
            warned_instances: false,
            residency: ResidencyPlanner::default(),
            sources: Vec::new(),
            shared_images: SharedImages::default(),
            streaming_on: true,
            lightened: 0,
            clock: 0.0,
            stream_budget: u64::from(crate::three::post::Streaming::default().budget_mb)
                * 1024
                * 1024,
            budget: BudgetController::default(),
            level_change: level_change::LevelChange::default(),
            split: (0, 1),
            keeps_liquids: true,
            borrows_light: false,
            main_probes: [false; 2],
            view_histories: Vec::new(),
            velocity: None,
            between: None,
            skin: None,
            strands: None,
            origin: DVec3::ZERO,
            shadow_cache: ShadowCache::default(),
            cascade_anchors: CascadeAnchors::default(),
            point_slots: [None; MAX_SHADOWED_POINT_LIGHTS],
            occlusion: occlusion::supported(&gpu.adapter).then(|| Occlusion::new(device)),
            sort_occlusion: None,
            occluder_pipelines: Vec::new(),
            depth_pipelines: Vec::new(),
            shadow_shader,
            shadow_pipeline_layout,
            occlusion_pause: 0,
            prepared_msaa: None,
            prepared_kinds: (false, false, 0, false),
            background: BackgroundWork::default(),
            background_planned: false,
            spare: BackgroundWork::default(),
            spare_planned: false,
            spare_sources: Vec::new(),
            spare_liquids: Vec::new(),
            drawn_rays: true,
            drawn_panes: false,
            drawn_source: None,
            loading_frame: true,
            warming: false,
            warm_parts: Vec::new(),
            first_half: None,
            halving: false,
            more_to_come: false,
            first_half_ms: 0.0,
            pipeline_stutters: 0,
            myriade,
            myriade_stats: MyriadeStats::default(),
        })
    }

    /// Refait les groupes de liaison (après le changement d'une texture ou d'un tampon).
    pub(super) fn rebuild_groups(&mut self, device: &wgpu::Device) {
        self.groups = make_groups(device, &self.group_inputs());
        self.groups_dirty = false;
    }

    /// Ressources des groupes de liaison de la scène.
    pub(super) fn group_inputs(&self) -> GroupInputs<'_> {
        GroupInputs {
            scene_layout: &self.scene_layout,
            shadow_layout: &self.shadow_layout,
            view_buffer: &self.view_buffer,
            lights_buffer: &self.lights_buffer,
            shadow_buffer: &self.shadow_buffer,
            joints: &self.joints,
            morph_weights: &self.morph_weights,
            overrides: &self.overrides,
            sun_shadows: &self.sun_shadows,
            sun_tint: &self.sun_tint.view,
            point_shadows: &self.point_shadows.view,
            shadow_sampler: &self.shadow_sampler,
            sh: self.baked.view().unwrap_or(&self.sh_view),
            env: self.env.as_ref().map_or(&self.dummy_cube, |e| &e.cube_view),
            dummy_cube: &self.dummy_cube,
            env_sampler: &self.env_sampler,
            lueur: self.lueur.bindings(),
            myriade: &self.myriade,
            clouds: self.clouds.shade(),
            cover: self.cover.bindings(),
        }
    }

    /// Phase 120 : crée d'avance tous les pipelines qu'une partie peut demander avec
    /// `settings`, et attend. À appeler pendant un écran de chargement ; sinon, le moteur crée
    /// ce que montre la première image, puis le reste à côté du jeu.
    pub fn prepare_pipelines(&mut self, gpu: &GpuContext, settings: &PostSettings) {
        self.plan_pipelines(gpu, settings);
        self.start_background(false);
        self.start_spare();
        self.finish_pipelines();
    }

    /// Commence [`Self::prepare_pipelines`] sans attendre, pendant que les modèles se chargent :
    /// l'image de préparation ([`Self::warm_up`]) finit ce qui reste. `liquids` : ceux de la
    /// scène.
    pub fn begin_pipelines(
        &mut self,
        gpu: &GpuContext,
        settings: &PostSettings,
        liquids: LiquidKinds,
    ) {
        self.plan_pipelines(gpu, settings);
        // Aucune image n'attend ces pipelines : ils ne comptent pas comme créés en jeu.
        crate::three::pipelines::take();
        let mut common = self.common_material_jobs(settings);
        if let Some(liquid) = &self.liquid {
            liquid.plan_kinds(self.post.msaa_for(settings.msaa), liquids, &mut common);
        }
        // Dans une page, seul ce qui sert à coup sûr est demandé d'avance : la suite attend d'être
        // utile.
        if cfg!(target_arch = "wasm32") {
            if settings.gi.enabled || settings.reflections.enabled {
                self.capture_pipelines[0].plan(&mut common);
            }
            if settings.sky.enabled {
                self.vault.plan_next(&mut common);
            }
        }
        self.background.begin(common);
        self.start_background(true);
    }

    /// Shaders dont la première image a besoin : prêts et demandés. Se lit d'un autre fil
    /// pendant [`Self::warm_up`].
    #[must_use]
    pub fn shader_count(&self) -> crate::ShaderCount {
        self.background.count()
    }

    /// `false` : les liquides arrêtés sont recalculés à chaque image, pour comparer.
    pub fn keep_still_liquids(&mut self, keep: bool) {
        self.keeps_liquids = keep;
    }

    /// Attend la fin des créations lancées à côté du jeu depuis la deuxième image.
    pub fn finish_pipelines(&mut self) {
        self.background.finish();
        self.spare.finish();
    }

    /// Prévoit les pipelines d'une partie avec `settings` : passes à l'échantillonnage MSAA
    /// choisi et sans MSAA (dernier palier de la qualité automatique), ciel, herbe et eau,
    /// foule, Maille. Les plus longs ([`Later`]) attendent d'être utiles. Sans effet tant que
    /// les réglages ne changent pas.
    pub(super) fn plan_pipelines(&mut self, gpu: &GpuContext, settings: &PostSettings) {
        let msaa = self.post.msaa_for(settings.msaa);
        // Le premier modèle à cartes et chaque shader du jeu, même arrivés en cours de partie,
        // amènent leurs pipelines.
        // La mémoire des ombres, allumée ou coupée, change ceux à rayons.
        let kinds = (
            self.detail_used,
            self.relief_used,
            self.custom.len(),
            self.note_shadows(settings),
        );
        if self.prepared_msaa == Some(msaa) && self.prepared_kinds == kinds {
            return;
        }
        self.prepared_msaa = Some(msaa);
        self.prepared_kinds = kinds;
        self.background_planned = true;
        self.spare_planned = true;
        self.crowd.get_or_insert_with(|| {
            CrowdRenderer::new(gpu, &self.scene_layout, &self.shadow_layout)
        });
        self.velocity
            .get_or_insert_with(|| VelocityPass::new(&gpu.device));
        self.liquid.get_or_insert_with(|| {
            LiquidRenderer::new(gpu, self.nature.shared().0, self.clouds.shared().0)
        });
        self.rain.wake(gpu, self.nature.over_layouts());
        if let Some(rt) = &mut self.rt {
            (rt.caustics).get_or_insert_with(|| CausticScreen::new(&gpu.device));
        }
        // Pas de saccade quand apparaît le premier modèle à cartes chargé en cours de partie.
        self.ensure_detail(&gpu.device, msaa);
        for samples in [msaa, 1] {
            self.ensure_samples(&gpu.device, samples);
            self.nature.ensure_samples(&gpu.device, samples);
            if let Some(liquid) = &mut self.liquid {
                liquid.ensure_pipelines(&gpu.device, samples);
            }
            if settings.sky.enabled {
                self.vault.wake(&gpu.device, false, samples);
            }
        }
        // Ni quand apparaît le premier objet à couches ou à style.
        for (detail, living) in [(false, false), (true, false), (true, true)] {
            if (!detail || self.detail_used) && (!living || self.living_used) {
                self.ensure_pbr(
                    &gpu.device,
                    PbrVariant {
                        samples: msaa,
                        layers_and_style: true,
                        detail,
                        living,
                        relief: false,
                    },
                );
            }
        }
    }

    /// Lance à côté du jeu la création des pipelines prévus que rien n'a encore demandés.
    pub(super) fn start_background(&mut self, hurry: bool) {
        if !std::mem::take(&mut self.background_planned) {
            return;
        }
        let mut jobs = Vec::new();
        for slot in &self.capture_pipelines {
            slot.plan(&mut jobs);
        }
        if let Some(crowd) = &self.crowd {
            crowd.plan(&mut jobs);
        }
        if let Some(swarm) = &self.swarm {
            swarm.plan(&mut jobs);
        }
        if let Some(grains) = &self.grains {
            grains.plan(&mut jobs);
        }
        if let Some(rubble) = &self.rubble {
            rubble.plan(&mut jobs);
        }
        self.rain.plan(&mut jobs);
        self.background.run(jobs, hurry);
    }

    /// Lance la création de tout ce qui manque encore, même ce que les réglages n'utilisent pas :
    /// derrière un écran d'attente, ou hors écran. En jeu : [`Self::plan_source`].
    pub(super) fn start_spare(&mut self) {
        if !std::mem::take(&mut self.spare_planned) {
            return;
        }
        let mut jobs = Vec::new();
        let custom = self.custom.values().map(|c| &c.pipelines);
        let traced = self.rt.iter().flat_map(|rt| {
            let panes = self.drawn_panes.then_some(&rt.pane_pipelines);
            std::iter::once(&rt.pipelines).chain(panes)
        });
        for (variant, set) in std::iter::once(&self.base)
            .chain(custom)
            .chain(traced)
            .flatten()
        {
            // Un réglage abandonné ne reviendra sans doute pas.
            if variant.samples == 1 || Some(variant.samples) == self.prepared_msaa {
                set.plan(&mut jobs);
                // Hors écran, une image attend ces pipelines ; en jeu, elle s'en passe.
                if let Some(laid) = set.laid().filter(|_| self.patient) {
                    laid.plan(&mut jobs);
                }
            }
        }
        // Coupés au départ, le joueur peut les demander dans les options.
        if let Some(rt) = &mut self.rt {
            rt.hybrid.plan(&mut jobs);
            // Phase 212 : le premier verre ou la première eau amène ses caustiques.
            rt.programs.plan_photons(&mut jobs);
            if let Some(screen) = &mut rt.caustics {
                for samples in self.prepared_msaa.into_iter().chain([1]) {
                    screen.plan(samples, &mut jobs);
                }
            }
        }
        if let Some(liquid) = &self.liquid {
            liquid.plan(&mut jobs);
        }
        self.spare.run(jobs, false);
    }

    /// Phase 147 : dessine `frame` hors écran et attend le GPU. Ce qu'elle montre est ensuite
    /// compilé et envoyé : l'image suivante, à l'écran, ne fait plus attendre. Les variantes des
    /// matières qu'elle ne montre pas se créent à côté du jeu ; pour tout créer d'abord, appeler
    /// [`Self::prepare_pipelines`] avant.
    /// Renvoie le temps passé à compiler avant de dessiner.
    ///
    /// # Errors
    /// Voir [`Self::draw`].
    pub fn warm_up(
        &mut self,
        gpu: &GpuContext,
        size: (u32, u32),
        frame: &Frame3d<'_>,
    ) -> Result<std::time::Duration, RenderError> {
        self.warm_up_with(gpu, size, frame, || {})
    }

    /// Comme [`Self::warm_up`] ; `compiled` est appelée une fois les shaders prêts, avant de
    /// dessiner.
    ///
    /// # Errors
    /// Voir [`Self::draw`].
    pub fn warm_up_with(
        &mut self,
        gpu: &GpuContext,
        size: (u32, u32),
        frame: &Frame3d<'_>,
        compiled: impl FnOnce(),
    ) -> Result<std::time::Duration, RenderError> {
        let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.warm_up"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let view = target.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.warm_up_encoder"),
            });
        self.select_view(0, 1);
        // Ensemble, sur tous les cœurs : le dessin les créerait un par un.
        let start = crate::clock::Instant::now();
        if frame.continuous {
            self.drawn_panes = self.wants_panes(frame);
            self.plan_pipelines(gpu, &frame.post);
            let mut shown = Vec::new();
            self.trace_jobs(&frame.post.sanitized(), &mut shown);
            shown.extend(self.material_jobs(gpu, frame));
            self.liquid_jobs(frame, &mut shown);
            self.background.first(shown);
            self.start_background(false);
            self.background.finish();
        }
        let compiling = start.elapsed();
        compiled();
        self.warming = true;
        let drawn = self.draw(gpu, &mut encoder, &view, size, frame);
        self.warming = false;
        let mut parts = std::mem::take(&mut self.warm_parts);
        drawn?;
        parts.push(encoder.finish());
        self.start_background(false);
        // Un morceau à la fois : l'écran de chargement passe entre deux.
        for part in parts {
            gpu.queue.submit([part]);
            gpu.wait_beside_window()?;
        }
        self.background.finish();
        Ok(compiling)
    }

    /// Crée au besoin les pipelines des matières à cartes, si un modèle chargé en a une.
    pub(super) fn ensure_detail(&mut self, device: &wgpu::Device, samples: u32) {
        if !self.detail_used {
            return;
        }
        self.ensure_pbr(
            device,
            PbrVariant {
                samples,
                layers_and_style: false,
                detail: true,
                living: false,
                relief: false,
            },
        );
        if self.living_used {
            self.ensure_pbr(
                device,
                PbrVariant {
                    samples,
                    layers_and_style: false,
                    detail: true,
                    living: true,
                    relief: false,
                },
            );
        }
        if self.cut_shadow.is_none() {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.cut_shadow_layout"),
                bind_group_layouts: &[Some(&self.shadow_layout), Some(&self.material_layout)],
                immediate_size: 0,
            });
            let make = |entry: &str, skinned: bool| {
                make_pipeline(
                    device,
                    "se_render.cut_shadow",
                    &layout,
                    (&self.shadow_shader, entry),
                    (skinned, 1),
                    Some(wgpu::FragmentState {
                        module: &self.shadow_shader,
                        entry_point: Some("fs_shadow_cut"),
                        compilation_options: wgpu::PipelineCompilationOptions::default(),
                        targets: &[],
                    }),
                    (SHADOW_BIAS, true, None),
                )
            };
            self.cut_shadow = Some([
                make("vs_shadow_cut", false),
                make("vs_shadow_cut_skinned", true),
            ]);
        }
    }

    /// Crée au besoin les pipelines PBR d'une variante (moteur, shaders de matériau, ombres
    /// ray tracées).
    pub(super) fn ensure_pbr(&mut self, device: &wgpu::Device, variant: PbrVariant) {
        if variant.detail && !variant.relief && self.relief_used {
            self.ensure_pbr(
                device,
                PbrVariant {
                    relief: true,
                    ..variant
                },
            );
        }
        let layouts = (
            &self.pbr_layout,
            &self.pbr_morph_layout,
            &self.pbr_glass_layout,
        );
        add_pbr_set(
            &mut self.base,
            device,
            layouts,
            (&self.base_module, false, false),
            variant,
        );
        for custom in self.custom.values_mut() {
            add_pbr_set(
                &mut custom.pipelines,
                device,
                layouts,
                (&custom.module, false, false),
                variant,
            );
        }
        if let Some(rt) = self.rt.as_mut() {
            let layouts = (&rt.layouts.0, &rt.layouts.1, &rt.layouts.2);
            for (sets, panes) in [(&mut rt.pipelines, false), (&mut rt.pane_pipelines, true)] {
                add_pbr_set(
                    sets,
                    device,
                    layouts,
                    (&rt.module, panes, rt.noted),
                    variant,
                );
            }
        }
    }

    /// Crée au besoin les pipelines (moteur, contours, shaders de matériau, effets, massif)
    /// pour `samples` échantillons MSAA.
    pub(super) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        self.vitrail.ensure_samples(device, samples);
        self.ensure_pbr(
            device,
            PbrVariant {
                samples,
                layers_and_style: false,
                detail: false,
                living: false,
                relief: false,
            },
        );
        if for_samples(&self.outlines, samples).is_none() {
            let outlines = outline_set(device, &self.pbr_layout, &self.base_module, samples);
            self.outlines.push((samples, outlines));
        }
        if for_samples(&self.depth_pipelines, samples).is_none() {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("se_render.depth_first_layout"),
                bind_group_layouts: &[Some(&self.scene_layout)],
                immediate_size: 0,
            });
            let pipeline = make_pipeline(
                device,
                "se_render.depth_first",
                &layout,
                (&self.base_module, "vs_main"),
                (false, samples),
                None,
                (wgpu::DepthBiasState::default(), true, None),
            );
            // Sans elle, chaque feuille cachée par une autre était éclairée pour rien.
            let cut = make_pipeline(
                device,
                "se_render.depth_first_cut",
                &self.pbr_layout,
                (&self.base_module, "vs_detail"),
                (false, samples),
                Some(wgpu::FragmentState {
                    module: &self.base_module,
                    entry_point: Some("fs_cut"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[],
                }),
                (wgpu::DepthBiasState::default(), true, None),
            );
            // Mèches et peau : des dizaines de mèches se recouvrent dans chaque pixel, et chaque
            // point du visage caché par un autre était éclairé pour rien. Puis les vêtements.
            let [strands, face, clothes] = [
                ("vs_detail_skinned", &self.pbr_layout),
                ("vs_detail_morph_skinned", &self.pbr_morph_layout),
                ("vs_skinned", &layout),
            ]
            .map(|(vs, layout)| {
                make_pipeline(
                    device,
                    "se_render.depth_first_bodies",
                    layout,
                    (&self.base_module, vs),
                    (true, samples),
                    None,
                    (wgpu::DepthBiasState::default(), true, None),
                )
            });
            self.depth_pipelines
                .push((samples, [pipeline, cut, strands, face, clothes]));
        }
        if self.occlusion.is_some() && for_samples(&self.occluder_pipelines, samples).is_none() {
            // Phase 105 : mêmes échantillons que la scène, sinon un bord d'occulteur cache
            // un objet encore visible dans une partie du pixel.
            let pipeline = make_pipeline(
                device,
                "se_render.occluder_pipeline",
                &self.shadow_pipeline_layout,
                (&self.shadow_shader, "vs_occluder"),
                (false, samples),
                None,
                (wgpu::DepthBiasState::default(), true, None),
            );
            self.occluder_pipelines.push((samples, pipeline));
        }
        let (effects, volumes) = (&mut self.effects, &mut self.volumes);
        let (massive, maille) = (&mut self.massive, &mut self.maille);
        let (crowd, grains) = (&mut self.crowd, &mut self.grains);
        let (rubble, swarm) = (&mut self.rubble, &mut self.swarm);
        both(
            || {
                both(
                    || effects.ensure_samples(device, samples),
                    || volumes.ensure_samples(device, samples),
                )
            },
            || {
                both(
                    || massive.ensure_samples(device, samples),
                    || {
                        both(
                            || maille.ensure_samples(device, samples),
                            || {
                                if let Some(crowd) = crowd {
                                    crowd.ensure_samples(device, samples);
                                }
                                if let Some(swarm) = swarm {
                                    swarm.ensure_samples(device, samples);
                                }
                                if let Some(grains) = grains {
                                    grains.ensure_samples(device, samples);
                                }
                                if let Some(rubble) = rubble {
                                    rubble.ensure_samples(device, samples);
                                }
                            },
                        )
                    },
                )
            },
        );
    }

    pub(super) fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.instances3d"),
            size: (capacity * std::mem::size_of::<InstanceRaw>()) as wgpu::BufferAddress,
            // Phase 93 : lu par le tri sur le GPU (occlusion Hi-Z).
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un téléphone ou un navigateur ne lit que 16 textures par pixel. Au-delà, le pipeline du
    /// verre est refusé et l'image n'est plus dessinée.
    #[test]
    fn glass_reads_sixteen_textures_at_most() {
        let limit = wgpu::Limits::downlevel_defaults().max_sampled_textures_per_shader_stage;
        let glass = crate::three::vitrail::glass_entries();
        let read = scene_entries()
            .iter()
            .chain(&material_entries())
            .chain(&glass)
            .filter(|e| {
                e.visibility.contains(wgpu::ShaderStages::FRAGMENT)
                    && matches!(e.ty, wgpu::BindingType::Texture { .. })
            })
            .count();
        assert!(
            read <= limit as usize,
            "{read} textures lues par le verre pour {limit} permises : en regrouper deux"
        );
    }
}

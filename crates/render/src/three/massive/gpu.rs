//! Partie GPU de la géométrie massive : réservoir d'occurrences, culling compute, dessin
//! indirect par niveau, pré-rendu des imposteurs.

use std::sync::Arc;

use crate::three::pipelines::{ComputePipeline, RenderPipeline};
use glam::{DVec3, Mat4, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::{
    FieldLook, FieldSettings, GpuInstance, LodChain, LodMesh, LodVertex, PAGE_SIZE,
    ScatterInstance, StreamGrid,
};
use crate::error::format_ids;
use crate::three::myriade::MyriadeGpu;
use crate::three::post::{SceneWrite, scene_targets};
use crate::{Camera3d, DirectionalLight, GpuContext, ModelData, RenderError};

/// Nombre d'angles pré-rendus par imposteur.
const IMPOSTOR_TILES: u32 = 8;
/// Taille d'une case de l'atlas d'imposteur, en pixels.
const IMPOSTOR_TILE_SIZE: u32 = 256;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const ATLAS_COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const ATLAS_NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Identifiant d'un champ d'occurrences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldId(pub u32);

/// Bilan de la géométrie massive (affichage, outils MCP, tests).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MassiveStats {
    /// Champs chargés.
    pub fields: usize,
    /// Occurrences au total.
    pub instances: usize,
    /// Occurrences présentes sur le GPU (streaming).
    pub resident_instances: usize,
    /// Cellules au total.
    pub cells: usize,
    /// Cellules présentes sur le GPU.
    pub resident_cells: usize,
    /// Triangles par occurrence au niveau 0 (somme des champs).
    pub lod0_triangles: usize,
    /// Triangles par occurrence au niveau 1 (somme des champs).
    pub lod1_triangles: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CullUniform {
    planes: [[f32; 4]; 6],
    camera: [f32; 4],
    lod: [f32; 4],
    center: [f32; 4],
    info: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    light_color: [f32; 4],
    ambient: [f32; 4],
    nature: [f32; 4],
    tint: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct FieldUniform {
    info: [u32; 4],
    extent: [f32; 4],
    axis: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BakeUniform {
    view_proj: [[f32; 4]; 4],
    view: [[f32; 4]; 4],
    only: [f32; 4],
}

struct GpuLod {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}

/// Modèle prêt à être semé : niveaux de détail et imposteur, sur le GPU. Plusieurs champs du
/// même modèle se le partagent ([`MassiveRenderer::add_field_of`]).
pub struct FieldModel {
    chain_center: Vec3,
    radius: f32,
    lod_triangles: (usize, usize),
    lods: [GpuLod; 2],
    /// Axe et demi-largeur de l'imposteur.
    axis: Vec3,
    half_width: f32,
    /// Bas et haut du modèle.
    height: (f32, f32),
    atlas_group: wgpu::BindGroup,
    _atlas: [wgpu::Texture; 2],
}

struct Field {
    grid: StreamGrid,
    settings: FieldSettings,
    shape: Arc<FieldModel>,
    instances: wgpu::Buffer,
    pages: wgpu::Buffer,
    page_count: u32,
    looks: wgpu::Buffer,
    /// Aspects à envoyer à la prochaine image.
    new_looks: Option<Vec<FieldLook>>,
    args: wgpu::Buffer,
    args_template: wgpu::Buffer,
    cull_uniform: wgpu::Buffer,
    cull_group: wgpu::BindGroup,
    draw_groups: [wgpu::BindGroup; 3],
    field_uniforms: [wgpu::Buffer; 3],
    /// Phase 113 : du repère du champ à celui de l'image (X, Z), déjà écrit sur le GPU.
    shift: Vec3,
    _visible: wgpu::Buffer,
}

/// Lampes de l'image et leurs cartes d'ombre.
pub(crate) struct LampInputs<'a> {
    pub(crate) lights: &'a wgpu::Buffer,
    pub(crate) point_shadows: &'a wgpu::TextureView,
    pub(crate) myriade: &'a MyriadeGpu,
}

/// Dessine des champs d'occurrences massifs (voir le module).
pub struct MassiveRenderer {
    cull_pipeline: ComputePipeline,
    shader: wgpu::ShaderModule,
    mesh_layout: wgpu::PipelineLayout,
    impostor_layout: wgpu::PipelineLayout,
    /// Pipelines (maillages, imposteurs) par nombre d'échantillons MSAA.
    pipelines: Vec<(u32, RenderPipeline, RenderPipeline)>,
    bake_pipeline: RenderPipeline,
    cull_layout: wgpu::BindGroupLayout,
    draw_layout: wgpu::BindGroupLayout,
    atlas_layout: wgpu::BindGroupLayout,
    bake_layout: wgpu::BindGroupLayout,
    scene_buffer: wgpu::Buffer,
    wind: wgpu::Buffer,
    scene_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    /// Refait à chaque image : les cartes d'ombre des lampes changent de place.
    scene_group: Option<wgpu::BindGroup>,
    quad_indices: wgpu::Buffer,
    sampler: wgpu::Sampler,
    fields: Vec<(FieldId, Field)>,
    next_id: u32,
    /// Caméra (et rapport d'image) dont le tri est montré d'ailleurs ; `None` : celle de l'image.
    pub watched: Option<(Camera3d, f32)>,
}

fn storage_entry(
    binding: u32,
    read_only: bool,
    visibility: wgpu::ShaderStages,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn uniform_entry(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

fn lod_vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 3] =
        wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<LodVertex>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRS,
    }
}

fn depth_state() -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(true),
        depth_compare: Some(wgpu::CompareFunction::Less),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

/// Pipelines de dessin (maillages, imposteurs) pour la passe HDR de la scène : cible HDR
/// + normales (non écrites), `samples` échantillons MSAA.
fn draw_pipelines(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    (mesh_layout, impostor_layout): (&wgpu::PipelineLayout, &wgpu::PipelineLayout),
    samples: u32,
) -> (RenderPipeline, RenderPipeline) {
    let target = scene_targets(None, SceneWrite::Surface);
    let vertex_layouts = [Some(lod_vertex_layout())];
    let multisample = wgpu::MultisampleState {
        count: samples,
        ..Default::default()
    };
    let mesh = crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some("se_render.massive_mesh"),
            layout: Some(mesh_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_mesh"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &vertex_layouts,
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_state()),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_mesh"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        },
    );
    let impostor = crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some("se_render.massive_impostor"),
            layout: Some(impostor_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_impostor"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(depth_state()),
            multisample,
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_impostor"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &target,
            }),
            multiview_mask: None,
            cache: None,
        },
    );
    (mesh, impostor)
}

/// Plans du cône de vue (normales vers l'intérieur, normalisées), profondeur 0..1.
fn frustum_planes(view_proj: Mat4) -> [[f32; 4]; 6] {
    let r0 = view_proj.row(0);
    let r1 = view_proj.row(1);
    let r2 = view_proj.row(2);
    let r3 = view_proj.row(3);
    [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(|p: Vec4| {
        let len = p.truncate().length().max(1e-6);
        (p / len).to_array()
    })
}

impl MassiveRenderer {
    /// Crée les pipelines. Les champs sont dessinés dans la passe HDR de la scène (phase 19 :
    /// couleur linéaire `Rgba16Float` + normales, profondeur `Depth32Float`), sans tone mapping.
    /// `clouds` : disposition du groupe des nuages, pour leur ombre (phase 159).
    #[must_use]
    pub(crate) fn new(
        gpu: &GpuContext,
        clouds: &wgpu::BindGroupLayout,
        wind: &wgpu::Buffer,
    ) -> Self {
        let device = &gpu.device;
        let source = [
            &super::super::wind_map::shader_block(0, 1),
            "\n",
            include_str!("massive.wgsl"),
            &crate::three::clouds::shade_source(3),
            &crate::three::effects::lights_source(),
            &crate::three::myriade::lists_source(),
            "\n",
            include_str!("lamps.wgsl"),
        ]
        .concat();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.massive_shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let bake_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.impostor_bake_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("impostor_bake.wgsl").into()),
        });
        let compute = wgpu::ShaderStages::COMPUTE;
        let cull_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.massive_cull_layout"),
            entries: &[
                uniform_entry(0, compute),
                storage_entry(1, true, compute),
                storage_entry(2, true, compute),
                storage_entry(3, false, compute),
                storage_entry(4, false, compute),
                storage_entry(5, true, compute),
            ],
        });
        // Lampes : mêmes liaisons que `pbr.wgsl`.
        let mut scene_entries = vec![
            uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
            uniform_entry(1, wgpu::ShaderStages::VERTEX),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                count: None,
            },
            uniform_entry(6, wgpu::ShaderStages::FRAGMENT),
            wgpu::BindGroupLayoutEntry {
                binding: 8,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
        ];
        scene_entries.extend(crate::three::myriade::layout_entries());
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.massive_scene_layout"),
            entries: &scene_entries,
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.massive_draw_layout"),
            entries: &[
                storage_entry(0, true, wgpu::ShaderStages::VERTEX),
                storage_entry(1, true, wgpu::ShaderStages::VERTEX),
                uniform_entry(2, wgpu::ShaderStages::VERTEX),
                storage_entry(3, true, wgpu::ShaderStages::VERTEX_FRAGMENT),
            ],
        });
        let atlas_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.massive_atlas_layout"),
            entries: &[
                texture_entry(0),
                texture_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let bake_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.impostor_bake_layout"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT)],
        });

        let cull_pipeline = crate::three::pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("se_render.massive_cull"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("se_render.massive_cull_pipeline_layout"),
                        bind_group_layouts: &[Some(&cull_layout)],
                        immediate_size: 0,
                    }),
                ),
                module: &shader,
                entry_point: Some("cull_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        let mesh_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.massive_mesh_layout"),
            bind_group_layouts: &[Some(&scene_layout), Some(&draw_layout), None, Some(clouds)],
            immediate_size: 0,
        });
        let impostor_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.massive_impostor_layout"),
            bind_group_layouts: &[
                Some(&scene_layout),
                Some(&draw_layout),
                Some(&atlas_layout),
                Some(clouds),
            ],
            immediate_size: 0,
        });
        let draw_pipelines = draw_pipelines(device, &shader, (&mesh_layout, &impostor_layout), 1);
        let vertex_layouts = [Some(lod_vertex_layout())];
        let bake_pipeline = crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.impostor_bake"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("se_render.impostor_bake_pipeline_layout"),
                        bind_group_layouts: &[Some(&bake_layout)],
                        immediate_size: 0,
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: &bake_shader,
                    entry_point: Some("vs_bake"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &vertex_layouts,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(depth_state()),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &bake_shader,
                    entry_point: Some("fs_bake"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[
                        Some(ATLAS_COLOR_FORMAT.into()),
                        Some(ATLAS_NORMAL_FORMAT.into()),
                    ],
                }),
                multiview_mask: None,
                cache: None,
            },
        );

        let scene_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.massive_scene"),
            size: std::mem::size_of::<SceneUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let quad_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.massive_quad"),
            contents: bytemuck::cast_slice(&[0u32, 1, 2, 2, 1, 3]),
            usage: wgpu::BufferUsages::INDEX,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.massive_atlas_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            cull_pipeline,
            shader,
            mesh_layout,
            impostor_layout,
            pipelines: vec![(1, draw_pipelines.0, draw_pipelines.1)],
            bake_pipeline,
            cull_layout,
            draw_layout,
            atlas_layout,
            bake_layout,
            scene_buffer,
            wind: wind.clone(),
            scene_layout,
            shadow_sampler: crate::three::effects::medium_shadow_sampler(device),
            scene_group: None,
            quad_indices,
            sampler,
            fields: Vec::new(),
            next_id: 0,
            watched: None,
        }
    }

    /// Ajoute un champ : `instances` occurrences de `model`. Les LOD et l'imposteur sont
    /// générés ici ; les occurrences partent au GPU au fil des images (streaming).
    ///
    /// # Errors
    /// [`RenderError::Model`] si le modèle n'a aucun sommet.
    pub fn add_field(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        instances: Vec<ScatterInstance>,
        settings: FieldSettings,
    ) -> Result<FieldId, RenderError> {
        // Dans le navigateur, wgpu reste sur un seul fil : ses types n'y sont pas `Send`.
        #[cfg_attr(target_arch = "wasm32", allow(clippy::arc_with_non_send_sync))]
        let shape = Arc::new(self.field_model(gpu, model, settings.crown_shade)?);
        Ok(self.add_field_of(gpu, &shape, instances, settings))
    }

    /// Prépare `model` une fois pour tous les champs qui le sèment ; `crown_shade` : voir
    /// [`FieldSettings::crown_shade`].
    ///
    /// # Errors
    /// [`RenderError::Model`] si le modèle n'a aucun sommet.
    pub fn field_model(
        &self,
        gpu: &GpuContext,
        model: &ModelData,
        crown_shade: bool,
    ) -> Result<FieldModel, RenderError> {
        let mut chain = LodChain::generate(model).ok_or_else(|| RenderError::Model {
            origin: model.origin.clone(),
            message: "le modèle n'a aucun sommet : impossible d'en faire un champ".to_owned(),
        })?;
        if crown_shade {
            chain.full.shade_crown();
            chain.reduced.shade_crown();
        }
        let device = &gpu.device;
        let lods = [&chain.full, &chain.reduced].map(|mesh| upload_lod(device, mesh));
        let (lo, hi) = chain.bounds;
        let axis = Vec3::new((lo.x + hi.x) * 0.5, 0.0, (lo.z + hi.z) * 0.5);
        let half_width = chain
            .full
            .vertices
            .iter()
            .map(|v| Vec2::new(v.position[0] - axis.x, v.position[2] - axis.z).length())
            .fold(0.0f32, f32::max)
            .max(0.01)
            * 1.02;
        let (lo_y, hi_y) = (lo.y, hi.y.max(lo.y + 0.01));
        let atlas = self.bake_impostor(
            gpu,
            &lods[0],
            chain.full.indices.len() as u32,
            axis,
            half_width,
            (lo_y, hi_y),
        );
        let views = atlas
            .each_ref()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
        let atlas_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.massive_atlas_group"),
            layout: &self.atlas_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&views[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&views[1]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        Ok(FieldModel {
            chain_center: (lo + hi) * 0.5,
            radius: chain.radius(),
            lod_triangles: (chain.full.triangle_count(), chain.reduced.triangle_count()),
            lods,
            axis,
            half_width,
            height: (lo_y, hi_y),
            atlas_group,
            _atlas: atlas,
        })
    }

    /// Ajoute un champ d'un modèle déjà préparé par [`Self::field_model`].
    pub fn add_field_of(
        &mut self,
        gpu: &GpuContext,
        shape: &Arc<FieldModel>,
        instances: Vec<ScatterInstance>,
        settings: FieldSettings,
    ) -> FieldId {
        let device = &gpu.device;
        let max_pages = settings.max_resident.div_ceil(PAGE_SIZE);
        let grid = StreamGrid::new(
            instances,
            settings.cell_size,
            settings.spare_pages,
            max_pages,
        );
        let page_count = grid.page_counts.len() as u32;
        let capacity = (page_count as usize * PAGE_SIZE).max(PAGE_SIZE);
        let instances_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.massive_instances"),
            size: (capacity * std::mem::size_of::<GpuInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let pages = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.massive_pages"),
            size: u64::from(page_count.max(1)) * 4,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let looks = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.massive_looks"),
            contents: bytemuck::cast_slice(&vec![FieldLook::default(); settings.looks.max(1)]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let visible = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.massive_visible"),
            size: (capacity * 3 * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let (full, reduced) = shape.lod_triangles;
        let template: [u32; 15] = [
            full as u32 * 3,
            0,
            0,
            0,
            0,
            reduced as u32 * 3,
            0,
            0,
            0,
            0,
            6,
            0,
            0,
            0,
            0,
        ];
        let args_template = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.massive_args_template"),
            contents: bytemuck::cast_slice(&template),
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        let args = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.massive_args"),
            contents: bytemuck::cast_slice(&template),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::INDIRECT
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
        });
        let cull_uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.massive_cull_uniform"),
            size: std::mem::size_of::<CullUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let cull_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.massive_cull_group"),
            layout: &self.cull_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: cull_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instances_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: pages.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: visible.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: args.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: looks.as_entire_binding(),
                },
            ],
        });

        let (axis, half_width, (lo_y, hi_y)) = (shape.axis, shape.half_width, shape.height);
        let field_uniforms = [0u32, 1, 2].map(|level| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("se_render.massive_field_uniform"),
                contents: bytemuck::bytes_of(&FieldUniform {
                    info: [level * capacity as u32, IMPOSTOR_TILES, 0, 0],
                    extent: [half_width, lo_y, hi_y, settings.thin_distance(shape.radius)],
                    axis: [axis.x, 0.0, axis.z, 0.0],
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            })
        });
        let draw_groups = [0, 1, 2].map(|level: usize| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.massive_draw_group"),
                layout: &self.draw_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: instances_buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: visible.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: field_uniforms[level].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: looks.as_entire_binding(),
                    },
                ],
            })
        });
        let id = FieldId(self.next_id);
        self.next_id += 1;
        self.fields.push((
            id,
            Field {
                grid,
                settings,
                shape: Arc::clone(shape),
                instances: instances_buffer,
                pages,
                page_count,
                looks,
                new_looks: None,
                args,
                args_template,
                cull_uniform,
                cull_group,
                draw_groups,
                field_uniforms,
                shift: Vec3::ZERO,
                _visible: visible,
            },
        ));
        id
    }

    /// Change les aspects d'un champ (phase 162) à la prochaine image, sans toucher aux
    /// occurrences. Au plus [`FieldSettings::looks`] sont gardés. Renvoie `false` si le champ
    /// n'existe pas.
    pub fn set_looks(&mut self, id: FieldId, looks: Vec<FieldLook>) -> bool {
        let field = self.fields.iter_mut().find(|(f, _)| *f == id);
        let Some((_, field)) = field else {
            return false;
        };
        let mut looks = looks;
        looks.truncate(field.settings.looks.max(1));
        field.new_looks = Some(looks);
        true
    }

    /// Remplace les occurrences de la cellule `key` d'un champ (phase 162) à la prochaine
    /// image ; vide, elle disparaît. Le reste du champ ne bouge pas. Renvoie `false` si le
    /// champ n'existe pas.
    pub fn replace_cell(&mut self, id: FieldId, key: u32, instances: Vec<ScatterInstance>) -> bool {
        let field = self.fields.iter_mut().find(|(f, _)| *f == id);
        let Some((_, field)) = field else {
            return false;
        };
        field.grid.replace(key, instances);
        true
    }

    /// Une cellule proche n'est pas dessinée faute de place : le champ est à recréer avec plus
    /// de [`FieldSettings::spare_pages`].
    #[must_use]
    pub fn is_short_of_pages(&self, id: FieldId) -> bool {
        self.fields.iter().any(|(f, field)| {
            *f == id
                && field.grid.short
                && field.grid.page_counts.len() < field.settings.max_resident.div_ceil(PAGE_SIZE)
        })
    }

    /// Pré-rend l'imposteur : `IMPOSTOR_TILES` vues de côté dans un atlas horizontal, avec tout
    /// en haut et le bois seul en bas.
    fn bake_impostor(
        &self,
        gpu: &GpuContext,
        lod: &GpuLod,
        index_count: u32,
        axis: Vec3,
        half_width: f32,
        (lo_y, hi_y): (f32, f32),
    ) -> [wgpu::Texture; 2] {
        let device = &gpu.device;
        let size = wgpu::Extent3d {
            width: IMPOSTOR_TILE_SIZE * IMPOSTOR_TILES,
            height: IMPOSTOR_TILE_SIZE * 2,
            depth_or_array_layers: 1,
        };
        let make = |label: &str, format: wgpu::TextureFormat| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let color = make("se_render.impostor_color", ATLAS_COLOR_FORMAT);
        let normal = make("se_render.impostor_normal", ATLAS_NORMAL_FORMAT);
        let depth = make("se_render.impostor_depth", DEPTH_FORMAT);
        let views = [&color, &normal, &depth]
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()));
        let depth_range = half_width * 4.0 + 1.0;
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("se_render.impostor_bake"),
        });
        let mut uniforms = Vec::new();
        for (row, tile) in [0u32, 1]
            .into_iter()
            .flat_map(|row| (0..IMPOSTOR_TILES).map(move |tile| (row, tile)))
        {
            let angle = tile as f32 / IMPOSTOR_TILES as f32 * std::f32::consts::TAU;
            let dir = Vec3::new(angle.sin(), 0.0, angle.cos());
            let eye = axis + dir * depth_range * 0.5;
            let view = glam::camera::rh::view::look_at_mat4(eye, axis, Vec3::Y);
            let proj = glam::camera::rh::proj::directx::orthographic(
                -half_width,
                half_width,
                lo_y,
                hi_y,
                0.0,
                depth_range,
            );
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("se_render.impostor_bake_uniform"),
                contents: bytemuck::bytes_of(&BakeUniform {
                    view_proj: (proj * view).to_cols_array_2d(),
                    view: view.to_cols_array_2d(),
                    only: [row as f32, 0.0, 0.0, 0.0],
                }),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            uniforms.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.impostor_bake_group"),
                layout: &self.bake_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            }));
        }
        {
            let clear = |c: wgpu::Color| wgpu::Operations {
                load: wgpu::LoadOp::Clear(c),
                store: wgpu::StoreOp::Store,
            };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.impostor_bake_pass"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: &views[0],
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear(wgpu::Color::TRANSPARENT),
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: &views[1],
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear(wgpu::Color {
                            r: 0.5,
                            g: 0.5,
                            b: 1.0,
                            a: 0.0,
                        }),
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &views[2],
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.bake_pipeline);
            pass.set_vertex_buffer(0, lod.vertices.slice(..));
            pass.set_index_buffer(lod.indices.slice(..), wgpu::IndexFormat::Uint32);
            for (tile, group) in uniforms.iter().enumerate() {
                let s = IMPOSTOR_TILE_SIZE as f32;
                let (row, tile) = (tile as u32 / IMPOSTOR_TILES, tile as u32 % IMPOSTOR_TILES);
                pass.set_viewport(tile as f32 * s, row as f32 * s, s, s, 0.0, 1.0);
                pass.set_bind_group(0, group, &[]);
                pass.draw_indexed(0..index_count, 0, 0..1);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        [color, normal]
    }

    /// Retire un champ. Renvoie `false` s'il n'existait pas.
    pub fn remove_field(&mut self, id: FieldId) -> bool {
        let before = self.fields.len();
        self.fields.retain(|(f, _)| *f != id);
        self.fields.len() != before
    }

    /// Identifiants des champs chargés.
    #[must_use]
    pub fn field_ids(&self) -> Vec<FieldId> {
        self.fields.iter().map(|(id, _)| *id).collect()
    }

    /// `true` si aucun champ n'est chargé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.fields.is_empty()
    }

    /// Bilan courant.
    #[must_use]
    pub fn stats(&self) -> MassiveStats {
        let mut s = MassiveStats {
            fields: self.fields.len(),
            ..MassiveStats::default()
        };
        for (_, f) in &self.fields {
            s.instances += f
                .grid
                .cells
                .iter()
                .map(|c| c.instances.len())
                .sum::<usize>();
            s.resident_instances += f.grid.resident;
            s.cells += f.grid.cells.len();
            s.resident_cells += f.grid.resident_cells();
            s.lod0_triangles += f.shape.lod_triangles.0;
            s.lod1_triangles += f.shape.lod_triangles.1;
        }
        s
    }

    /// Streaming + culling : à appeler avant la passe de rendu qui dessine les champs.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        // Vue, et origine de l'image (phase 113).
        (camera, aspect, origin): (&Camera3d, f32, DVec3),
        (light, lamps): (&DirectionalLight, &LampInputs<'_>),
        foliage: Option<crate::FoliageParams>,
        continuous: bool,
    ) {
        if self.fields.is_empty() {
            return;
        }
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let mut entries = vec![
            entry(0, self.scene_buffer.as_entire_binding()),
            entry(1, self.wind.as_entire_binding()),
            entry(2, wgpu::BindingResource::Sampler(&self.shadow_sampler)),
            entry(6, lamps.lights.as_entire_binding()),
            entry(8, wgpu::BindingResource::TextureView(lamps.point_shadows)),
        ];
        entries.extend(lamps.myriade.bind_entries());
        self.scene_group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.massive_scene_group"),
            layout: &self.scene_layout,
            entries: &entries,
        }));
        let view_proj = camera.view_projection(aspect);
        let scene = SceneUniform {
            view_proj: view_proj.to_cols_array_2d(),
            camera_pos: camera.position.extend(1.0).to_array(),
            light_dir: light
                .direction
                .normalize_or(Vec3::NEG_Y)
                .extend(0.0)
                .to_array(),
            light_color: (light.color * light.intensity).extend(1.0).to_array(),
            ambient: light.ambient.extend(1.0).to_array(),
            nature: foliage.map_or([0.0; 4], |f| [f.wind.x, f.wind.y, f.time, f.snow]),
            tint: foliage.map_or([1.0; 4], |f| f.tint.extend(1.0).to_array()),
        };
        gpu.queue
            .write_buffer(&self.scene_buffer, 0, bytemuck::bytes_of(&scene));
        // Un tri montré d'ailleurs suit sa propre caméra ; le dessin, celle de l'image.
        let (camera, view_proj) = match &self.watched {
            Some((camera, aspect)) => (camera, camera.view_projection(*aspect)),
            None => (camera, view_proj),
        };
        let world_planes = frustum_planes(view_proj);
        for (_, field) in &mut self.fields {
            if let Some(looks) = field.new_looks.take() {
                gpu.queue
                    .write_buffer(&field.looks, 0, bytemuck::cast_slice(&looks));
            }
            // Tri et streaming dans le repère du champ, dessin dans celui de l'image.
            let shift = (field.settings.origin - origin).as_vec3().with_y(0.0);
            let (planes, eye) = if shift == Vec3::ZERO {
                (world_planes, camera.position)
            } else {
                let seen = view_proj * Mat4::from_translation(shift);
                (frustum_planes(seen), camera.position - shift)
            };
            if shift != field.shift {
                for uniform in &field.field_uniforms {
                    gpu.queue
                        .write_buffer(uniform, 8, bytemuck::cast_slice(&[shift.x, shift.z]));
                }
                field.shift = shift;
            }
            let cam2 = Vec2::new(eye.x, eye.z);
            let draw = field.settings.draw_distance.min(camera.far);
            let (uploads, changed) = field.grid.update(
                cam2,
                draw + field.shape.radius * 2.0,
                // Image isolée : pas d'image suivante, tout ce qui est à portée part d'un coup.
                if continuous {
                    field.settings.upload_budget
                } else {
                    usize::MAX
                },
            );
            for upload in &uploads {
                let packed: Vec<GpuInstance> = field.grid.cells[upload.cell].instances
                    [upload.range.clone()]
                .iter()
                .map(ScatterInstance::packed)
                .collect();
                let offset = u64::from(upload.page)
                    * (PAGE_SIZE * std::mem::size_of::<GpuInstance>()) as u64;
                gpu.queue
                    .write_buffer(&field.instances, offset, bytemuck::cast_slice(&packed));
            }
            if changed {
                gpu.queue.write_buffer(
                    &field.pages,
                    0,
                    bytemuck::cast_slice(&field.grid.page_counts),
                );
            }
            let (lod1, impostor) = field.settings.lod_distances(field.shape.radius);
            let capacity = (field.page_count as usize * PAGE_SIZE).max(PAGE_SIZE) as u32;
            let uniform = CullUniform {
                planes,
                camera: eye.extend(1.0).to_array(),
                lod: [lod1, impostor, draw, field.shape.radius],
                center: field
                    .shape
                    .chain_center
                    .extend(field.settings.thin_distance(field.shape.radius))
                    .to_array(),
                info: [
                    capacity,
                    field.page_count,
                    field.settings.near_cutoff.max(0.0).to_bits(),
                    0,
                ],
            };
            gpu.queue
                .write_buffer(&field.cull_uniform, 0, bytemuck::bytes_of(&uniform));
            encoder.copy_buffer_to_buffer(&field.args_template, 0, &field.args, 0, 60);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.massive_cull_pass"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.cull_pipeline);
        for (_, field) in &self.fields {
            if field.page_count == 0 {
                continue;
            }
            let groups = field.page_count * (PAGE_SIZE as u32 / 256);
            let x = groups.min(65_535);
            let y = groups.div_ceil(x);
            pass.set_bind_group(0, &field.cull_group, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
    }

    /// Prépare les pipelines pour une passe à `samples` échantillons MSAA.
    pub fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if !self.pipelines.iter().any(|(n, _, _)| *n == samples) {
            let (mesh, impostor) = draw_pipelines(
                device,
                &self.shader,
                (&self.mesh_layout, &self.impostor_layout),
                samples,
            );
            self.pipelines.push((samples, mesh, impostor));
        }
    }

    /// Dessine les champs dans la passe HDR de la scène (`samples` échantillons, préparés par
    /// [`Self::ensure_samples`]). `clouds` : groupe des nuages.
    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, clouds: &wgpu::BindGroup, samples: u32) {
        let Some((_, mesh_pipeline, impostor_pipeline)) =
            self.pipelines.iter().find(|(n, _, _)| *n == samples)
        else {
            return;
        };
        let Some(scene) = self
            .scene_group
            .as_ref()
            .filter(|_| !self.fields.is_empty())
        else {
            return;
        };
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(3, clouds, &[]);
        pass.set_pipeline(mesh_pipeline);
        // Du plus proche au plus loin, tous champs confondus : ce qui est devant cache le reste.
        for level in 0..2 {
            for (_, field) in &self.fields {
                let Some(lod) = field.shape.lods.get(level) else {
                    continue;
                };
                pass.set_bind_group(1, &field.draw_groups[level], &[]);
                pass.set_vertex_buffer(0, lod.vertices.slice(..));
                pass.set_index_buffer(lod.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed_indirect(&field.args, level as u64 * 20);
            }
        }
        pass.set_pipeline(impostor_pipeline);
        pass.set_index_buffer(self.quad_indices.slice(..), wgpu::IndexFormat::Uint32);
        for (_, field) in &self.fields {
            pass.set_bind_group(1, &field.draw_groups[2], &[]);
            pass.set_bind_group(2, &field.shape.atlas_group, &[]);
            pass.draw_indexed_indirect(&field.args, 40);
        }
    }

    /// Occurrences dessinées à la dernière image, par champ : `[LOD 0, LOD 1, imposteurs]`.
    /// Relit le GPU (bloquant) : pour les tests et les outils, pas à chaque image.
    ///
    /// # Errors
    /// [`RenderError::Readback`] si la relecture échoue.
    pub fn visible_counts(
        &self,
        gpu: &GpuContext,
    ) -> Result<Vec<(FieldId, [u32; 3])>, RenderError> {
        let mut out = Vec::with_capacity(self.fields.len());
        for (id, field) in &self.fields {
            let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.massive_args_readback"),
                size: 60,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.massive_readback"),
                });
            encoder.copy_buffer_to_buffer(&field.args, 0, &staging, 0, 60);
            gpu.queue.submit([encoder.finish()]);
            let slice = staging.slice(..);
            let (tx, rx) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |r| {
                let _ = tx.send(r);
            });
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| RenderError::Readback(e.to_string()))?;
            rx.recv()
                .map_err(|e| RenderError::Readback(e.to_string()))?
                .map_err(|e| RenderError::Readback(e.to_string()))?;
            let data = staging
                .get_mapped_range(..)
                .map_err(|e| RenderError::Readback(e.to_string()))?;
            let words: &[u32] = bytemuck::cast_slice(&data);
            out.push((*id, [words[1], words[6], words[11]]));
        }
        Ok(out)
    }

    /// Erreur lisible pour un champ inconnu.
    #[must_use]
    pub fn unknown_field(&self, id: FieldId) -> RenderError {
        RenderError::UnknownField {
            requested: id.0,
            existing: format_ids(self.fields.iter().map(|(f, _)| f.0)),
        }
    }
}

fn upload_lod(device: &wgpu::Device, mesh: &LodMesh) -> GpuLod {
    GpuLod {
        vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.massive_lod_vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        }),
        indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.massive_lod_indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: wgpu::BufferUsages::INDEX,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_sizes_match_wgsl() {
        assert_eq!(std::mem::size_of::<CullUniform>(), 160);
        assert_eq!(std::mem::size_of::<SceneUniform>(), 160);
        assert_eq!(std::mem::size_of::<FieldUniform>(), 48);
        assert_eq!(std::mem::size_of::<GpuInstance>(), 20);
        assert_eq!(std::mem::size_of::<LodVertex>(), 28);
    }

    #[test]
    fn frustum_keeps_points_in_front() {
        let cam = Camera3d::look_at(Vec3::new(0.0, 2.0, 10.0), Vec3::ZERO);
        let planes = frustum_planes(cam.view_projection(1.0));
        let inside = |p: Vec3| {
            planes
                .iter()
                .all(|pl| Vec4::from(*pl).truncate().dot(p) + pl[3] >= 0.0)
        };
        assert!(inside(Vec3::ZERO));
        assert!(!inside(Vec3::new(0.0, 0.0, 30.0)), "derrière la caméra");
        assert!(!inside(Vec3::new(500.0, 0.0, 0.0)), "hors champ");
    }
}

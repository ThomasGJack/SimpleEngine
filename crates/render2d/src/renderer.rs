//! Moteur de rendu 2D éclairé : sprites avec normal maps, lumières 2D, masque d'ombres.

use std::collections::HashMap;

use bytemuck::{Pod, Zeroable};
use glam::Vec2;
use se_render::{Camera2d, GpuContext, ImageData, RenderError, TextureFilter, TextureId};
use wgpu::util::DeviceExt;

/// Nombre maximal de lumières par image (les plus proches du centre de l'écran gardées).
pub const MAX_LIGHTS: usize = 128;

/// Un sprite à dessiner.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sprite2d {
    /// Texture de couleur.
    pub texture: TextureId,
    /// Normal map (même cadrage) ; `None` = surface plate.
    pub normal: Option<TextureId>,
    /// Centre dans le monde, en mètres.
    pub position: Vec2,
    /// Taille en mètres (négative = retournée).
    pub size: Vec2,
    /// Rotation en radians, sens anti-horaire.
    pub rotation: f32,
    /// Teinte RGBA linéaire.
    pub color: [f32; 4],
    /// `[u0, v0, u1, v1]`, `v = 0` en haut.
    pub uv: [f32; 4],
    /// Filtrage propre ; `None` = filtrage par défaut.
    pub filter: Option<TextureFilter>,
    /// Reçoit l'éclairage 2D (`false` : interface, météo, effets lumineux).
    pub lit: bool,
}

impl Sprite2d {
    /// Sprite éclairé, sans teinte ni normal map.
    #[must_use]
    pub fn new(texture: TextureId, position: Vec2, size: Vec2) -> Self {
        Self {
            texture,
            normal: None,
            position,
            size,
            rotation: 0.0,
            color: [1.0; 4],
            uv: [0.0, 0.0, 1.0, 1.0],
            filter: None,
            lit: true,
        }
    }
}

/// Lumière 2D d'une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Light2d {
    /// Position dans le monde.
    pub position: Vec2,
    /// Hauteur fictive (relief des normal maps), en mètres.
    pub height: f32,
    /// Portée en mètres.
    pub radius: f32,
    /// Couleur RGB linéaire.
    pub color: [f32; 3],
    /// Intensité.
    pub intensity: f32,
    /// Cône : `Some((direction en radians, ouverture totale en radians))`, `None` = point.
    pub cone: Option<(f32, f32)>,
    /// Projette des ombres.
    pub shadows: bool,
}

impl Light2d {
    /// Lumière ponctuelle blanche.
    #[must_use]
    pub fn point(position: Vec2, radius: f32) -> Self {
        Self {
            position,
            height: 1.0,
            radius,
            color: [1.0; 3],
            intensity: 1.0,
            cone: None,
            shadows: true,
        }
    }
}

/// Rectangle qui bloque la lumière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Occluder {
    /// Centre.
    pub center: Vec2,
    /// Taille en mètres.
    pub size: Vec2,
    /// Rotation en radians.
    pub rotation: f32,
}

/// Tout ce qu'il faut pour une image 2D.
#[derive(Debug, Clone, Copy)]
pub struct Frame2d<'a> {
    /// Caméra.
    pub camera: &'a Camera2d,
    /// Sprites, dans l'ordre de dessin (arrière → avant).
    pub sprites: &'a [Sprite2d],
    /// Lumières.
    pub lights: &'a [Light2d],
    /// Occulteurs.
    pub occluders: &'a [Occluder],
    /// Ambiante RGB linéaire.
    pub ambient: [f32; 3],
    /// Éclairage actif (sinon : rendu identique au moteur de sprites de base).
    pub lighting: bool,
    /// Ombres actives.
    pub shadows: bool,
    /// Couleur de fond RGBA linéaire.
    pub clear_color: [f64; 4],
}

impl<'a> Frame2d<'a> {
    /// Image sans éclairage.
    #[must_use]
    pub fn unlit(camera: &'a Camera2d, sprites: &'a [Sprite2d]) -> Self {
        Self {
            camera,
            sprites,
            lights: &[],
            occluders: &[],
            ambient: [1.0; 3],
            lighting: false,
            shadows: false,
            clear_color: [0.05, 0.05, 0.08, 1.0],
        }
    }
}

/// Statistiques de la dernière image (bench, `server_metrics` côté client).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DrawStats {
    /// Sprites dessinés.
    pub sprites: usize,
    /// Appels de dessin.
    pub draw_calls: usize,
    /// Lumières utilisées.
    pub lights: usize,
    /// Occulteurs.
    pub occluders: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Instance {
    position: [f32; 2],
    size: [f32; 2],
    color: [f32; 4],
    rotation: [f32; 2],
    uv: [f32; 4],
    flags: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct OccluderInstance {
    center: [f32; 2],
    size: [f32; 2],
    rotation: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct Params {
    view_proj: [[f32; 4]; 4],
    ambient: [f32; 4],
    counts: [f32; 4],
    /// Colonnes complétées à 4 (alignement WGSL `mat3x3`).
    color_matrix: [[f32; 4]; 3],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    position: [f32; 4],
    color: [f32; 4],
    cone: [f32; 4],
}

impl GpuLight {
    fn from_light(l: &Light2d) -> Self {
        let cone = match l.cone {
            Some((dir, angle)) => [
                dir.cos(),
                dir.sin(),
                (angle * 0.5).clamp(0.0, 3.1).cos(),
                0.0,
            ],
            None => [1.0, 0.0, -2.0, 0.0],
        };
        let [r, g, b] = l.color;
        Self {
            position: [
                l.position.x,
                l.position.y,
                l.height.max(0.01),
                l.radius.max(0.01),
            ],
            color: [
                r * l.intensity,
                g * l.intensity,
                b * l.intensity,
                if l.shadows { 1.0 } else { 0.0 },
            ],
            cone,
        }
    }
}

const QUAD_CORNERS: [[f32; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
const QUAD_INDICES: [u16; 6] = [0, 1, 2, 0, 2, 3];
const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

struct Texture2d {
    width: u32,
    height: u32,
    view: wgpu::TextureView,
    normal: bool,
    _texture: wgpu::Texture,
}

/// Suite de sprites partageant textures et filtrage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Batch {
    key: (u32, u32, usize),
    start: u32,
    end: u32,
}

fn build_batches(sprites: &[Sprite2d], default_filter: TextureFilter, flat: u32) -> Vec<Batch> {
    let mut batches: Vec<Batch> = Vec::new();
    for (i, s) in (0u32..).zip(sprites) {
        let filter = s.filter.unwrap_or(default_filter);
        let key = (
            s.texture.0,
            s.normal.map_or(flat, |n| n.0),
            usize::from(filter == TextureFilter::Linear),
        );
        match batches.last_mut() {
            Some(last) if last.key == key => last.end = i + 1,
            _ => batches.push(Batch {
                key,
                start: i,
                end: i + 1,
            }),
        }
    }
    batches
}

/// Garde les `MAX_LIGHTS` lumières les plus utiles : celles qui touchent la vue, les plus
/// proches du centre d'abord.
fn select_lights(lights: &[Light2d], center: Vec2, half: Vec2) -> Vec<GpuLight> {
    let mut visible: Vec<(f32, &Light2d)> = lights
        .iter()
        .filter(|l| {
            let d = (l.position - center).abs() - half;
            d.x < l.radius && d.y < l.radius && l.intensity > 0.0 && l.radius > 0.0
        })
        .map(|l| (l.position.distance_squared(center), l))
        .collect();
    visible.sort_by(|a, b| a.0.total_cmp(&b.0));
    visible
        .into_iter()
        .take(MAX_LIGHTS)
        .map(|(_, l)| GpuLight::from_light(l))
        .collect()
}

/// Moteur de rendu 2D éclairé.
///
/// Garde ses propres textures : un [`TextureId`] n'est valable que pour ce moteur.
/// Les textures 0 (blanc) et 1 (normale plate) sont créées d'office.
pub struct Renderer2d {
    pipeline: wgpu::RenderPipeline,
    occluder_pipeline: wgpu::RenderPipeline,
    scene_layout: wgpu::BindGroupLayout,
    occluder_group: wgpu::BindGroup,
    texture_layout: wgpu::BindGroupLayout,
    samplers: [wgpu::Sampler; 2],
    mask_sampler: wgpu::Sampler,
    params: wgpu::Buffer,
    lights: wgpu::Buffer,
    quad_vertices: wgpu::Buffer,
    quad_indices: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_capacity: usize,
    occluders: wgpu::Buffer,
    occluder_capacity: usize,
    mask: Option<((u32, u32), wgpu::Texture, wgpu::BindGroup)>,
    textures: Vec<Texture2d>,
    groups: HashMap<(u32, u32, usize), wgpu::BindGroup>,
    default_filter: TextureFilter,
    stats: DrawStats,
    /// Matrice de couleur appliquée à toute l'image (lignes, RGB linéaire) : filtre
    /// daltonisme du joueur. Identité par défaut.
    pub color_matrix: [[f32; 3]; 3],
}

impl Renderer2d {
    /// Texture blanche intégrée (teintée par `Sprite2d::color`).
    pub const WHITE: TextureId = TextureId(0);
    /// Normal map plate intégrée.
    pub const FLAT_NORMAL: TextureId = TextureId(1);

    /// Crée les pipelines pour une cible au format `target_format`.
    #[must_use]
    pub fn new(gpu: &GpuContext, target_format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let lit_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render2d.lit"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lit.wgsl").into()),
        });
        let occ_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render2d.occluder"),
            source: wgpu::ShaderSource::Wgsl(include_str!("occluder.wgsl").into()),
        });
        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let texture_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render2d.scene_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(2),
                sampler_entry(3),
            ],
        });
        let occluder_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render2d.occluder_layout"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::VERTEX)],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render2d.texture_layout"),
            entries: &[texture_entry(0), texture_entry(1), sampler_entry(2)],
        });

        let quad_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 2]>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x2],
        };
        let lit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render2d.lit_layout"),
            bind_group_layouts: &[Some(&scene_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("se_render2d.lit_pipeline"),
            layout: Some(&lit_layout),
            vertex: wgpu::VertexState {
                module: &lit_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(quad_layout.clone()),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Instance>() as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Float32x4, 4 => Float32x2, 5 => Float32x4, 6 => Float32x2],
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &lit_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let occ_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render2d.occluder_pipeline_layout"),
            bind_group_layouts: &[Some(&occluder_layout)],
            immediate_size: 0,
        });
        let occluder_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("se_render2d.occluder_pipeline"),
            layout: Some(&occ_layout),
            vertex: wgpu::VertexState {
                module: &occ_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(quad_layout),
                    Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<OccluderInstance>()
                            as wgpu::BufferAddress,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Float32x2],
                    }),
                ],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &occ_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: MASK_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let make_sampler = |mode: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render2d.sampler"),
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: mode,
                min_filter: mode,
                ..Default::default()
            })
        };
        let samplers = [
            make_sampler(wgpu::FilterMode::Nearest),
            make_sampler(wgpu::FilterMode::Linear),
        ];
        let mask_sampler = make_sampler(wgpu::FilterMode::Nearest);
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render2d.params"),
            size: std::mem::size_of::<Params>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let lights = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render2d.lights"),
            size: (MAX_LIGHTS * std::mem::size_of::<GpuLight>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let occluder_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render2d.occluder_group"),
            layout: &occluder_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: params.as_entire_binding(),
            }],
        });
        let quad_vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render2d.quad_vertices"),
            contents: bytemuck::cast_slice(&QUAD_CORNERS),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let quad_indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render2d.quad_indices"),
            contents: bytemuck::cast_slice(&QUAD_INDICES),
            usage: wgpu::BufferUsages::INDEX,
        });
        let instance_capacity = 256;
        let occluder_capacity = 64;
        let mut renderer = Self {
            pipeline,
            occluder_pipeline,
            scene_layout,
            occluder_group,
            texture_layout,
            samplers,
            mask_sampler,
            params,
            lights,
            quad_vertices,
            quad_indices,
            instances: vertex_buffer::<Instance>(device, instance_capacity, "instances"),
            instance_capacity,
            occluders: vertex_buffer::<OccluderInstance>(device, occluder_capacity, "occluders"),
            occluder_capacity,
            mask: None,
            textures: Vec::new(),
            groups: HashMap::new(),
            default_filter: TextureFilter::default(),
            stats: DrawStats::default(),
            color_matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        };
        // Textures intégrées : la création d'une image 1×1 valide ne peut pas échouer.
        if let Ok(white) = ImageData::from_rgba(1, 1, vec![255; 4]) {
            let _ = renderer.load_texture(gpu, &white);
        }
        if let Ok(flat) = ImageData::from_rgba(1, 1, vec![128, 128, 255, 255]) {
            let _ = renderer.load_normal_map(gpu, &flat);
        }
        renderer
    }

    /// Envoie une image de couleur (sRGB) au GPU.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] si l'image dépasse la taille maximale du GPU.
    pub fn load_texture(
        &mut self,
        gpu: &GpuContext,
        image: &ImageData,
    ) -> Result<TextureId, RenderError> {
        let texture = upload(gpu, image, false)?;
        self.push(texture)
    }

    /// Envoie une normal map (valeurs linéaires, pas de conversion sRGB) au GPU.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] si l'image dépasse la taille maximale du GPU.
    pub fn load_normal_map(
        &mut self,
        gpu: &GpuContext,
        image: &ImageData,
    ) -> Result<TextureId, RenderError> {
        let texture = upload(gpu, image, true)?;
        self.push(texture)
    }

    fn push(&mut self, texture: Texture2d) -> Result<TextureId, RenderError> {
        let id = u32::try_from(self.textures.len()).map_err(|_| RenderError::InvalidImageSize {
            width: 0,
            height: 0,
            max: 0,
        })?;
        self.textures.push(texture);
        Ok(TextureId(id))
    }

    /// Remplace la texture `id` (rechargement à chaud), en gardant son type (couleur ou
    /// normal map) et son identifiant.
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si `id` n'existe pas.
    pub fn replace_texture(
        &mut self,
        gpu: &GpuContext,
        id: TextureId,
        image: &ImageData,
    ) -> Result<(), RenderError> {
        let normal = self
            .textures
            .get(id.0 as usize)
            .map(|t| t.normal)
            .ok_or_else(|| self.unknown(id))?;
        let texture = upload(gpu, image, normal)?;
        if let Some(slot) = self.textures.get_mut(id.0 as usize) {
            *slot = texture;
        }
        self.groups.retain(|k, _| k.0 != id.0 && k.1 != id.0);
        Ok(())
    }

    /// Taille en pixels d'une texture.
    #[must_use]
    pub fn texture_size(&self, id: TextureId) -> Option<(u32, u32)> {
        self.textures
            .get(id.0 as usize)
            .map(|t| (t.width, t.height))
    }

    /// Nombre de textures chargées (dont les 2 intégrées).
    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Filtrage par défaut.
    pub fn set_default_filter(&mut self, filter: TextureFilter) {
        self.default_filter = filter;
    }

    /// Statistiques de la dernière image.
    #[must_use]
    pub fn stats(&self) -> DrawStats {
        self.stats
    }

    fn unknown(&self, id: TextureId) -> RenderError {
        let count = self.textures.len();
        let existing = if count == 0 {
            "aucune".to_owned()
        } else {
            format!("0 à {}", count - 1)
        };
        RenderError::UnknownTexture {
            requested: id.0,
            existing,
        }
    }

    fn check(&self, sprites: &[Sprite2d]) -> Result<(), RenderError> {
        let n = self.textures.len() as u32;
        for s in sprites {
            if s.texture.0 >= n {
                return Err(self.unknown(s.texture));
            }
            if let Some(normal) = s.normal
                && normal.0 >= n
            {
                return Err(self.unknown(normal));
            }
        }
        Ok(())
    }

    fn ensure_mask(&mut self, gpu: &GpuContext, size: (u32, u32)) {
        if self.mask.as_ref().is_some_and(|(s, _, _)| *s == size) {
            return;
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render2d.occluder_mask"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MASK_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render2d.scene_group"),
            layout: &self.scene_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.lights.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.mask_sampler),
                },
            ],
        });
        self.mask = Some((size, texture, group));
    }

    fn texture_group(&mut self, gpu: &GpuContext, key: (u32, u32, usize)) {
        if self.groups.contains_key(&key) {
            return;
        }
        let (Some(color), Some(normal)) = (
            self.textures.get(key.0 as usize),
            self.textures.get(key.1 as usize),
        ) else {
            return;
        };
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render2d.texture_group"),
            layout: &self.texture_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&color.view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&normal.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.samplers[key.2]),
                },
            ],
        });
        self.groups.insert(key, group);
    }

    /// Enregistre dans `encoder` le dessin de `frame` vers `target` (`target_size` en pixels).
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si un sprite référence une texture non chargée.
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        frame: &Frame2d<'_>,
    ) -> Result<(), RenderError> {
        self.check(frame.sprites)?;
        let device = &gpu.device;
        let aspect = target_size.0.max(1) as f32 / target_size.1.max(1) as f32;
        let half = frame.camera.visible_size(aspect) * 0.5;
        let lights = if frame.lighting {
            select_lights(frame.lights, frame.camera.position, half)
        } else {
            Vec::new()
        };
        let use_shadows =
            frame.lighting && frame.shadows && lights.iter().any(|l| l.color[3] > 0.5);
        let [ar, ag, ab] = frame.ambient;
        let m = &self.color_matrix;
        let params = Params {
            view_proj: frame.camera.view_projection(aspect).to_cols_array_2d(),
            ambient: [ar, ag, ab, if frame.lighting { 1.0 } else { 0.0 }],
            counts: [
                lights.len() as f32,
                if use_shadows { 1.0 } else { 0.0 },
                0.0,
                0.0,
            ],
            color_matrix: [0, 1, 2].map(|c| [m[0][c], m[1][c], m[2][c], 0.0]),
        };
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        if !lights.is_empty() {
            gpu.queue
                .write_buffer(&self.lights, 0, bytemuck::cast_slice(&lights));
        }

        // Masque des occulteurs (toujours effacé : le shader le lit même sans ombres).
        self.ensure_mask(gpu, target_size);
        let occluders: Vec<OccluderInstance> = if use_shadows {
            frame
                .occluders
                .iter()
                .map(|o| OccluderInstance {
                    center: o.center.to_array(),
                    size: o.size.to_array(),
                    rotation: [o.rotation.cos(), o.rotation.sin()],
                })
                .collect()
        } else {
            Vec::new()
        };
        if occluders.len() > self.occluder_capacity {
            self.occluder_capacity = occluders.len().next_power_of_two();
            self.occluders =
                vertex_buffer::<OccluderInstance>(device, self.occluder_capacity, "occluders");
        }
        if !occluders.is_empty() {
            gpu.queue
                .write_buffer(&self.occluders, 0, bytemuck::cast_slice(&occluders));
        }
        if let Some((_, mask, _)) = &self.mask {
            let mask_view = mask.create_view(&wgpu::TextureViewDescriptor::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render2d.occluder_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &mask_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !occluders.is_empty() {
                pass.set_pipeline(&self.occluder_pipeline);
                pass.set_bind_group(0, &self.occluder_group, &[]);
                pass.set_vertex_buffer(0, self.quad_vertices.slice(..));
                pass.set_vertex_buffer(1, self.occluders.slice(..));
                pass.set_index_buffer(self.quad_indices.slice(..), wgpu::IndexFormat::Uint16);
                pass.draw_indexed(0..6, 0, 0..occluders.len() as u32);
            }
        }

        // Sprites.
        if frame.sprites.len() > self.instance_capacity {
            self.instance_capacity = frame.sprites.len().next_power_of_two();
            self.instances = vertex_buffer::<Instance>(device, self.instance_capacity, "instances");
        }
        let instances: Vec<Instance> = frame
            .sprites
            .iter()
            .map(|s| Instance {
                position: s.position.to_array(),
                size: s.size.to_array(),
                color: s.color,
                rotation: [s.rotation.cos(), s.rotation.sin()],
                uv: s.uv,
                flags: [if s.lit { 1.0 } else { 0.0 }, 0.0],
            })
            .collect();
        if !instances.is_empty() {
            gpu.queue
                .write_buffer(&self.instances, 0, bytemuck::cast_slice(&instances));
        }
        let batches = build_batches(frame.sprites, self.default_filter, Self::FLAT_NORMAL.0);
        for batch in &batches {
            self.texture_group(gpu, batch.key);
        }
        let [r, g, b, a] = frame.clear_color;
        let m = self.color_matrix.map(|row| row.map(f64::from));
        let [r, g, b] = m.map(|row| row[0] * r + row[1] * g + row[2] * b);
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render2d.sprite_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.stats = DrawStats {
            sprites: instances.len(),
            draw_calls: batches.len(),
            lights: lights.len(),
            occluders: occluders.len(),
        };
        let Some((_, _, scene_group)) = &self.mask else {
            return Ok(());
        };
        if instances.is_empty() {
            return Ok(());
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, scene_group, &[]);
        pass.set_vertex_buffer(0, self.quad_vertices.slice(..));
        pass.set_vertex_buffer(1, self.instances.slice(..));
        pass.set_index_buffer(self.quad_indices.slice(..), wgpu::IndexFormat::Uint16);
        for batch in batches {
            if let Some(group) = self.groups.get(&batch.key) {
                pass.set_bind_group(1, group, &[]);
                pass.draw_indexed(0..6, 0, batch.start..batch.end);
            }
        }
        Ok(())
    }
}

fn vertex_buffer<T>(device: &wgpu::Device, capacity: usize, label: &str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(&format!("se_render2d.{label}")),
        size: (capacity.max(1) * std::mem::size_of::<T>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn upload(gpu: &GpuContext, image: &ImageData, normal: bool) -> Result<Texture2d, RenderError> {
    let max = gpu.max_texture_size();
    let (width, height) = (image.width(), image.height());
    if width > max || height > max {
        return Err(RenderError::InvalidImageSize { width, height, max });
    }
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let up = image.upload(gpu.device.features(), normal);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(if normal {
            "se_render2d.normal_map"
        } else {
            "se_render2d.texture"
        }),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: up.format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        up.data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(up.bytes_per_row),
            rows_per_image: Some(up.rows),
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Ok(Texture2d {
        width,
        height,
        view,
        normal,
        _texture: texture,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_match_shader() {
        assert_eq!(std::mem::size_of::<Instance>(), 64);
        assert_eq!(std::mem::size_of::<GpuLight>(), 48);
        // mat4x4 (64) + ambiance (16) + compteurs (16) + mat3x3 WGSL (3 colonnes de 16 octets).
        assert_eq!(std::mem::size_of::<Params>(), 144);
    }

    #[test]
    fn batches_split_on_normal_and_filter() {
        let a = Sprite2d::new(TextureId(2), Vec2::ZERO, Vec2::ONE);
        let b = Sprite2d {
            normal: Some(TextureId(3)),
            ..a
        };
        let c = Sprite2d {
            filter: Some(TextureFilter::Linear),
            ..b
        };
        let batches = build_batches(&[a, a, b, c, c], TextureFilter::Nearest, 1);
        let ranges: Vec<_> = batches.iter().map(|b| (b.start, b.end)).collect();
        assert_eq!(ranges, vec![(0, 2), (2, 3), (3, 5)]);
    }

    #[test]
    fn far_lights_are_culled_and_nearest_kept() {
        let near = Light2d::point(Vec2::new(1.0, 0.0), 2.0);
        let far = Light2d::point(Vec2::new(100.0, 0.0), 2.0);
        let kept = select_lights(&[far, near], Vec2::ZERO, Vec2::new(5.0, 5.0));
        assert_eq!(kept.len(), 1);
        assert!((kept[0].position[0] - 1.0).abs() < 1e-6);
        let many: Vec<_> = (0..300)
            .map(|i| Light2d::point(Vec2::new(i as f32 * 0.01, 0.0), 1.0))
            .collect();
        assert_eq!(
            select_lights(&many, Vec2::ZERO, Vec2::ONE).len(),
            MAX_LIGHTS
        );
    }
}

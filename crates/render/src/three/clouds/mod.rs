//! Phase 159 : nuages du ciel vivant (cumulus, stratus, cirrus, cumulonimbus, rideaux de
//! pluie). Une marche de rayon traverse un volume décrit par deux cartes vues de dessus, l'une
//! fine autour de la caméra, l'autre large ; la lumière suit les fonctions de phase de
//! [`optics`], d'où le halo et l'arc-en-ciel. Une carte d'ombre donne la part du soleil qui
//! atteint le sol.

mod optics;

use std::sync::Arc;

use glam::{Vec2, Vec3};
use wgpu::util::DeviceExt;

use crate::GpuContext;
use crate::three::nature::{NatureTargets, Sky, sun_transmittance};
use crate::three::pipelines;

/// Côté du bruit 3D.
const NOISE_SIDE: u32 = 128;
/// Côté de la carte d'ombre.
const SHADOW_SIDE: u32 = 512;
/// Éclairs montrés à la fois.
pub const MAX_FLASHES: usize = 4;
/// Part de la lumière que renvoie le sol sous les nuages.
const GROUND_ALBEDO: f32 = 0.18;

/// Nuages qui montent, vus de dessus.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudMap {
    /// Centre (X, Z) en m.
    pub center: Vec2,
    /// Demi-côté (m).
    pub half: f32,
    /// Points par côté.
    pub side: u32,
    /// Par point, rangés par Z puis X : épaisseur au-dessus de la base (km), matière (0 à 1),
    /// pluie (mm/h), enclume (0 à 1).
    pub texels: Arc<Vec<[f32; 4]>>,
    /// Change quand `texels` change : la carte n'est renvoyée au GPU qu'à ce moment.
    pub revision: u64,
}

/// Couche de stratus.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StratusLayer {
    /// Part du ciel couverte (0 à 1).
    pub cover: f32,
    /// Base (m).
    pub base: f32,
    /// Sommet (m).
    pub top: f32,
    /// Pluie qui en tombe (mm/h).
    pub rain: f32,
}

/// Lumière d'un éclair dans les nuages.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct CloudFlash {
    /// Position (m).
    pub position: Vec3,
    /// Force (0 à 1 environ).
    pub power: f32,
    /// Pied de l'éclair (X, Z) s'il touche le sol.
    pub foot: Option<Vec2>,
    /// Graine de sa forme (0 à 1).
    pub seed: f32,
}

/// Nuages d'une image.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CloudScene {
    /// Base des cumulus et des orages (m).
    pub base: f32,
    /// Altitude où il gèle (m).
    pub freezing: f32,
    /// Couche de stratus.
    pub stratus: StratusLayer,
    /// Part du ciel couverte de cirrus (0 à 1).
    pub cirrus: f32,
    /// Altitude des cirrus (m).
    pub cirrus_altitude: f32,
    /// Sommet des plus hauts nuages (m) : les enclumes occupent les 1500 derniers mètres.
    pub top: f32,
    /// Chemin déjà parcouru par l'air (X, Z), en bas et en haut (m).
    pub drift: [Vec2; 2],
    /// Carte fine autour de la caméra.
    pub near: CloudMap,
    /// Carte large.
    pub far: CloudMap,
    /// `true` s'il pleut quelque part sur les cartes.
    pub raining: bool,
    /// Éclairs en cours : les [`MAX_FLASHES`] premiers comptent.
    pub flashes: Vec<CloudFlash>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CloudUniform {
    near_map: [f32; 4],
    far_map: [f32; 4],
    stratus: [f32; 4],
    cirrus: [f32; 4],
    drift: [f32; 4],
    sun: [f32; 4],
    toward: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    flashes: [[f32; 4]; MAX_FLASHES],
    bolts: [[f32; 4]; MAX_FLASHES],
}

/// Nombre à demi-précision (0 à 65504), ce qu'une texture filtrable sait garder.
fn half(x: f32) -> u16 {
    let x = x.clamp(0.0, 65_504.0);
    if x < 6.0e-5 {
        return (x * 16_777_216.0).round() as u16;
    }
    // L'arrondi peut passer à l'exposant suivant : l'addition s'en occupe.
    let bits = x.to_bits() + 0x1000;
    ((bits >> 13) - (112 << 10)) as u16
}

struct MapTexture {
    texture: wgpu::Texture,
    side: u32,
    revision: Option<u64>,
}

impl MapTexture {
    fn new(device: &wgpu::Device, side: u32) -> Self {
        Self {
            texture: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("se_render.cloud_map"),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            }),
            side,
            revision: None,
        }
    }

    /// Envoie `map` si elle a changé. Renvoie `true` si la texture a été recréée.
    fn update(&mut self, gpu: &GpuContext, map: &CloudMap) -> bool {
        let side = map.side.max(1);
        let grown = side != self.side;
        if grown {
            *self = Self::new(&gpu.device, side);
        }
        if self.revision == Some(map.revision) || map.texels.len() != (side * side) as usize {
            return grown;
        }
        self.revision = Some(map.revision);
        let data: Vec<[u16; 4]> = map.texels.iter().map(|t| t.map(half)).collect();
        gpu.queue.write_texture(
            self.texture.as_image_copy(),
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(side * 8),
                rows_per_image: None,
            },
            self.texture.size(),
        );
        grown
    }

    fn view(&self) -> wgpu::TextureView {
        self.texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// Ce qui ne sert qu'à un ciel vivant, créé au premier qui se montre.
struct Engine {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: Vec<(u32, wgpu::RenderPipeline)>,
    over: wgpu::RenderPipeline,
    depth_layout: wgpu::BindGroupLayout,
    shadow: wgpu::ComputePipeline,
    shadow_out: wgpu::BindGroup,
    write_layout: wgpu::BindGroupLayout,
    write_group: wgpu::BindGroup,
}

/// Textures du groupe des nuages : vides (1 × 1) tant qu'aucun ciel vivant ne se montre.
struct Views {
    near: MapTexture,
    far: MapTexture,
    noise: wgpu::TextureView,
    shadow: wgpu::TextureView,
    phases: wgpu::Buffer,
}

/// Dessine les nuages du ciel vivant et prête leur ombre au reste de la scène.
pub(crate) struct CloudRenderer {
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    samplers: [wgpu::Sampler; 2],
    views: Views,
    engine: Option<Engine>,
    active: bool,
    frame: u32,
}

/// Liaisons de l'état des nuages, de leur ombre et de son échantillonneur dans le groupe des
/// nuages.
const OWN_BINDINGS: [u32; 3] = [0, 7, 5];

/// WGSL : état des nuages et fonction `cloud_shadow`, au groupe et aux liaisons donnés.
pub(crate) fn data_source(group: u32, [data, shadow, edge]: [u32; 3]) -> String {
    include_str!("data.wgsl")
        .replace("@group(CLOUDS)", &format!("@group({group})"))
        .replace("B_DATA", &data.to_string())
        .replace("B_SHADOW", &shadow.to_string())
        .replace("B_EDGE", &edge.to_string())
}

/// WGSL : `cloud_shadow` avec le groupe des nuages en `group`.
pub(crate) fn shade_source(group: u32) -> String {
    data_source(group, OWN_BINDINGS)
}

/// WGSL : ombre et vue des nuages (`living_sky`), avec le groupe des nuages en `group`.
/// À placer derrière `nature/common.wgsl`.
pub(crate) fn living_source(group: u32) -> String {
    let living = include_str!("living.wgsl").replace("@group(CLOUDS)", &format!("@group({group})"));
    format!("{}\n{living}", shade_source(group))
}

fn sky_source(more: &str) -> String {
    [
        include_str!("../nature/common.wgsl"),
        &living_source(1),
        more,
    ]
    .join("\n")
}

/// Disposition du groupe des nuages ; `shaded` : avec la carte d'ombre (sauf pour qui l'écrit).
fn group_layout(device: &wgpu::Device, shaded: bool) -> wgpu::BindGroupLayout {
    let visibility = wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let texture = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
            multisampled: false,
        },
        count: None,
    };
    let sampler = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    };
    let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let mut entries = vec![
        buffer(0, wgpu::BufferBindingType::Uniform),
        texture(1, wgpu::TextureViewDimension::D2),
        texture(2, wgpu::TextureViewDimension::D2),
        texture(3, wgpu::TextureViewDimension::D3),
        sampler(4),
        sampler(5),
        buffer(6, wgpu::BufferBindingType::Storage { read_only: true }),
    ];
    if shaded {
        entries.push(texture(7, wgpu::TextureViewDimension::D2));
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.clouds_layout"),
        entries: &entries,
    })
}

/// Texture que remplit un shader de calcul, avec la disposition et le groupe pour l'écrire.
fn storage(
    device: &wgpu::Device,
    label: &str,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
) -> (wgpu::TextureView, wgpu::BindGroupLayout, wgpu::BindGroup) {
    let volume = size.depth_or_array_layers > 1;
    let view = device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: if volume {
                wgpu::TextureDimension::D3
            } else {
                wgpu::TextureDimension::D2
            },
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(label),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format,
                view_dimension: if volume {
                    wgpu::TextureViewDimension::D3
                } else {
                    wgpu::TextureViewDimension::D2
                },
            },
            count: None,
        }],
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout: &layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    });
    (view, layout, group)
}

/// Calcule une fois pour toutes le bruit 3D.
fn bake_noise(gpu: &GpuContext) -> wgpu::TextureView {
    let device = &gpu.device;
    let size = wgpu::Extent3d {
        width: NOISE_SIDE,
        height: NOISE_SIDE,
        depth_or_array_layers: NOISE_SIDE,
    };
    let (view, layout, group) = storage(
        device,
        "se_render.cloud_noise",
        size,
        wgpu::TextureFormat::Rgba8Unorm,
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("se_render.cloud_noise"),
        source: wgpu::ShaderSource::Wgsl(include_str!("noise.wgsl").into()),
    });
    let pipeline = compute(device, &module, "cs_noise", &[Some(&layout)]);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    {
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        let n = NOISE_SIDE / 4;
        pass.dispatch_workgroups(n, n, n);
    }
    gpu.queue.submit([encoder.finish()]);
    view
}

fn compute(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry: &str,
    groups: &[Option<&wgpu::BindGroupLayout>],
) -> wgpu::ComputePipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(entry),
        bind_group_layouts: groups,
        immediate_size: 0,
    });
    pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some(entry),
            layout: Some(&layout),
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    )
}

impl CloudRenderer {
    pub(crate) fn new(gpu: &GpuContext) -> Self {
        let device = &gpu.device;
        let sampler = |mode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render.clouds"),
                address_mode_u: mode,
                address_mode_v: mode,
                address_mode_w: mode,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            })
        };
        let samplers = [
            sampler(wgpu::AddressMode::Repeat),
            sampler(wgpu::AddressMode::ClampToEdge),
        ];
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.clouds_uniform"),
            size: std::mem::size_of::<CloudUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let empty = |dimension, view| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("se_render.no_clouds"),
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(view),
                    ..wgpu::TextureViewDescriptor::default()
                })
        };
        let views = Views {
            near: MapTexture::new(device, 1),
            far: MapTexture::new(device, 1),
            noise: empty(wgpu::TextureDimension::D3, wgpu::TextureViewDimension::D3),
            shadow: empty(wgpu::TextureDimension::D2, wgpu::TextureViewDimension::D2),
            phases: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.cloud_phases"),
                size: 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
        };
        let layout = group_layout(device, true);
        let group = bind(device, &layout, &uniform, &samplers, (&views, true));
        Self {
            layout,
            group,
            uniform,
            samplers,
            views,
            engine: None,
            active: false,
            frame: 0,
        }
    }

    /// Disposition et groupe des nuages (`cloud_shadow`, `living_sky`).
    pub(crate) fn shared(&self) -> (&wgpu::BindGroupLayout, &wgpu::BindGroup) {
        (&self.layout, &self.group)
    }

    /// État des nuages, carte d'ombre et échantillonneur, pour le groupe de la scène.
    pub(crate) fn shade(&self) -> (&wgpu::Buffer, &wgpu::TextureView, &wgpu::Sampler) {
        (&self.uniform, &self.views.shadow, &self.samplers[1])
    }

    /// `true` si l'image montre un ciel vivant.
    pub(crate) fn active(&self) -> bool {
        self.active
    }

    /// Crée au besoin ce que demande un ciel vivant. Renvoie `true` si la carte d'ombre est
    /// nouvelle. `nature` : disposition du groupe commun du ciel.
    pub(crate) fn wake(
        &mut self,
        gpu: &GpuContext,
        nature: &wgpu::BindGroupLayout,
        samples: u32,
    ) -> bool {
        let new = self.engine.is_none();
        if new {
            self.engine = Some(self.start(gpu, nature));
        }
        if let Some(engine) = &mut self.engine
            && !engine.pipelines.iter().any(|(n, _)| *n == samples)
        {
            let pipeline = NatureTargets::sky_pipeline(
                &gpu.device,
                ("se_render.living_sky", &engine.pipeline_layout),
                (&engine.shader, "vs_living", "fs_living"),
                samples,
            );
            engine.pipelines.push((samples, pipeline));
        }
        new
    }

    fn start(&mut self, gpu: &GpuContext, nature: &wgpu::BindGroupLayout) -> Engine {
        let device = &gpu.device;
        self.views.noise = bake_noise(gpu);
        self.views.phases = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.cloud_phases"),
            contents: bytemuck::cast_slice(&optics::phase_table()),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let (shadow_view, shadow_layout, shadow_out) = storage(
            device,
            "se_render.cloud_shadow",
            wgpu::Extent3d {
                width: SHADOW_SIDE,
                height: SHADOW_SIDE,
                depth_or_array_layers: 1,
            },
            wgpu::TextureFormat::Rgba16Float,
        );
        self.views.shadow = shadow_view;
        let write_layout = group_layout(device, false);
        let module = |label, more: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(sky_source(more).into()),
            })
        };
        let shadow = compute(
            device,
            &module("se_render.cloud_shadow", include_str!("shadow.wgsl")),
            "cs_shadow",
            &[Some(nature), Some(&write_layout), Some(&shadow_layout)],
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.living_sky"),
            bind_group_layouts: &[Some(nature), Some(&self.layout)],
            immediate_size: 0,
        });
        let (over, depth_layout) = NatureTargets::over_pipeline(
            device,
            &module("se_render.clouds_over", include_str!("over.wgsl")),
            [nature, &self.layout],
        );
        self.group = self.bind(device, &self.layout, true);
        Engine {
            over,
            depth_layout,
            shader: module("se_render.living_sky", include_str!("draw.wgsl")),
            pipeline_layout,
            pipelines: Vec::new(),
            shadow,
            shadow_out,
            write_group: self.bind(device, &write_layout, false),
            write_layout,
        }
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        shaded: bool,
    ) -> wgpu::BindGroup {
        bind(
            device,
            layout,
            &self.uniform,
            &self.samplers,
            (&self.views, shaded),
        )
    }

    /// Numéro de l'image précédente, d'où se déduit le bruit de la suivante.
    pub(crate) fn seed(&mut self, frame: u32) {
        self.frame = frame;
    }

    /// Image sans ciel vivant : pas d'ombre de nuage.
    pub(crate) fn rest(&mut self, gpu: &GpuContext) {
        if std::mem::take(&mut self.active) {
            let none: CloudUniform = bytemuck::Zeroable::zeroed();
            gpu.queue
                .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&none));
        }
    }

    /// Envoie les cartes et calcule l'ombre. `nature` : groupe commun du ciel ; `steps` : pas de
    /// la marche ; `moving` : l'image suit la précédente.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        nature: &wgpu::BindGroup,
        (sky, scene): (&Sky, &CloudScene),
        (steps, moving): (u32, bool),
    ) {
        self.active = true;
        self.frame = if moving { self.frame % 64 + 1 } else { 0 };
        let uniform = uniform_of(sky, scene, steps, self.frame);
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let near = self.views.near.update(gpu, &scene.near);
        let grown = self.views.far.update(gpu, &scene.far) || near;
        if grown {
            self.group = self.bind(&gpu.device, &self.layout, true);
            let write = self
                .engine
                .as_ref()
                .map(|e| self.bind(&gpu.device, &e.write_layout, false));
            if let (Some(engine), Some(write)) = (&mut self.engine, write) {
                engine.write_group = write;
            }
        }
        let Some(engine) = &self.engine else {
            return;
        };
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.cloud_shadow"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&engine.shadow);
        pass.set_bind_group(0, nature, &[]);
        pass.set_bind_group(1, &engine.write_group, &[]);
        pass.set_bind_group(2, &engine.shadow_out, &[]);
        let n = SHADOW_SIDE / 8;
        pass.dispatch_workgroups(n, n, 1);
    }

    /// Nuages et rideaux de pluie devant le décor, par-dessus l'image `target` ; `depth` :
    /// profondeur de la scène.
    pub(crate) fn draw_over(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        nature: &wgpu::BindGroup,
        (target, depth): (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        let Some(engine) = self.engine.as_ref().filter(|_| self.active) else {
            return;
        };
        let depth = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.clouds_depth"),
            layout: &engine.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        });
        let mut pass = NatureTargets::over_pass(encoder, target);
        pass.set_pipeline(&engine.over);
        pass.set_bind_group(0, nature, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_bind_group(2, &depth, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Dessine le ciel seul dans `target`, tel qu'à l'écran ou (`reference`) goutte à goutte.
    pub(crate) fn draw_alone(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        nature: (&wgpu::BindGroupLayout, &wgpu::BindGroup),
        (target, format): (&wgpu::TextureView, wgpu::TextureFormat),
        reference: bool,
    ) {
        let (more, vs, fs) = if reference {
            (
                include_str!("reference.wgsl"),
                "vs_reference",
                "fs_reference",
            )
        } else {
            (include_str!("draw.wgsl"), "vs_living", "fs_living")
        };
        let shader = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_render.sky_alone"),
                source: wgpu::ShaderSource::Wgsl(sky_source(more).into()),
            });
        let pipeline = NatureTargets::alone_pipeline(
            &gpu.device,
            (&shader, vs, fs),
            [nature.0, &self.layout],
            format,
        );
        let mut pass = NatureTargets::over_pass(encoder, target);
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, nature.1, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Dessine le ciel et ses nuages dans la passe de la scène.
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        nature: &wgpu::BindGroup,
        samples: u32,
    ) {
        let pipelines = self.engine.iter().flat_map(|e| &e.pipelines);
        if let Some((_, pipeline)) = pipelines.into_iter().find(|(n, _)| *n == samples) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, nature, &[]);
            pass.set_bind_group(1, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    [wrap, edge]: &[wgpu::Sampler; 2],
    (views, shaded): (&Views, bool),
) -> wgpu::BindGroup {
    let (near, far) = (views.near.view(), views.far.view());
    let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
    let texture = wgpu::BindingResource::TextureView;
    let mut entries = vec![
        entry(0, uniform.as_entire_binding()),
        entry(1, texture(&near)),
        entry(2, texture(&far)),
        entry(3, texture(&views.noise)),
        entry(4, wgpu::BindingResource::Sampler(wrap)),
        entry(5, wgpu::BindingResource::Sampler(edge)),
        entry(6, views.phases.as_entire_binding()),
    ];
    if shaded {
        entries.push(entry(7, texture(&views.shadow)));
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.clouds_group"),
        layout,
        entries: &entries,
    })
}

fn uniform_of(sky: &Sky, scene: &CloudScene, steps: u32, frame: u32) -> CloudUniform {
    let light = sky.light();
    let toward = (-light.direction).normalize_or(Vec3::Y);
    // Aux nuages, le soleil a traversé moins d'air qu'au sol.
    let day = sky.to_sun().y > -0.02;
    let sun = if day {
        sun_transmittance(toward).sqrt() * light.intensity
            / sun_transmittance(toward).max_element().max(1e-3)
    } else {
        light.color * light.intensity
    };
    let ambient = sky.diffuse_light();
    let ground =
        (ambient + light.color * light.intensity * toward.y / std::f32::consts::PI) * GROUND_ALBEDO;
    let map = |m: &CloudMap, w: f32| [m.center.x, m.center.y, m.half.max(1.0), w];
    let mut flashes = [[0.0; 4]; MAX_FLASHES];
    let mut bolts = [[0.0; 4]; MAX_FLASHES];
    for ((out, bolt), flash) in flashes.iter_mut().zip(&mut bolts).zip(&scene.flashes) {
        *out = flash.position.extend(flash.power).to_array();
        if let Some(foot) = flash.foot {
            *bolt = [foot.x, foot.y, flash.seed, 1.0];
        }
    }
    let (low, high) = (scene.drift[0], scene.drift[1]);
    CloudUniform {
        near_map: map(&scene.near, scene.base),
        far_map: map(&scene.far, scene.freezing),
        stratus: [
            scene.stratus.cover,
            scene.stratus.base,
            scene.stratus.top,
            scene.stratus.rain,
        ],
        cirrus: [
            scene.cirrus,
            scene.cirrus_altitude,
            scene.top - 1500.0,
            scene.top,
        ],
        drift: [low.x, low.y, high.x, high.y],
        sun: sun.extend(steps as f32).to_array(),
        toward: toward.extend(1.0).to_array(),
        sky: ambient.extend(frame as f32).to_array(),
        ground: ground
            .extend(if scene.raining { 1.0 } else { 0.0 })
            .to_array(),
        flashes,
        bolts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_precision_keeps_the_value() {
        for x in [0.0f32, 1e-5, 0.1, 0.5, 1.0, 2.0, 7.77, 100.0, 1023.6] {
            let h = half(x);
            let (e, m) = (i32::from(h >> 10), f32::from(h & 0x3ff));
            let back = if e == 0 {
                m / 16_777_216.0
            } else {
                (1.0 + m / 1024.0) * 2f32.powi(e - 15)
            };
            assert!((back - x).abs() <= x * 0.001 + 1e-7, "{x} devient {back}");
        }
    }
}

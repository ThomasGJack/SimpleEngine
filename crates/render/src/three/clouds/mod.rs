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
        self.texture.create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// Dessine les nuages du ciel vivant.
pub(crate) struct CloudRenderer {
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: Vec<(u32, wgpu::RenderPipeline)>,
    shadow: wgpu::ComputePipeline,
    shadow_group: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    near: MapTexture,
    far: MapTexture,
    noise: wgpu::TextureView,
    wrap: wgpu::Sampler,
    border: wgpu::Sampler,
    phases: wgpu::Buffer,
    frame: u32,
}

fn living_source(more: &str) -> String {
    [
        include_str!("../nature/common.wgsl"),
        include_str!("living.wgsl"),
        more,
    ]
    .join("\n")
}

fn layouts(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let visibility = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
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
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.clouds_layout"),
        entries: &[
            buffer(0, wgpu::BufferBindingType::Uniform),
            texture(1, wgpu::TextureViewDimension::D2),
            texture(2, wgpu::TextureViewDimension::D2),
            texture(3, wgpu::TextureViewDimension::D3),
            sampler(4),
            sampler(5),
            buffer(6, wgpu::BufferBindingType::Storage { read_only: true }),
        ],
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
    /// `nature` : disposition du groupe commun du ciel.
    pub(crate) fn new(gpu: &GpuContext, nature: &wgpu::BindGroupLayout) -> Self {
        let device = &gpu.device;
        let noise = bake_noise(gpu);
        let layout = layouts(device);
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
        let (wrap, border) = (
            sampler(wgpu::AddressMode::Repeat),
            sampler(wgpu::AddressMode::ClampToEdge),
        );
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.clouds_uniform"),
            size: std::mem::size_of::<CloudUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let phases = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.cloud_phases"),
            contents: bytemuck::cast_slice(&optics::phase_table()),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let (near, far) = (MapTexture::new(device, 1), MapTexture::new(device, 1));
        let group = Self::bind(
            device,
            &layout,
            (&uniform, &phases),
            [&near.view(), &far.view(), &noise],
            [&wrap, &border],
        );
        let (shadow_view, shadow_layout, shadow_group) = storage(
            device,
            "se_render.cloud_shadow",
            wgpu::Extent3d {
                width: SHADOW_SIDE,
                height: SHADOW_SIDE,
                depth_or_array_layers: 1,
            },
            wgpu::TextureFormat::Rgba16Float,
        );
        let module = |label, more: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(living_source(more).into()),
            })
        };
        let shadow = compute(
            device,
            &module("se_render.cloud_shadow", include_str!("shadow.wgsl")),
            "cs_shadow",
            &[Some(nature), Some(&layout), Some(&shadow_layout)],
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.living_sky"),
            bind_group_layouts: &[Some(nature), Some(&layout)],
            immediate_size: 0,
        });
        Self {
            shader: module("se_render.living_sky", ""),
            pipeline_layout,
            pipelines: Vec::new(),
            shadow,
            shadow_group,
            shadow_view,
            layout,
            group,
            uniform,
            near,
            far,
            noise,
            wrap,
            border,
            phases,
            frame: 0,
        }
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        (uniform, phases): (&wgpu::Buffer, &wgpu::Buffer),
        views: [&wgpu::TextureView; 3],
        samplers: [&wgpu::Sampler; 2],
    ) -> wgpu::BindGroup {
        let texture = |k: usize| wgpu::BindGroupEntry {
            binding: 1 + k as u32,
            resource: wgpu::BindingResource::TextureView(views[k]),
        };
        let sampler = |k: usize| wgpu::BindGroupEntry {
            binding: 4 + k as u32,
            resource: wgpu::BindingResource::Sampler(samplers[k]),
        };
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.clouds_group"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                texture(0),
                texture(1),
                texture(2),
                sampler(0),
                sampler(1),
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: phases.as_entire_binding(),
                },
            ],
        })
    }

    /// Prépare le pipeline pour une passe à `samples` échantillons.
    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if !self.pipelines.iter().any(|(n, _)| *n == samples) {
            let pipeline = NatureTargets::sky_pipeline(
                device,
                ("se_render.living_sky", &self.pipeline_layout),
                (&self.shader, "vs_living", "fs_living"),
                samples,
            );
            self.pipelines.push((samples, pipeline));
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
        self.frame = if moving { self.frame % 64 + 1 } else { 0 };
        let uniform = uniform_of(sky, scene, steps, self.frame);
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let near = self.near.update(gpu, &scene.near);
        if self.far.update(gpu, &scene.far) || near {
            self.group = Self::bind(
                &gpu.device,
                &self.layout,
                (&self.uniform, &self.phases),
                [&self.near.view(), &self.far.view(), &self.noise],
                [&self.wrap, &self.border],
            );
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.cloud_shadow"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.shadow);
        pass.set_bind_group(0, nature, &[]);
        pass.set_bind_group(1, &self.group, &[]);
        pass.set_bind_group(2, &self.shadow_group, &[]);
        let n = SHADOW_SIDE / 8;
        pass.dispatch_workgroups(n, n, 1);
    }

    /// Dessine le ciel et ses nuages dans la passe de la scène.
    pub(crate) fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        nature: &wgpu::BindGroup,
        samples: u32,
    ) {
        if let Some((_, pipeline)) = self.pipelines.iter().find(|(n, _)| *n == samples) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, nature, &[]);
            pass.set_bind_group(1, &self.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    /// Carte d'ombre : part du soleil qui passe.
    pub(crate) fn shadow_view(&self) -> &wgpu::TextureView {
        &self.shadow_view
    }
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
    let ground = (ambient + light.color * light.intensity * toward.y / std::f32::consts::PI)
        * GROUND_ALBEDO;
    let map = |m: &CloudMap, w: f32| [m.center.x, m.center.y, m.half.max(1.0), w];
    let mut flashes = [[0.0; 4]; MAX_FLASHES];
    for (out, flash) in flashes.iter_mut().zip(&scene.flashes) {
        *out = flash.position.extend(flash.power).to_array();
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
        toward: toward.extend(0.0).to_array(),
        sky: ambient.extend(frame as f32).to_array(),
        ground: ground.extend(0.0).to_array(),
        flashes,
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

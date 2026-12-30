//! Pluie dessinée goutte par goutte (phase 194), éclaboussures et eau que lèvent les roues.
//!
//! Les gouttes suivent la répartition de Marshall et Palmer dans trois boîtes emboîtées autour de
//! la caméra. Chaque boîte en dessine un nombre fixe, les plus grosses d'abord : le coût ne
//! dépend pas de l'intensité. Les plus fines et les plus lointaines ne se distinguent pas une à
//! une, le voile de pluie des nuages les porte. Rien n'est gardé d'une image à l'autre : tout se
//! déduit du temps.

use glam::{Mat4, Vec2, Vec3};

use crate::GpuContext;
use crate::three::cover;
use crate::three::lamp::LampKind;
use crate::three::lighting::PointLight;
use crate::three::nature::{NatureTargets, Sky};
use crate::three::pipelines::{Job, Later, RenderPipeline};
use crate::three::post::HDR_FORMAT;
use crate::three::rain_grain;

/// Demi-côtés (m) des boîtes de gouttes.
const BOXES: [f32; 3] = [2.5, 8.0, 24.0];
/// Gouttes de chaque boîte et éclaboussures, qualité entière.
const DROPS: [f32; 3] = [30_000.0, 40_000.0, 26_000.0];
const SPLASHES: f32 = 5_000.0;
/// Mêmes nombres que dans `rain.wgsl`.
const FIRST_SPLASH: u32 = 1 << 20;
const FIRST_SPRAY: u32 = 1 << 21;
const SPLASH_REACH: f32 = 9.0;
const SPLASH_TIME: f32 = 0.16;
/// Grains d'eau par roue.
const PER_WHEEL: u32 = 160;
/// Roues et lampes montrées à la fois.
pub const MAX_WET_WHEELS: usize = 24;
const LAMPS: usize = 8;
/// Le temps du shader repart de zéro après cette durée (s) : sans quoi les gouttes trembleraient.
const LOOP: f32 = 2048.0;

/// Eau que lève une roue.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WetWheel {
    /// Point de contact avec le sol (m).
    pub place: Vec3,
    /// Vitesse au sol (X, Z), en m/s.
    pub velocity: Vec2,
    /// Rayon de la roue (m).
    pub radius: f32,
    /// Eau arrachée au film et changée en brume (m³/s).
    pub mist: f32,
    /// Eau d'une flaque chassée sur les côtés (m³/s).
    pub sheet: f32,
}

impl WetWheel {
    /// Eau que lève une roue de `width` m à `speed` m/s sur un film et dans une flaque (mm).
    /// Le pneu balaie la section d'eau devant lui ; un dixième du film part en brume, le reste
    /// passe dans les sculptures (Weir, Strange et Heffley, 1978).
    #[must_use]
    pub fn flows(width: f32, speed: f32, film: f32, depth: f32) -> (f32, f32) {
        let swept = width * speed * 0.001;
        (0.1 * swept * (film + depth.min(2.0)), swept * depth)
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct RainUniform {
    boxes: [[f32; 4]; 3],
    field: [f32; 4],
    motion: [f32; 4],
    camera: [f32; 4],
    sky: f32,
    /// 1 : `cabin` compte.
    inside: f32,
    _pad: [f32; 2],
    cabin: [[f32; 4]; 4],
    lamps: [[f32; 4]; 3 * LAMPS],
    wheels: [[f32; 4]; 2 * MAX_WET_WHEELS],
}

/// Ce qui tombe et ce qui gicle dans une image.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RainInput<'a> {
    pub sky: &'a Sky,
    pub wheels: &'a [WetWheel],
    pub cabin: Option<Mat4>,
    pub lamps: &'a [PointLight],
    pub eye: Vec3,
    pub size: (u32, u32),
    /// Durée de l'image (s), 0 pour une image isolée.
    pub dt: f32,
    /// Part (0 à 1) des gouttes à dessiner.
    pub detail: f32,
}

/// Décroissance (1/mm) du nombre de gouttes avec leur taille : `DropField` de `se_sky`.
fn slope(rate: f32) -> f32 {
    4.1 * rate.max(1e-3).powf(-0.21)
}

/// Plus petite goutte (mm) à dessiner pour n'en avoir que `density` par mètre cube.
fn least(slope: f32, density: f32) -> f32 {
    ((8000.0 / slope / density.max(1e-6)).ln() / slope).clamp(0.3, 5.5)
}

fn volume(k: usize) -> f32 {
    (2.0 * BOXES[k]).powi(3)
}

struct Engine {
    /// Gouttes et lames d'eau ; brume des roues.
    pipelines: [Later<RenderPipeline>; 2],
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
}

/// Dessine la pluie et les gerbes par-dessus la scène.
#[derive(Default)]
pub(crate) struct RainRenderer {
    engine: Option<Engine>,
    /// Instances à dessiner : gouttes, éclaboussures, eau des roues.
    counts: [u32; 3],
    /// Gouttes et gerbes réunies, et sa taille : `post.wgsl` la pose sur l'image, la lumière
    /// indirecte et le reflet. Mélanger chaque grain dans les trois coûterait trois fois plus.
    /// La seconde, à mi-résolution, ne reçoit que la brume.
    layers: Option<((u32, u32), [wgpu::TextureView; 2])>,
    last_eye: Option<Vec3>,
}

/// Couche de pluie vide.
pub(crate) fn layer(device: &wgpu::Device, (width, height): (u32, u32)) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.rain_layer"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default())
}

impl RainRenderer {
    /// Prévoit le pipeline, à créer à côté du jeu : la première goutte n'arrête pas l'image.
    /// `groups` : dispositions du ciel, de la profondeur et de l'abri.
    pub(crate) fn wake(&mut self, gpu: &GpuContext, groups: [&wgpu::BindGroupLayout; 3]) {
        self.engine.get_or_insert_with(|| Engine::new(gpu, groups));
    }

    pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
        if let Some(engine) = &self.engine {
            for pipeline in &engine.pipelines {
                pipeline.plan(jobs);
            }
        }
    }

    /// Prépare une image ; mêmes `groups` que [`Self::wake`].
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        groups: [&wgpu::BindGroupLayout; 3],
        input: Option<RainInput<'_>>,
    ) {
        let last = self.last_eye.take();
        self.counts = [0; 3];
        let Some(input) = input else { return };
        self.last_eye = Some(input.eye);
        let rate = input.sky.rain();
        let wheels = input.wheels.len().min(MAX_WET_WHEELS);
        if rate <= 0.0 && wheels == 0 {
            return;
        }
        let uniform = self.fill(&input, last);
        let engine = self.engine.get_or_insert_with(|| Engine::new(gpu, groups));
        gpu.queue
            .write_buffer(&engine.uniform, 0, bytemuck::bytes_of(&uniform));
        let size = (input.size.0.max(1), input.size.1.max(1));
        if self.layers.as_ref().is_none_or(|(s, _)| *s != size) {
            let half = (size.0.div_ceil(2), size.1.div_ceil(2));
            let device = &gpu.device;
            self.layers = Some((size, [layer(device, size), layer(device, half)]));
        }
    }

    fn fill(&mut self, input: &RainInput<'_>, last: Option<Vec3>) -> RainUniform {
        let sky = input.sky;
        let rate = sky.rain();
        let mut out: RainUniform = bytemuck::Zeroable::zeroed();
        let slope = slope(rate);
        let detail = input.detail.clamp(0.0, 1.0);
        let mut total = 0.0;
        if rate > 0.0 {
            let mut inner = 0.0;
            for (k, line) in out.boxes.iter_mut().enumerate() {
                let most = (DROPS[k] * detail).floor();
                let least = least(slope, most / volume(k));
                // Une bruine n'a pas assez de gouttes visibles pour remplir le budget.
                let real = 8000.0 / slope * (-slope * least).exp() * volume(k);
                let count = most.min(real).floor();
                *line = [BOXES[k], least, count, inner];
                inner = BOXES[k];
                total += count;
            }
            // Gouttes de plus de 1,2 mm qui touchent le disque en une durée d'éclaboussure.
            let landing = 8000.0 / slope * (-slope * 1.2).exp() * 6.0;
            let real = landing * std::f32::consts::PI * SPLASH_REACH.powi(2) * SPLASH_TIME;
            let count = (SPLASHES * detail).min(real).floor();
            out.field[3] = real / count.max(1.0);
            self.counts[1] = count as u32;
        }
        self.counts[0] = total as u32;
        let bright = sky.diffuse_light().dot(Vec3::new(0.2126, 0.7152, 0.0722));
        // De jour une caméra pose un 125e de seconde, de nuit un 60e.
        let day = (bright / sky.scale() / 0.15).clamp(0.0, 1.0);
        out.field[0] = slope;
        out.field[1] = 1.0 / (60.0 + 65.0 * day);
        out.field[2] = sky.time.rem_euclid(LOOP);
        out.motion = [
            sky.wind.x,
            sky.wind.y,
            input.size.0.max(1) as f32,
            input.size.1.max(1) as f32,
        ];
        let moved = last.filter(|_| input.dt > 1e-4).map_or(Vec3::ZERO, |l| {
            let v = (input.eye - l) / input.dt;
            // Changement de plan ou d'origine : la caméra n'a pas bougé.
            if v.length() < 120.0 { v } else { Vec3::ZERO }
        });
        let cover = sky.cloud_cover.clamp(0.0, 1.0);
        out.camera = moved.extend(1.0 - cover).to_array();
        // Les nuages d'un ciel vivant sont plus lumineux que la lumière diffuse qui en est déduite :
        // les gouttes prennent la clarté du ciel que l'on voit.
        if let Some(cabin) = input.cabin {
            out.cabin = cabin.to_cols_array_2d();
            out.inside = 1.0;
        }
        out.sky = if sky.living {
            1.0 + 1.3 * cover * day
        } else {
            1.0
        };
        let mut lamps: Vec<(f32, &PointLight)> = (input.lamps.iter())
            .filter(|l| l.intensity > 0.0 && l.range > 0.0)
            .map(|l| (l.position.distance(input.eye) - l.range, l))
            .filter(|(gap, _)| *gap < BOXES[2])
            .collect();
        lamps.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (line, (_, lamp)) in out.lamps.as_chunks_mut::<3>().0.iter_mut().zip(&lamps) {
            // Une ampoule, un tube ou un panneau éclairent de tous les côtés des gouttes.
            let (core, edge) = match lamp.shape.kind {
                LampKind::Spot => lamp.shape.cones,
                _ => (-2.0, -3.0),
            };
            *line = [
                lamp.position.extend(lamp.range).to_array(),
                (lamp.color * lamp.intensity).extend(edge).to_array(),
                lamp.shape.axis.extend(core).to_array(),
            ];
        }
        let shown = input.wheels.iter().take(MAX_WET_WHEELS);
        for (line, w) in out.wheels.as_chunks_mut::<2>().0.iter_mut().zip(shown) {
            *line = [
                w.place.extend(w.mist).to_array(),
                [w.velocity.x, w.velocity.y, w.sheet, w.radius],
            ];
        }
        self.counts[2] = input.wheels.len().min(MAX_WET_WHEELS) as u32 * PER_WHEEL;
        out
    }

    /// Dessine tout dans les couches et les renvoie ; rien s'il ne pleut pas. `groups` : ciel,
    /// profondeur et abri.
    pub(crate) fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        groups: [&wgpu::BindGroup; 3],
    ) -> Option<[&wgpu::TextureView; 2]> {
        let engine = self.engine.as_ref().filter(|_| self.counts != [0; 3])?;
        let (size, views) = self.layers.as_ref()?;
        let [drops, splashes, spray] = self.counts;
        let kinds = [
            [(0, drops), (FIRST_SPLASH, splashes), (FIRST_SPRAY, spray)],
            [(0, 0), (0, 0), (FIRST_SPRAY, spray)],
        ];
        for ((view, pipeline), draws) in views.iter().zip(&engine.pipelines).zip(kinds) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.rain_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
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
            if draws.iter().all(|(_, count)| *count == 0) {
                continue;
            }
            if std::ptr::eq(view, &views[1]) {
                // Un côté impair laisse un demi-pixel au bord de la couche.
                let (w, h) = (size.0 as f32 * 0.5, size.1 as f32 * 0.5);
                pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
            }
            pass.set_pipeline(pipeline.get());
            for (i, group) in (0..).zip(groups) {
                pass.set_bind_group(i, group, &[]);
            }
            pass.set_bind_group(3, &engine.group, &[]);
            for (first, count) in draws {
                if count > 0 {
                    pass.draw(0..4, first..first + count);
                }
            }
        }
        Some(views.each_ref())
    }
}

/// Disposition des deux couches, lues par `post.wgsl`.
pub(crate) fn layers_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.rain_layers"),
        entries: &[0, 1].map(|binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }),
    })
}

pub(crate) fn layers_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    [drops, mist]: [&wgpu::TextureView; 2],
) -> wgpu::BindGroup {
    let entry = |binding, view| wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    };
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.rain_layers"),
        layout,
        entries: &[entry(0, drops), entry(1, mist)],
    })
}

impl Engine {
    fn new(gpu: &GpuContext, [nature, depth, cover]: [&wgpu::BindGroupLayout; 3]) -> Self {
        let device = &gpu.device;
        let own = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.rain_layout"),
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
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.rain"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.rain"),
            bind_group_layouts: &[Some(nature), Some(depth), Some(cover), Some(&own)],
            immediate_size: 0,
        });
        let pipelines = [("se_render.rain", 0.0), ("se_render.mist", 1.0)].map(|(label, mist)| {
            Later::new({
                let device = device.clone();
                let (layout, shader) = (layout.clone(), shader.clone());
                move || {
                    NatureTargets::strip_pipeline(
                        &device,
                        (label, &layout),
                        (&shader, "vs_rain", "fs_rain"),
                        &[("MIST", mist)],
                    )
                }
            })
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.rain_uniform"),
            size: std::mem::size_of::<RainUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let grain = grain_texture(gpu);
        let repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.rain_grain"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.rain_group"),
            layout: &own,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&grain),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&repeat),
                },
            ],
        });
        Self {
            pipelines,
            uniform,
            group,
        }
    }
}

/// Matière des gerbes, avec ses réductions.
fn grain_texture(gpu: &GpuContext) -> wgpu::TextureView {
    let mips = rain_grain::mips();
    let side = rain_grain::SIDE as u32;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.rain_grain"),
        size: wgpu::Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: 1,
        },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (level, data) in mips.iter().enumerate() {
        let wide = side >> level;
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: level as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * wide),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: wide,
                height: wide,
                depth_or_array_layers: 1,
            },
        );
    }
    texture.create_view(&wgpu::TextureViewDescriptor::default())
}

/// WGSL complet de la pluie.
pub(crate) fn source() -> String {
    let own = crate::live_wgsl("rain.wgsl", include_str!("rain.wgsl"))
        .replace("PARTICLES_PER_WHEEL", &PER_WHEEL.to_string());
    let grain = format!(
        "const GRAIN_SIDE: f32 = {:?};\nconst GRAIN_SPAN: f32 = {:?};\nconst GRAIN_MEAN: f32 = {:?};",
        rain_grain::SIDE as f32,
        rain_grain::SPAN,
        rain_grain::MEAN
    );
    [
        include_str!("nature/common.wgsl"),
        &crate::three::nature::heavens_source(),
        &grain,
        &own,
        &cover::source(2, [0, 1]),
    ]
    .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_follow_the_law_of_the_sky() {
        for rate in [1.0, 10.0, 50.0] {
            let field = se_sky::DropField::new(rate);
            assert!((slope(rate) - field.slope).abs() < 1e-5);
            let least = least(slope(rate), 20.0);
            assert!((field.least_for(20.0).clamp(0.3, 5.5) - least).abs() < 1e-3);
        }
        assert_eq!(std::mem::size_of::<RainUniform>() % 16, 0);
        assert!(source().contains("PER_WHEEL: u32 = 160u"));
    }

    /// Le shader est assemblé avec ceux du ciel et de l'abri : un des trois qui change ne doit pas
    /// le casser. Sans carte graphique.
    #[test]
    fn the_whole_shader_is_valid() {
        let source = source();
        let module = naga::front::wgsl::parse_str(&source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{e:?}"));
    }

    /// Le nombre de gouttes dessinées ne suit pas l'intensité.
    #[test]
    fn a_downpour_costs_no_more_than_a_shower() {
        let count = |rate: f32| {
            let sky = Sky {
                rain_rate: rate,
                ..Sky::default()
            };
            let mut rain = RainRenderer::default();
            rain.fill(
                &RainInput {
                    sky: &sky,
                    wheels: &[],
                    cabin: None,
                    lamps: &[],
                    eye: Vec3::ZERO,
                    size: (1920, 1080),
                    dt: 0.0,
                    detail: 1.0,
                },
                None,
            );
            rain.counts
        };
        let most = DROPS.iter().sum::<f32>() as u32;
        assert!(count(1.0)[0] <= most && count(100.0)[0] <= most);
        assert!(count(10.0)[0] > most / 2, "{:?}", count(10.0));
        assert_eq!(count(0.0), [0; 3]);
    }
}

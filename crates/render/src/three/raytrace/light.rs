//! Phase 121 — préréglage « ultra » : la lumière de chaque pixel est celle de l'image de
//! référence (`three::reference`), un tirage par pixel et par image, débruitée en temps réel.
//!
//! La lumière est séparée en diffus et reflet, sans la couleur du matériau, moyennée dans le
//! temps (caméra et objets suivis) puis avec les voisins de même surface (`light.wgsl`). Elle
//! remplace la scène tramée sur les objets connus des rayons ; les autres (personnages animés,
//! herbe, foules) gardent leur éclairage ordinaire. Leur ombre au soleil sur le reste de la scène vient
//! de leurs cartes d'ombre (`SunMaps`).

use crate::three::brdf::BRDF_WGSL;
use crate::three::pipelines::{ComputePipeline, Job, Later, RenderPipeline};
use glam::{Mat4, Vec3};

use super::hybrid::{RtFrame, storage, storage_texture, tex, uniform, view_entry};
use crate::GpuContext;
use crate::three::post::{SceneWrite, scene_targets};
use crate::three::profile::GpuTimer;
use crate::three::reference::fitted::Fit;
use crate::three::reference::{
    LightTargets, LitList, RESERVOIR_BYTES, ReferenceTracer, Reuse, TraceRequest,
};

const LIGHT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Lumière la plus forte d'un tirage. Son carré est rangé dans [`LIGHT_FORMAT`], qui s'arrête à
/// 65 504. Plus bas, une lampe reflétée sur une route mouillée perdait son halo.
const BRIGHTEST: f32 = 250.0;
/// Lumière de la surface ; son alpha contient deux nombres (voir `cs_light`).
const DIRECT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
const GUIDE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
/// Écart entre deux tranches d'uniformes (alignement des décalages dynamiques).
const SLOT: u64 = 512;
/// Pas des passes du filtre spatial, en pixels : vue immobile, vue qui bouge (moins de passes pour
/// presque la même portée), image isolée, dont chaque pixel a déjà beaucoup de tirages.
/// Toujours un nombre impair : `compose` lit le tampon que remplit la dernière.
const SETTLED_STEPS: [u32; 5] = [1, 2, 4, 8, 16];
const MOVING_STEPS: [u32; 3] = [1, 3, 9];
const ISOLATED_STEPS: [u32; 3] = [1, 2, 4];
/// Images moyennées au plus quand la caméra ou la scène bouge.
const MOVING_FRAMES: f32 = 32.0;
/// Images sans aucun changement avant de croire de nouveau la scène immobile. Un soleil qui avance à
/// chaque tick (20 par seconde) laisse plusieurs images identiques entre deux pas : prises pour une vue
/// posée, elles demandaient deux fois plus de tirages, et l'anticrénelage oubliait son historique à
/// chaque pas.
const CALM_FRAMES: u32 = 24;
/// Tirages moyennés tant que rien ne bouge : l'image rejoint la référence.
const STILL_SAMPLES: f32 = 2048.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    inv_view_proj: [[f32; 4]; 4],
    view_proj: [[f32; 4]; 4],
    steady_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    prev_camera: [f32; 4],
    size: [u32; 4],
    pace: [u32; 4],
    sun_dir: [f32; 4],
    sun_light: [f32; 4],
    eye: [[f32; 4]; 3],
}

/// Ce que la passe doit faire à cette image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LightRequest {
    pub bounces: u32,
    /// Tirages par pixel (1 en temps réel, plus pour une capture).
    pub samples: u32,
    pub denoise: bool,
    /// Tirages répartis entre images et pixels voisins.
    pub stratified: bool,
    /// Garde la lumière des rebonds dans le monde (`reference::cache`).
    pub cached: bool,
    /// N'éclaire que les pixels mal connus et une part des autres, à tour de rôle.
    pub adaptive: bool,
    /// Tirages réemployés entre pixels voisins et entre images (`reference/reuse.wgsl`).
    pub reuse: bool,
    /// Sources tirées selon leur puissance et leur distance (`reference::tree`).
    pub guided: bool,
    /// Rebonds tirés aussi vers la lumière déjà trouvée.
    pub aimed: bool,
    /// Programme taillé pour la scène.
    pub fit: Fit,
    /// Image isolée : les tirages couvrent tout le pixel.
    pub still: bool,
    /// Vue sans la gigue de l'anticrénelage (repère d'une caméra immobile).
    pub steady_view_proj: Mat4,
}

struct Targets {
    size: (u32, u32),
    /// Diffus, reflet, lumière de la surface.
    raw: [wgpu::TextureView; 3],
    guide: [wgpu::TextureView; 2],
    /// Pixels à éclairer (`cs_plan`).
    plan: wgpu::TextureView,
    /// Diffus, reflet, état : image courante et précédente.
    history: [[wgpu::TextureView; 3]; 2],
    /// Diffus, reflet : deux tampons du filtre.
    work: [[wgpu::TextureView; 2]; 2],
    /// Lecture sans objet (texel nul).
    empty: wgpu::TextureView,
    empty_guide: wgpu::TextureView,
    spare: [wgpu::TextureView; 2],
    /// Tirages gardés par pixel : image courante et précédente ; minuscules sans réemploi.
    reservoirs: [wgpu::Buffer; 2],
    list: LitList,
}

impl Targets {
    fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let light = |label: &str| storage_texture(device, label, size, LIGHT_FORMAT);
        let guide = |label: &str| storage_texture(device, label, size, GUIDE_FORMAT);
        let past = |a: &str, b: &str, c: &str| [light(a), light(b), light(c)];
        Self {
            size,
            raw: [
                light("se_render.light_diffuse"),
                light("se_render.light_specular"),
                storage_texture(device, "se_render.light_direct", size, DIRECT_FORMAT),
            ],
            guide: [
                guide("se_render.light_guide_a"),
                guide("se_render.light_guide_b"),
            ],
            plan: light("se_render.light_plan"),
            history: [
                past(
                    "se_render.light_past_diffuse_a",
                    "se_render.light_past_specular_a",
                    "se_render.light_past_state_a",
                ),
                past(
                    "se_render.light_past_diffuse_b",
                    "se_render.light_past_specular_b",
                    "se_render.light_past_state_b",
                ),
            ],
            work: [
                [
                    light("se_render.light_work_diffuse_a"),
                    light("se_render.light_work_specular_a"),
                ],
                [
                    light("se_render.light_work_diffuse_b"),
                    light("se_render.light_work_specular_b"),
                ],
            ],
            empty: storage_texture(device, "se_render.light_empty", (1, 1), LIGHT_FORMAT),
            empty_guide: storage_texture(
                device,
                "se_render.light_empty_guide",
                (1, 1),
                GUIDE_FORMAT,
            ),
            spare: ["se_render.light_spare_a", "se_render.light_spare_b"]
                .map(|label| storage_texture(device, label, (1, 1), LIGHT_FORMAT)),
            reservoirs: reservoirs(device, RESERVOIR_BYTES),
            list: LitList::new(device, size),
        }
    }
}

fn reservoirs(device: &wgpu::Device, size: u64) -> [wgpu::Buffer; 2] {
    [
        "se_render.light_reservoirs_a",
        "se_render.light_reservoirs_b",
    ]
    .map(|label| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    })
}

/// Vue de l'image précédente.
#[derive(Clone, Copy)]
struct Past {
    steady_view_proj: Mat4,
    camera: Vec3,
    scene: u64,
    things: u64,
}

/// Éclairage « ultra ».
pub(crate) struct PathLight {
    filters: Later<LightFilters>,
    params: wgpu::Buffer,
    targets: Option<Targets>,
    past: Option<Past>,
    current: usize,
    frame: u32,
    /// Images de suite sans changement de vue ni de scène.
    settled: u32,
    /// Images de suite où seuls le soleil et le ciel ont pu changer.
    posed: u32,
    /// Images à attendre avant de croire la scène immobile, depuis son dernier changement.
    restless: u32,
    /// Les réservoirs de l'image précédente sont remplis.
    reservoirs_known: bool,
}

/// Texture lue aussi entre ses pixels.
fn smooth(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        ..tex(binding)
    }
}

fn guide_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Uint,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        ..tex(binding)
    }
}

/// Direction vue en (0, 0), et ce qu'y ajoutent `uv.x` et `uv.y` (à normaliser après la somme) : un
/// plan devant la caméra se parcourt en ligne droite.
fn eye_axes(view_proj: Mat4, camera: Vec3) -> [[f32; 4]; 3] {
    let back = view_proj.inverse();
    let at = |x, y| back.project_point3(Vec3::new(x, y, 1.0)) - camera;
    let corner = at(-1.0, 1.0);
    // Distance ramenée à 1 : les directions gardent toute leur précision.
    let scale = corner.length_recip();
    let axes = [corner, at(1.0, 1.0) - corner, at(-1.0, -1.0) - corner];
    axes.map(|a| (a * scale).extend(0.0).to_array())
}

/// Textures d'une passe du débruitage ; ce qu'elle ne lit pas est remplacé par un texel nul.
struct Pass<'a> {
    guide: &'a wgpu::TextureView,
    input: [&'a wgpu::TextureView; 2],
    state: &'a wgpu::TextureView,
    past: Option<(&'a wgpu::TextureView, &'a [wgpu::TextureView; 3])>,
    velocity: Option<&'a wgpu::TextureView>,
    depth: &'a wgpu::TextureView,
    /// Reflet de la scène tramée, dont l'alpha dit si les rayons connaissent la surface.
    drawn: &'a wgpu::TextureView,
    output: [&'a wgpu::TextureView; 3],
}

/// Shader du débruitage et de l'écriture dans la scène.
pub(crate) fn light_filters_source() -> String {
    format!(
        "{}\n{BRDF_WGSL}\n{}",
        sun_maps_source(),
        include_str!("light.wgsl")
    )
}

/// Lecture des cartes d'ombre du soleil, celle de `pbr.wgsl` : le shader qui la reçoit déclare
/// `lights`, `shadow_map` et `shadow_sampler`.
fn sun_maps_source() -> String {
    let pbr = include_str!("../pbr.wgsl");
    [
        ("struct PointLightRaw", "struct Material {"),
        ("const POISSON", "// Part (0..1) de la lumière directe"),
        (
            "// Demi-largeur du bord adouci",
            "// Ombre d'une lumière ponctuelle",
        ),
    ]
    .into_iter()
    .filter_map(|(from, to)| {
        let start = pbr.find(from)?;
        let end = start + pbr.get(start..)?.find(to)?;
        pbr.get(start..end)
    })
    .collect::<Vec<_>>()
    .join("\n")
}

/// Lumières et cartes d'ombre de la scène tramée, lues par la passe d'écriture.
pub(crate) struct SunMaps<'a> {
    pub lights: &'a wgpu::Buffer,
    pub map: &'a wgpu::TextureView,
    pub sampler: &'a wgpu::Sampler,
}

/// Passes du débruitage et écriture dans la scène.
#[derive(Clone)]
pub(crate) struct LightFilters {
    layout: wgpu::BindGroupLayout,
    /// Lecture entre les pixels, moyenne de quatre voisins.
    between: wgpu::Sampler,
    plan: ComputePipeline,
    temporal: ComputePipeline,
    variance: ComputePipeline,
    atrous: ComputePipeline,
    compose_layout: wgpu::BindGroupLayout,
    compose: RenderPipeline,
}

impl LightFilters {
    pub(crate) fn new(device: &wgpu::Device, depth_format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.light"),
            source: wgpu::ShaderSource::Wgsl(light_filters_source().into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.light_layout"),
            entries: &[
                uniform(0, true),
                guide_entry(1),
                smooth(2),
                smooth(3),
                tex(4),
                guide_entry(5),
                tex(6),
                tex(7),
                tex(8),
                tex(9),
                tex(10),
                tex(11),
                storage(12, LIGHT_FORMAT),
                storage(13, LIGHT_FORMAT),
                storage(14, LIGHT_FORMAT),
                wgpu::BindGroupLayoutEntry {
                    binding: 15,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                tex(19),
            ],
        });
        let fragment = |entry| wgpu::BindGroupLayoutEntry {
            visibility: wgpu::ShaderStages::FRAGMENT,
            ..entry
        };
        let compose_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.light_compose_layout"),
            entries: &[
                fragment(uniform(0, false)),
                fragment(guide_entry(1)),
                fragment(tex(2)),
                fragment(tex(3)),
                fragment(tex(4)),
                fragment(tex(11)),
                fragment(uniform(16, false)),
                fragment(wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    ..tex(17)
                }),
                fragment(wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    ..tex(18)
                }),
            ],
        });
        let pipeline_layout = |label: &str, layout: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            })
        };
        let filters = pipeline_layout("se_render.light_filters", &layout);
        let compute = |label: &str, entry: &str| {
            crate::three::pipelines::compute(
                device,
                &wgpu::ComputePipelineDescriptor {
                    label: Some(label),
                    layout: Some(&filters),
                    module: &module,
                    entry_point: Some(entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    cache: None,
                },
            )
        };
        let compose = crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.light_compose"),
                layout: Some(&pipeline_layout("se_render.light_compose", &compose_layout)),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs_compose"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: depth_format,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs_compose"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &scene_targets(None, SceneWrite::Surface),
                }),
                multiview_mask: None,
                cache: None,
            },
        );
        Self {
            plan: compute("se_render.light_plan", "cs_plan"),
            temporal: compute("se_render.light_temporal", "cs_temporal"),
            variance: compute("se_render.light_variance", "cs_variance"),
            atrous: compute("se_render.light_atrous", "cs_atrous"),
            between: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render.light_between"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            layout,
            compose_layout,
            compose,
        }
    }
}

impl PathLight {
    pub(crate) fn new(device: &wgpu::Device, filters: Later<LightFilters>) -> Self {
        Self {
            filters,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.light_params"),
                size: SLOT * SETTLED_STEPS.len() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            targets: None,
            past: None,
            current: 0,
            frame: 0,
            settled: 0,
            posed: 0,
            restless: 0,
            reservoirs_known: false,
        }
    }

    /// Oublie les images précédentes.
    pub(crate) fn forget(&mut self) {
        self.past = None;
        self.current = 0;
        self.frame = 0;
    }

    /// Images de suite sans changement de vue ni de scène.
    pub(crate) fn settled(&self) -> u32 {
        self.settled
    }

    /// Images de suite de la même vue sur les mêmes objets, sous un soleil et un ciel qui peuvent
    /// changer ; au moins autant que [`Self::settled`].
    pub(crate) fn posed(&self) -> u32 {
        self.posed
    }

    /// Tirages gardés au plus : beaucoup quand ni la vue, ni la scène ne changent.
    fn kept_frames(&self, req: &LightRequest, scene: u64) -> f32 {
        let still = self
            .past
            .is_some_and(|p| p.steady_view_proj == req.steady_view_proj && p.scene == scene)
            && self.restless == 0;
        if !req.denoise {
            1.0
        } else if still {
            STILL_SAMPLES
        } else {
            MOVING_FRAMES * req.samples.max(1) as f32
        }
    }

    /// Réservoirs prêts pour cette image, et vues à leur donner. Rien sans débruitage (chaque
    /// image doit rester indépendante), ni si l'image dépasse ce que le GPU sait lier.
    fn prepare_reuse(
        &mut self,
        gpu: &GpuContext,
        req: &LightRequest,
        (width, height): (u32, u32),
    ) -> Option<Reuse> {
        let bytes = u64::from(width) * u64::from(height) * RESERVOIR_BYTES;
        let limits = gpu.device.limits();
        let most = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let t = self.targets.as_mut()?;
        if !req.reuse || !req.denoise || req.still || bytes > most {
            return None;
        }
        if t.reservoirs[0].size() < bytes {
            t.reservoirs = reservoirs(&gpu.device, bytes);
            self.reservoirs_known = false;
        }
        let past = self.past;
        Some(Reuse {
            steady_view_proj: req.steady_view_proj,
            prev_view_proj: past.map_or(req.steady_view_proj, |p| p.steady_view_proj),
            prev_camera: past.map_or(Vec3::ZERO, |p| p.camera),
            known: self.reservoirs_known && past.is_some(),
        })
    }

    fn filter_steps(&self, isolated: bool) -> &'static [u32] {
        if isolated {
            &ISOLATED_STEPS
        } else if self.settled > 0 {
            &SETTLED_STEPS
        } else {
            &MOVING_STEPS
        }
    }

    fn write_params(
        &self,
        gpu: &GpuContext,
        (f, steady): (&RtFrame, Mat4),
        size: (u32, u32),
        (kept, flags): (f32, u32),
        adaptive: bool,
        steps: &[u32],
    ) {
        let past = self.past.unwrap_or(Past {
            steady_view_proj: steady,
            camera: f.camera,
            scene: 0,
            things: 0,
        });
        let forget = f.reset || self.past.is_none();
        let eye = eye_axes(f.view_proj, f.camera);
        for (pass, &step) in (0u64..).zip(steps) {
            let params = Params {
                inv_view_proj: f.view_proj.inverse().to_cols_array_2d(),
                view_proj: f.view_proj.to_cols_array_2d(),
                steady_view_proj: steady.to_cols_array_2d(),
                prev_view_proj: past.steady_view_proj.to_cols_array_2d(),
                camera: f.camera.extend(f32::from(u8::from(forget))).to_array(),
                prev_camera: past.camera.extend(kept).to_array(),
                size: [size.0, size.1, step, flags],
                pace: [
                    self.frame,
                    u32::from(kept == STILL_SAMPLES),
                    u32::from(adaptive) | u32::from(self.posed > 0) << 1,
                    self.settled,
                ],
                sun_dir: (-f.sun_dir.normalize_or(Vec3::NEG_Y))
                    .extend(f32::from(u8::from(f.sun_left > 0.0)))
                    .to_array(),
                sun_light: (f.sun_color * f.sun_left / f.daylight)
                    .extend(f.daylight)
                    .to_array(),
                eye,
            };
            gpu.queue
                .write_buffer(&self.params, pass * SLOT, bytemuck::bytes_of(&params));
        }
    }

    fn params_entry(&self) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &self.params,
                offset: 0,
                size: wgpu::BufferSize::new(std::mem::size_of::<Params>() as u64),
            }),
        }
    }

    fn filter(
        &self,
        (gpu, encoder): (&GpuContext, &mut wgpu::CommandEncoder),
        pipeline: &ComputePipeline,
        t: &Targets,
        slot: u32,
        pass: &Pass<'_>,
    ) {
        let (past_guide, past) = pass
            .past
            .map_or((&t.empty_guide, [&t.empty; 3]), |(guide, [a, b, c])| {
                (guide, [a, b, c])
            });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.light_group"),
            layout: &self.filters.get().layout,
            entries: &[
                self.params_entry(),
                view_entry(1, pass.guide),
                view_entry(2, pass.input[0]),
                view_entry(3, pass.input[1]),
                view_entry(4, pass.state),
                view_entry(5, past_guide),
                view_entry(6, past[0]),
                view_entry(7, past[1]),
                view_entry(8, past[2]),
                view_entry(9, pass.velocity.unwrap_or(&t.empty)),
                view_entry(10, pass.depth),
                view_entry(19, pass.drawn),
                view_entry(11, &t.raw[2]),
                view_entry(12, pass.output[0]),
                view_entry(13, pass.output[1]),
                view_entry(14, pass.output[2]),
                wgpu::BindGroupEntry {
                    binding: 15,
                    resource: wgpu::BindingResource::Sampler(&self.filters.get().between),
                },
            ],
        });
        let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.light_pass"),
            timestamp_writes: None,
        });
        compute.set_pipeline(pipeline);
        compute.set_bind_group(0, &group, &[slot * SLOT as u32]);
        compute.dispatch_workgroups(t.size.0.div_ceil(8), t.size.1.div_ceil(8), 1);
    }

    /// Calcule et débruite la lumière de l'image ; vrai si le programme taillé pour la scène a
    /// servi, `jobs` reçoit celui qui reste à compiler. `depth`, `drawn` : profondeur lisible et
    /// reflet de la scène tramée ; `velocity` : vitesse des objets (phase 124).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn run(
        &mut self,
        gpu: &GpuContext,
        (encoder, timer): (&mut wgpu::CommandEncoder, &mut GpuTimer),
        (tlas, reference): (super::SceneTlas<'_>, &mut ReferenceTracer),
        (depth, drawn, size): (&wgpu::TextureView, &wgpu::TextureView, (u32, u32)),
        velocity: Option<&wgpu::TextureView>,
        f: &RtFrame,
        req: &LightRequest,
        jobs: &mut Vec<Job>,
    ) -> bool {
        if self.targets.as_ref().is_none_or(|t| t.size != size) {
            self.targets = Some(Targets::new(&gpu.device, size));
            self.past = None;
        }
        if f.reset {
            self.reservoirs_known = false;
        }
        let reuse = self.prepare_reuse(gpu, req, size);
        let scene = reference.scene_key();
        self.restless = match self.past {
            // Autre vue ou autre scène d'un coup : une nouvelle moyenne commence.
            _ if f.reset => 0,
            Some(past) if past.scene != scene => CALM_FRAMES,
            _ => self.restless.saturating_sub(1),
        };
        let things = reference.things_key();
        let posed = req.denoise
            && !f.reset
            && (self.past)
                .is_some_and(|p| p.steady_view_proj == req.steady_view_proj && p.things == things);
        self.posed = if posed {
            self.posed.saturating_add(1)
        } else {
            0
        };
        let kept = self.kept_frames(req, scene);
        self.settled = if kept == STILL_SAMPLES {
            self.settled.saturating_add(1)
        } else {
            0
        };
        let flags = (req.samples.max(1) << 1) | u32::from(velocity.is_some());
        self.frame = self.frame.wrapping_add(1);
        let view = (f, req.steady_view_proj);
        let steps = self.filter_steps(req.still);
        self.write_params(gpu, view, size, (kept, flags), req.adaptive, steps);
        let previous = self.current;
        self.current = 1 - previous;
        let current = self.current;
        let Some(t) = self.targets.as_ref() else {
            return false;
        };
        let guide = &t.guide[current];
        // Sans débruitage, rien ne garde la lumière d'une image à l'autre.
        let planned =
            (req.adaptive || reuse.is_some()) && req.denoise && !req.still && self.past.is_some();
        if planned {
            self.filter(
                (gpu, encoder),
                &self.filters.get().plan,
                t,
                0,
                &Pass {
                    guide: &t.empty_guide,
                    input: [&t.empty; 2],
                    state: &t.empty,
                    past: Some((&t.guide[previous], &t.history[previous])),
                    velocity,
                    depth,
                    drawn: &t.empty,
                    output: [&t.spare[0], &t.spare[1], &t.plan],
                },
            );
        }
        timer.mark(encoder, "éclairage ultra : choix des pixels");
        let cached = req.cached && !req.still;
        if self.past.is_none() {
            reference.cache.clear(encoder);
        }
        let fitted = reference.dispatch_light(
            gpu,
            encoder,
            tlas,
            &TraceRequest {
                view_proj: f.view_proj,
                camera: f.camera,
                size,
                // Suite de tirages propre à cette image.
                done: self.frame.wrapping_mul(req.samples.max(1)),
                samples: req.samples.max(1),
                bounces: req.bounces,
                clamp: BRIGHTEST,
                stratified: req.stratified,
                cached,
                reuse,
                guided: req.guided,
                aimed: req.aimed,
                lens: None,
            },
            req.still,
            &LightTargets {
                outputs: [&t.raw[0], &t.raw[1], &t.raw[2], guide],
                plan: if planned { &t.plan } else { &t.empty },
                past_guide: &t.guide[previous],
                velocity: velocity.unwrap_or(&t.empty),
                reservoirs: [&t.reservoirs[previous], &t.reservoirs[current]],
                // Avec le réemploi, un pixel laissé de côté garde aussi son réservoir : `cs_light`
                // s'en occupe.
                list: (planned && reuse.is_none()).then_some(&t.list),
            },
            (req.fit, jobs),
        );
        timer.mark(encoder, "éclairage ultra : rayons");
        if cached {
            let still = self.past.is_some_and(|p| p.scene == scene);
            reference.cache.resolve(gpu, encoder, still);
        }
        timer.mark(encoder, "éclairage ultra : cache");
        let [diffuse, specular, state] = &t.history[current];
        self.filter(
            (gpu, encoder),
            &self.filters.get().temporal,
            t,
            0,
            &Pass {
                guide,
                input: [&t.raw[0], &t.raw[1]],
                state: &t.empty,
                past: Some((&t.guide[previous], &t.history[previous])),
                velocity,
                depth,
                drawn,
                output: [diffuse, specular, state],
            },
        );
        if req.denoise {
            let mut read = [diffuse, specular];
            for pass in 0..=steps.len() as u32 {
                let [a, b] = &t.work[(pass % 2) as usize];
                let (pipeline, slot) = match pass {
                    0 => (&self.filters.get().variance, 0),
                    _ => (&self.filters.get().atrous, pass - 1),
                };
                let filter = Pass {
                    guide,
                    input: read,
                    state,
                    past: None,
                    velocity: None,
                    depth: &t.empty,
                    drawn: &t.empty,
                    output: [a, b, &t.spare[0]],
                };
                self.filter((gpu, encoder), pipeline, t, slot, &filter);
                read = [a, b];
            }
        }
        timer.mark(encoder, "éclairage ultra : débruitage");
        self.reservoirs_known = reuse.is_some();
        self.past = Some(Past {
            steady_view_proj: req.steady_view_proj,
            camera: f.camera,
            scene,
            things,
        });
        fitted
    }

    /// Écrit la lumière dans l'image de la scène (couleur, normale, indirect, reflet et
    /// profondeur), aux pixels connus des rayons.
    pub(crate) fn compose(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        attachments: &[Option<wgpu::RenderPassColorAttachment<'_>>],
        depth: &wgpu::TextureView,
        denoised: bool,
        sun: &SunMaps<'_>,
    ) {
        let Some(t) = self.targets.as_ref() else {
            return;
        };
        let [diffuse, specular, state] = &t.history[self.current];
        let [a, b] = &t.work[SETTLED_STEPS.len() % 2];
        let (diffuse, specular) = if denoised {
            (a, b)
        } else {
            (diffuse, specular)
        };
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.light_compose_group"),
            layout: &self.filters.get().compose_layout,
            entries: &[
                self.params_entry(),
                view_entry(1, &t.guide[self.current]),
                view_entry(2, diffuse),
                view_entry(3, specular),
                view_entry(4, state),
                view_entry(11, &t.raw[2]),
                wgpu::BindGroupEntry {
                    binding: 16,
                    resource: sun.lights.as_entire_binding(),
                },
                view_entry(17, sun.map),
                wgpu::BindGroupEntry {
                    binding: 18,
                    resource: wgpu::BindingResource::Sampler(sun.sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.light_compose_pass"),
            color_attachments: attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.filters.get().compose);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_filter_ends_in_the_buffer_read_by_compose() {
        for steps in [&SETTLED_STEPS[..], &MOVING_STEPS, &ISOLATED_STEPS] {
            assert_eq!(steps.len() % 2, SETTLED_STEPS.len() % 2);
            assert!(steps.len() <= SETTLED_STEPS.len());
        }
    }

    #[test]
    fn a_direction_is_a_sum_of_three_axes() {
        let camera = Vec3::new(120.0, 3.0, -45.0);
        let look = camera + Vec3::new(0.3, -0.2, 1.0);
        let view = glam::camera::rh::view::look_at_mat4(camera, look, Vec3::Y);
        let proj = glam::camera::rh::proj::directx::perspective(1.1, 16.0 / 9.0, 0.1, 500.0);
        let view_proj = proj * view;
        let [a, x, y] = eye_axes(view_proj, camera).map(|v| Vec3::new(v[0], v[1], v[2]));
        for uv in [[0.0, 0.0], [0.5, 0.5], [0.93, 0.21], [1.0, 1.0]] {
            let sum = (a + x * uv[0] + y * uv[1]).normalize();
            let right = (look - camera).cross(Vec3::Y).normalize();
            let up = right.cross((look - camera).normalize());
            let tall = (1.1f32 * 0.5).tan();
            let (across, down) = (uv[0] * 2.0 - 1.0, 1.0 - uv[1] * 2.0);
            let true_dir = (look - camera).normalize()
                + right * (across * tall * 16.0 / 9.0)
                + up * (down * tall);
            let off = sum.distance(true_dir.normalize());
            assert!(off < 1e-4, "{uv:?} : écart {off}");
        }
    }

    #[test]
    fn params_fit_a_slot_and_the_shader() {
        assert_eq!(std::mem::size_of::<Params>(), 4 * 64 + 9 * 16);
        assert!(std::mem::size_of::<Params>() as u64 <= SLOT);
    }
}

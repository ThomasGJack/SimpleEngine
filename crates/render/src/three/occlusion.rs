//! Phase 93 — Tamis 3 : rendu piloté par le GPU et occlusion Hi-Z pour la caméra.
//!
//! 1. Pré-passe de profondeur des **occulteurs** (les plus gros objets opaques à l'écran :
//!    immeubles, murs, sol), choisis sur le CPU.
//! 2. Pyramide de profondeur (Hi-Z) de cette pré-passe : chaque niveau garde la profondeur
//!    la plus lointaine des pixels qu'il couvre.
//! 3. Tri sur le GPU (compute) : la boîte de chaque instance opaque gardée par le tri de la
//!    phase 91 est projetée et comparée à la pyramide ; les instances visibles sont
//!    recopiées, groupe par groupe et dans le même ordre, dans un tampon d'instances
//!    compacté.
//! 4. Dessin indirect : le nombre d'instances de chaque appel de dessin vient du GPU ; un
//!    objet caché derrière un immeuble ne coûte ni sommet ni pixel.
//!
//! La pré-passe est de l'image en cours (pas de reprojection de l'image précédente) : pas
//! d'objet qui apparaît en retard quand la caméra tourne. Le test est conservateur : une
//! boîte qui touche le plan proche, sort de l'écran ou dont un coin est devant la
//! profondeur la plus lointaine de sa zone est gardée.
//!
//! Phase 105 : l'image est la même avec et sans occlusion. La pré-passe a les échantillons
//! MSAA et le niveau de détail de la passe principale, et l'ordre des instances est gardé.

use crate::three::pipelines::ComputePipeline;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use glam::Mat4;

/// Octets d'une instance (`InstanceRaw`), mots copiés par le shader de tri.
pub(crate) const INSTANCE_BYTES: u64 = 144;

/// Candidat au tri : boîte monde, groupe de dessin, emplacement dans le tampon d'instances.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct Candidate {
    pub lo: [f32; 3],
    pub group: u32,
    pub hi: [f32; 3],
    pub src: u32,
}

/// Appel de dessin indirect : groupe dont il prend le nombre d'instances, nombre d'indices.
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ArgEntry {
    pub group: u32,
    pub index_count: u32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CullParams {
    view_proj: [[f32; 4]; 4],
    size: [f32; 4],
    counts: [u32; 4],
}

/// Travail d'une image : candidats, début de chaque groupe, appels indirects.
pub(crate) struct OcclusionInput<'a> {
    pub candidates: &'a [Candidate],
    pub group_starts: &'a [u32],
    /// Premier candidat de chaque groupe.
    pub group_first: &'a [u32],
    /// Par groupe : (instances, triangles par instance), pour le profil.
    pub group_sizes: &'a [(u32, u64)],
    pub entries: &'a [ArgEntry],
    pub view_proj: Mat4,
    /// Test Hi-Z actif (sinon le GPU garde tout : dessin indirect seul, pour comparer).
    pub test: bool,
}

struct Targets {
    size: (u32, u32),
    /// Échantillons de la pré-passe (ceux de la passe principale).
    samples: u32,
    mips: u32,
    depth_view: wgpu::TextureView,
    hiz_view: wgpu::TextureView,
    init_group: wgpu::BindGroup,
    down_groups: Vec<wgpu::BindGroup>,
}

const FREE: u8 = 0;
const COPIED: u8 = 1;
const MAPPING: u8 = 2;
const MAPPED: u8 = 3;

/// Résultat du tri GPU d'une image (lu avec deux images de retard).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OcclusionCounts {
    /// Instances testées.
    pub tested: u32,
    /// Instances visibles (dessinées).
    pub visible: u32,
    /// Triangles non dessinés grâce à l'occlusion.
    pub triangles_hidden: u64,
}

/// Relecture sans attente des instances visibles par groupe (deux images de retard).
struct Readback {
    buffer: wgpu::Buffer,
    capacity: u64,
    state: Arc<AtomicU8>,
    /// Candidats et groupes (instances, triangles par instance) de l'image copiée.
    copied_candidates: u32,
    copied_groups: Vec<(u32, u64)>,
    /// Dernier résultat, et s'il n'a pas encore été consulté par `take_fresh`.
    last: Option<OcclusionCounts>,
    fresh: bool,
}

impl Readback {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: Self::create(device, 256),
            capacity: 256,
            state: Arc::new(AtomicU8::new(FREE)),
            copied_candidates: 0,
            copied_groups: Vec::new(),
            last: None,
            fresh: false,
        }
    }

    fn create(device: &wgpu::Device, size: u64) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.occlusion_readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn start_map(&self) {
        self.state.store(MAPPING, Ordering::Release);
        let state = Arc::clone(&self.state);
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| {
                state.store(if r.is_ok() { MAPPED } else { FREE }, Ordering::Release);
            });
    }

    fn read_if_mapped(&mut self) {
        if self.state.load(Ordering::Acquire) != MAPPED {
            return;
        }
        if let Ok(data) = self.buffer.slice(..).get_mapped_range() {
            let words: &[u32] = bytemuck::cast_slice(&data);
            let groups = self.copied_groups.len();
            if let Some(&visible) = words.get(groups) {
                let triangles_hidden = self
                    .copied_groups
                    .iter()
                    .zip(words)
                    .map(|(&(n, tris), &v)| u64::from(n.saturating_sub(v)) * tris)
                    .sum();
                self.last = Some(OcclusionCounts {
                    tested: self.copied_candidates,
                    visible,
                    triangles_hidden,
                });
                self.fresh = true;
            }
        }
        self.buffer.unmap();
        self.state.store(FREE, Ordering::Release);
    }

    fn poll(&mut self, device: &wgpu::Device) {
        let _ = device.poll(wgpu::PollType::Poll);
        self.read_if_mapped();
        if self.state.load(Ordering::Acquire) == COPIED {
            self.start_map();
        }
    }

    fn wait(&mut self, device: &wgpu::Device) {
        if self.state.load(Ordering::Acquire) == COPIED {
            self.start_map();
        }
        if self.state.load(Ordering::Acquire) == MAPPING {
            let _ = device.poll(wgpu::PollType::wait_indefinitely());
        }
        self.read_if_mapped();
    }
}

/// Tampon de stockage qui grandit par puissances de deux.
struct Growable {
    label: &'static str,
    usage: wgpu::BufferUsages,
    buffer: wgpu::Buffer,
    capacity: u64,
}

impl Growable {
    fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages) -> Self {
        let capacity = 256;
        Self {
            label,
            usage,
            buffer: Self::create(device, label, usage, capacity),
            capacity,
        }
    }

    fn create(
        device: &wgpu::Device,
        label: &'static str,
        usage: wgpu::BufferUsages,
        size: u64,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size,
            usage,
            mapped_at_creation: false,
        })
    }

    fn ensure(&mut self, device: &wgpu::Device, bytes: u64) {
        if bytes > self.capacity {
            self.capacity = bytes.next_power_of_two();
            self.buffer = Self::create(device, self.label, self.usage, self.capacity);
        }
    }
}

/// Occlusion Hi-Z et dessin indirect de la caméra principale.
pub(crate) struct Occlusion {
    hiz_init: (wgpu::BindGroupLayout, ComputePipeline),
    /// Niveau 0 de la pyramide depuis une pré-passe MSAA.
    hiz_init_ms: (wgpu::BindGroupLayout, ComputePipeline),
    hiz_down: (wgpu::BindGroupLayout, ComputePipeline),
    /// Étapes `cull`, `scan` et `compact` (même groupe de liaison).
    cull_layout: wgpu::BindGroupLayout,
    cull: [ComputePipeline; 3],
    write_args: (wgpu::BindGroupLayout, ComputePipeline),
    targets: Option<Targets>,
    params: wgpu::Buffer,
    args_params: wgpu::Buffer,
    candidates: Growable,
    entries: Growable,
    counters: Growable,
    args: Growable,
    compacted: Growable,
    /// Visibles (un bit par candidat) et visibles avant chaque bloc de 256.
    ranks: Growable,
    readback: Readback,
    /// Travail enregistré pour l'image en cours : (candidats, groupes, entrées).
    pending: (u32, u32, u32),
    /// Groupes de l'image en cours : (instances, triangles par instance).
    pending_groups: Vec<(u32, u64)>,
}

/// Le GPU sait-il faire le tri et le dessin indirect (compute + indirect) ?
pub(crate) fn supported(adapter: &wgpu::Adapter) -> bool {
    let flags = adapter.get_downlevel_capabilities().flags;
    flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS | wgpu::DownlevelFlags::INDIRECT_EXECUTION)
}

/// Entrée de liaison d'un shader de calcul.
fn entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn buffer(read_only: bool) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Storage { read_only },
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

const UNIFORM: wgpu::BindingType = wgpu::BindingType::Buffer {
    ty: wgpu::BufferBindingType::Uniform,
    has_dynamic_offset: false,
    min_binding_size: None,
};

fn texture(sample_type: wgpu::TextureSampleType, multisampled: bool) -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type,
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled,
    }
}

const STORAGE_R32: wgpu::BindingType = wgpu::BindingType::StorageTexture {
    access: wgpu::StorageTextureAccess::WriteOnly,
    format: wgpu::TextureFormat::R32Float,
    view_dimension: wgpu::TextureViewDimension::D2,
};

const UNFILTERED: wgpu::TextureSampleType = wgpu::TextureSampleType::Float { filterable: false };

/// Pipeline de calcul et la disposition de son groupe 0.
fn pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry_point: &str,
    entries: &[wgpu::BindGroupLayoutEntry],
) -> (wgpu::BindGroupLayout, ComputePipeline) {
    let label = format!("se_render.occlusion_{entry_point}");
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(&label),
        entries,
    });
    let pipeline = pipeline_with(device, module, entry_point, &layout);
    (layout, pipeline)
}

/// Pipeline de calcul pour une disposition de groupe 0 déjà créée.
fn pipeline_with(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry_point: &str,
    layout: &wgpu::BindGroupLayout,
) -> ComputePipeline {
    let label = format!("se_render.occlusion_{entry_point}");
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(&label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    crate::three::pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some(&label),
            layout: Some(&pipeline_layout),
            module,
            entry_point: Some(entry_point),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    )
}

impl Occlusion {
    pub fn new(device: &wgpu::Device) -> Self {
        let hiz = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.hiz"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hiz.wgsl").into()),
        });
        let hiz_ms = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.hiz_ms"),
            source: wgpu::ShaderSource::Wgsl(include_str!("hiz_ms.wgsl").into()),
        });
        let cull = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.occlusion"),
            source: wgpu::ShaderSource::Wgsl(include_str!("occlusion.wgsl").into()),
        });
        let args = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.occlusion_args"),
            source: wgpu::ShaderSource::Wgsl(include_str!("occlusion_args.wgsl").into()),
        });
        let uniform = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let (cull_layout, test) = pipeline(
            device,
            &cull,
            "cull",
            &[
                entry(0, UNIFORM),
                entry(1, buffer(true)),
                entry(2, buffer(true)),
                entry(3, buffer(false)),
                entry(4, buffer(false)),
                entry(5, texture(UNFILTERED, false)),
                entry(6, buffer(false)),
            ],
        );
        let scan = pipeline_with(device, &cull, "scan", &cull_layout);
        let compact = pipeline_with(device, &cull, "compact", &cull_layout);
        Self {
            hiz_init: pipeline(
                device,
                &hiz,
                "hiz_init",
                &[
                    entry(0, texture(wgpu::TextureSampleType::Depth, false)),
                    entry(1, STORAGE_R32),
                ],
            ),
            hiz_init_ms: pipeline(
                device,
                &hiz_ms,
                "hiz_init",
                &[
                    entry(0, texture(wgpu::TextureSampleType::Depth, true)),
                    entry(1, STORAGE_R32),
                ],
            ),
            hiz_down: pipeline(
                device,
                &hiz,
                "hiz_down",
                &[entry(2, texture(UNFILTERED, false)), entry(3, STORAGE_R32)],
            ),
            cull_layout,
            cull: [test, scan, compact],
            write_args: pipeline(
                device,
                &args,
                "write_args",
                &[
                    entry(0, UNIFORM),
                    entry(1, buffer(true)),
                    entry(2, buffer(true)),
                    entry(3, buffer(false)),
                ],
            ),
            targets: None,
            params: uniform(
                "se_render.occlusion_params",
                std::mem::size_of::<CullParams>() as u64,
            ),
            args_params: uniform("se_render.occlusion_args_params", 16),
            candidates: Growable::new(device, "se_render.occlusion_candidates", storage),
            entries: Growable::new(device, "se_render.occlusion_entries", storage),
            counters: Growable::new(
                device,
                "se_render.occlusion_counters",
                storage | wgpu::BufferUsages::COPY_SRC,
            ),
            args: Growable::new(
                device,
                "se_render.occlusion_args",
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            ),
            compacted: Growable::new(
                device,
                "se_render.occlusion_instances",
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
            ),
            ranks: Growable::new(
                device,
                "se_render.occlusion_ranks",
                storage | wgpu::BufferUsages::COPY_SRC,
            ),
            readback: Readback::new(device),
            pending: (0, 0, 0),
            pending_groups: Vec::new(),
        }
    }

    /// Profondeur de la pré-passe (mêmes échantillons que la passe principale) et pyramide
    /// à la taille de rendu.
    pub fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32), samples: u32) {
        let size = (size.0.max(1), size.1.max(1));
        let samples = samples.max(1);
        if self
            .targets
            .as_ref()
            .is_some_and(|t| t.size == size && t.samples == samples)
        {
            return;
        }
        let extent = wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        };
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.occluder_depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: samples,
            dimension: wgpu::TextureDimension::D2,
            format: super::renderer::DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let mips = 32 - size.0.max(size.1).leading_zeros();
        let hiz = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.hiz"),
            size: extent,
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let depth_view = depth.create_view(&wgpu::TextureViewDescriptor::default());
        let mip = |level: u32| {
            hiz.create_view(&wgpu::TextureViewDescriptor {
                label: Some("se_render.hiz_mip"),
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        };
        let mip_views: Vec<wgpu::TextureView> = (0..mips).map(mip).collect();
        let init_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.hiz_init"),
            layout: if samples > 1 {
                &self.hiz_init_ms.0
            } else {
                &self.hiz_init.0
            },
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&depth_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&mip_views[0]),
                },
            ],
        });
        let down_layout = &self.hiz_down.0;
        let down_groups = (1..mips as usize)
            .map(|level| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.hiz_down"),
                    layout: down_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&mip_views[level - 1]),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::TextureView(&mip_views[level]),
                        },
                    ],
                })
            })
            .collect();
        self.targets = Some(Targets {
            size,
            samples,
            mips,
            depth_view,
            hiz_view: hiz.create_view(&wgpu::TextureViewDescriptor::default()),
            init_group,
            down_groups,
        });
    }

    /// Profondeur de la pré-passe des occulteurs.
    pub fn depth_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.depth_view)
    }

    /// Tampon d'instances compacté (emplacements des groupes de la caméra).
    pub fn instances(&self) -> &wgpu::Buffer {
        &self.compacted.buffer
    }

    /// Arguments des dessins indirects (20 octets par entrée).
    pub fn args(&self) -> &wgpu::Buffer {
        &self.args.buffer
    }

    /// Lit le résultat prêt (sans attendre) et lance la lecture de l'image copiée.
    pub fn poll(&mut self, device: &wgpu::Device) {
        self.readback.poll(device);
    }

    /// Attend le nombre d'instances visibles de la dernière image soumise (bancs d'essai).
    pub fn wait(&mut self, device: &wgpu::Device) {
        self.readback.wait(device);
    }

    /// Dernier résultat lu.
    pub fn last_counts(&self) -> Option<OcclusionCounts> {
        self.readback.last
    }

    /// Dernier résultat, s'il est arrivé depuis l'appel précédent.
    pub fn take_fresh(&mut self) -> Option<OcclusionCounts> {
        std::mem::take(&mut self.readback.fresh)
            .then_some(self.readback.last)
            .flatten()
    }

    /// Envoie le travail de l'image : candidats, compteurs, entrées, paramètres.
    /// `main_len` : instances du segment de la caméra (début du tampon d'instances).
    pub fn prepare(&mut self, gpu: &crate::GpuContext, input: &OcclusionInput<'_>, main_len: u32) {
        let device = &gpu.device;
        let queue = &gpu.queue;
        let Some(targets) = &self.targets else {
            return;
        };
        let groups = input.group_starts.len();
        self.candidates
            .ensure(device, (input.candidates.len().max(1) * 32) as u64);
        self.entries
            .ensure(device, (input.entries.len().max(1) * 8) as u64);
        self.counters.ensure(device, ((groups * 3 + 1) * 4) as u64);
        self.args
            .ensure(device, (input.entries.len().max(1) * 20) as u64);
        let words = input.candidates.len().div_ceil(32);
        self.ranks
            .ensure(device, ((words + words.div_ceil(8)).max(1) * 4) as u64);
        self.compacted
            .ensure(device, u64::from(main_len.max(1)) * INSTANCE_BYTES);
        let mut counters = vec![0u32; groups + 1];
        counters.extend_from_slice(input.group_starts);
        counters.extend_from_slice(input.group_first);
        queue.write_buffer(&self.counters.buffer, 0, bytemuck::cast_slice(&counters));
        if !input.candidates.is_empty() {
            queue.write_buffer(
                &self.candidates.buffer,
                0,
                bytemuck::cast_slice(input.candidates),
            );
        }
        if !input.entries.is_empty() {
            queue.write_buffer(&self.entries.buffer, 0, bytemuck::cast_slice(input.entries));
        }
        let params = CullParams {
            view_proj: input.view_proj.to_cols_array_2d(),
            size: [
                targets.size.0 as f32,
                targets.size.1 as f32,
                targets.mips as f32,
                0.0,
            ],
            counts: [
                input.candidates.len() as u32,
                groups as u32,
                u32::from(input.test),
                input.entries.len() as u32,
            ],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        queue.write_buffer(
            &self.args_params,
            0,
            bytemuck::cast_slice(&[input.entries.len() as u32, 0, 0, 0]),
        );
        self.pending = (
            input.candidates.len() as u32,
            groups as u32,
            input.entries.len() as u32,
        );
        self.pending_groups.clear();
        self.pending_groups.extend_from_slice(input.group_sizes);
    }

    fn cull_group(
        &self,
        device: &wgpu::Device,
        targets: &Targets,
        instances: &wgpu::Buffer,
        main_len: u32,
    ) -> wgpu::BindGroup {
        let words = |n: u64| wgpu::BufferSize::new(n.max(4));
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.occlusion_cull"),
            layout: &self.cull_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.candidates.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: instances,
                        offset: 0,
                        size: words(u64::from(main_len) * INSTANCE_BYTES),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.compacted.buffer,
                        offset: 0,
                        size: words(u64::from(main_len) * INSTANCE_BYTES),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: self.counters.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&targets.hiz_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: self.ranks.buffer.as_entire_binding(),
                },
            ],
        })
    }

    /// Pyramide de profondeur de la pré-passe.
    fn build_pyramid(&self, pass: &mut wgpu::ComputePass<'_>, targets: &Targets) {
        let (w, h) = targets.size;
        pass.set_pipeline(if targets.samples > 1 {
            &self.hiz_init_ms.1
        } else {
            &self.hiz_init.1
        });
        pass.set_bind_group(0, &targets.init_group, &[]);
        pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        pass.set_pipeline(&self.hiz_down.1);
        for (i, group) in targets.down_groups.iter().enumerate() {
            let level = i as u32 + 1;
            let (mw, mh) = ((w >> level).max(1), (h >> level).max(1));
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(mw.div_ceil(8), mh.div_ceil(8), 1);
        }
    }

    /// Test seul, sans recopier d'instance ni écrire de dessin : un bit par candidat visible,
    /// prêt à lire dans le tampon rendu. Pour montrer le tri (`sort_view`).
    pub fn record_marks(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        instances: &wgpu::Buffer,
    ) -> Option<wgpu::Buffer> {
        let targets = self.targets.as_ref()?;
        let (candidates, ..) = self.pending;
        if candidates == 0 {
            return None;
        }
        // Le test ne lit pas les instances : la plus petite plage suffit.
        let cull_group = self.cull_group(device, targets, instances, 1);
        encoder.clear_buffer(&self.ranks.buffer, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.sort_view"),
                timestamp_writes: None,
            });
            self.build_pyramid(&mut pass, targets);
            pass.set_bind_group(0, &cull_group, &[]);
            pass.set_pipeline(&self.cull[0]);
            pass.dispatch_workgroups(candidates.div_ceil(64), 1, 1);
        }
        let bytes = u64::from(candidates.div_ceil(32)) * 4;
        let marks = Readback::create(device, bytes);
        encoder.copy_buffer_to_buffer(&self.ranks.buffer, 0, &marks, 0, bytes);
        Some(marks)
    }

    /// Enregistre la pyramide, le tri et l'écriture des arguments (après la pré-passe).
    /// `instances` : tampon d'instances du moteur, dont les `main_len` premières sont
    /// celles de la caméra.
    pub fn record(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        instances: &wgpu::Buffer,
        main_len: u32,
    ) {
        let Some(targets) = &self.targets else {
            return;
        };
        let (candidates, groups, entries) = self.pending;
        let cull_group = self.cull_group(device, targets, instances, main_len);
        let args_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.occlusion_args"),
            layout: &self.write_args.0,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.args_params.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.entries.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.counters.buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.args.buffer.as_entire_binding(),
                },
            ],
        });
        encoder.clear_buffer(&self.ranks.buffer, 0, None);
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.occlusion"),
                timestamp_writes: None,
            });
            self.build_pyramid(&mut pass, targets);
            if candidates > 0 {
                let [test, scan, compact] = &self.cull;
                let workgroups = candidates.div_ceil(64);
                pass.set_bind_group(0, &cull_group, &[]);
                pass.set_pipeline(test);
                pass.dispatch_workgroups(workgroups, 1, 1);
                pass.set_pipeline(scan);
                pass.dispatch_workgroups(1, 1, 1);
                pass.set_pipeline(compact);
                pass.dispatch_workgroups(workgroups, 1, 1);
            }
            if entries > 0 {
                pass.set_pipeline(&self.write_args.1);
                pass.set_bind_group(0, &args_group, &[]);
                pass.dispatch_workgroups(entries.div_ceil(64), 1, 1);
            }
        }
        if self.readback.state.load(Ordering::Acquire) == FREE {
            let bytes = (u64::from(groups) + 1) * 4;
            if bytes > self.readback.capacity {
                self.readback.capacity = bytes.next_power_of_two();
                self.readback.buffer = Readback::create(device, self.readback.capacity);
            }
            encoder.copy_buffer_to_buffer(
                &self.counters.buffer,
                0,
                &self.readback.buffer,
                0,
                bytes,
            );
            self.readback.copied_candidates = candidates;
            self.readback.copied_groups.clone_from(&self.pending_groups);
            self.readback.state.store(COPIED, Ordering::Release);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_structs_match_wgsl() {
        assert_eq!(std::mem::size_of::<Candidate>(), 32);
        assert_eq!(std::mem::size_of::<ArgEntry>(), 8);
        assert_eq!(std::mem::size_of::<CullParams>(), 96);
    }
}

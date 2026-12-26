//! Phase 181 : peau des personnages déformés, calculée une fois et relue par toutes les passes.
//!
//! Sans ce module, chaque passe (cascades d'ombre, scène, vitesse) recalcule la chair de chaque
//! sommet. Ici, un calcul GPU range la peau finie à la suite des os, dans le même tampon : les
//! shaders la relisent sans liaison de plus. Une peau est retrouvée par sa clé
//! ([`FleshCells::key`]) : un corps qui ne bouge plus n'est ni recalculé ni renvoyé.

use super::*;
use crate::three::brdf::FLESH_BODY_WGSL;
use crate::three::pipelines::ComputePipeline;
use se_anim::flesh::field::{FINE_CELLS, network, shader_constants};
use se_anim::flesh::{Build, FleshBody};

/// Marque d'une peau prête (`FLESH_READY` de `flesh.wgsl`).
pub(super) const READY: u32 = 1 << 29;
/// Colonnes (16 octets, un sommet) par matrice du tampon des os.
const COLUMNS: usize = 4;
/// Mémoire (octets) au-delà de laquelle les autres peaux restent calculées dans chaque passe.
const MOST: u64 = 256 * 1024 * 1024;
/// Nappes que le réseau complète dans une image, au plus (12 Mo) ; les suivantes restent grossières.
const MOST_FINE: u32 = 2048;
/// Images pendant lesquelles une peau qui ne sert plus est gardée : la vitesse relit la
/// précédente.
const KEPT: u64 = 2;

/// Une peau : modèle, version de ses maillages, et clé de sa chair (0 : inconnue).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct SkinKey {
    model: u32,
    revision: u32,
    key: u64,
}

impl SkinKey {
    pub(super) fn of(models: &[GpuModel], instance: &ModelInstance) -> Self {
        let model = instance.model.0;
        Self {
            model,
            revision: models.get(model as usize).map_or(0, |m| m.revision),
            key: instance.skin_key(),
        }
    }

    /// Vaut pour toutes les passes d'une image.
    pub(super) fn known(self) -> bool {
        self.key != 0
    }
}

#[derive(Debug, Clone, Copy)]
struct Region {
    /// Première matrice, depuis le début des peaux.
    start: usize,
    /// Matrices.
    size: usize,
    /// Dernière image où elle a servi.
    last: u64,
}

/// Places des peaux dans le tampon des os, après les os de l'image.
#[derive(Debug, Default)]
struct Shelf {
    regions: HashMap<SkinKey, Region>,
    /// Places libres, par taille : un modèle rend toujours la même.
    free: HashMap<usize, Vec<usize>>,
    /// Matrices déjà distribuées.
    used: usize,
    frame: u64,
}

impl Shelf {
    /// Commence une image : les peaux qui ne servent plus rendent leur place.
    fn next(&mut self) {
        self.frame += 1;
        let (frame, free) = (self.frame, &mut self.free);
        self.regions.retain(|_, r| {
            let keep = r.last + KEPT > frame;
            if !keep {
                free.entry(r.size).or_default().push(r.start);
            }
            keep
        });
    }

    /// Place de la peau `key` si elle est déjà calculée.
    fn find(&mut self, key: SkinKey) -> Option<usize> {
        let region = self.regions.get_mut(&key)?;
        region.last = self.frame;
        Some(region.start)
    }

    /// Réserve `size` matrices pour `key`, ou `None` au-delà de `most`.
    fn reserve(&mut self, key: SkinKey, size: usize, most: usize) -> Option<usize> {
        let start = match self.free.get_mut(&size).and_then(Vec::pop) {
            Some(start) => start,
            None if self.used + size <= most => {
                self.used += size;
                self.used - size
            }
            None => return None,
        };
        let last = self.frame;
        self.regions.insert(key, Region { start, size, last });
        Some(start)
    }
}

/// Peau à calculer cette image.
pub(super) struct SkinJob {
    pub(super) skin: SkinKey,
    /// Premier os et premières cellules, dans les os de l'image.
    pub(super) bones: u32,
    pub(super) cells: u32,
    /// Matrices de la chair, et nappes que le réseau complète (deux matrices chacune, à la fin).
    pub(super) count: u32,
    pub(super) refined: u32,
}

/// Peaux calculées, et ce qu'il reste à calculer pour l'image en cours.
#[derive(Default)]
pub(super) struct FleshCache {
    /// `None` : aucun modèle n'en a besoin ; `Some(None)` : GPU sans shader de calcul.
    pass: Option<Option<FleshPass>>,
    shelf: Shelf,
    /// Matrices des os de l'image : les peaux commencent après.
    base: usize,
    /// Matrices réservées aux peaux dans le tampon.
    capacity: usize,
    /// Calculs de l'image, par modèle : `[os, cellules, colonne du premier sommet, 0]`.
    jobs: BTreeMap<u32, Vec<[u32; 4]>>,
    /// Nappes à compléter avant la peau (`flesh_learned.wgsl`).
    fine_jobs: Vec<[u32; 4]>,
    /// Peaux au repos des modèles, à la suite, et où commence chacune.
    sheets: Vec<[f32; 4]>,
    sheet_of: HashMap<(u32, u32), u32>,
    /// Tampon remplacé, dont les peaux sont à recopier : (tampon, début, matrices).
    moved: Option<(wgpu::Buffer, usize, usize)>,
}

struct FleshPass {
    pipeline: ComputePipeline,
    layout: wgpu::BindGroupLayout,
    jobs: wgpu::Buffer,
    /// Nappes complétées par le réseau, relues par le calcul de la peau.
    fine: wgpu::Buffer,
    learned: Option<LearnedPass>,
}

/// Le réseau de la chair (phase 213).
struct LearnedPass {
    pipeline: ComputePipeline,
    layout: wgpu::BindGroupLayout,
    jobs: wgpu::Buffer,
    weights: wgpu::Buffer,
    sheets: wgpu::Buffer,
    /// Peaux déjà envoyées.
    sent: usize,
}

/// Tampon lu ou écrit par un calcul.
fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

impl LearnedPass {
    /// `None` sans réseau livré : les nappes gardent leur finesse.
    fn new(gpu: &GpuContext) -> Option<Self> {
        let learned = network()?;
        let device = &gpu.device;
        let kernel = se_neural::gpu::kernel(&learned, "flesh_learned", "weights");
        let source = include_str!("../flesh_learned.wgsl").replacen(
            "//#learned",
            &format!("{}{kernel}", shader_constants()),
            1,
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.flesh_learned"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.flesh_learned_layout"),
            entries: &std::array::from_fn::<_, 5, _>(|k| storage(k as u32, k < 4)),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.flesh_learned_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = crate::three::pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("se_render.flesh_learned_pipeline"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("cs_refine"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        let numbers = se_neural::gpu::numbers(&learned);
        let weights = job_buffer(device, std::mem::size_of_val(&numbers[..]) as u64);
        gpu.queue
            .write_buffer(&weights, 0, bytemuck::cast_slice(&numbers));
        Some(Self {
            pipeline,
            layout,
            jobs: job_buffer(device, 0),
            weights,
            sheets: job_buffer(device, 0),
            sent: 0,
        })
    }
}

impl FleshPass {
    fn new(gpu: &GpuContext) -> Option<Self> {
        let flags = gpu.adapter.get_downlevel_capabilities().flags;
        if !flags.contains(wgpu::DownlevelFlags::COMPUTE_SHADERS) {
            return None;
        }
        let device = &gpu.device;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.flesh_layout"),
            entries: &std::array::from_fn::<_, 5, _>(|k| storage(k as u32, k > 0)),
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.flesh"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("../flesh_cache.wgsl")
                    .replacen("//#flesh", FLESH_BODY_WGSL, 1)
                    .into(),
            ),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.flesh_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = crate::three::pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("se_render.flesh_pipeline"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("cs_flesh"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            },
        );
        Some(Self {
            pipeline,
            layout,
            jobs: job_buffer(device, 0),
            fine: fine_buffer(device, 0),
            learned: LearnedPass::new(gpu),
        })
    }
}

/// Place de `count` nappes complétées.
fn fine_buffer(device: &wgpu::Device, count: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.flesh_fine"),
        size: u64::from(count.next_power_of_two().max(16)) * FINE_CELLS as u64 * 16,
        usage: wgpu::BufferUsages::STORAGE,
        mapped_at_creation: false,
    })
}

fn whole(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn job_buffer(device: &wgpu::Device, bytes: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.flesh_jobs"),
        size: bytes.next_power_of_two().max(4096),
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Sommets de `model` au format du GPU, chacun avec son numéro dans le modèle rangé dans les bits
/// hauts de ses deux premiers os. `first` : numéro du premier.
pub(super) fn numbered(skin: &[SkinVertex], first: u32) -> Vec<SkinVertex> {
    let number = |(v, k): (&SkinVertex, u32)| {
        let mut v = *v;
        v.joints = v.joints.map(|j| j & 0xffff);
        v.joints[0] |= k << 16;
        v.joints[1] |= k & 0xffff_0000;
        v
    };
    skin.iter().zip(first..).map(number).collect()
}

impl FleshCache {
    /// Prépare le calcul au chargement d'un modèle qui a de la chair : rien à compiler en jeu.
    /// `model` : son numéro et sa version.
    pub(super) fn prepare(&mut self, gpu: &GpuContext, model: (u32, u32), skeleton: &Skeleton) {
        if self.pass.is_none() {
            self.pass = Some(FleshPass::new(gpu));
        }
        let (Some(body), Some(flesh)) = (
            skeleton.body.as_deref(),
            FleshBody::new(skeleton, Build::default()),
        ) else {
            return;
        };
        self.sheet_of.insert(model, self.sheets.len() as u32);
        self.sheets.extend(flesh.sheets(body));
    }

    /// Range les nappes à compléter de `job`. Rend la première, à partir de 1 ; 0 : aucune.
    fn refine(&mut self, job: &SkinJob) -> u32 {
        let able = matches!(&self.pass, Some(Some(pass)) if pass.learned.is_some());
        let sheet = self.sheet_of.get(&(job.skin.model, job.skin.revision));
        let first = self.fine_jobs.len() as u32;
        let Some(sheet) = sheet.filter(|_| able && job.refined > 0) else {
            return 0;
        };
        if first + job.refined > MOST_FINE || job.count < 2 * job.refined {
            return 0;
        }
        let table = job.cells + job.count - 2 * job.refined;
        let one = |k| [table + 2 * k, job.cells, first + k, *sheet];
        self.fine_jobs.extend((0..job.refined).map(one));
        first + 1
    }

    /// Commence une image.
    pub(super) fn begin(&mut self) {
        self.jobs.clear();
        self.fine_jobs.clear();
        self.shelf.next();
    }

    fn ready(&self) -> bool {
        matches!(self.pass, Some(Some(_)))
    }

    /// Place de la peau `skin` (depuis le début des peaux), si elle est déjà calculée.
    pub(super) fn find(&mut self, skin: SkinKey) -> Option<usize> {
        skin.known().then(|| self.shelf.find(skin)).flatten()
    }

    /// Réserve la peau de chaque calcul demandé, d'au plus `vertices(modèle)` sommets, après les
    /// `bones` os de l'image. Rend la place de chacune (`None` : chaque passe la calcule).
    pub(super) fn reserve(
        &mut self,
        gpu: &GpuContext,
        wanted: &[SkinJob],
        vertices: impl Fn(u32) -> usize,
    ) -> Vec<Option<usize>> {
        let limits = gpu.device.limits();
        let most = limits.max_storage_buffer_binding_size.min(MOST) / 64;
        // La moitié au plus : les os et la marge d'agrandissement prennent le reste.
        let most = if self.ready() { most as usize / 2 } else { 0 };
        let workgroups = limits.max_compute_workgroups_per_dimension as usize;
        wanted
            .iter()
            .map(|job| {
                let count = vertices(job.skin.model);
                if !job.skin.known() || count == 0 || count.div_ceil(64) > workgroups {
                    return None;
                }
                if let Some(start) = self.find(job.skin) {
                    return Some(start);
                }
                if (self.jobs.get(&job.skin.model)).is_some_and(|l| l.len() >= workgroups) {
                    return None;
                }
                let size = count.div_ceil(COLUMNS);
                let start = self.shelf.reserve(job.skin, size, most)?;
                let fine = self.refine(job);
                let line = self.jobs.entry(job.skin.model).or_default();
                line.push([job.bones, job.cells, (start * COLUMNS) as u32, fine]);
                Some(start)
            })
            .collect()
    }

    /// Place des peaux dans un tampon des os de `bones` matrices au moins : renvoie le tampon à
    /// utiliser s'il change.
    pub(super) fn make_room(
        &mut self,
        device: &wgpu::Device,
        old: &wgpu::Buffer,
        bones: usize,
    ) -> Option<wgpu::Buffer> {
        if bones <= self.base && self.shelf.used <= self.capacity {
            return None;
        }
        let kept = self.shelf.used.min(self.capacity);
        let before = self.base;
        self.base = self.base.max(bones.next_power_of_two());
        if self.shelf.used > self.capacity {
            self.capacity = self.shelf.used.next_power_of_two();
        }
        if kept > 0 {
            self.moved = Some((old.clone(), before, kept));
        }
        Some(joint_buffer(device, self.base + self.capacity))
    }

    /// Valeur de `joint_info.w` pour la peau rangée à `start`.
    pub(super) fn mark(&self, start: usize) -> u32 {
        READY | ((self.base + start) * COLUMNS) as u32
    }

    /// Enregistre les calculs de l'image.
    pub(super) fn record(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        joints: &wgpu::Buffer,
        models: &[GpuModel],
    ) {
        const MATRIX: u64 = std::mem::size_of::<Mat4>() as u64;
        if let Some((old, from, size)) = self.moved.take() {
            encoder.copy_buffer_to_buffer(
                &old,
                from as u64 * MATRIX,
                joints,
                self.base as u64 * MATRIX,
                size as u64 * MATRIX,
            );
        }
        let Some(Some(pass)) = &mut self.pass else {
            return;
        };
        if self.jobs.values().all(Vec::is_empty) {
            return;
        }
        let align = gpu.device.limits().min_storage_buffer_offset_alignment as usize / 16;
        let mut all: Vec<[u32; 4]> = Vec::new();
        let mut parts = Vec::new();
        for (model, jobs) in self.jobs.iter().filter(|(_, jobs)| !jobs.is_empty()) {
            all.resize(all.len().next_multiple_of(align.max(1)), [0; 4]);
            parts.push((*model, all.len(), jobs.len()));
            let base = (self.base * COLUMNS) as u32;
            all.extend(
                jobs.iter()
                    .map(|[b, c, at, fine]| [*b, *c, base + at, *fine]),
            );
        }
        let bytes: &[u8] = bytemuck::cast_slice(&all);
        if bytes.len() as u64 > pass.jobs.size() {
            pass.jobs = job_buffer(&gpu.device, bytes.len() as u64);
        }
        gpu.queue.write_buffer(&pass.jobs, 0, bytes);
        let count = self.fine_jobs.len() as u32;
        if u64::from(count) * FINE_CELLS as u64 * 16 > pass.fine.size() {
            pass.fine = fine_buffer(&gpu.device, count);
        }
        if let Some(learned) = pass.learned.as_mut().filter(|_| count > 0) {
            let fit = |buffer: &mut wgpu::Buffer, bytes: &[u8]| {
                if bytes.len() as u64 > buffer.size() {
                    *buffer = job_buffer(&gpu.device, bytes.len() as u64);
                }
                gpu.queue.write_buffer(buffer, 0, bytes);
            };
            if learned.sent != self.sheets.len() {
                learned.sent = self.sheets.len();
                fit(&mut learned.sheets, bytemuck::cast_slice(&self.sheets));
            }
            fit(&mut learned.jobs, bytemuck::cast_slice(&self.fine_jobs));
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.flesh_learned_group"),
                layout: &learned.layout,
                entries: &[
                    whole(0, joints),
                    whole(1, &learned.jobs),
                    whole(2, &learned.sheets),
                    whole(3, &learned.weights),
                    whole(4, &pass.fine),
                ],
            });
            let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.flesh_learned_pass"),
                timestamp_writes: None,
            });
            compute.set_pipeline(&learned.pipeline);
            compute.set_bind_group(0, &group, &[]);
            compute.dispatch_workgroups(count, 1, 1);
        }
        let mut groups = Vec::new();
        for (model, first, count) in parts {
            let meshes = models.get(model as usize).map_or(&[][..], |m| &m.meshes);
            for mesh in meshes {
                let Some(skin) = &mesh.skin else { continue };
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.flesh_group"),
                    layout: &pass.layout,
                    entries: &[
                        whole(0, joints),
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &pass.jobs,
                                offset: first as u64 * 16,
                                size: NonZeroU64::new(count as u64 * 16),
                            }),
                        },
                        whole(2, &mesh.vertices),
                        whole(3, skin),
                        whole(4, &pass.fine),
                    ],
                });
                let vertices = skin.size() / std::mem::size_of::<SkinVertex>() as u64;
                groups.push((group, (vertices as u32).div_ceil(64), count as u32));
            }
        }
        let mut compute = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.flesh_pass"),
            timestamp_writes: None,
        });
        compute.set_pipeline(&pass.pipeline);
        for (group, x, y) in &groups {
            compute.set_bind_group(0, group, &[]);
            compute.dispatch_workgroups(*x, *y, 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skin(key: u64) -> SkinKey {
        SkinKey {
            model: 0,
            revision: 0,
            key,
        }
    }

    #[test]
    fn a_still_body_keeps_its_skin_and_a_moving_one_reuses_old_places() {
        let mut shelf = Shelf::default();
        shelf.next();
        let still = shelf.reserve(skin(1), 100, 1000).unwrap();
        let mut most = 0;
        for k in 2..50u64 {
            shelf.next();
            assert_eq!(shelf.find(skin(1)), Some(still));
            assert_eq!(shelf.find(skin(k)), None);
            let at = shelf.reserve(skin(k), 100, 1000).unwrap();
            assert_ne!(at, still);
            if k > 2 {
                // Celle de l'image d'avant est encore là, à sa place.
                assert!(
                    shelf
                        .regions
                        .get(&skin(k - 1))
                        .is_some_and(|r| r.start != at)
                );
            }
            most = most.max(shelf.used);
        }
        assert!(most <= 400, "{most} matrices");
    }

    #[test]
    fn a_full_shelf_says_no() {
        let mut shelf = Shelf::default();
        assert!(shelf.reserve(skin(1), 100, 150).is_some());
        assert!(shelf.reserve(skin(2), 100, 150).is_none());
    }

    #[test]
    fn a_vertex_carries_its_number() {
        let v = SkinVertex {
            joints: [3, 14, 0, 7],
            weights: [0.25; 4],
        };
        let out = numbered(&[v; 3], 70_000);
        let [a, b, c, d] = out[2].joints;
        assert_eq!((a >> 16) | (b & 0xffff_0000), 70_002);
        assert_eq!([a & 0xffff, b & 0xffff, c, d], [3, 14, 0, 7]);
    }
}

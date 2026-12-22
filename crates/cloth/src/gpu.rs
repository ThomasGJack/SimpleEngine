//! Simulation du tissu en calcul `wgpu` (WGSL) : mêmes étapes que [`crate::CpuCloth`].
//!
//! Tout l'état reste sur le GPU ; seules les cibles des sommets épinglés et les capsules du
//! corps sont envoyées à chaque pas. Le résultat peut être écrit directement dans le tampon
//! de sommets d'un maillage du moteur de rendu (`Renderer3d::mesh_vertex_buffer`).

use glam::Vec3;
use se_render::GpuContext;
use wgpu::util::DeviceExt;

use crate::nedo::{TENSORS, WIDTH};
use crate::{
    Capsule, ClothAir, ClothError, ClothModel, ClothParams, MAX_CAPSULES, NedoWeights, SolverKind,
};

const NONE: u32 = u32::MAX;
const SHADER: &str = include_str!("cloth.wgsl");
/// Dimension maximale d'une grille de groupes (limite wgpu par défaut).
const MAX_GROUPS: u32 = 65_535;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    n: [u32; 4],
    m: [u32; 4],
    ou0: [u32; 4],
    ou1: [u32; 4],
    ou2: [u32; 4],
    of0: [u32; 4],
    of1: [u32; 4],
    os0: [u32; 4],
    os1: [u32; 4],
    os2: [u32; 4],
    os3: [u32; 4],
    oh: [u32; 4],
    p0: [f32; 4],
    p1: [f32; 4],
    p2: [f32; 4],
    air: [[f32; 4]; 3],
}

/// Ajoute `items` à `buf` et renvoie leur décalage.
fn push<T: Copy>(buf: &mut Vec<T>, items: impl IntoIterator<Item = T>) -> u32 {
    let start = buf.len() as u32;
    buf.extend(items);
    start
}

/// Constantes WGSL des décalages des tenseurs (ex. `W_BLOCKS_0_MLP_0_WEIGHT`).
fn weight_constants() -> String {
    let mut out = String::new();
    let mut offset = 0usize;
    for (name, shape) in TENSORS {
        let ident = name.replace('.', "_").to_uppercase();
        out.push_str(&format!("const W_{ident}: u32 = {offset}u;\n"));
        offset += shape.iter().product::<usize>();
    }
    out
}

struct Pipelines {
    predict: wgpu::ComputePipeline,
    elastic: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    grad_stats: wgpu::ComputePipeline,
    encode: wgpu::ComputePipeline,
    block: wgpu::ComputePipeline,
    pool: wgpu::ComputePipeline,
    apply: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
    write_vertices: wgpu::ComputePipeline,
}

/// Tissu simulé sur le GPU.
pub struct GpuCloth {
    params: ClothParams,
    raw: Params,
    vertex_count: u32,
    face_count: u32,
    hinge_count: u32,
    render_count: u32,
    pin_count: u32,
    nedo: bool,
    uniform: wgpu::Buffer,
    state: wgpu::Buffer,
    pipelines: Pipelines,
    group0: wgpu::BindGroup,
    group1: wgpu::BindGroup,
}

fn groups_1d(count: u32, size: u32) -> u32 {
    count.div_ceil(size).max(1)
}

impl GpuCloth {
    /// Prépare la simulation de `model` sur `gpu`. Avec `weights` (et un solveur `Auto` ou
    /// `Nedo`), l'optimiseur appris NeDO est utilisé, sinon le solveur classique.
    /// `render_vertices` : tampon de sommets (`Vertex3d`, usage `STORAGE`) où écrire positions et
    /// normales, un sommet par entrée de [`ClothModel::render_map`] ; `None` = pas de sortie.
    ///
    /// # Errors
    /// [`ClothError::Mesh`] si le solveur `Nedo` est demandé sans poids, ou si le tampon de
    /// rendu est trop petit.
    pub fn new(
        gpu: &GpuContext,
        model: &ClothModel,
        params: ClothParams,
        weights: Option<&NedoWeights>,
        render_vertices: Option<&wgpu::Buffer>,
    ) -> Result<Self, ClothError> {
        if params.solver == SolverKind::Nedo && weights.is_none() {
            return Err(ClothError::Mesh {
                garment: model.name.clone(),
                message: "solveur « nedo » demandé sans poids .senedo ; charger \
                          assets/nedo/*.senedo ou choisir « classique »"
                    .to_owned(),
            });
        }
        let nedo = weights.is_some() && params.solver != SolverKind::Classique;
        let n = model.vertex_count() as u32;
        let f = model.faces.len() as u32;
        let h = model.hinges.len() as u32;
        let m = model.render_map.len() as u32;
        if let Some(buffer) = render_vertices
            && buffer.size() < u64::from(m) * 32
        {
            return Err(ClothError::Mesh {
                garment: model.name.clone(),
                message: format!(
                    "tampon de rendu de {} octets pour {m} sommets (32 octets chacun)",
                    buffer.size()
                ),
            });
        }
        // Entiers.
        let mut iu: Vec<u32> = Vec::new();
        let faces = push(
            &mut iu,
            model.faces.iter().flat_map(|t| [t[0], t[1], t[2], 0]),
        );
        let hinges = push(&mut iu, model.hinges.iter().flatten().copied());
        let vf_ptr = push(&mut iu, model.vertex_faces.ptr.iter().copied());
        let vf_items = push(&mut iu, model.vertex_faces.items.iter().copied());
        let vh_ptr = push(&mut iu, model.vertex_hinges.ptr.iter().copied());
        let vh_items = push(&mut iu, model.vertex_hinges.items.iter().copied());
        let nb_ptr = push(&mut iu, model.neighbors.ptr.iter().copied());
        let nb_items = push(&mut iu, model.neighbors.items.iter().copied());
        let mut pin_count = 0u32;
        let pin_index: Vec<u32> = model
            .pinned
            .iter()
            .map(|&p| {
                if p {
                    pin_count += 1;
                    pin_count - 1
                } else {
                    NONE
                }
            })
            .collect();
        let pin_off = push(&mut iu, pin_index);
        let render_off = push(&mut iu, model.render_map.iter().copied());
        // Flottants, à la suite des entiers dans le même tampon (bits des f32).
        let mut fs: Vec<f32> = Vec::new();
        let base = iu.len() as u32;
        let dm = push(&mut fs, model.dm_inverse.iter().flatten().copied());
        let area = push(&mut fs, model.area.iter().copied());
        let bend = push(
            &mut fs,
            model.hinge_length.iter().map(|l| params.edge_ke * l),
        );
        let mass = push(&mut fs, model.masses(params.density));
        let diag = push(
            &mut fs,
            model.stretch_diagonal(params.tri_ke, params.tri_ka),
        );
        let (dm, area, bend, mass, diag) = (
            dm + base,
            area + base,
            bend + base,
            mass + base,
            diag + base,
        );
        iu.extend(fs.iter().map(|f| f.to_bits()));
        // Poids du réseau.
        let weights_off = iu.len() as u32;
        if nedo && let Some(w) = weights {
            iu.extend(w.data.iter().map(|f| f.to_bits()));
        }
        iu.push(0);
        // État (vec4).
        let mut st: Vec<[f32; 4]> = Vec::new();
        let rest: Vec<[f32; 4]> = model.rest.iter().map(|p| [p.x, p.y, p.z, 0.0]).collect();
        let zeros = |k: u32| vec![[0.0f32; 4]; k as usize];
        let x = push(&mut st, rest.iter().copied());
        let v = push(&mut st, zeros(n));
        let v_prev = push(&mut st, zeros(n));
        let inertial = push(&mut st, rest.iter().copied());
        let cand = push(&mut st, rest.iter().copied());
        let grad = push(&mut st, zeros(n));
        let last_grad = push(&mut st, zeros(n));
        let last_update = push(&mut st, zeros(n));
        let direction = push(&mut st, zeros(n));
        let face_grads = push(&mut st, zeros(3 * f));
        let hinge_grads = push(&mut st, zeros(4 * h));
        let init_log = weights.map_or(1e-4, |w| w.initial_scale).ln();
        let stats = push(
            &mut st,
            [
                [0.0; 4],
                [init_log, init_log, init_log, 0.0],
                [init_log, init_log, init_log, 0.0],
                [0.0; 4],
            ],
        );
        let pins = push(&mut st, zeros(pin_count.max(1)));
        let capsules = push(&mut st, zeros(2 * MAX_CAPSULES as u32));
        // Activations du réseau.
        let hid_len = if nedo { 3 * n as usize * WIDTH } else { 1 };
        let oh = [0, n * WIDTH as u32, 2 * n * WIDTH as u32, 0];
        let (mu, bulk_slope) = (params.tri_ke, params.stretching_coefficients());
        let raw = Params {
            n: [n, f, h, 0],
            m: [
                m,
                u32::from(nedo),
                model.pinned.iter().filter(|p| !**p).count() as u32,
                pin_count,
            ],
            ou0: [faces, hinges, vf_ptr, vf_items],
            ou1: [vh_ptr, vh_items, nb_ptr, nb_items],
            ou2: [pin_off, render_off, weights_off, 0],
            of0: [dm, area, bend, mass],
            of1: [diag, 0, 0, 0],
            os0: [x, v, v_prev, inertial],
            os1: [cand, grad, last_grad, last_update],
            os2: [direction, face_grads, hinge_grads, stats],
            os3: [pins, capsules, 0, 0],
            oh,
            p0: [params.dt, params.gravity, mu, bulk_slope.0 as f32],
            p1: [
                bulk_slope.1 as f32,
                params.contact_radius,
                params.contact_stiffness,
                ClothParams::max_log_scale(),
            ],
            p2: [
                params.classic_step,
                weights.map_or(1e-5, |w| w.layer_norm_eps),
                params.gravity * params.dt * params.dt,
                0.0,
            ],
            air: [[0.0; 4]; 3],
        };
        let device = &gpu.device;
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let init = |label: &str, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let uniform = init(
            "se_cloth.params",
            bytemuck::bytes_of(&raw),
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let ro_buf = init("se_cloth.read_only", bytemuck::cast_slice(&iu), storage);
        let state = init(
            "se_cloth.state",
            bytemuck::cast_slice(&st),
            storage | wgpu::BufferUsages::COPY_SRC,
        );
        let hid = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_cloth.hidden"),
            size: (hid_len * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let dummy;
        let out = match render_vertices {
            Some(b) => b,
            None => {
                dummy = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("se_cloth.no_output"),
                    size: u64::from(m.max(1)) * 32,
                    usage: wgpu::BufferUsages::STORAGE,
                    mapped_at_creation: false,
                });
                &dummy
            }
        };

        let storage_entry = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout0 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_cloth.layout0"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                storage_entry(1, true),
                storage_entry(2, false),
                storage_entry(3, false),
            ],
        });
        let layout1 = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_cloth.layout1"),
            entries: &[storage_entry(0, false)],
        });
        let bind = |layout, buffers: &[&wgpu::Buffer]| {
            let entries: Vec<wgpu::BindGroupEntry> = buffers
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: b.as_entire_binding(),
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_cloth.group"),
                layout,
                entries: &entries,
            })
        };
        let group0 = bind(&layout0, &[&uniform, &ro_buf, &state, &hid]);
        let group1 = bind(&layout1, &[out]);
        let source = format!("{}\n{SHADER}", weight_constants());
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_cloth.shader"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_cloth.pipeline_layout"),
            bind_group_layouts: &[Some(&layout0), Some(&layout1)],
            immediate_size: 0,
        });
        let pipeline = |entry: &str| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        let pipelines = Pipelines {
            predict: pipeline("predict"),
            elastic: pipeline("elastic"),
            gather: pipeline("gather"),
            grad_stats: pipeline("grad_stats"),
            encode: pipeline("encode"),
            block: pipeline("block"),
            pool: pipeline("pool"),
            apply: pipeline("apply"),
            finish: pipeline("finish"),
            write_vertices: pipeline("write_vertices"),
        };
        Ok(Self {
            params,
            raw,
            vertex_count: n,
            face_count: f,
            hinge_count: h,
            render_count: m,
            pin_count,
            nedo,
            uniform,
            state,
            pipelines,
            group0,
            group1,
        })
    }

    /// `true` si l'optimiseur appris NeDO est utilisé (sinon solveur classique).
    #[must_use]
    pub fn uses_nedo(&self) -> bool {
        self.nedo
    }

    /// Paramètres en cours.
    #[must_use]
    pub fn params(&self) -> &ClothParams {
        &self.params
    }

    /// Change le nombre d'itérations par sous-pas (seul paramètre modifiable à chaud ; les
    /// autres demandent de recréer la simulation).
    pub fn set_iterations(&mut self, iterations: u32) {
        self.params.iterations = iterations.max(1);
    }

    /// Air qui souffle pendant les pas suivants ; `None` : tissu dans le vide (phase 32).
    pub fn set_air(&mut self, air: Option<ClothAir>) {
        self.raw.air = air.map_or([[0.0; 4]; 3], |a| a.uniforms());
    }

    /// Place le tissu (téléportation : vitesses remises à zéro), ex. à l'apparition.
    pub fn set_positions(&self, gpu: &GpuContext, x: &[Vec3]) {
        let n = self.vertex_count as usize;
        let data: Vec<[f32; 4]> = x.iter().take(n).map(|p| [p.x, p.y, p.z, 0.0]).collect();
        let zeros = vec![[0.0f32; 4]; data.len()];
        let at = |slot: u32| u64::from(slot) * 16;
        gpu.queue.write_buffer(
            &self.state,
            at(self.raw.os0[0]),
            bytemuck::cast_slice(&data),
        );
        gpu.queue.write_buffer(
            &self.state,
            at(self.raw.os0[1]),
            bytemuck::cast_slice(&zeros),
        );
        gpu.queue.write_buffer(
            &self.state,
            at(self.raw.os0[2]),
            bytemuck::cast_slice(&zeros),
        );
    }

    /// Avance de `substeps` sous-pas de `params.dt`. `pins` : cible de chaque sommet épinglé
    /// (ordre croissant des indices) ; `capsules` : corps (16 au plus, les suivantes sont
    /// ignorées). Écrit ensuite le maillage de rendu, s'il y en a un.
    pub fn step(&self, gpu: &GpuContext, substeps: u32, pins: &[Vec3], capsules: &[Capsule]) {
        let mut raw = self.raw;
        let caps = capsules.len().min(MAX_CAPSULES);
        raw.n[3] = caps as u32;
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&raw));
        let at = |slot: u32| u64::from(slot) * 16;
        if self.pin_count > 0 {
            let data: Vec<[f32; 4]> = (0..self.pin_count as usize)
                .map(|k| {
                    let p = pins.get(k).copied().unwrap_or(Vec3::ZERO);
                    [p.x, p.y, p.z, 0.0]
                })
                .collect();
            gpu.queue
                .write_buffer(&self.state, at(raw.os3[0]), bytemuck::cast_slice(&data));
        }
        if caps > 0 {
            let data: Vec<[f32; 4]> = capsules[..caps]
                .iter()
                .flat_map(|c| [[c.a.x, c.a.y, c.a.z, c.radius], [c.b.x, c.b.y, c.b.z, 0.0]])
                .collect();
            gpu.queue
                .write_buffer(&self.state, at(raw.os3[1]), bytemuck::cast_slice(&data));
        }
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_cloth.step"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_cloth.pass"),
                timestamp_writes: None,
            });
            pass.set_bind_group(0, &self.group0, &[]);
            pass.set_bind_group(1, &self.group1, &[]);
            let n = self.vertex_count;
            let elastic = self.face_count.max(self.hinge_count);
            let per_vertex = (n.min(MAX_GROUPS), n.div_ceil(MAX_GROUPS).max(1));
            let p = &self.pipelines;
            for _ in 0..substeps {
                pass.set_pipeline(&p.predict);
                pass.dispatch_workgroups(groups_1d(n, 64), 1, 1);
                for _ in 0..self.params.iterations {
                    pass.set_pipeline(&p.elastic);
                    pass.dispatch_workgroups(groups_1d(elastic, 64), 1, 1);
                    pass.set_pipeline(&p.gather);
                    pass.dispatch_workgroups(groups_1d(n, 64), 1, 1);
                    if self.nedo {
                        pass.set_pipeline(&p.grad_stats);
                        pass.dispatch_workgroups(1, 1, 1);
                        pass.set_pipeline(&p.encode);
                        pass.dispatch_workgroups(per_vertex.0, per_vertex.1, 1);
                        pass.set_pipeline(&p.block);
                        pass.dispatch_workgroups(per_vertex.0, per_vertex.1, 1);
                        pass.set_pipeline(&p.pool);
                        pass.dispatch_workgroups(1, 1, 1);
                        pass.set_pipeline(&p.apply);
                        pass.dispatch_workgroups(groups_1d(n, 64), 1, 1);
                    }
                }
                pass.set_pipeline(&p.finish);
                pass.dispatch_workgroups(groups_1d(n, 64), 1, 1);
            }
            pass.set_pipeline(&p.write_vertices);
            pass.dispatch_workgroups(groups_1d(self.render_count, 64), 1, 1);
        }
        gpu.queue.submit([encoder.finish()]);
    }

    /// Relit les positions des sommets simulés (tests, débogage ; bloquant).
    ///
    /// # Errors
    /// [`ClothError::Gpu`] si la lecture échoue.
    pub fn positions(&self, gpu: &GpuContext) -> Result<Vec<Vec3>, ClothError> {
        let size = u64::from(self.vertex_count) * 16;
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_cloth.readback"),
            size: size.max(16),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_cloth.readback"),
            });
        encoder.copy_buffer_to_buffer(
            &self.state,
            u64::from(self.raw.os0[0]) * 16,
            &staging,
            0,
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        let (sender, receiver) = std::sync::mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |r| {
            let _ = sender.send(r);
        });
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| ClothError::Gpu(e.to_string()))?;
        receiver
            .recv()
            .map_err(|e| ClothError::Gpu(e.to_string()))?
            .map_err(|e| ClothError::Gpu(e.to_string()))?;
        let mapped = staging
            .get_mapped_range(..)
            .map_err(|e| ClothError::Gpu(e.to_string()))?;
        let data: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
        Ok(data.iter().map(|p| Vec3::new(p[0], p[1], p[2])).collect())
    }
}

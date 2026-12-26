//! Calcul sur la carte graphique, en WGSL : Vulkan, DirectX 12 et Metal, sans CUDA.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use wgpu::util::DeviceExt;

use super::{Act, Compute, Heads};
use crate::PhotoError;

const SHADER: &str = include_str!("gpu.wgsl");
const OPS: [&str; 13] = [
    "linear",
    "layer_norm",
    "attention",
    "act",
    "geglu",
    "add",
    "mask",
    "affine",
    "transpose_",
    "rows",
    "conv",
    "conv_big",
    "resize",
];
/// Nombres qu'un groupe garde pour lui : lignes d'attention et pixels vus.
const SCORES: usize = 3584;
/// Plus grand tampon demandé par nos réseaux (octets).
const NEEDED: u64 = 128 << 20;

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable, Default)]
struct Params {
    a: [u32; 4],
    b: [u32; 4],
    f: [f32; 4],
}

/// Tableau rangé dans la mémoire de la carte graphique.
#[derive(Debug, Clone)]
pub struct Slab {
    shape: Vec<usize>,
    buffer: Arc<wgpu::Buffer>,
}

impl Slab {
    fn len(&self) -> usize {
        self.shape.iter().product()
    }

    fn rows(&self) -> (usize, usize) {
        let c = self.shape.last().copied().unwrap_or(1).max(1);
        (self.len() / c, c)
    }

    fn image(&self) -> [usize; 3] {
        match *self.shape.as_slice() {
            [c, h, w] => [c, h, w],
            _ => [self.shape[0], 1, self.len() / self.shape[0].max(1)],
        }
    }
}

/// Carte graphique prête à faire tourner les réseaux.
pub struct Gpu {
    name: String,
    device: wgpu::Device,
    queue: wgpu::Queue,
    layout: wgpu::BindGroupLayout,
    pipelines: BTreeMap<&'static str, wgpu::ComputePipeline>,
    empty: wgpu::Buffer,
    fault: Arc<Mutex<Option<String>>>,
}

impl std::fmt::Debug for Gpu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gpu").field("name", &self.name).finish()
    }
}

fn gpu_error(e: impl std::fmt::Display) -> PhotoError {
    PhotoError::Gpu(e.to_string())
}

impl Gpu {
    /// Ouvre la carte la plus puissante. Une carte logicielle est refusée : le processeur est
    /// alors plus rapide avec [`super::Cpu`].
    ///
    /// # Errors
    /// [`PhotoError::Gpu`] si aucune carte ne convient.
    pub fn open() -> Result<Self, PhotoError> {
        Self::with(false)
    }

    /// Comme [`Self::open`], en acceptant une carte logicielle (essais sans carte graphique).
    ///
    /// # Errors
    /// [`PhotoError::Gpu`] si aucune carte ne convient.
    pub fn open_any() -> Result<Self, PhotoError> {
        Self::with(true)
    }

    fn with(software: bool) -> Result<Self, PhotoError> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        // Comme le rendu : sous Windows, ouvrir OpenGL charge un pilote qui peut planter.
        desc.backends = wgpu::Backends::VULKAN | wgpu::Backends::DX12 | wgpu::Backends::METAL;
        let instance = wgpu::Instance::new(desc.with_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            apply_limit_buckets: false,
        }))
        .map_err(gpu_error)?;
        let info = adapter.get_info();
        if info.device_type == wgpu::DeviceType::Cpu && !software {
            return Err(PhotoError::Gpu(format!(
                "« {} » est une carte logicielle, plus lente que le processeur",
                info.name
            )));
        }
        let can = adapter.limits();
        let largest = can
            .max_buffer_size
            .min(u64::from(can.max_storage_buffer_binding_size));
        if largest < NEEDED || can.max_compute_workgroup_storage_size < 4 * SCORES as u32 + 512 {
            return Err(PhotoError::Gpu(format!(
                "« {} » n'accepte pas de tampon de {} Mo",
                info.name,
                NEEDED >> 20
            )));
        }
        let limits = wgpu::Limits {
            max_buffer_size: can.max_buffer_size,
            max_storage_buffer_binding_size: can.max_storage_buffer_binding_size,
            ..wgpu::Limits::default()
        };
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("se_photo"),
            required_limits: limits,
            ..Default::default()
        }))
        .map_err(gpu_error)?;
        let fault: Arc<Mutex<Option<String>>> = Arc::default();
        let note = |fault: &Arc<Mutex<Option<String>>>, message: String| {
            fault
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get_or_insert(message);
        };
        let seen = Arc::clone(&fault);
        device.on_uncaptured_error(Arc::new(move |e| note(&seen, e.to_string())));
        let seen = Arc::clone(&fault);
        device.set_device_lost_callback(move |reason, message| {
            if reason != wgpu::DeviceLostReason::Destroyed {
                note(&seen, format!("carte perdue : {message}"));
            }
        });
        let source = SHADER.replace("SCORES", &format!("{SCORES}u"));
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_photo"),
            source: wgpu::ShaderSource::Wgsl(Cow::Owned(source)),
        });
        let entry = |binding: u32| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: match binding {
                    0 => wgpu::BufferBindingType::Uniform,
                    6 => wgpu::BufferBindingType::Storage { read_only: false },
                    _ => wgpu::BufferBindingType::Storage { read_only: true },
                },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_photo"),
            entries: &std::array::from_fn::<_, 7, _>(|i| entry(i as u32)),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_photo"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipelines = OPS
            .into_iter()
            .map(|op| {
                let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(op),
                    layout: Some(&pipeline_layout),
                    module: &module,
                    entry_point: Some(op),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        zero_initialize_workgroup_memory: false,
                        ..Default::default()
                    },
                    cache: None,
                });
                (op, pipeline)
            })
            .collect();
        let empty = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("vide"),
            size: 16,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let gpu = Self {
            name: info.name,
            device,
            queue,
            layout,
            pipelines,
            empty,
            fault,
        };
        gpu.check()?;
        Ok(gpu)
    }

    /// Nom de la carte.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    fn slab(&self, shape: &[usize]) -> Slab {
        let n = shape.iter().product::<usize>().max(4);
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("tableau"),
            size: (n as u64 * 4).next_multiple_of(16),
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_SRC
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Slab {
            shape: shape.to_vec(),
            buffer: Arc::new(buffer),
        }
    }

    fn run(
        &self,
        op: &str,
        params: Params,
        inputs: [Option<&Slab>; 4],
        index: Option<&[u32]>,
        shape: &[usize],
        groups: [usize; 3],
    ) -> Slab {
        let out = self.slab(shape);
        let Some(pipeline) = self.pipelines.get(op) else {
            return out;
        };
        let uniform = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("réglages"),
                contents: bytemuck::bytes_of(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let index = index.map(|i| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("choix"),
                    contents: bytemuck::cast_slice(i),
                    usage: wgpu::BufferUsages::STORAGE,
                })
        });
        let mut entries = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        }];
        for (i, slab) in inputs.iter().enumerate() {
            entries.push(wgpu::BindGroupEntry {
                binding: i as u32 + 1,
                resource: slab
                    .map_or(&self.empty, |s| s.buffer.as_ref())
                    .as_entire_binding(),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: 5,
            resource: index.as_ref().unwrap_or(&self.empty).as_entire_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 6,
            resource: out.buffer.as_entire_binding(),
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(op),
            layout: &self.layout,
            entries: &entries,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(groups[0] as u32, groups[1] as u32, groups[2] as u32);
        }
        self.queue.submit([encoder.finish()]);
        out
    }

    /// Opération point par point sur `n` sorties.
    fn each(
        &self,
        op: &str,
        mut params: Params,
        inputs: [Option<&Slab>; 4],
        index: Option<&[u32]>,
        shape: &[usize],
    ) -> Slab {
        // 65 535 groupes par rangée au plus (limite de wgpu, voir `flat_id`).
        let n: usize = shape.iter().product();
        params.a[0] = n as u32;
        const ROW: usize = 65_535;
        let groups = n.div_ceil(64);
        let wide = if groups < ROW { groups } else { ROW };
        self.run(
            op,
            params,
            inputs,
            index,
            shape,
            [wide, groups.div_ceil(ROW), 1],
        )
    }
}

fn dims(v: [usize; 4]) -> [u32; 4] {
    v.map(|v| v as u32)
}

impl Compute for Gpu {
    type T = Slab;

    fn upload(&self, shape: &[usize], data: Vec<f32>) -> Result<Slab, PhotoError> {
        let slab = self.slab(shape);
        self.queue
            .write_buffer(&slab.buffer, 0, bytemuck::cast_slice(&data));
        Ok(slab)
    }

    fn download(&self, x: &Slab) -> Result<Vec<f32>, PhotoError> {
        let size = x.len() as u64 * 4;
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("retour"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(&x.buffer, 0, &staging, 0, size);
        self.queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            // Le lecteur peut être parti si la carte a été perdue.
            let _ = send.send(r);
        });
        self.check()?;
        receive.recv().map_err(gpu_error)?.map_err(gpu_error)?;
        let view = staging.slice(..).get_mapped_range().map_err(gpu_error)?;
        Ok(bytemuck::cast_slice(&view).to_vec())
    }

    fn shape<'a>(&self, x: &'a Slab) -> &'a [usize] {
        &x.shape
    }

    fn reshape(&self, x: Slab, shape: &[usize]) -> Slab {
        debug_assert_eq!(shape.iter().product::<usize>(), x.len());
        Slab {
            shape: shape.to_vec(),
            buffer: x.buffer,
        }
    }

    fn linear(&self, x: &Slab, w: &Slab, b: Option<&Slab>) -> Slab {
        let (n, c) = x.rows();
        let o = w.shape[0];
        debug_assert_eq!(c % 4, 0);
        let params = Params {
            a: dims([n, c, o, usize::from(b.is_some())]),
            ..Default::default()
        };
        self.run(
            "linear",
            params,
            [Some(x), Some(w), b, None],
            None,
            &[n, o],
            [o.div_ceil(32), n.div_ceil(32), 1],
        )
    }

    fn layer_norm(&self, x: &Slab, scale: &Slab, bias: &Slab, eps: f32) -> Slab {
        let (n, c) = x.rows();
        let params = Params {
            a: dims([n, c, 0, 0]),
            f: [eps, 0.0, 0.0, 0.0],
            ..Default::default()
        };
        self.run(
            "layer_norm",
            params,
            [Some(x), Some(scale), Some(bias), None],
            None,
            &x.shape,
            [n.min(32_768), n.div_ceil(32_768), 1],
        )
    }

    fn attention(&self, q: &Slab, k: &Slab, v: &Slab, h: Heads<'_, Slab>) -> Slab {
        let (qn, c) = q.rows();
        let (kn, _) = k.rows();
        let (n, m) = (qn / h.batch, kn / h.batch);
        debug_assert!(m <= SCORES);
        let params = Params {
            a: dims([n, m, c, h.heads]),
            b: [u32::from(h.bias.is_some()), 0, 0, 0],
            f: [1.0 / ((c / h.heads) as f32).sqrt(), 0.0, 0.0, 0.0],
        };
        self.run(
            "attention",
            params,
            [Some(q), Some(k), Some(v), h.bias.map(|b| b.0)],
            h.bias.map(|b| b.1),
            &[qn, c],
            [n, h.heads, h.batch],
        )
    }

    fn act(&self, x: &Slab, act: Act) -> Slab {
        let kind = match act {
            Act::Relu => 0,
            Act::Gelu => 1,
            Act::GeluTanh => 2,
            Act::Silu => 3,
            Act::Sigmoid => 4,
        };
        let params = Params {
            a: [0, kind, 0, 0],
            ..Default::default()
        };
        self.each("act", params, [Some(x), None, None, None], None, &x.shape)
    }

    fn geglu(&self, x: &Slab) -> Slab {
        let (n, c) = x.rows();
        let params = Params {
            a: dims([0, c / 2, 0, 0]),
            ..Default::default()
        };
        self.each(
            "geglu",
            params,
            [Some(x), None, None, None],
            None,
            &[n, c / 2],
        )
    }

    fn add(&self, a: &Slab, b: &Slab) -> Slab {
        self.each(
            "add",
            Params::default(),
            [Some(a), Some(b), None, None],
            None,
            &a.shape,
        )
    }

    fn mask(&self, x: &Slab, m: &Slab) -> Slab {
        let params = Params {
            a: dims([0, m.len(), 0, 0]),
            ..Default::default()
        };
        self.each(
            "mask",
            params,
            [Some(x), Some(m), None, None],
            None,
            &x.shape,
        )
    }

    fn affine(&self, x: &Slab, scale: &Slab, bias: &Slab) -> Slab {
        let params = Params {
            a: dims([0, x.len() / x.shape[0], 0, 0]),
            ..Default::default()
        };
        self.each(
            "affine",
            params,
            [Some(x), Some(scale), Some(bias), None],
            None,
            &x.shape,
        )
    }

    fn transpose(&self, x: &Slab) -> Slab {
        let (n, c) = x.rows();
        let params = Params {
            a: dims([0, c, n, 0]),
            ..Default::default()
        };
        self.each(
            "transpose_",
            params,
            [Some(x), None, None, None],
            None,
            &[c, n],
        )
    }

    fn rows(&self, x: &Slab, index: &[u32]) -> Slab {
        let (_, c) = x.rows();
        let params = Params {
            a: dims([0, c, 0, 0]),
            ..Default::default()
        };
        self.each(
            "rows",
            params,
            [Some(x), None, None, None],
            Some(index),
            &[index.len(), c],
        )
    }

    fn concat(&self, parts: &[&Slab]) -> Slab {
        let mut shape = parts[0].shape.clone();
        shape[0] = parts.iter().map(|p| p.shape[0]).sum();
        let out = self.slab(&shape);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let mut at = 0;
        for p in parts {
            let size = p.len() as u64 * 4;
            encoder.copy_buffer_to_buffer(&p.buffer, 0, &out.buffer, at, size);
            at += size;
        }
        self.queue.submit([encoder.finish()]);
        out
    }

    fn conv(&self, x: &Slab, w: &Slab, b: Option<&Slab>, pad: usize) -> Slab {
        let [c, h, wide] = x.image();
        let (o, k) = (w.shape[0], w.shape[2]);
        let params = Params {
            a: dims([c, h, wide, o]),
            b: dims([k, pad, usize::from(b.is_some()), 0]),
            ..Default::default()
        };
        let op = if c * k * k <= SCORES {
            "conv"
        } else {
            "conv_big"
        };
        self.run(
            op,
            params,
            [Some(x), Some(w), b, None],
            None,
            &[o, h, wide],
            [wide, h, 1],
        )
    }

    fn deform_conv(&self, x: &Slab, offsets: &Slab, weights: &Slab, w: &Slab, pad: usize) -> Slab {
        let [c, h, wide] = x.image();
        let (o, k) = (w.shape[0], w.shape[2]);
        debug_assert!(c * k * k <= SCORES);
        let params = Params {
            a: dims([c, h, wide, o]),
            b: dims([k, pad, 0, 1]),
            ..Default::default()
        };
        self.run(
            "conv",
            params,
            [Some(x), Some(w), Some(offsets), Some(weights)],
            None,
            &[o, h, wide],
            [wide, h, 1],
        )
    }

    fn resize(&self, x: &Slab, h: usize, w: usize) -> Slab {
        let [c, sh, sw] = x.image();
        if (sh, sw) == (h, w) {
            return x.clone();
        }
        let step = |from: usize, to: usize| {
            if to > 1 {
                (from - 1) as f32 / (to - 1) as f32
            } else {
                0.0
            }
        };
        let params = Params {
            a: dims([0, h, w, 0]),
            b: dims([sh, sw, 0, 0]),
            f: [step(sh, h), step(sw, w), 0.0, 0.0],
        };
        self.each(
            "resize",
            params,
            [Some(x), None, None, None],
            None,
            &[c, h, w],
        )
    }

    fn check(&self) -> Result<(), PhotoError> {
        let done = self.device.poll(wgpu::PollType::wait_indefinitely());
        if let Some(message) = self
            .fault
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        {
            return Err(PhotoError::Gpu(message));
        }
        done.map(|_| ()).map_err(gpu_error)
    }
}

//! Apprentissage sur la carte graphique : les mêmes pas que [`crate::fit`], en parallèle.

use std::f32::consts::PI;

use super::{Gpu, buffer, read};
use crate::error::NeuralError;
use crate::examples::Examples;
use crate::math::BrainRng;
use crate::mlp::Mlp;
use crate::train::{Epoch, Recipe, check, rms};

const WIDE: usize = 64;
/// Pas envoyés d'un coup à la carte.
const TOGETHER: usize = 32;
/// Exemples sur lesquels l'erreur de chaque passage est mesurée.
const CHECKED: usize = 4096;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Step {
    batch: u32,
    first: u32,
    inputs: u32,
    outputs: u32,
    rate: f32,
    decay: f32,
    lift: f32,
    spread: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Layer {
    cols: u32,
    rows: u32,
    weights: u32,
    before: u32,
    after: u32,
    last: u32,
    params: u32,
    pad: u32,
}

/// Place de chaque couche dans les tampons.
fn layers(sizes: &[usize], batch: usize) -> Vec<Layer> {
    let (mut weights, mut before) = (0, 0);
    (0..sizes.len() - 1)
        .map(|k| {
            let (cols, rows) = (sizes[k], sizes[k + 1]);
            let layer = Layer {
                cols: cols as u32,
                rows: rows as u32,
                weights: weights as u32,
                before: before as u32,
                after: (before + cols * batch) as u32,
                last: u32::from(k + 2 == sizes.len()),
                params: (rows * (cols + 1)) as u32,
                pad: 0,
            };
            weights += rows * (cols + 1);
            before += cols * batch;
            layer
        })
        .collect()
}

fn groups(tasks: usize) -> [u32; 2] {
    let all = tasks.div_ceil(WIDE).max(1);
    let wide = all.min(65535);
    [wide as u32, all.div_ceil(wide) as u32]
}

/// Apprend `examples` (entrées déjà à l'échelle) à `net` sur la carte `gpu`. Même graine, même
/// carte et même pilote : mêmes poids au bit près. `each` est appelé après chaque passage et peut
/// tout arrêter en renvoyant `false`.
///
/// # Errors
/// Aucun exemple, tailles différentes de celles du réseau, exemples plus gros que ce que la carte
/// sait lier, valeurs démesurées, carte perdue.
pub fn fit(
    gpu: &Gpu,
    net: &mut Mlp,
    examples: &Examples,
    recipe: &Recipe,
    mut each: impl FnMut(Epoch, &Mlp) -> bool,
) -> Result<(), NeuralError> {
    use wgpu::BufferUsages as U;
    let sizes = check(net, examples)?;
    let Gpu { device, queue, .. } = gpu;
    let most = device.limits().max_storage_buffer_binding_size as usize;
    if examples.x.len().max(examples.y.len()) * 4 > most {
        return Err(NeuralError::Training(format!(
            "{} exemples de {} valeurs : la carte graphique ne sait en lier que {}",
            examples.len(),
            examples.inputs,
            most / 4 / examples.inputs.max(examples.outputs)
        )));
    }
    let count = examples.len();
    let batch = recipe.batch.clamp(1, count);
    let placed = layers(&sizes, batch);
    let params = net.params();
    let store = |data: &[u8], usage| {
        let made = buffer(device, data.len(), U::STORAGE | U::COPY_DST | usage);
        // Par morceaux : un envoi de plusieurs Go d'un coup dépasse la mémoire de passage.
        for (k, part) in data.chunks(64 << 20).enumerate() {
            queue.write_buffer(&made, (k as u64) << 26, part);
            queue.submit([]);
        }
        made
    };
    let empty = |numbers: usize| buffer(device, numbers * 4, U::STORAGE);
    let weights = store(bytemuck::cast_slice(&params), U::COPY_SRC);
    let order_buffer = buffer(device, count * 4, U::STORAGE | U::COPY_DST);
    let held = sizes.iter().sum::<usize>() * batch;
    let bound = [
        store(bytemuck::cast_slice(&examples.x), U::empty()),
        store(bytemuck::cast_slice(&examples.y), U::empty()),
        order_buffer.clone(),
        weights.clone(),
        empty(params.len() * 2),
        empty(held),
        empty(held),
        empty(params.len()),
    ];

    let module = device.create_shader_module(wgpu::include_wgsl!("train.wgsl"));
    let entry = |binding, ty, dynamic, size| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: dynamic,
            min_binding_size: size,
        },
        count: None,
    };
    let size = wgpu::BufferSize::new(32);
    let pace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_neural.pas"),
        entries: &[0, 1].map(|k| entry(k, wgpu::BufferBindingType::Uniform, true, size)),
    });
    let data_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_neural.nombres"),
        entries: &std::array::from_fn::<_, 8, _>(|k| {
            let read_only = k < 3;
            entry(
                k as u32,
                wgpu::BufferBindingType::Storage { read_only },
                false,
                None,
            )
        }),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("se_neural"),
        bind_group_layouts: &[Some(&pace_layout), Some(&data_layout)],
        immediate_size: 0,
    });
    let pipeline = |name: &str| {
        device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(name),
            layout: Some(&layout),
            module: &module,
            entry_point: Some(name),
            compilation_options: Default::default(),
            cache: None,
        })
    };
    let [gather, forward, error, backward, slope, learn] =
        ["gather", "forward", "error", "backward", "slope", "learn"].map(pipeline);
    let stride = device.limits().min_uniform_buffer_offset_alignment.max(32) as usize;
    let mut table = vec![0u8; stride * placed.len()];
    for (k, layer) in placed.iter().enumerate() {
        table[k * stride..][..32].copy_from_slice(bytemuck::bytes_of(layer));
    }
    let table_buffer = buffer(device, table.len(), U::UNIFORM | U::COPY_DST);
    queue.write_buffer(&table_buffer, 0, &table);
    let step_buffer = buffer(device, stride * TOGETHER, U::UNIFORM | U::COPY_DST);
    let part = |buffer| {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer,
            offset: 0,
            size,
        })
    };
    let pace = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_neural.pas"),
        layout: &pace_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: part(&step_buffer),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: part(&table_buffer),
            },
        ],
    });
    let entries: Vec<_> = bound
        .iter()
        .enumerate()
        .map(|(k, b)| wgpu::BindGroupEntry {
            binding: k as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    let data = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_neural.nombres"),
        layout: &data_layout,
        entries: &entries,
    });

    let checked = examples.some(CHECKED);
    let mut order: Vec<u32> = (0..count as u32).collect();
    let mut rng = BrainRng::new(recipe.seed);
    // Un reste de paquet attend le passage suivant, sous un autre tirage.
    let turns = count / batch;
    let steps = (turns * recipe.epochs as usize).max(1);
    let mut done = 0usize;
    let last = placed.len() - 1;
    for number in 1..=recipe.epochs {
        for i in (1..order.len()).rev() {
            order.swap(i, (rng.next_u64() % (i as u64 + 1)) as usize);
        }
        queue.write_buffer(&order_buffer, 0, bytemuck::cast_slice(&order));
        for first in (0..turns).step_by(TOGETHER) {
            let together = TOGETHER.min(turns - first);
            let mut paces = vec![0u8; stride * together];
            for k in 0..together {
                done += 1;
                let turn = done as i32;
                let along = 0.5 * (1.0 + (PI * done as f32 / steps as f32).cos());
                let step = Step {
                    batch: batch as u32,
                    first: ((first + k) * batch) as u32,
                    inputs: examples.inputs as u32,
                    outputs: examples.outputs as u32,
                    rate: recipe.rate * (0.01 + 0.99 * along),
                    decay: recipe.decay,
                    lift: 1.0 / (1.0 - 0.9f32.powi(turn)),
                    spread: 1.0 / (1.0 - 0.999f32.powi(turn)),
                };
                paces[k * stride..][..32].copy_from_slice(bytemuck::bytes_of(&step));
            }
            queue.write_buffer(&step_buffer, 0, &paces);
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_bind_group(1, &data, &[]);
                for k in 0..together {
                    let mut go = |pipeline: &wgpu::ComputePipeline, layer: usize, tasks: usize| {
                        pass.set_pipeline(pipeline);
                        let at = [(k * stride) as u32, (layer * stride) as u32];
                        pass.set_bind_group(0, &pace, &at);
                        let [x, y] = groups(tasks);
                        pass.dispatch_workgroups(x, y, 1);
                    };
                    go(&gather, 0, batch * examples.inputs);
                    for (k, layer) in placed.iter().enumerate() {
                        go(&forward, k, batch * layer.rows as usize);
                    }
                    go(&error, last, batch * examples.outputs);
                    for (k, layer) in placed.iter().enumerate().skip(1).rev() {
                        go(&backward, k, batch * layer.cols as usize);
                    }
                    for pipeline in [&slope, &learn] {
                        for (k, layer) in placed.iter().enumerate() {
                            go(pipeline, k, layer.params as usize);
                        }
                    }
                }
            }
            queue.submit([encoder.finish()]);
            // La file ne s'allonge pas : la carte reste disponible pour l'écran.
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|e| NeuralError::Gpu(format!("la carte ne répond plus ({e})")))?;
        }
        let found = read(device, queue, &weights, params.len())?;
        if !found.iter().all(|p| p.is_finite()) {
            return Err(NeuralError::Training(
                "les poids s'envolent : valeurs démesurées dans les exemples, ou pas trop grand"
                    .into(),
            ));
        }
        if let Some(next) = Mlp::from_params(&sizes, &found) {
            *net = next;
        }
        let learned = rms(net, &checked);
        if !each(Epoch { number, learned }, net) {
            break;
        }
    }
    Ok(())
}

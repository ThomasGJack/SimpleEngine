//! Code WGSL d'un calcul appris.

use std::fmt::Write;

use super::{Gpu, buffer, read};
use crate::error::NeuralError;
use crate::learned::Learned;

/// Nombres du réseau, dans l'ordre où [`kernel`] les lit : échelle, bornes connues, puis les
/// poids par blocs de quatre lignes sur quatre colonnes.
#[must_use]
pub fn numbers(learned: &Learned) -> Vec<[f32; 4]> {
    let mut out = Vec::new();
    let sizes = learned.net.sizes();
    let wide = sizes.first().copied().unwrap_or(0).div_ceil(4);
    let at = |v: &[f32], i: usize| v.get(i).copied().unwrap_or(0.0);
    let columns = [
        &learned.scaling.mean,
        &learned.scaling.scale,
        &learned.domain.low,
        &learned.domain.high,
    ];
    for k in 0..wide {
        for column in columns {
            out.push(std::array::from_fn(|c| at(column, k * 4 + c)));
        }
    }
    let params = learned.net.params();
    let mut start = 0;
    for w in sizes.windows(2) {
        let (cols, rows) = (w[0], w[1]);
        let of = |r: usize, c: usize| {
            if r < rows && c < cols {
                params[start + r * cols + c]
            } else {
                0.0
            }
        };
        for r in (0..rows).step_by(4) {
            out.push(std::array::from_fn(|k| {
                at(
                    &params[start + rows * cols..start + rows * (cols + 1)],
                    r + k,
                )
            }));
            // Une colonne du bloc à la fois, comme les range `mat4x4`.
            for c in (0..cols).step_by(4) {
                for k in 0..4 {
                    out.push(std::array::from_fn(|q| of(r + q, c + k)));
                }
            }
        }
        start += rows * (cols + 1);
    }
    out
}

/// Fonction WGSL `name(x: ptr<function, array<vec4<f32>, N>>) -> name_out` : `known` est faux si
/// la situation est étrangère, `trust` passe alors peu à peu de 1 à 0, `y` donne les sorties. `x` (entrées brutes) est mis à l'échelle sur
/// place. Les nombres ([`numbers`]) sont lus dans `source`, un tampon `array<vec4<f32>>`.
#[must_use]
pub fn kernel(learned: &Learned, name: &str, source: &str) -> String {
    let sizes = learned.net.sizes();
    let quads: Vec<usize> = sizes.iter().map(|s| s.div_ceil(4)).collect();
    let (first, last) = (quads[0], quads[quads.len() - 1]);
    let mut out = String::new();
    // Écrire dans une chaîne ne peut pas échouer.
    let _ = write!(
        out,
        "struct {name}_out {{
    known: bool,
    // 1 en terrain connu, 0 en terrain étranger, sans marche entre les deux.
    trust: f32,
    y: array<vec4<f32>, {last}>,
}};

fn {name}(x: ptr<function, array<vec4<f32>, {first}>>) -> {name}_out {{
    var out: {name}_out;
    var strange = 0.0;
    var a0: array<vec4<f32>, {first}>;
    for (var i = 0u; i < {first}u; i++) {{
        let v = ((*x)[i] - {source}[i * 4u]) * {source}[i * 4u + 1u];
        let over = max(max({source}[i * 4u + 2u] - v, v - {source}[i * 4u + 3u]), vec4<f32>(0.0));
        strange += dot(over, over);
        a0[i] = v;
    }}
    out.known = strange <= {limit:?};
    out.trust = clamp(2.0 - strange / {limit:?}, 0.0, 1.0);
",
        limit = learned.domain.limit
    );
    let mut start = first * 4;
    for (k, w) in quads.windows(2).enumerate() {
        let (cols, rows) = (w[0], w[1]);
        let row = cols * 4 + 1;
        let value = if k + 2 == quads.len() {
            "sum"
        } else {
            "tanh(clamp(sum, vec4<f32>(-20.0), vec4<f32>(20.0)))"
        };
        let next = k + 1;
        let _ = write!(
            out,
            "    var a{next}: array<vec4<f32>, {rows}>;
    for (var r = 0u; r < {rows}u; r++) {{
        let w = {start}u + r * {row}u;
        var sum = {source}[w];
        for (var c = 0u; c < {cols}u; c++) {{
            let v = a{k}[c];
            let q = w + 1u + c * 4u;
            sum += {source}[q] * v.x + {source}[q + 1u] * v.y + {source}[q + 2u] * v.z + {source}[q + 3u] * v.w;
        }}
        a{next}[r] = {value};
    }}
"
        );
        start += rows * row;
    }
    let _ = write!(
        out,
        "    out.y = a{};\n    return out;\n}}\n",
        quads.len() - 1
    );
    out
}

/// Calcul prêt à lancer.
struct Job {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    told: wgpu::Buffer,
    count: usize,
}

impl Job {
    fn new(gpu: &Gpu, learned: &Learned, x: &[f32]) -> Self {
        use wgpu::BufferUsages as U;
        let sizes = learned.net.sizes();
        let (inputs, outputs) = (sizes[0], sizes[sizes.len() - 1]);
        let first = inputs.div_ceil(4);
        let count = x.len() / inputs;
        let source = format!(
            "@group(0) @binding(0) var<storage, read> weights: array<vec4<f32>>;
@group(0) @binding(1) var<storage, read> asked: array<f32>;
@group(0) @binding(2) var<storage, read_write> told: array<f32>;
{}
@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {{
    let i = id.x + id.y * groups.x * 64u;
    if i >= {count}u {{
        return;
    }}
    var x: array<vec4<f32>, {first}>;
    for (var k = 0u; k < {inputs}u; k++) {{
        x[k / 4u][k % 4u] = asked[i * {inputs}u + k];
    }}
    let found = learned(&x);
    let at = i * {width}u;
    told[at] = select(0.0, 1.0, found.known);
    var y = found.y;
    for (var k = 0u; k < {outputs}u; k++) {{
        told[at + 1u + k] = y[k / 4u][k % 4u];
    }}
}}
",
            kernel(learned, "learned", "weights"),
            width = outputs + 1,
        );
        let Gpu { device, queue, .. } = gpu;
        let store = |data: &[u8]| {
            let made = buffer(device, data.len(), U::STORAGE | U::COPY_DST);
            queue.write_buffer(&made, 0, data);
            made
        };
        let size = count * (outputs + 1) * 4;
        let told = buffer(device, size, U::STORAGE | U::COPY_SRC);
        let bound = [
            store(bytemuck::cast_slice(&numbers(learned))),
            store(bytemuck::cast_slice(x)),
            told.clone(),
        ];
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_neural.calcul"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("se_neural.calcul"),
            layout: None,
            module: &module,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let entries: Vec<_> = (bound.iter().enumerate())
            .map(|(k, b)| wgpu::BindGroupEntry {
                binding: k as u32,
                resource: b.as_entire_binding(),
            })
            .collect();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_neural.calcul"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Self {
            pipeline,
            group,
            told,
            count,
        }
    }

    fn record(&self, pass: &mut wgpu::ComputePass) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        let all = self.count.div_ceil(64).max(1) as u32;
        let wide = all.min(65535);
        pass.dispatch_workgroups(wide, all.div_ceil(wide), 1);
    }
}

/// Calcule sur la carte les exemples rangés dans `x` : pour chacun, « connu » puis les sorties.
///
/// # Errors
/// Carte perdue.
pub fn run(gpu: &Gpu, learned: &Learned, x: &[f32]) -> Result<Vec<(bool, Vec<f32>)>, NeuralError> {
    let job = Job::new(gpu, learned, x);
    let width = learned.net.sizes().last().copied().unwrap_or(0) + 1;
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    job.record(&mut encoder.begin_compute_pass(&Default::default()));
    gpu.queue.submit([encoder.finish()]);
    Ok(read(&gpu.device, &gpu.queue, &job.told, job.count * width)?
        .chunks_exact(width)
        .map(|row| (row[0] > 0.5, row[1..].to_vec()))
        .collect())
}

/// Temps médian (ms) que met la carte à calculer les exemples rangés dans `x`, sur `times`
/// lancements ; `None` si elle n'a pas de chronomètre.
///
/// # Errors
/// Carte perdue.
pub fn time(
    gpu: &Gpu,
    learned: &Learned,
    x: &[f32],
    times: usize,
) -> Result<Option<f32>, NeuralError> {
    use wgpu::BufferUsages as U;
    let Gpu { device, queue, .. } = gpu;
    if !device.features().contains(wgpu::Features::TIMESTAMP_QUERY) {
        return Ok(None);
    }
    let job = Job::new(gpu, learned, x);
    let set = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("se_neural.temps"),
        ty: wgpu::QueryType::Timestamp,
        count: 2,
    });
    let ticks = buffer(device, 16, U::QUERY_RESOLVE | U::COPY_SRC);
    let mut found = Vec::with_capacity(times);
    for _ in 0..times.max(1) {
        let mut encoder = device.create_command_encoder(&Default::default());
        job.record(
            &mut encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_neural.calcul"),
                timestamp_writes: Some(wgpu::ComputePassTimestampWrites {
                    query_set: &set,
                    beginning_of_pass_write_index: Some(0),
                    end_of_pass_write_index: Some(1),
                }),
            }),
        );
        encoder.resolve_query_set(&set, 0..2, &ticks, 0);
        queue.submit([encoder.finish()]);
        let words = read(device, queue, &ticks, 4)?;
        let tick =
            |k: usize| u64::from(words[k].to_bits()) | u64::from(words[k + 1].to_bits()) << 32;
        let span = tick(2).wrapping_sub(tick(0)) as f64;
        found.push((span * f64::from(queue.get_timestamp_period()) / 1e6) as f32);
    }
    found.sort_by(f32::total_cmp);
    Ok(Some(found[found.len() / 2]))
}

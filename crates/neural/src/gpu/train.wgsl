// Phase 213 — apprentissage d'un réseau dense sur la carte graphique.
//
// Un pas : `gather` range le paquet, `forward` calcule chaque couche, `error` compare aux exemples,
// `backward` remonte les écarts, `slope` en tire la pente de chaque poids, `learn` les corrige
// (AdamW). Aucune addition ne dépend de l'ordre des tâches : même graine, mêmes poids sur la même
// carte.

struct Step {
    // Exemples du paquet, son début dans l'ordre tiré, entrées et sorties du réseau.
    batch: u32,
    first: u32,
    inputs: u32,
    outputs: u32,
    // Pas, oubli, corrections du départ de l'élan et de l'ampleur.
    rate: f32,
    decay: f32,
    lift: f32,
    spread: f32,
};

struct Layer {
    cols: u32,
    rows: u32,
    // Débuts des poids, des valeurs d'entrée et de sortie (pour un paquet plein).
    weights: u32,
    before: u32,
    after: u32,
    last: u32,
    params: u32,
    pad: u32,
};

@group(0) @binding(0) var<uniform> step: Step;
@group(0) @binding(1) var<uniform> layer: Layer;
@group(1) @binding(0) var<storage, read> seen: array<f32>;
@group(1) @binding(1) var<storage, read> wanted: array<f32>;
@group(1) @binding(2) var<storage, read> order: array<u32>;
@group(1) @binding(3) var<storage, read_write> params: array<f32>;
// Élan puis ampleur de chaque poids.
@group(1) @binding(4) var<storage, read_write> moments: array<vec2<f32>>;
@group(1) @binding(5) var<storage, read_write> values: array<f32>;
@group(1) @binding(6) var<storage, read_write> gaps: array<f32>;
@group(1) @binding(7) var<storage, read_write> slopes: array<f32>;

const WIDE: u32 = 64u;

fn index(id: vec3<u32>, groups: vec3<u32>) -> u32 {
    return id.x + id.y * groups.x * WIDE;
}

@compute @workgroup_size(WIDE)
fn gather(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = index(id, groups);
    if i >= step.batch * step.inputs {
        return;
    }
    let from_row = order[step.first + i / step.inputs];
    values[i] = seen[from_row * step.inputs + i % step.inputs];
}

@compute @workgroup_size(WIDE)
fn forward(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = index(id, groups);
    if i >= step.batch * layer.rows {
        return;
    }
    let r = i % layer.rows;
    let x = layer.before + (i / layer.rows) * layer.cols;
    let w = layer.weights + r * layer.cols;
    var sum = params[layer.weights + layer.rows * layer.cols + r];
    for (var c = 0u; c < layer.cols; c++) {
        sum += params[w + c] * values[x + c];
    }
    if layer.last == 0u {
        sum = tanh(clamp(sum, -20.0, 20.0));
    }
    values[layer.after + i] = sum;
}

@compute @workgroup_size(WIDE)
fn error(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = index(id, groups);
    if i >= step.batch * step.outputs {
        return;
    }
    let from_row = order[step.first + i / step.outputs];
    gaps[layer.after + i] = values[layer.after + i] - wanted[from_row * step.outputs + i % step.outputs];
}

@compute @workgroup_size(WIDE)
fn backward(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = index(id, groups);
    if i >= step.batch * layer.cols {
        return;
    }
    let c = i % layer.cols;
    let d = layer.after + (i / layer.cols) * layer.rows;
    var sum = 0.0;
    for (var r = 0u; r < layer.rows; r++) {
        sum += gaps[d + r] * params[layer.weights + r * layer.cols + c];
    }
    let a = values[layer.before + i];
    gaps[layer.before + i] = sum * (1.0 - a * a);
}

@compute @workgroup_size(WIDE)
fn slope(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = index(id, groups);
    let weights = layer.rows * layer.cols;
    if i >= weights + layer.rows {
        return;
    }
    var sum = 0.0;
    if i < weights {
        let r = i / layer.cols;
        let c = i % layer.cols;
        for (var e = 0u; e < step.batch; e++) {
            sum += gaps[layer.after + e * layer.rows + r] * values[layer.before + e * layer.cols + c];
        }
    } else {
        for (var e = 0u; e < step.batch; e++) {
            sum += gaps[layer.after + e * layer.rows + i - weights];
        }
    }
    slopes[layer.weights + i] = sum / f32(step.batch);
}

@compute @workgroup_size(WIDE)
fn learn(@builtin(global_invocation_id) id: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = index(id, groups);
    let weights = layer.rows * layer.cols;
    if i >= weights + layer.rows {
        return;
    }
    let at = layer.weights + i;
    let g = slopes[at];
    let m = mix(vec2<f32>(g, g * g), moments[at], vec2<f32>(0.9, 0.999));
    moments[at] = m;
    // Les biais ne s'oublient pas.
    let fade = select(0.0, step.decay * params[at], i < weights);
    params[at] -= step.rate * (m.x * step.lift / (sqrt(m.y * step.spread) + 1e-8) + fade);
}

// Phase 123 — tri des particules du plus loin au plus près (tri bitonique sur le GPU, ordre
// toujours croissant : pas de sens à inverser). Précédé de particles_common.wgsl.

struct SortStep {
    // Taille du bloc en cours, 1 s'il faut comparer en miroir.
    block: u32,
    mirror: u32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(0) var<uniform> sort_step: SortStep;
@group(0) @binding(1) var<storage, read> sort_particles: array<Particle>;
@group(0) @binding(2) var<storage, read_write> order: array<vec2<u32>>;
@group(0) @binding(3) var<uniform> sort_camera: Camera;

const LOCAL: u32 = 512u;
var<workgroup> block_items: array<vec2<u32>, 512>;

// `a` se dessine-t-elle après `b` ? À égalité, l'indice tranche : ordre reproductible.
fn after(a: vec2<u32>, b: vec2<u32>) -> bool {
    return a.x < b.x || (a.x == b.x && a.y > b.y);
}

@compute @workgroup_size(64)
fn cs_keys(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= arrayLength(&order) {
        return;
    }
    var key = 0u;
    if i < arrayLength(&sort_particles) {
        let p = sort_particles[i];
        if p.vel_life.w > 0.0 {
            // Un flottant positif garde son ordre une fois lu comme un entier.
            key = bitcast<u32>(distance(p.pos_age.xyz, sort_camera.eye.xyz) + 1.0);
        }
    }
    // Emplacements au-delà de la capacité : morts, donc à la fin et jamais dessinés.
    order[i] = vec2<u32>(key, i);
}

fn local_swap(i: u32, j: u32) {
    let a = block_items[i];
    let b = block_items[j];
    if after(a, b) {
        block_items[i] = b;
        block_items[j] = a;
    }
}

fn pair(k: u32, half: u32) -> u32 {
    return (k / half) * half * 2u + k % half;
}

// Trie chaque paquet de 512.
@compute @workgroup_size(256)
fn cs_sort_local(@builtin(local_invocation_index) k: u32, @builtin(workgroup_id) group: vec3<u32>) {
    let base = group.x * LOCAL;
    block_items[2u * k] = order[base + 2u * k];
    block_items[2u * k + 1u] = order[base + 2u * k + 1u];
    for (var half = 1u; half < LOCAL; half *= 2u) {
        workgroupBarrier();
        let i = pair(k, half);
        local_swap(i, (i / (2u * half)) * 2u * half + 2u * half - 1u - k % half);
        for (var step = half / 2u; step > 0u; step /= 2u) {
            workgroupBarrier();
            let a = pair(k, step);
            local_swap(a, a + step);
        }
    }
    workgroupBarrier();
    order[base + 2u * k] = block_items[2u * k];
    order[base + 2u * k + 1u] = block_items[2u * k + 1u];
}

// Un pas entre paquets.
@compute @workgroup_size(256)
fn cs_sort_wide(@builtin(global_invocation_id) gid: vec3<u32>) {
    let half = sort_step.block / 2u;
    let i = pair(gid.x, half);
    var j = i + half;
    if sort_step.mirror == 1u {
        j = (i / sort_step.block) * sort_step.block + sort_step.block - 1u - gid.x % half;
    }
    if j >= arrayLength(&order) {
        return;
    }
    let a = order[i];
    let b = order[j];
    if after(a, b) {
        order[i] = b;
        order[j] = a;
    }
}

// Fin d'une fusion : tout tient dans un paquet.
@compute @workgroup_size(256)
fn cs_sort_merge(@builtin(local_invocation_index) k: u32, @builtin(workgroup_id) group: vec3<u32>) {
    let base = group.x * LOCAL;
    block_items[2u * k] = order[base + 2u * k];
    block_items[2u * k + 1u] = order[base + 2u * k + 1u];
    for (var step = LOCAL / 2u; step > 0u; step /= 2u) {
        workgroupBarrier();
        let a = pair(k, step);
        local_swap(a, a + step);
    }
    workgroupBarrier();
    order[base + 2u * k] = block_items[2u * k];
    order[base + 2u * k + 1u] = block_items[2u * k + 1u];
}

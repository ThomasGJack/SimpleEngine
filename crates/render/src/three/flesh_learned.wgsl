// Chair apprise (phase 213) : avant le calcul de la peau, un petit réseau rend à chaque nappe
// grossière la forme qu'aurait la plus fine. Mêmes entrées que `Patch::look` (se_anim).

@group(0) @binding(0) var<storage, read> joints: array<mat4x4<f32>>;
// x : les deux matrices ajoutées par `FleshBody::pack` ; y : première matrice du corps ; z : place
// de la nappe dans `fine` ; w : début des peaux au repos du modèle dans `sheets`.
@group(0) @binding(1) var<storage, read> jobs: array<vec4<u32>>;
// Peau au repos sur la grille fine : normale, rayon.
@group(0) @binding(2) var<storage, read> sheets: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> weights: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> fine: array<vec4<f32>>;

const COLUMNS: u32 = 24u;
const LINES: u32 = 16u;
const CELLS: u32 = 384u;
const WIDE: u32 = 128u;
const TURN: f32 = 6.28318531;

// Écart le long de la normale et plus grand enfoncement, en part de l'épaisseur : ce que voient les
// cellules voisines.
var<workgroup> near: array<vec2<f32>, CELLS>;

//#learned

fn smooth_weights(f: f32) -> vec3<f32> {
    let a = 0.5 - f;
    let b = 0.5 + f;
    return vec3<f32>(0.5 * a * a, 0.75 - f * f, 0.5 * b * b);
}

struct Cell {
    // Écart de la nappe grossière, muscles compris.
    whole: vec3<f32>,
    shift: vec3<f32>,
    normal: vec3<f32>,
    radius: f32,
    // Enfoncement dans chaque surface, la plus profonde d'abord.
    into: vec3<f32>,
};

fn look(job: vec4<u32>, i: u32) -> Cell {
    let planes = joints[job.x];
    let more = joints[job.x + 1u];
    let depth = planes[3].x;
    let long = planes[3].y;
    let first = job.y + u32(planes[3].z);
    let columns = i32(more[1].x);
    let lines = i32(more[1].y);
    let rest = sheets[job.w + u32(planes[3].w) * CELLS + i];
    let turn = f32(i % COLUMNS) / f32(COLUMNS);
    let along = (f32(i / COLUMNS) + 0.5) / f32(LINES);

    let u = turn * f32(columns);
    let v = clamp(along * f32(lines) - 0.5, 0.0, f32(lines) - 1.0);
    let at = vec2<f32>(floor(u + 0.5), floor(v + 0.5));
    let across = smooth_weights(u - at.x);
    let down = smooth_weights(v - at.y);
    var sum = vec4<f32>(0.0);
    for (var j = 0; j < 3; j++) {
        let line = clamp(i32(at.y) + j - 1, 0, lines - 1) * columns;
        for (var k = 0; k < 3; k++) {
            let cell = u32(line + (i32(at.x) + k - 1 + columns) % columns);
            sum += joints[first + cell / 4u][cell % 4u] * (across[k] * down[j]);
        }
    }

    var out: Cell;
    out.whole = sum.xyz;
    out.normal = rest.xyz;
    out.radius = rest.w;
    out.shift = sum.xyz - rest.xyz * sum.w;
    let p = vec3<f32>(cos(turn * TURN) * rest.w, sin(turn * TURN) * rest.w, along * long);
    var into: vec3<f32>;
    for (var k = 0u; k < 3u; k++) {
        let plane = planes[k];
        let fade = clamp((0.40 - abs(along - 0.15 - 0.35 * f32(k))) / 0.10, 0.0, 1.0);
        let counts = max(fade, more[0][k]);
        var deep = -1.0;
        if any(plane.xyz != vec3<f32>(0.0)) && counts > 0.0 {
            deep = (min(plane.w, plane.z * p.z) - dot(plane.xyz, p)) * counts - (1.0 - counts);
        }
        into[k] = clamp(deep / depth, -4.0, 3.0);
    }
    let high = max(into.x, max(into.y, into.z));
    let low = min(into.x, min(into.y, into.z));
    out.into = vec3<f32>(high, into.x + into.y + into.z - high - low, low);
    return out;
}

@compute @workgroup_size(WIDE)
fn cs_refine(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) own: u32) {
    let job = jobs[group.x];
    var cells: array<Cell, 3>;
    let depth = joints[job.x][3].x;
    for (var k = 0u; k < 3u; k++) {
        let i = own + k * WIDE;
        cells[k] = look(job, i);
        near[i] = vec2<f32>(dot(cells[k].normal, cells[k].shift) / depth, cells[k].into.x);
    }
    workgroupBarrier();
    let more = joints[job.x + 1u];
    for (var k = 0u; k < 3u; k++) {
        let i = own + k * WIDE;
        let c = cells[k];
        let line = i32(i / COLUMNS);
        let column = i32(i % COLUMNS);
        var around = vec3<f32>(-c.normal.y, c.normal.x, 0.0);
        let size = length(around);
        around = select(vec3<f32>(0.0, 1.0, 0.0), around / max(size, 1e-12), size > 1e-6);
        let third = cross(c.normal, around);
        // Rangées comme dans `Patch::look`.
        var x: array<vec4<f32>, INPUT_QUADS>;
        x[0] = vec4<f32>(near[i].x, dot(around, c.shift) / depth, dot(third, c.shift) / depth, c.into.x);
        x[1] = vec4<f32>(c.into.yz, c.radius * 10.0, depth * 25.0);
        x[2] = vec4<f32>(c.normal.z, 2.0 * f32(line) / f32(LINES - 1u) - 1.0, more[1].z, 0.0);
        for (var a = 0; a < AROUND_COUNT; a++) {
            let o = AROUND[a];
            let l = clamp(line + o.x, 0, i32(LINES) - 1);
            let q = (column + o.y + i32(COLUMNS)) % i32(COLUMNS);
            let seen = near[l * i32(COLUMNS) + q];
            let place = 11u + 2u * u32(a);
            x[place / 4u][place % 4u] = seen.x;
            x[(place + 1u) / 4u][(place + 1u) % 4u] = seen.y;
        }
        let found = flesh_learned(&x);
        let y = found.y[0].xyz * (depth * more[0].w * found.trust);
        let d = c.normal * y.x + around * y.y + third * y.z;
        fine[job.z * CELLS + i] = vec4<f32>(c.whole + d, 0.0);
    }
}

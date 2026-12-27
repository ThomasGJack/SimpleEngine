// Phase 193 — étalement de la lumière sous la peau. `fs_skin_light` (living_pbr.wgsl) a noté, pour
// chaque pixel de peau proche, la lumière entrée et la part qui ressort vers l'œil. Ici, chaque pixel
// reçoit la lumière entrée autour de lui, selon la distance réelle sur la peau et la forme de Burley,
// et l'écart avec sa propre lumière s'ajoute à l'image.

struct Params {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // rgb : distance de diffusion 1/σtr (m) ; w : numéro de l'image.
    spread: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var light_tex: texture_2d<f32>;
@group(0) @binding(2) var share_tex: texture_2d<f32>;
@group(0) @binding(3) var depth_tex: texture_depth_2d;

const TAPS: u32 = 24u;
const PI: f32 = 3.14159265;
// Cosinus et sinus de l'angle d'or (0,61803399 tour).
const GOLDEN: vec2<f32> = vec2<f32>(-0.73736888, -0.67549029);

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    return vec4<f32>(uv * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
}

fn place(p: vec2<i32>, size: vec2<f32>) -> vec3<f32> {
    let uv = (vec2<f32>(p) + 0.5) / size;
    let q = params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, textureLoad(depth_tex, p, 0), 1.0);
    return q.xyz / q.w;
}

// Pente la plus douce des deux côtés : le bord du nez ne déforme pas la joue.
fn slope(p: vec2<i32>, step: vec2<i32>, here: vec3<f32>, size: vec2<f32>) -> vec3<f32> {
    let a = place(p + step, size) - here;
    let b = here - place(p - step, size);
    return select(b, a, dot(a, a) < dot(b, b));
}

// Part reçue par unité de surface à la distance `r`, par couleur.
fn burley(r: f32, d: vec3<f32>) -> vec3<f32> {
    let x = max(r, 1e-5) / d;
    let far = exp(-x / 3.0);
    return far * (far * far + 1.0) / (8.0 * PI * d * d * x);
}

@fragment
fn fs_spread(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(at.xy);
    let own = textureLoad(light_tex, p, 0);
    if own.a < 0.5 {
        discard;
    }
    let share = textureLoad(share_tex, p, 0).rgb;
    let size = vec2<f32>(textureDimensions(light_tex));
    let here = place(p, size);
    let dx = slope(p, vec2<i32>(1, 0), here, size);
    let dy = slope(p, vec2<i32>(0, 1), here, size);
    // Un pixel plus grand que l'étalement n'a rien à montrer : il s'efface avec la distance.
    let shown = 1.0 - smoothstep(0.45, 0.9, min(length(dx), length(dy)) / params.spread.r);
    if shown <= 0.0 {
        discard;
    }
    let n = normalize(cross(dx, dy));
    let t = normalize(dx);
    let b = cross(n, t);
    let s = clamp(share, vec3<f32>(0.0), vec3<f32>(1.0)) - 0.33;
    let d = params.spread.rgb / (3.5 + 100.0 * s * s * s * s);
    let noise = fract(52.9829189 * fract(dot(vec2<f32>(p) + 5.588238 * params.spread.w, vec2<f32>(0.06711056, 0.00583715))));
    // Point, puis pas d'un mètre dans les deux sens de la surface, déjà projetés ; d'un tirage au
    // suivant, la direction tourne d'un angle d'or.
    let center = params.view_proj * vec4<f32>(here, 1.0);
    let along = params.view_proj * vec4<f32>(t, 0.0);
    let across = params.view_proj * vec4<f32>(b, 0.0);
    var way = vec2<f32>(cos(2.0 * PI * noise), sin(2.0 * PI * noise));
    var sum = vec3<f32>(0.0);
    var total = vec3<f32>(0.0);
    for (var i = 0u; i < TAPS; i++) {
        // Un tirage sur trois pour chaque couleur ; dans chacune, un quart au court, le reste au long.
        let scale = d[i % 3u];
        let u = (f32(i / 3u) + fract(noise + 0.381966 * f32(i % 3u))) / f32(TAPS / 3u);
        let r = select(-3.0 * scale * log(max(1.0 - (u - 0.25) / 0.75, 1e-4)), -scale * log(max(1.0 - u * 4.0, 1e-4)), u < 0.25);
        let q = center + (along * way.x + across * way.y) * r;
        way = vec2<f32>(dot(way, GOLDEN * vec2<f32>(1.0, -1.0)), dot(way, GOLDEN.yx));
        let uv = vec2<f32>(q.x / q.w * 0.5 + 0.5, 0.5 - q.y / q.w * 0.5);
        let k = vec2<i32>(uv * size);
        if any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
            continue;
        }
        let light = textureLoad(light_tex, k, 0);
        if light.a < 0.5 {
            continue;
        }
        let chance = burley(r, d);
        let gap = distance(place(k, size), here);
        var weight = chance;
        if gap > r {
            weight = burley(gap, d);
        }
        weight /= chance.r + chance.g + chance.b;
        sum += light.rgb * weight;
        total += weight;
    }
    let around = sum / max(total, vec3<f32>(1e-6));
    let known = select(own.rgb, around, total > vec3<f32>(1e-6));
    return vec4<f32>((known - own.rgb) * share * shown, 0.0);
}

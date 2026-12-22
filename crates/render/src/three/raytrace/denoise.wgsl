// Phase 104 — débruitage des effets ray tracés : accumulation temporelle reprojetée, puis
// filtre spatial « à trous » (3×3 à pas croissant) guidé par la profondeur et les normales.
// Canaux : reflets (rgba, prémultipliés par la part touchée) et occlusion (r).

struct Params {
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    // Taille des textures RT (l, h), facteur vers le G-buffer (1 ou 2), drapeaux (1 = reset, 2 = image
    // unique : taches isolées des reflets retirées).
    size: vec4<u32>,
    // x : pas du filtre (px), y : images max accumulées (reflets), z : idem (AO),
    // w : 1 = image path tracée (pas de canal AO, pas de garde de rugosité).
    tune: vec4<f32>,
    // Taille du G-buffer (l, h).
    full: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var depth_tex: texture_2d<f32>;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var refl_in: texture_2d<f32>;
@group(0) @binding(4) var ao_in: texture_2d<f32>;
@group(0) @binding(5) var refl_hist: texture_2d<f32>;
@group(0) @binding(6) var ao_hist: texture_2d<f32>;
@group(0) @binding(7) var meta_hist: texture_2d<f32>;
@group(0) @binding(8) var refl_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(9) var ao_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(10) var meta_out: texture_storage_2d<rgba16float, write>;

fn source_pixel(p: vec2<i32>) -> vec2<i32> {
    return min(p * i32(params.size.z), vec2<i32>(params.full.xy) - vec2<i32>(1));
}

fn world_at(src: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(src) + 0.5) / vec2<f32>(params.full.xy);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = params.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Profondeur de vue (distance le long de l'axe de la caméra) d'un pixel RT ; < 0 = ciel.
fn view_depth(p: vec2<i32>) -> f32 {
    let src = source_pixel(p);
    let d = textureLoad(depth_tex, src, 0).r;
    if d >= 1.0 {
        return -1.0;
    }
    return (params.view_proj * vec4<f32>(world_at(src, d), 1.0)).w;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Reflet d'une image unique, sans ses points isolés : un rayon tombé par chance sur une lampe
// ferait une tache que rien ne vient moyenner. Un reflet net garde ses points, qui sont vrais.
fn without_specks(p: vec2<i32>, refl: vec4<f32>, roughness: f32) -> vec4<f32> {
    if (params.size.w & 2u) == 0u || roughness < 0.05 {
        return refl;
    }
    // Deux plus fortes luminances voisines.
    var top = vec2<f32>(0.0);
    for (var k = 0; k < 9; k++) {
        if k == 4 {
            continue;
        }
        let q = clamp(p + vec2<i32>(k % 3 - 1, k / 3 - 1), vec2<i32>(0), vec2<i32>(params.size.xy) - 1);
        let l = luminance(textureLoad(refl_in, q, 0).rgb);
        top = select(vec2<f32>(top.x, max(top.y, l)), vec2<f32>(l, top.x), l > top.x);
    }
    let own = luminance(refl.rgb);
    return vec4<f32>(refl.rgb * min(1.0, top.y / max(own, 1e-6)), refl.a);
}

@compute @workgroup_size(8, 8)
fn cs_temporal(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.size.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let p = vec2<i32>(id.xy);
    let ao = textureLoad(ao_in, p, 0).r;
    let src = source_pixel(p);
    let refl = without_specks(p, textureLoad(refl_in, p, 0), textureLoad(normal_tex, src, 0).w);
    let d = textureLoad(depth_tex, src, 0).r;
    if d >= 1.0 {
        textureStore(refl_out, p, refl);
        textureStore(ao_out, p, vec4<f32>(ao));
        textureStore(meta_out, p, vec4<f32>(-1.0, 0.0, 0.0, 0.0));
        return;
    }
    let world = world_at(src, d);
    let z = (params.view_proj * vec4<f32>(world, 1.0)).w;
    var count = 1.0;
    var out_refl = refl;
    var out_ao = ao;
    let prev = params.prev_view_proj * vec4<f32>(world, 1.0);
    if (params.size.w & 1u) == 0u && prev.w > 0.0 {
        let ndc = prev.xyz / prev.w;
        let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        let q = vec2<i32>(floor(uv * vec2<f32>(size)));
        if all(q >= vec2<i32>(0)) && all(q < vec2<i32>(size)) {
            let m = textureLoad(meta_hist, q, 0);
            // Même surface qu'à l'image précédente (profondeur cohérente) : on accumule.
            if m.y > 0.0 && abs(m.x - prev.w) < 0.03 * prev.w + 0.02 {
                count = m.y + 1.0;
                let a_refl = 1.0 / min(count, params.tune.y);
                let a_ao = 1.0 / min(count, params.tune.z);
                out_refl = mix(textureLoad(refl_hist, q, 0), refl, a_refl);
                out_ao = mix(textureLoad(ao_hist, q, 0).r, ao, a_ao);
            }
        }
    }
    textureStore(refl_out, p, out_refl);
    textureStore(ao_out, p, vec4<f32>(out_ao));
    textureStore(meta_out, p, vec4<f32>(z, min(count, 255.0), 0.0, 0.0));
}

@compute @workgroup_size(8, 8)
fn cs_atrous(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<i32>(params.size.xy);
    let p = vec2<i32>(id.xy);
    if p.x >= size.x || p.y >= size.y {
        return;
    }
    let center_refl = textureLoad(refl_in, p, 0);
    let center_ao = textureLoad(ao_in, p, 0).r;
    let z = view_depth(p);
    if z < 0.0 {
        textureStore(refl_out, p, center_refl);
        textureStore(ao_out, p, vec4<f32>(center_ao));
        return;
    }
    let nr = textureLoad(normal_tex, source_pixel(p), 0);
    let n = normalize(nr.xyz);
    let path = params.tune.w > 0.5;
    // Reflets presque miroirs : un rayon suffit, le filtre ne ferait que les flouter.
    let refl_spread = select(smoothstep(0.1, 0.45, nr.w), 1.0, path);
    let step = i32(params.tune.x);
    let kernel = array<f32, 3>(0.25, 0.5, 0.25);
    var sum_refl = vec4<f32>(0.0);
    var sum_ao = 0.0;
    var w_refl = 0.0;
    var w_ao = 0.0;
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let q = clamp(p + vec2<i32>(i, j) * step, vec2<i32>(0), size - vec2<i32>(1));
            let zq = view_depth(q);
            if zq < 0.0 {
                continue;
            }
            let nq = normalize(textureLoad(normal_tex, source_pixel(q), 0).xyz);
            let k = kernel[i + 1] * kernel[j + 1];
            let wd = exp(-abs(zq - z) / (0.02 * z + 0.02));
            let wn = pow(max(dot(n, nq), 0.0), 32.0);
            let w = k * wd * wn;
            let center = i == 0 && j == 0;
            let wr = select(w * refl_spread, k, center);
            sum_refl += textureLoad(refl_in, q, 0) * wr;
            w_refl += wr;
            sum_ao += textureLoad(ao_in, q, 0).r * select(w, k, center);
            w_ao += select(w, k, center);
        }
    }
    textureStore(refl_out, p, sum_refl / max(w_refl, 1e-5));
    textureStore(ao_out, p, vec4<f32>(sum_ao / max(w_ao, 1e-5)));
}

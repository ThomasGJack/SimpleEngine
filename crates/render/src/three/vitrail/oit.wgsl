// Phase 123 — verse un fragment transparent dans Vitrail (phase 75), pour la fumée et les
// particules. Mêmes tampons et même format que `fs_oit` (pbr.wgsl).

struct OitParams {
    // x : mode (0 approché, 1 exact), y : largeur, z : hauteur, w : capacité en fragments.
    info: vec4<u32>,
    extra: vec4<u32>,
};
@group(2) @binding(2) var oit_depth: texture_2d<f32>;
@group(2) @binding(3) var<storage, read_write> oit_heads: array<atomic<u32>>;
@group(2) @binding(4) var<storage, read_write> oit_nodes: array<u32>;
@group(2) @binding(5) var<uniform> oit: OitParams;

struct OitOut {
    @location(0) accum: vec4<f32>,
    @location(1) reveal: vec4<f32>,
};

fn oit_encode(c: vec3<f32>) -> u32 {
    let rc = clamp(c, vec3<f32>(0.0), vec3<f32>(65000.0));
    let m = max(rc.r, max(rc.g, rc.b));
    var e = max(-16, i32(floor(log2(max(m, 1e-30))))) + 1;
    var denom = exp2(f32(e - 9));
    if floor(m / denom + 0.5) >= 512.0 {
        e += 1;
        denom *= 2.0;
    }
    let q = vec3<u32>(min(floor(rc / denom + 0.5), vec3<f32>(511.0)));
    return q.r | (q.g << 9u) | (q.b << 18u) | (u32(e + 15) << 27u);
}

// `rgb` non prémultiplié, `depth` : profondeur du fragment, `dist` : distance à l'œil.
// Renvoie ce qu'il reste à écrire dans les cibles du mode approché.
fn oit_push(pixel: vec2<f32>, rgb_in: vec3<f32>, alpha: f32, depth: f32, dist: f32) -> OitOut {
    var out: OitOut;
    let px = vec2<u32>(pixel);
    if px.x >= oit.info.y || px.y >= oit.info.z || alpha <= 0.0 {
        return out;
    }
    // L'opacité est gardée sur 8 bits : la couleur compense l'arrondi (lueurs presque
    // transparentes des étincelles).
    let q = clamp(floor(alpha * 255.0 + 0.5), 1.0, 255.0);
    let a = q / 255.0;
    let rgb = rgb_in * (alpha / a);
    if oit.info.x == 1u {
        let index = atomicAdd(&oit_heads[0], 1u);
        if index < oit.info.w {
            let slot = 2u + px.y * oit.info.y + px.x;
            let next = atomicExchange(&oit_heads[slot], index + 1u);
            oit_nodes[3u * index] = oit_encode(rgb);
            oit_nodes[3u * index + 1u] = (u32(q) << 24u)
                | u32(clamp(depth, 0.0, 1.0) * 16777215.0);
            oit_nodes[3u * index + 2u] = next;
            return out;
        }
        atomicAdd(&oit_heads[1], 1u);
    }
    let w = a * clamp(10.0 / (1e-5 + pow(dist / 5.0, 2.0) + pow(dist / 200.0, 6.0)), 1e-2, 3e3);
    out.accum = vec4<f32>(rgb * w, w);
    out.reveal = vec4<f32>(a);
    return out;
}

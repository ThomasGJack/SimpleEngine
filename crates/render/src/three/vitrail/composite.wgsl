// Phase 75 — Vitrail : composition des objets transparents sur l'image HDR.
// Mode exact : la liste des fragments du pixel est triée (les `max_layers` plus proches),
// puis mélangée d'avant en arrière. Ce qui reste (mode approché, ou fragments au-delà de
// la mémoire) est mélangé derrière, pondéré (McGuire et Bavoil). Sortie prémultipliée :
// fond × transmission + couleur des transparents.

struct OitParams {
    // x : mode (0 approché, 1 exact), y : largeur, z : hauteur, w : capacité.
    info: vec4<u32>,
    // x : couches gardées par pixel.
    extra: vec4<u32>,
};

@group(0) @binding(0) var accum_tex: texture_2d<f32>;
@group(0) @binding(1) var reveal_tex: texture_2d<f32>;
@group(0) @binding(2) var<storage, read> heads: array<u32>;
// 3 × u32 par fragment : couleur RGB9E5, alpha (8 bits) + profondeur (24 bits), suivant.
@group(0) @binding(3) var<storage, read> nodes: array<u32>;

fn decode_rgb9e5(x: u32) -> vec3<f32> {
    let scale = exp2(f32(i32(x >> 27u) - 15 - 9));
    return vec3<f32>(f32(x & 511u), f32((x >> 9u) & 511u), f32((x >> 18u) & 511u)) * scale;
}
@group(0) @binding(4) var<uniform> oit: OitParams;

struct FsIn {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) index: u32) -> FsIn {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FsIn;
    out.clip = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

const MAX_LAYERS: u32 = 32u;

struct FsOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
    // Opacité (alpha) : atténue la lumière indirecte et le reflet du fond.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

@fragment
fn fs_composite(in: FsIn) -> FsOut {
    let px = vec2<u32>(in.clip.xy);
    var out: FsOut;
    out.normal = vec4<f32>(0.0);
    if px.x >= oit.info.y || px.y >= oit.info.z {
        discard;
    }
    var depth: array<u32, MAX_LAYERS>;
    var color: array<vec4<f32>, MAX_LAYERS>;
    var count = 0u;
    let keep = min(oit.extra.x, MAX_LAYERS);
    if oit.info.x == 1u {
        var index = heads[2u + px.y * oit.info.y + px.x];
        var guard = 0u;
        // Tri par insertion des `keep` fragments les plus proches.
        loop {
            if index == 0u || guard >= 4096u {
                break;
            }
            let base = 3u * (index - 1u);
            let packed = nodes[base];
            let az = nodes[base + 1u];
            index = nodes[base + 2u];
            guard += 1u;
            let z = az & 0xffffffu;
            if count == keep && z >= depth[keep - 1u] {
                continue;
            }
            var i = min(count, keep - 1u);
            loop {
                if i == 0u || depth[i - 1u] <= z {
                    break;
                }
                depth[i] = depth[i - 1u];
                color[i] = color[i - 1u];
                i -= 1u;
            }
            depth[i] = z;
            color[i] = vec4<f32>(decode_rgb9e5(packed), f32(az >> 24u) / 255.0);
            count = min(count + 1u, keep);
        }
    }
    // D'avant en arrière : couleur accumulée, transmission restante.
    var c = vec3<f32>(0.0);
    var t = vec3<f32>(1.0);
    for (var i = 0u; i < count; i++) {
        let f = color[i];
        // Opacité 0 : filtre d'un verre teinté.
        if f.a == 0.0 {
            t *= f.rgb;
            continue;
        }
        c += t * f.a * f.rgb;
        t *= 1.0 - f.a;
    }
    let accum = textureLoad(accum_tex, vec2<i32>(px), 0);
    let reveal = textureLoad(reveal_tex, vec2<i32>(px), 0);
    let coverage = clamp(1.0 - reveal.a, 0.0, 1.0);
    if coverage > 1e-4 && accum.a > 1e-6 {
        c += t * (accum.rgb / accum.a) * coverage;
        t *= reveal.rgb;
    }
    // Le mélange ne connaît qu'une opacité : `fs_filter` a déjà teinté le fond.
    let clearest = max(t.r, max(t.g, t.b));
    if clearest > 0.9999 {
        discard;
    }
    out.color = vec4<f32>(c, 1.0 - clearest);
    out.indirect = vec4<f32>(0.0, 0.0, 0.0, 1.0 - clearest);
    out.specular = out.indirect;
    return out;
}

// Phase 121 : teinte du fond par les verres colorés, avant `fs_composite`. Un produit : l'ordre des
// verres n'y change rien.
@fragment
fn fs_filter(in: FsIn) -> FsOut {
    let px = vec2<u32>(in.clip.xy);
    if px.x >= oit.info.y || px.y >= oit.info.z {
        discard;
    }
    var t = max(textureLoad(reveal_tex, vec2<i32>(px), 0).rgb, vec3<f32>(1e-6));
    if oit.info.x == 1u {
        var index = heads[2u + px.y * oit.info.y + px.x];
        for (var guard = 0u; guard < 4096u && index != 0u; guard++) {
            let base = 3u * (index - 1u);
            if (nodes[base + 1u] >> 24u) == 0u {
                t *= decode_rgb9e5(nodes[base]);
            }
            index = nodes[base + 2u];
        }
    }
    let ratio = t / max(max(t.r, max(t.g, t.b)), 1e-12);
    if min(ratio.r, min(ratio.g, ratio.b)) > 0.999 {
        discard;
    }
    var out: FsOut;
    out.color = vec4<f32>(ratio, 1.0);
    out.normal = vec4<f32>(0.0);
    out.indirect = out.color;
    out.specular = out.color;
    return out;
}

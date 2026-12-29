// Phase 75 — Vitrail : composition des objets transparents sur l'image HDR.
// Mode exact : les fragments du pixel (les `max_layers` plus proches) sont mélangés d'avant en
// arrière. Ce qui reste (mode approché, ou fragments au-delà de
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
@group(0) @binding(5) var depth_tex: texture_2d<f32>;

// Profondeur (24 bits) au-delà de laquelle un fragment est caché. Les listes peuvent dater d'avant le
// dessin des liquides : un verre derrière l'eau y est encore. Même marge que `fs_oit`.
fn hidden_from(px: vec2<u32>) -> u32 {
    let opaque = textureLoad(depth_tex, vec2<i32>(px), 0).r;
    return min(u32(clamp(opaque, 0.0, 1.0) * 16777215.0) + 18u, 0xffffffu);
}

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
// Place vide dans la liste des plus proches : plus loin que toute profondeur (24 bits).
const NO_LAYER: u32 = 0xffffffffu;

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
    // D'avant en arrière : couleur accumulée, transmission restante.
    var c = vec3<f32>(0.0);
    var t = vec3<f32>(1.0);
    var first = 0u;
    if oit.info.x == 1u {
        first = heads[2u + px.y * oit.info.y + px.x];
    }
    // Les fragments les plus proches, quatre par quatre : la liste est relue à partir du dernier
    // pris. Un tableau trié serait mis à zéro pour chaque pixel de l'écran, même sans rien de
    // transparent (640 octets, plus cher que le verre lui-même).
    var left = min(oit.extra.x, MAX_LAYERS);
    var last = vec2<u32>(0u);
    var started = false;
    var hidden = 0u;
    if first != 0u {
        hidden = hidden_from(px);
    }
    while first != 0u && left > 0u {
        var z4 = vec4<u32>(NO_LAYER);
        var rank4 = vec4<u32>(0u);
        var node4 = vec4<u32>(0u);
        var index = first;
        for (var rank = 0u; rank < 4096u && index != 0u; rank++) {
            let node = 3u * (index - 1u);
            let z = nodes[node + 1u] & 0xffffffu;
            index = nodes[node + 2u];
            // Caché, déjà mélangé, ou plus loin que les quatre gardés. À profondeur égale, l'ordre de la
            // liste décide.
            if z > hidden || (started && (z < last.x || (z == last.x && rank <= last.y))) || z >= z4.w {
                continue;
            }
            if z < z4.x {
                z4 = vec4<u32>(z, z4.xyz);
                rank4 = vec4<u32>(rank, rank4.xyz);
                node4 = vec4<u32>(node, node4.xyz);
            } else if z < z4.y {
                z4 = vec4<u32>(z4.x, z, z4.yz);
                rank4 = vec4<u32>(rank4.x, rank, rank4.yz);
                node4 = vec4<u32>(node4.x, node, node4.yz);
            } else if z < z4.z {
                z4 = vec4<u32>(z4.xy, z, z4.z);
                rank4 = vec4<u32>(rank4.xy, rank, rank4.z);
                node4 = vec4<u32>(node4.xy, node, node4.z);
            } else {
                z4.w = z;
                rank4.w = rank;
                node4.w = node;
            }
        }
        for (var i = 0u; i < 4u && left > 0u; i++) {
            if z4[i] == NO_LAYER {
                left = 0u;
                break;
            }
            left -= 1u;
            let color = decode_rgb9e5(nodes[node4[i]]);
            let a = f32(nodes[node4[i] + 1u] >> 24u) / 255.0;
            // Opacité 0 : filtre d'un verre teinté.
            if a == 0.0 {
                t *= color;
            } else {
                c += t * a * color;
                t *= 1.0 - a;
            }
        }
        last = vec2<u32>(z4.w, rank4.w);
        started = true;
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
        var hidden = 0u;
        if index != 0u {
            hidden = hidden_from(px);
        }
        for (var guard = 0u; guard < 4096u && index != 0u; guard++) {
            let base = 3u * (index - 1u);
            let packed = nodes[base + 1u];
            if (packed >> 24u) == 0u && (packed & 0xffffffu) <= hidden {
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

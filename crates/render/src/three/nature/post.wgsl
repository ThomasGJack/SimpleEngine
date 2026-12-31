// Après les objets (phase 22) : air et brume jusqu'au décor + neige + éclair. La pluie est dans
// `rain.wgsl` (phase 194).
// Couleur prémultipliée, mélangée par-dessus l'image (One, OneMinusSrcAlpha).

@group(1) @binding(0) var depth_tex: texture_2d<f32>;
// Gouttes et gerbes déjà réunies (`rain.rs`), couleur prémultipliée ; un seul texel vide sans pluie.
@group(3) @binding(0) var rain_layer: texture_2d<f32>;
// La brume des roues, un pixel sur deux dans chaque sens.
@group(3) @binding(1) var mist_layer: texture_2d<f32>;

// Inverse de la distance (le long de l'axe de la caméra) du décor vu au pixel `p`.
fn inverse_depth(p: vec2<i32>) -> f32 {
    let size = vec2<f32>(textureDimensions(depth_tex));
    let uv = (vec2<f32>(p) + 0.5) / size;
    let ndc = vec2<f32>(uv.x, 1.0 - uv.y) * 2.0 - 1.0;
    let inverse = nature.inv_view_proj;
    let d = textureLoad(depth_tex, p, 0).r;
    return max(inverse[0].w * ndc.x + inverse[1].w * ndc.y + inverse[2].w * d + inverse[3].w, 1e-6);
}

// Brume au pixel `p` : la sienne s'il a été dessiné, sinon celle des voisins qui le furent. Devant
// un bord, seuls comptent ceux qui voient le décor à la même distance.
fn mist_at(p: vec2<i32>) -> vec4<f32> {
    let last = vec2<i32>(textureDimensions(mist_layer)) - 1;
    let q = min(p >> vec2<u32>(1u), last);
    let odd = p & vec2<i32>(1);
    let own = textureLoad(mist_layer, q, 0);
    if odd.x + odd.y == 0 {
        return own;
    }
    var near: array<vec4<f32>, 4>;
    near[0] = own;
    var seen = own.a;
    for (var k = 1; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1u);
        if any(o > odd) {
            continue;
        }
        near[k] = textureLoad(mist_layer, min(q + o, last), 0);
        seen += near[k].a;
    }
    if seen <= 0.0 {
        return vec4<f32>(0.0);
    }
    let here = inverse_depth(p);
    let far_end = vec2<i32>(textureDimensions(depth_tex)) - 1;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1u);
        if any(o > odd) {
            continue;
        }
        let there = inverse_depth(min(min(q + o, last) * 2, far_end));
        let w = 1e-4 + max(1.0 - 10.0 * abs(there - here) / max(there, here), 0.0);
        sum += w * near[k];
        total += w;
    }
    return sum / total;
}

// Couleur, puis opacité : la lumière indirecte et le reflet de la scène s'effacent dans le
// brouillard comme sa couleur.
struct Veil {
    @location(0) color: vec4<f32>,
    @location(1) indirect: vec4<f32>,
    @location(2) specular: vec4<f32>,
};

struct PostOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) vi: u32) -> PostOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: PostOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.ndc = ndc;
    return out;
}

// Une couche de flocons sur un cylindre de rayon `d` autour de la caméra.
fn precip_layer(rd: vec3<f32>, wind: vec2<f32>, d: f32, scene_dist: f32, seed: f32) -> f32 {
    let horizontal = length(rd.xz);
    if horizontal < 0.05 {
        return 0.0;
    }
    let t = d / horizontal;
    if t > scene_dist {
        return 0.0;
    }
    let p = nature.camera.xyz + rd * t;
    let angle = atan2(rd.z, rd.x);
    var u = angle * d;
    var v = p.y;
    let time = nature.camera.w;
    let cell = vec2<f32>(0.3, 0.3);
    let speed = 1.2;
    u += sin(time * 0.7 + v * 0.8 + seed) * 0.15;
    // Un flocon dérive avec le vent pendant qu'il tombe : la pente est le rapport des deux
    // vitesses, vue depuis la caméra.
    let across = dot(wind, vec2<f32>(-rd.z, rd.x)) / horizontal;
    u += clamp(across / speed, -4.0, 4.0) * (v - nature.camera.y);
    v += time * speed + seed * 13.0;
    let id = floor(vec2<f32>(u, v) / cell);
    let h = hash21(id + vec2<f32>(seed * 17.0, seed * 3.0));
    if h > nature.params.z * 0.9 {
        return 0.0;
    }
    // Rien ne tombe à travers un toit.
    if !drop_falls(p) {
        return 0.0;
    }
    let local = fract(vec2<f32>(u, v) / cell) - vec2<f32>(0.5);
    let offset = (hash21(id * 1.7 + 4.1) - 0.5) * 0.6;
    let r = length(vec2<f32>(local.x - offset, local.y));
    let size = 0.06 * cell.x / max(d * 0.08, 0.04);
    return smoothstep(0.12, 0.0, r) * clamp(size, 0.3, 1.0);
}

@fragment
fn fs_post(in: PostOut) -> Veil {
    let coord = vec2<i32>(in.clip.xy);
    let depth = textureLoad(depth_tex, coord, 0).r;
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let cam = nature.camera.xyz;
    let rd = normalize(far.xyz / far.w - near.xyz / near.w);
    var scene_dist = 1e9;
    var air = Air(vec3<f32>(0.0), 0.0);
    if depth < 1.0 {
        let wp = nature.inv_view_proj * vec4<f32>(in.ndc, depth, 1.0);
        let p = wp.xyz / wp.w;
        scene_dist = distance(p, cam);
        air = air_between(cam.y + nature.origin.y, p.y - cam.y, scene_dist, rd);
    }

    var pa = 0.0;
    if nature.params.z > 0.0 && nature.wind.z > 0.5 {
        let wind = wind_near_ground(cam.xz, nature.wind.xy);
        for (var i = 0; i < 4; i++) {
            let d = 3.0 * pow(2.0, f32(i));
            pa += precip_layer(rd, wind, d, scene_dist, f32(i));
        }
        pa = clamp(pa, 0.0, 0.85);
    }
    var precip_rgb = vec3<f32>(0.95 * nature.tint.w);
    // Les flocons renvoient la lumière du ciel et des éclairs : presque rien la nuit.
    let around = dot(nature.fog_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    precip_rgb *= clamp((around / nature.tint.w + 0.7 * max(-nature.wind.w, 0.0)) / 0.3, 0.0, 1.0);
    // Éclair d'un ciel simple : flash blanc sur toute l'image.
    let flash = max(nature.wind.w, 0.0) * 0.5;
    let f = air.hidden;
    var rgb = precip_rgb * pa + tonemap(air.light) * (1.0 - pa);
    var a = 1.0 - (1.0 - f) * (1.0 - pa);
    rgb = rgb * (1.0 - flash) + vec3<f32>(flash * nature.tint.w);
    a = 1.0 - (1.0 - a) * (1.0 - flash);
    // La pluie, par-dessus tout cela.
    let last = vec2<i32>(textureDimensions(rain_layer)) - 1;
    let drops = textureLoad(rain_layer, min(coord, last), 0);
    let rain = drops + mist_at(coord) * (1.0 - drops.a);
    rgb = rain.rgb + rgb * (1.0 - rain.a);
    a = 1.0 - (1.0 - a) * (1.0 - rain.a);
    return Veil(vec4<f32>(rgb, a), vec4<f32>(a), vec4<f32>(a));
}

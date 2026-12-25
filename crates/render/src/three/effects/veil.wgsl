// Pose la couche des voiles (particles_veil.wgsl) sur l'image : agrandie sans déborder des
// contours du décor. Précédé de particles_common.wgsl et de vitrail/oit.wgsl.

@group(0) @binding(0) var<uniform> camera: Camera;
@group(0) @binding(1) var veil_accum: texture_2d<f32>;
@group(0) @binding(2) var veil_depth: texture_2d<f32>;
@group(0) @binding(3) var scene_depth: texture_2d<f32>;

@vertex
fn vs_cover(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

fn ray_point(pixel: vec2<i32>, z: f32) -> vec3<f32> {
    let uv = (vec2<f32>(pixel) + 0.5) * camera.target_size.zw;
    let q = camera.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, z, 1.0);
    return q.xyz / q.w;
}

// Distance du décor vu par ce pixel ; le ciel est très loin.
fn backdrop(pixel: vec2<i32>) -> f32 {
    let z = textureLoad(scene_depth, pixel, 0).r;
    if z >= 1.0 {
        return 1e5;
    }
    return distance(ray_point(pixel, z), camera.eye.xyz);
}

struct Veil {
    color: vec4<f32>,
    dist: f32,
};

fn veil_at(pixel: vec2<i32>) -> Veil {
    var out: Veil;
    let size = vec2<i32>(textureDimensions(veil_accum));
    let at = vec2<f32>(pixel) * 0.5;
    let base = vec2<i32>(floor(at));
    let part = at - floor(at);
    var taps: array<vec4<f32>, 4>;
    var depths: array<vec4<f32>, 4>;
    var most = 0.0;
    for (var i = 0; i < 4; i++) {
        let p = min(base + vec2<i32>(i & 1, i >> 1u), size - 1);
        taps[i] = textureLoad(veil_accum, p, 0);
        depths[i] = textureLoad(veil_depth, p, 0);
        most = max(most, taps[i].w);
    }
    if most <= 0.0 {
        return out;
    }
    let here = backdrop(pixel);
    let last = vec2<i32>(camera.target_size.xy) - 1;
    var total = 0.0;
    var alpha = 0.0;
    var color = vec3<f32>(0.0);
    var dist = 0.0;
    for (var i = 0; i < 4; i++) {
        let step = vec2<i32>(i & 1, i >> 1u);
        let there = backdrop(min((base + step) * 2, last));
        let side = mix(1.0 - part, part, vec2<f32>(step));
        // Un voisin posé sur un autre objet ne compte presque pas : pas de halo.
        let same = 1.0 / (0.02 + abs(here - there) / min(here, there));
        let w = (side.x * side.y + 1e-3) * same;
        total += w;
        if taps[i].w > 0.0 {
            let a = (1.0 - depths[i].w) * w;
            alpha += a;
            color += a * taps[i].rgb / taps[i].w;
            dist += a * depths[i].x / taps[i].w;
        }
    }
    if alpha <= 0.0 {
        return out;
    }
    out.color = vec4<f32>(color / alpha, alpha / total);
    out.dist = dist / alpha;
    return out;
}

@fragment
fn fs_cover(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let v = veil_at(vec2<i32>(clip.xy));
    if v.color.a <= 0.001 {
        discard;
    }
    return v.color;
}

// Mêlé au verre : la couche entière compte pour un seul transparent, à sa distance moyenne.
@fragment
fn fs_cover_oit(@builtin(position) clip: vec4<f32>) -> OitOut {
    var none: OitOut;
    let pixel = vec2<i32>(clip.xy);
    let v = veil_at(pixel);
    if v.color.a <= 0.001 {
        return none;
    }
    let forward = normalize(ray_point(pixel, 0.5) - camera.eye.xyz);
    let at = camera.view_proj * vec4<f32>(camera.eye.xyz + forward * v.dist, 1.0);
    // Jamais derrière le décor : chaque bouffée a déjà été comparée à lui.
    let z = min(at.z / at.w, textureLoad(scene_depth, pixel, 0).r);
    return oit_push(clip.xy, v.color.rgb, v.color.a, z, v.dist);
}

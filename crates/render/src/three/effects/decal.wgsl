// Décals (phase 23) : boîte projetée sur la profondeur ; mélange multiplicatif (garde
// l'éclairage de la surface).

struct DecalScene {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // largeur, hauteur de la cible.
    size: vec4<f32>,
};

struct Decal {
    model: mat4x4<f32>,
    inv_model: mat4x4<f32>,
    color: vec4<f32>,
    // forme, graine.
    info: vec4<f32>,
};

@group(0) @binding(0) var<uniform> scene: DecalScene;
@group(0) @binding(1) var<storage, read> decals: array<Decal>;
@group(0) @binding(2) var depth_tex: texture_2d<f32>;

struct DecalOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) index: u32,
};

@vertex
fn vs_decal(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> DecalOut {
    // 36 sommets d'un cube unité centré.
    let faces = array<vec3<u32>, 6>(
        vec3<u32>(0u, 1u, 2u), vec3<u32>(1u, 0u, 2u), vec3<u32>(1u, 2u, 0u),
        vec3<u32>(2u, 1u, 0u), vec3<u32>(2u, 0u, 1u), vec3<u32>(0u, 2u, 1u),
    );
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, -0.5), vec2<f32>(0.5, 0.5),
        vec2<f32>(-0.5, -0.5), vec2<f32>(0.5, 0.5), vec2<f32>(-0.5, 0.5),
    );
    let face = vi / 6u;
    let q = quad[vi % 6u];
    let axes = faces[face];
    let side = select(-0.5, 0.5, face % 2u == 0u);
    var p = vec3<f32>(0.0);
    p[axes.x] = q.x;
    p[axes.y] = q.y;
    p[axes.z] = side;
    var out: DecalOut;
    out.clip = scene.view_proj * decals[ii].model * vec4<f32>(p, 1.0);
    out.index = ii;
    return out;
}

fn hash2(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn noise2(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(mix(hash2(i), hash2(i + vec2<f32>(1.0, 0.0)), u.x),
               mix(hash2(i + vec2<f32>(0.0, 1.0)), hash2(i + vec2<f32>(1.0, 1.0)), u.x), u.y);
}

// Distance au bord de cellule de Voronoï (fissures).
fn voronoi_edge(p: vec2<f32>) -> f32 {
    let i = floor(p);
    var d1 = 8.0;
    var d2 = 8.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = i + vec2<f32>(f32(x), f32(y));
            let o = vec2<f32>(hash2(c), hash2(c + vec2<f32>(17.0, 3.0)));
            let d = length(c + o - p);
            if d < d1 {
                d2 = d1;
                d1 = d;
            } else if d < d2 {
                d2 = d;
            }
        }
    }
    return d2 - d1;
}

fn shape_mask(uv: vec2<f32>, shape: u32, seed: f32) -> f32 {
    let r = length(uv) * 2.0;
    let s = vec2<f32>(seed * 13.1, seed * 7.7);
    switch shape {
        case 1u: { return 1.0 - smoothstep(0.85, 1.0, r); }
        case 2u: {
            let angle = atan2(uv.y, uv.x);
            let wobble = noise2(vec2<f32>(angle * 2.5, 0.0) + s) * 0.45 + noise2(uv * 9.0 + s) * 0.15;
            let blob = 1.0 - smoothstep(0.45 + wobble, 0.55 + wobble, r);
            let drops = step(0.93, noise2(uv * 14.0 + s)) * (1.0 - smoothstep(0.7, 1.0, r));
            return max(blob, drops);
        }
        case 3u: {
            let e = voronoi_edge(uv * 5.0 + s);
            let line = 1.0 - smoothstep(0.02, 0.08, e);
            return line * (1.0 - smoothstep(0.6, 1.0, r));
        }
        case 4u: {
            let n = noise2(uv * 6.0 + s) * 0.35;
            return (1.0 - smoothstep(0.1, 1.0, r + n)) * (0.7 + 0.3 * noise2(uv * 25.0 + s));
        }
        case 5u: {
            // Bords nets mais pas coupés, sillons le long de la trace, grain de la route.
            let edge = 1.0 - smoothstep(0.40, 0.5, abs(uv.x));
            let grooves = 0.62 + 0.38 * noise2(vec2<f32>(uv.x * 16.0, seed));
            let grain = 0.7 + 0.3 * noise2(uv * vec2<f32>(22.0, 60.0) + s);
            return edge * grooves * grain;
        }
        default: { return 1.0; }
    }
}

@fragment
fn fs_decal(in: DecalOut) -> @location(0) vec4<f32> {
    let pixel = vec2<i32>(in.clip.xy);
    let depth = textureLoad(depth_tex, pixel, 0).r;
    if depth >= 1.0 {
        discard;
    }
    let ndc = vec2<f32>(in.clip.x / scene.size.x * 2.0 - 1.0, 1.0 - in.clip.y / scene.size.y * 2.0);
    let w = scene.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    let world = w.xyz / w.w;
    let decal = decals[in.index];
    let local = (decal.inv_model * vec4<f32>(world, 1.0)).xyz;
    if any(abs(local) > vec3<f32>(0.5)) {
        discard;
    }
    let mask = shape_mask(local.xz, u32(decal.info.x + 0.5), decal.info.y)
        * (1.0 - smoothstep(0.3, 0.5, abs(local.y)));
    let a = clamp(mask * decal.color.a, 0.0, 1.0);
    return vec4<f32>(mix(vec3<f32>(1.0), decal.color.rgb, a), 1.0);
}

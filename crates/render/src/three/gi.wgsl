// Éclairage global par sondes (phase 20).
//
// `fs_project` : projette les 6 faces capturées de chaque sonde (16×16, scène vue depuis la
// sonde) sur les harmoniques sphériques L1. Cible : texture SH (colonne = sonde, ligne =
// canal R, G, B ; texel = (c0, c1x, c1y, c1z)), puis deux lignes de profondeur libre : jusqu'où
// la sonde voit vers +X +Y +Z et vers −X −Y −Z (elle n'éclaire pas ce qui est derrière un mur). L'hystérésis vient de la constante de mélange.

struct ProjectParams {
    // x : première sonde du lot (colonne de la texture SH), y : côté d'une face capturée.
    first: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: ProjectParams;
@group(0) @binding(1) var capture_tex: texture_2d_array<f32>;
@group(0) @binding(2) var capture_depth: texture_depth_2d_array;

// Plans des captures (`cube_faces` dans renderer/draw.rs).
const GI_NEAR: f32 = 0.01;
const GI_FAR: f32 = 200.0;

struct FsIn {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_fullscreen(@builtin(vertex_index) index: u32) -> FsIn {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: FsIn;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

// (avant, droite, haut) de chaque face, ordre +X, −X, +Y, −Y, +Z, −Z (voir lighting.rs).
fn face_basis(face: u32) -> mat3x3<f32> {
    switch face {
        case 0u: { return mat3x3<f32>(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(0.0, 1.0, 0.0)); }
        case 1u: { return mat3x3<f32>(vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(0.0, 1.0, 0.0)); }
        case 2u: { return mat3x3<f32>(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, -1.0)); }
        case 3u: { return mat3x3<f32>(vec3<f32>(0.0, -1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 0.0, 1.0)); }
        case 4u: { return mat3x3<f32>(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)); }
        default: { return mat3x3<f32>(vec3<f32>(0.0, 0.0, -1.0), vec3<f32>(-1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0)); }
    }
}

// Plus grande distance, dans l'axe de la face, au centre de l'image : la distance d'un mur, même
// quand le sol ou un meuble cache une partie de la vue.
fn face_reach(layer: i32, size: u32) -> f32 {
    var reach = 0.0;
    for (var j = size / 4u; j < size - size / 4u; j++) {
        for (var i = size / 4u; i < size - size / 4u; i++) {
            let z = textureLoad(capture_depth, vec2<i32>(i32(i), i32(j)), layer, 0);
            reach = max(reach, GI_NEAR * GI_FAR / (GI_FAR - z * (GI_FAR - GI_NEAR)));
        }
    }
    return reach;
}

@fragment
fn fs_project(in: FsIn) -> @location(0) vec4<f32> {
    let column = u32(in.pos.x);
    let channel = u32(in.pos.y);
    let probe = column - params.first.x;
    let size = params.first.y;
    if channel >= 3u {
        let first = i32(probe * 6u + channel - 3u);
        return vec4<f32>(face_reach(first, size), face_reach(first + 2, size), face_reach(first + 4, size), 1.0);
    }
    let inv = 2.0 / f32(size);
    var c0 = 0.0;
    var c1 = vec3<f32>(0.0);
    var total = 0.0;
    for (var face = 0u; face < 6u; face++) {
        let basis = face_basis(face);
        let layer = i32(probe * 6u + face);
        for (var j = 0u; j < size; j++) {
            for (var i = 0u; i < size; i++) {
                let u = (f32(i) + 0.5) * inv - 1.0;
                let v = 1.0 - (f32(j) + 0.5) * inv;
                let d = basis[0] + basis[1] * u + basis[2] * v;
                let len2 = dot(d, d);
                // Angle solide du texel.
                let w = inv * inv / (len2 * sqrt(len2));
                let dir = d / sqrt(len2);
                let radiance = textureLoad(capture_tex, vec2<i32>(i32(i), i32(j)), layer, 0)[channel];
                c0 += radiance * 0.282095 * w;
                c1 += radiance * 0.488603 * dir * w;
                total += w;
            }
        }
    }
    // Normalisation : la somme des angles solides doit valoir 4π.
    let k = 4.0 * 3.14159265 / total;
    return vec4<f32>(c0 * k, c1 * k);
}

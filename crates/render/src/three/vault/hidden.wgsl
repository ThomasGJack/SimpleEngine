// Ciel caché : un point par rayon de la couche, 1 si le moindre pixel de l'écran qu'il couvre est
// encore au plan lointain, 0 si le décor les couvre tous.
//
// `DEPTH` et `SAMPLES` sont remplacés à l'assemblage : profondeur simple, ou à plusieurs
// échantillons par pixel (un seul qui laisse voir le ciel suffit).

// Début de l'uniforme de la couche (`air.wgsl`).
struct Vault {
    before_view_proj: mat4x4<f32>,
    before_eye: vec4<f32>,
    travel: vec4<f32>,
    sizes: vec4<f32>,
    block: vec4<f32>,
};

@group(0) @binding(0) var scene_depth: DEPTH;
@group(0) @binding(1) var<uniform> vault: Vault;

@vertex
fn vs_vault(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_hidden(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let screen = vec2<f32>(textureDimensions(scene_depth));
    let scale = vault.block.z / vault.sizes.xy * screen;
    let first = vec2<i32>(floor(floor(clip.xy) * scale));
    let last = min(vec2<i32>(ceil((floor(clip.xy) + 1.0) * scale)), vec2<i32>(screen));
    for (var y = first.y; y < last.y; y++) {
        for (var x = first.x; x < last.x; x++) {
            for (var s = 0; s < SAMPLES; s++) {
                if textureLoad(scene_depth, vec2<i32>(x, y), s) >= 1.0 {
                    return vec4<f32>(1.0);
                }
            }
        }
    }
    return vec4<f32>(0.0);
}

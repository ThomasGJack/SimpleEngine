// Ciel caché : un point par rayon de la couche, 1 si le moindre pixel de l'écran qu'il couvre est
// encore au plan lointain, 0 si le décor les couvre tous.
//
// `DEPTH` et `SAMPLES` sont remplacés à l'assemblage : profondeur simple, ou à plusieurs
// échantillons par pixel (un seul qui laisse voir le ciel suffit).

// Le même uniforme que dans `air.wgsl`.
struct Vault {
    before_view_proj: mat4x4<f32>,
    before_eye: vec4<f32>,
    travel: vec4<f32>,
    sizes: vec4<f32>,
    block: vec4<f32>,
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,
    anchor: vec4<f32>,
    water: vec4<f32>,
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

// Eau cachée : une petite image de l'écran, 1 où l'on voit peut-être de l'eau. Là où le décor est
// plus haut que l'eau la plus haute, il n'y en a pas devant lui. Un pixel sur seize suffit : une
// flaque manquée garde un reflet, refait moins souvent.
@fragment
fn fs_flooded(@builtin(position) clip: vec4<f32>) -> @location(0) vec4<f32> {
    let screen = vec2<f32>(textureDimensions(scene_depth));
    let scale = screen / vec2<f32>(FLOOD_WIDTH.0, FLOOD_HEIGHT.0);
    let first = vec2<i32>(floor(floor(clip.xy) * scale));
    let last = min(vec2<i32>(ceil((floor(clip.xy) + 1.0) * scale)), vec2<i32>(screen));
    for (var y = first.y; y < last.y; y += 4) {
        for (var x = first.x; x < last.x; x += 4) {
            let uv = (vec2<f32>(f32(x), f32(y)) + 0.5) / screen;
            let ndc = vec3<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, textureLoad(scene_depth, vec2<i32>(x, y), 0));
            let p = vault.inv_view_proj * vec4<f32>(ndc, 1.0);
            if p.y < vault.water.x * p.w {
                return vec4<f32>(1.0);
            }
        }
    }
    return vec4<f32>(0.0);
}

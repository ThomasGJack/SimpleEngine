// Copie de l'image et de sa profondeur avant de dessiner un liquide (phase 153).

@group(0) @binding(0) var color: texture_2d<f32>;
@group(0) @binding(1) var depth: texture_2d<f32>;

struct Copy {
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
};

@vertex
fn vs_copy(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_copy(@builtin(position) at: vec4<f32>) -> Copy {
    var out: Copy;
    out.color = textureLoad(color, vec2<i32>(at.xy), 0);
    out.depth = textureLoad(depth, vec2<i32>(at.xy), 0).r;
    return out;
}

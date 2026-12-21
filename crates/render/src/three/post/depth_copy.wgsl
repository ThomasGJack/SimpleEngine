// Copie de la profondeur multiéchantillonnée (MSAA) vers une texture R32Float simple.

@group(0) @binding(0) var depth_ms: texture_depth_multisampled_2d;

struct CopyIn {
    @builtin(position) pos: vec4<f32>,
};

@vertex
fn vs_copy(@builtin(vertex_index) index: u32) -> CopyIn {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: CopyIn;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return out;
}

@fragment
fn fs_copy(in: CopyIn) -> @location(0) vec4<f32> {
    return vec4<f32>(textureLoad(depth_ms, vec2<i32>(in.pos.xy), 0));
}

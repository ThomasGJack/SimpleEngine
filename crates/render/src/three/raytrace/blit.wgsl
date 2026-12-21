// Phase 24 : copie du path tracing vers l'image finale (tonemap Reinhard doux).
@group(0) @binding(0) var traced: texture_2d<f32>;

@vertex
fn vs_blit(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_blit(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let c = textureLoad(traced, vec2<i32>(pos.xy), 0).rgb;
    return vec4<f32>(c / (1.0 + c), 1.0);
}

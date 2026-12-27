// Profondeur la plus proche dans des carrés de pixels de plus en plus grands : un reflet qui ne peut
// rien rencontrer y est écarté d'un coup (`nothing_near`, liquid.wgsl).

@group(0) @binding(0) var finer: texture_2d<f32>;

@vertex
fn vs_nearest(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_nearest(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<i32>(textureDimensions(finer));
    // Un niveau sur deux : quatre points par côté, et ce qui reste de l'image au dernier carré.
    let from_ = 4 * vec2<i32>(at.xy);
    let to = select(from_ + 3, size - 1, from_ + 8 > size);
    var depth = 1.0;
    for (var y = from_.y; y <= to.y; y++) {
        for (var x = from_.x; x <= to.x; x++) {
            depth = min(depth, textureLoad(finer, vec2<i32>(x, y), 0).r);
        }
    }
    return vec4<f32>(depth, 0.0, 0.0, 0.0);
}

struct Corner {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn corner(@builtin(vertex_index) i: u32) -> Corner {
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return Corner(vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0), uv);
}

@group(0) @binding(0) var larger: texture_2d<f32>;

// Moyenne de quatre pixels du niveau au-dessus.
@fragment
fn reduce(corner: Corner) -> @location(0) vec4<f32> {
    let at = vec2<i32>(corner.position.xy) * 2;
    let last = vec2<i32>(textureDimensions(larger)) - 1;
    return 0.25 * (textureLoad(larger, min(at, last), 0)
        + textureLoad(larger, min(at + vec2<i32>(1, 0), last), 0)
        + textureLoad(larger, min(at + vec2<i32>(0, 1), last), 0)
        + textureLoad(larger, min(at + vec2<i32>(1, 1), last), 0));
}

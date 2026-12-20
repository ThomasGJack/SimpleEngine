// Niveau de mip suivant d'une face de la sonde de réflexion (phase 20).

@group(0) @binding(0) var down_src: texture_2d<f32>;
@group(0) @binding(1) var down_sampler: sampler;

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

@fragment
fn fs_downsample(in: FsIn) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(down_src));
    let a = textureSampleLevel(down_src, down_sampler, in.uv + texel * vec2<f32>(-0.5, -0.5), 0.0);
    let b = textureSampleLevel(down_src, down_sampler, in.uv + texel * vec2<f32>(0.5, -0.5), 0.0);
    let c = textureSampleLevel(down_src, down_sampler, in.uv + texel * vec2<f32>(-0.5, 0.5), 0.0);
    let d = textureSampleLevel(down_src, down_sampler, in.uv + texel * vec2<f32>(0.5, 0.5), 0.0);
    return (a + b + c + d) * 0.25;
}

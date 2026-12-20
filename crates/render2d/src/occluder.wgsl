// Masque des occulteurs 2D : 1 là où la lumière est bloquée.

struct Params {
    view_proj: mat4x4<f32>,
    ambient: vec4<f32>,
    counts: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;

struct VertexInput {
    @location(0) corner: vec2<f32>,
    @location(1) center: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) rotation: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> @builtin(position) vec4<f32> {
    let local = (in.corner - vec2<f32>(0.5, 0.5)) * in.size;
    let c = in.rotation.x;
    let s = in.rotation.y;
    let world = in.center + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    return params.view_proj * vec4<f32>(world, 0.0, 1.0);
}

@fragment
fn fs_main() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0, 0.0, 0.0, 1.0);
}

// Placé après `draw.wgsl`.

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
}

@group(0) @binding(0) var<uniform> shadow_pass: ShadowUniform;
@group(1) @binding(6) var<storage, read> seen_pieces: array<SeenPiece>;
@group(1) @binding(7) var<uniform> piece_look: PieceLook;

@vertex
fn vs_piece_shadow(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> @builtin(position) vec4<f32> {
    let p = piece_vertex(seen_pieces[index], piece_look, vertex);
    return shadow_pass.light_view_proj * vec4<f32>(p.place, 1.0);
}

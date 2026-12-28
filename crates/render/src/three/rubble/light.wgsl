// Placé après `pbr.wgsl` et `draw.wgsl`.

@group(2) @binding(6) var<storage, read> seen_pieces: array<SeenPiece>;
@group(2) @binding(7) var<uniform> piece_look: PieceLook;

@vertex
fn vs_piece(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> VertexOut {
    let p = piece_vertex(seen_pieces[index], piece_look, vertex);
    var out: VertexOut;
    out.clip = scene.view_proj * vec4<f32>(p.place, 1.0);
    out.world_pos = p.place;
    out.normal = p.normal;
    // La matière est posée à plat sur chaque face, à un endroit propre au morceau.
    let flat = select(select(p.own.xy, p.own.xz, p.face == 1u), p.own.yz, p.face == 0u);
    out.uv = flat / piece_look.corner.w + vec2<f32>(p.luck * 17.0, p.luck * 31.0);
    out.tint = vec4<f32>(vec3<f32>(0.86 + 0.2 * p.luck), 1.0);
    out.local_pos = p.own;
    out.material_index = 0u;
    out.unseen = 1u;
    return out;
}

@fragment
fn fs_piece(in: VertexOut) -> FragmentOut {
    return shade(in, true, textureSample(base_texture, base_sampler, in.uv), plain_detail());
}

// Entrées de `pbr.wgsl` qui tiennent la mémoire des ombres. La profondeur est testée avant elles : un
// shader qui écrit dans un tampon serait sinon exécuté aussi pour les pixels cachés.
@fragment @early_depth_test(force)
fn fs_main_noted(in: VertexOut, @builtin(front_facing) front: bool) -> FragmentOut {
    recall(in.world_pos, in.clip.xy, mat2x3<f32>(dpdx(in.world_pos), dpdy(in.world_pos)));
    let shaded = shade(in, front, textureSample(base_texture, base_sampler, in.uv), plain_detail());
    write_note(in.clip);
    return seen_by_rays(shaded, in.unseen);
}

@fragment @early_depth_test(force)
fn fs_detail_noted(in: DetailOut, @builtin(front_facing) front: bool) -> FragmentOut {
    recall(in.world_pos, in.clip.xy, mat2x3<f32>(dpdx(in.world_pos), dpdy(in.world_pos)));
    let hollow = relief_hollow(in, front);
    let shaded = shade(plain_vertex(in), front, detail_color(in, hollow), read_detail(in, front, hollow));
    write_note(in.clip);
    return seen_by_rays(shaded, in.unseen);
}

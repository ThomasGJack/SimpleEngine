// Profondeur de champ : rayon de flou (CoC) selon l'écart à la distance nette, échantillonnage
// en disque (angle d'or).

fn coc_px(depth: f32) -> f32 {
    if depth >= 1.0 {
        return post.dof.z;
    }
    let z = -view_pos(vec2<f32>(0.5), depth).z;
    let off = abs(z - post.dof.x) - post.dof.y * 0.5;
    return clamp(off / max(post.dof.y, 0.01), 0.0, 1.0) * post.dof.z;
}

@fragment
fn fs_dof(in: FsIn) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    let coc = coc_px(depth_at(in.uv));
    if coc < 0.5 {
        return center;
    }
    let texel = post.size.zw;
    var sum = center.rgb;
    var weight = 1.0;
    let count = 32;
    let rot = ign(in.pos.xy) * 6.2831853;
    for (var i = 0; i < count; i++) {
        let fi = f32(i) + 0.5;
        let r = sqrt(fi / f32(count)) * coc;
        let a = fi * 2.39996323 + rot;
        let uv = in.uv + vec2<f32>(cos(a), sin(a)) * r * texel;
        let sample_coc = coc_px(depth_at(uv));
        // Un échantillon net plus proche ne doit pas baver sur le flou de fond.
        let w = clamp(sample_coc - r + 1.0, 0.0, 1.0);
        sum += textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb * w;
        weight += w;
    }
    return vec4<f32>(sum / weight, center.a);
}

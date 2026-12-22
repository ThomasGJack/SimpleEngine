// Mise à l'échelle vers la cible (échelle de rendu) + netteté, puis conversion vers le format
// de la cible (décodage gamma si la cible est sRGB : le matériel réencode).

@fragment
fn fs_final(in: FsIn) -> @location(0) vec4<f32> {
    let src = textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0);
    var c = src.rgb;
    let s = post.misc.x;
    if s > 0.0 {
        let t = post.size.zw;
        let n = textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(0.0, -t.y), 0.0).rgb
            + textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(0.0, t.y), 0.0).rgb
            + textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(-t.x, 0.0), 0.0).rgb
            + textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(t.x, 0.0), 0.0).rgb;
        c = clamp(c + (c * 4.0 - n) * s * 0.25, vec3<f32>(0.0), vec3<f32>(post.jitter.w));
    }
    c = for_player(c);
    if post.misc.y > 0.5 {
        c = srgb_to_linear(c);
    }
    return vec4<f32>(c, select(1.0, src.a, post.misc.z > 0.5));
}

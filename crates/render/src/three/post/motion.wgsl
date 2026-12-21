// Flou de mouvement de la caméra : vitesse par reprojection, échantillons le long du vecteur.

@fragment
fn fs_motion(in: FsIn) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    if post.frame.w > 0.5 {
        return center;
    }
    let prev = previous_uv(in.uv, depth_at(in.uv));
    var velocity = (in.uv - prev) * post.motion.x;
    let len = length(velocity);
    let max_len = 0.04;
    if len > max_len {
        velocity *= max_len / len;
    }
    if length(velocity * post.size.xy) < 0.5 {
        return center;
    }
    let count = i32(post.motion.y);
    let offset = ign(in.pos.xy) - 0.5;
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < count; i++) {
        let t = (f32(i) + 0.5 + offset) / f32(count) - 0.5;
        sum += textureSampleLevel(src_tex, lin_sampler, in.uv + velocity * t, 0.0).rgb;
    }
    return vec4<f32>(sum / f32(count), center.a);
}

// Anticrénelage temporel : image courante (src) + historique reprojeté (aux1), écrêtage par
// le voisinage 3×3 pour éviter les traînées.

@fragment
fn fs_taa(in: FsIn) -> @location(0) vec4<f32> {
    let current = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    if post.frame.w > 0.5 {
        return current;
    }
    let texel = post.size.zw;
    var lo = current.rgb;
    var hi = current.rgb;
    var mean = vec3<f32>(0.0);
    var sq = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = textureSampleLevel(src_tex, point_sampler, in.uv + vec2<f32>(f32(x), f32(y)) * texel, 0.0).rgb;
            lo = min(lo, c);
            hi = max(hi, c);
            mean += c;
            sq += c * c;
        }
    }
    mean /= 9.0;
    let sigma = sqrt(max(sq / 9.0 - mean * mean, vec3<f32>(0.0)));
    lo = max(lo, mean - sigma * 1.25);
    hi = min(hi, mean + sigma * 1.25);

    let prev = previous_uv(in.uv, depth_at(in.uv));
    if any(prev < vec2<f32>(0.0)) || any(prev > vec2<f32>(1.0)) {
        return current;
    }
    let history = clamp(textureSampleLevel(aux1_tex, lin_sampler, prev, 0.0).rgb, lo, hi);
    // Moins d'historique quand le pixel bouge beaucoup (évite le flou de mouvement parasite).
    let motion = length((prev - in.uv) * post.size.xy);
    let blend = clamp(0.1 + motion * 0.02, 0.1, 0.5);
    return vec4<f32>(mix(history, current.rgb, blend), current.a);
}

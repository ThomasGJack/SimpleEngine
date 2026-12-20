// Exposition automatique : moyenne géométrique de la luminance (grille 16×16), adaptation
// progressive vers la valeur cible. Écrit log2(luminance moyenne) dans une texture 1×1.

@fragment
fn fs_exposure(in: FsIn) -> @location(0) vec4<f32> {
    var sum = 0.0;
    var weight = 0.0;
    for (var y = 0; y < 16; y++) {
        for (var x = 0; x < 16; x++) {
            let uv = (vec2<f32>(f32(x), f32(y)) + 0.5) / 16.0;
            // Le centre de l'image compte plus que les bords.
            let w = 1.0 - 0.6 * length(uv - 0.5);
            let l = luma(textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb);
            sum += log2(max(l, 1e-4)) * w;
            weight += w;
        }
    }
    let target_ev = clamp(sum / weight, post.exposure.z + log2(EXPOSURE_KEY), post.exposure.w + log2(EXPOSURE_KEY));
    if post.frame.w > 0.5 {
        return vec4<f32>(target_ev);
    }
    let previous = textureLoad(aux1_tex, vec2<i32>(0, 0), 0).r;
    let k = 1.0 - exp(-post.frame.y * post.exposure2.x);
    return vec4<f32>(mix(previous, target_ev, k));
}

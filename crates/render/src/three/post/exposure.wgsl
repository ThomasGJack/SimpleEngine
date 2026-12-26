// Exposition automatique : moyenne géométrique de la luminance (grille 16×16), adaptation
// progressive vers la valeur cible. Écrit log2(luminance moyenne) dans une texture 1×1.

// Phase 186 : part de la lumière moyenne `l` (cd/m²) que l'œil rend en gris moyen. Une pièce sombre
// reste plus sombre qu'un jardin (Krawczyk, Myszkowski et Seidel, 2005), ramené à `EXPOSURE_KEY`
// au soleil (5000 cd/m²).
fn eye_key(l: f32) -> f32 {
    let key = 1.03 - 2.0 / (2.0 + log2(l + 1.0) * 0.30103);
    return EXPOSURE_KEY * key / 0.679;
}

@fragment
fn fs_exposure(in: FsIn) -> @location(0) vec4<f32> {
    let eye = post.exposure2.x < 0.0;
    let floor_light = select(1e-4, 1e-6, eye);
    var sum = 0.0;
    var weight = 0.0;
    for (var y = 0; y < 16; y++) {
        for (var x = 0; x < 16; x++) {
            let uv = (vec2<f32>(f32(x), f32(y)) + 0.5) / 16.0;
            // Le centre de l'image compte plus que les bords.
            let w = 1.0 - 0.6 * length(uv - 0.5);
            let l = luma(textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb);
            sum += log2(max(l, floor_light)) * w;
            weight += w;
        }
    }
    var target_ev = clamp(sum / weight, post.exposure.z + log2(EXPOSURE_KEY), post.exposure.w + log2(EXPOSURE_KEY));
    if eye {
        target_ev += log2(EXPOSURE_KEY / eye_key(exp2(target_ev) * 100.0));
    }
    if post.frame.w > 0.5 {
        return vec4<f32>(target_ev);
    }
    let previous = textureLoad(aux1_tex, vec2<i32>(0, 0), 0).r;
    // L'œil s'habitue au noir bien plus lentement qu'à la lumière.
    let slower = select(1.0, 0.3, eye && target_ev < previous);
    let k = 1.0 - exp(-post.frame.y * abs(post.exposure2.x) * slower);
    return vec4<f32>(mix(previous, target_ev, k));
}

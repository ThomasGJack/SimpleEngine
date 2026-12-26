// Relief d'une surface mate (Oren-Nayar qui garde l'énergie, voir `brdf.wgsl`) : part de la lumière
// diffuse qui dépend du point de vue. À part, car le débruitage de la lumière s'en sert aussi.

// Part de lumière renvoyée sans rebond entre les creux, pour un relief de force `r`.
fn brdf_relief_albedo(cos_theta: f32, r: f32, simple: f32) -> f32 {
    let k = 1.0 - clamp(cos_theta, 0.0, 1.0);
    return simple * (1.0 + r * k * (0.0571085 + k * (0.4918819 + k * (-0.3321814 + k * 0.0714430))));
}

// Force, part simple et part des rebonds vue depuis `cos_theta`.
fn brdf_relief(cos_theta: f32, roughness: f32) -> vec3<f32> {
    let r = roughness * roughness;
    let simple = 1.0 / (1.0 + 0.2877934 * r);
    let average = simple * (1.0 + 0.0724882 * r);
    let left = 1.0 - brdf_relief_albedo(cos_theta, r, simple);
    return vec3<f32>(r, simple, left / max(1.0 - average, 1e-4));
}

// Diffus d'une surface à relief, rapporté à Lambert ; vaut 1 en moyenne dans toute direction.
fn brdf_relief_shape(relief: vec3<f32>, n_dot_v: f32, n_dot_l: f32, v_dot_l: f32) -> f32 {
    let s = v_dot_l - n_dot_v * n_dot_l;
    let t = select(1.0, max(max(n_dot_v, n_dot_l), 1e-4), s > 0.0);
    return relief.y * (1.0 + relief.x * s / t)
        + relief.z * (1.0 - brdf_relief_albedo(n_dot_l, relief.x, relief.y));
}

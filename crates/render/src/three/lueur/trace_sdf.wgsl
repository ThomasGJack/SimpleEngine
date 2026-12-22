// Phase 70 — Lueur : rayons logiciels (marche dans le champ de distance), sans RT matériel.

// L'émission est lue dans les voxels, avec la radiance des surfaces.
const EMISSION_IN_CACHE: f32 = 1.0;
const hit_emission: vec3<f32> = vec3<f32>(0.0);

fn lueur_trace(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    return lueur_march(origin, dir, max_t, steps);
}

// Le champ épaissi arrête tout de suite un rayon parti de la matière : rien de plus à vérifier.
fn lueur_trace_outside(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    return lueur_trace(origin, dir, max_t, steps);
}

fn lueur_shadow(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    return lueur_soft_visibility(origin, dir, max_t, steps);
}

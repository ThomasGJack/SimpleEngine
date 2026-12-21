// Phase 70 — Lueur : rayons logiciels (marche dans le champ de distance), sans RT matériel.

fn lueur_trace(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    return lueur_march(origin, dir, max_t, steps);
}

fn lueur_shadow(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    return lueur_soft_visibility(origin, dir, max_t, steps);
}

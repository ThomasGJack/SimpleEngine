// Phase 73 : balancement dû au vent, croissant avec la hauteur dans le modèle (le pied ne
// bouge pas). Même fonction pour le dessin matériel, logiciel, l'ombre et la résolution.
// Précédé de common.wgsl et de wind_map.wgsl.
fn wind_offset(p: Params, base: vec3<f32>, local_height: f32, scale: f32) -> vec3<f32> {
    if p.wind.x <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = max(local_height, 0.0) / max(p.wind.y, 0.01);
    let phase = dot(base.xz, vec2<f32>(0.11, 0.07)) - p.lod.w * 1.6;
    // Le vent local porte déjà les rafales (phase 158) ; l'arbre y ajoute son balancement.
    let sway = (0.8 + 0.15 * sin(phase) + 0.1 * sin(phase * 3.7 + local_height * 2.0))
        * h * h * p.wind.x * scale;
    let wind = wind_yield(wind_above(base.xz, p.screen.zw));
    return vec3<f32>(wind.x, 0.0, wind.y) * sway;
}

fn world_position(p: Params, m: mat4x4<f32>, local: vec3<f32>) -> vec3<f32> {
    let w = (m * vec4<f32>(local, 1.0)).xyz;
    return w + wind_offset(p, m[3].xyz, local.y, inst_scale(m));
}

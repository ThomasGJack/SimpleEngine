// Sol quadrillé de la vidéo : lignes tous les 1,2 m, plus larges tous les 6 m, sans texture.
// `part` : largeur d'un pixel au sol ; une ligne plus fine que lui pâlit au lieu de scintiller.
fn lines(at: vec2<f32>, every: f32, width: f32, part: vec2<f32>) -> f32 {
    let away = abs(fract(at / every + 0.5) - 0.5) * every;
    let wide = max(part, vec2<f32>(width)) * 0.5;
    let ink = (1.0 - smoothstep(wide - part * 0.5, wide + part * 0.5, away)) * min(vec2<f32>(1.0), width / part);
    return max(ink.x, ink.y);
}

fn surface(s: Surface) -> Surface {
    let along = dpdx(s.world_pos.xz);
    let across = dpdy(s.world_pos.xz);
    let part = max(abs(along) + abs(across), vec2<f32>(0.0001));
    // Plus le regard rase le sol, plus il se fond dans l'horizon.
    let a = length(along);
    let b = length(across);
    let graze = max(a, b) / max(min(a, b), 0.00001);
    let fade = smoothstep(6.0, 70.0, graze);
    let fine = lines(s.world_pos.xz, 1.2, 0.028, part);
    let large = lines(s.world_pos.xz, 6.0, 0.08, part);
    var color = mix(vec3<f32>(0.185, 0.19, 0.185), vec3<f32>(0.36, 0.365, 0.36), fine);
    color = mix(color, vec3<f32>(0.56, 0.57, 0.56), large);
    var o = s;
    o.base_color = vec4<f32>(color * (1.0 - fade), 1.0);
    o.emissive = vec3<f32>(0.345, 0.385, 0.385) * fade;
    o.roughness = 0.85;
    o.metallic = 0.0;
    return o;
}

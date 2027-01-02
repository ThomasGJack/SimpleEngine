// Phase 121 — lumière renvoyée par une surface sous un panneau ou un tube : diffus exact et reflet
// intégré sur toute la lampe. Demande `brdf.wgsl`, `falloff.wgsl` et `lamp.wgsl`.

// Table de `lamp_lobe.rs`, après les formes et les profils.
const LAMP_LOBES_AT: u32 = 81920u;
const LAMP_LOBE_SIZE: u32 = 24u;

struct LampLobe {
    // Matrice qui ramène le lobe GGX à un simple cosinus : [[x, 0, y], [0, z, 0], [w, 0, 1]].
    inverse: vec4<f32>,
    // Part du lobe étalée comme un diffus (longues queues de GGX).
    tail: f32,
};

fn lamp_lobe_cell(i: u32) -> LampLobe {
    let b = LAMP_LOBES_AT + i * 5u;
    var c: LampLobe;
    c.inverse = vec4<f32>(lamp_word(b), lamp_word(b + 1u), lamp_word(b + 2u), lamp_word(b + 3u));
    c.tail = lamp_word(b + 4u);
    return c;
}

fn lamp_lobe_mix(a: LampLobe, b: LampLobe, t: f32) -> LampLobe {
    return LampLobe(mix(a.inverse, b.inverse, t), mix(a.tail, b.tail, t));
}

// Lobe GGX vu sous cet angle.
fn lamp_lobe(n_dot_v: f32, roughness: f32) -> LampLobe {
    let last = f32(LAMP_LOBE_SIZE - 1u);
    let x = sqrt(clamp(1.0 - n_dot_v, 0.0, 1.0)) * last;
    let y = (clamp(roughness, BRDF_MIN_ROUGHNESS, 1.0) - BRDF_MIN_ROUGHNESS) / (1.0 - BRDF_MIN_ROUGHNESS) * last;
    let i = min(u32(x), LAMP_LOBE_SIZE - 2u);
    let j = min(u32(y), LAMP_LOBE_SIZE - 2u);
    let k = j * LAMP_LOBE_SIZE + i;
    let fx = x - f32(i);
    let a = lamp_lobe_mix(lamp_lobe_cell(k), lamp_lobe_cell(k + 1u), fx);
    let b = lamp_lobe_mix(lamp_lobe_cell(k + LAMP_LOBE_SIZE), lamp_lobe_cell(k + LAMP_LOBE_SIZE + 1u), fx);
    return lamp_lobe_mix(a, b, y - f32(j));
}

// Lumière directe d'un panneau ou d'un tube : `color` est son intensité de face.
fn lamp_area_light(s: LampShape, center: vec3<f32>, color: vec3<f32>, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView) -> BrdfParts {
    var out: BrdfParts;
    let c = center - p;
    let e = lamp_area_irradiance(s, center, p, n);
    if e <= 0.0 {
        return out;
    }
    // Relief de la matière : celui de la direction du centre de la lampe.
    let to = normalize(c);
    let relief = brdf_relief_shape(m.relief, m.n_dot_v, max(dot(n, to), 0.05), dot(v, to));
    out.diffuse = m.diffuse_albedo * color * (e / LAMP_PI * relief);
    // Un tube se voit comme une bande de sa largeur, tournée vers le point éclairé.
    var seen = s;
    if s.kind == LAMP_TUBE {
        seen.up = normalize(cross(s.side, c)) * s.radius;
    }
    let area = 4.0 * length(seen.side) * length(seen.up);
    // Repère de la surface, x du côté de l'œil.
    let flat = v - n * dot(n, v);
    let t = normalize(select(cross(n, select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9)), flat, dot(flat, flat) > 1e-8));
    let b = cross(n, t);
    let lobe = lamp_lobe(m.n_dot_v, m.roughness);
    let k = lobe.inverse;
    var corners = lamp_panel_corners(seen, c);
    for (var i = 0u; i < 4u; i++) {
        let q = vec3<f32>(dot(corners[i], t), dot(corners[i], b), dot(corners[i], n));
        corners[i] = vec3<f32>(k.x * q.x + k.y * q.z, k.z * q.y, k.w * q.x + q.z);
    }
    let sharp = lamp_polygon_factor(corners, vec3<f32>(0.0, 0.0, 1.0)) / area;
    out.specular = m.specular_albedo * color * brdf_polish * mix(sharp, e / LAMP_PI, lobe.tail);
    return out;
}

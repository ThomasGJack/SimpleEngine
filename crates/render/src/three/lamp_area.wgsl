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

// Lobe du dernier matériau demandé : toutes les lampes d'un pixel ont le même.
var<private> lamp_lobe_kept: LampLobe;
var<private> lamp_lobe_of: vec2<f32> = vec2<f32>(-1.0);

fn lamp_lobe_of_pixel(n_dot_v: f32, roughness: f32) -> LampLobe {
    let of_material = vec2<f32>(n_dot_v, roughness);
    if any(of_material != lamp_lobe_of) {
        lamp_lobe_kept = lamp_lobe(n_dot_v, roughness);
        lamp_lobe_of = of_material;
    }
    return lamp_lobe_kept;
}

// Distance, en tailles de panneau, à partir de laquelle il compte comme un point.
const LAMP_FAR: f32 = 10.0;

// `lamp_polygon_factor` du panneau de centre `c`, de demi-côtés `side` et `up`. Loin et bien au-dessus
// de l'horizon, toute sa surface se voit sous le même angle : son centre suffit, à 1 % près.
fn lamp_quad_factor(c: vec3<f32>, side: vec3<f32>, up: vec3<f32>, n: vec3<f32>) -> f32 {
    let size2 = dot(side, side) + dot(up, up);
    let d2 = dot(c, c);
    let h = dot(c, n);
    if d2 > LAMP_FAR * LAMP_FAR * size2 && h * h > 4.0 * size2 {
        return select(0.0, 4.0 * abs(dot(c, cross(side, up))) * h / (LAMP_PI * d2 * d2), h > 0.0);
    }
    return lamp_polygon_factor(
        array<vec3<f32>, 4>(c - side - up, c + side - up, c + side + up, c - side + up), n,
    );
}

// Lumière directe d'un panneau ou d'un tube : `color` est son intensité de face.
fn lamp_area_light(s: LampShape, center: vec3<f32>, color: vec3<f32>, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView) -> BrdfParts {
    var out: BrdfParts;
    let c = center - p;
    // Derrière le panneau : rien.
    if s.kind == LAMP_PANEL && dot(c, s.axis) >= 0.0 {
        return out;
    }
    var e = 0.0;
    if s.kind == LAMP_PANEL {
        e = lamp_quad_factor(c, s.side, s.up, n) * LAMP_PI / max(4.0 * length(s.side) * length(s.up), 1e-8);
    } else {
        e = lamp_tube_irradiance(s, center, p, n);
    }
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
    let lobe = lamp_lobe_of_pixel(m.n_dot_v, m.roughness);
    let k = lobe.inverse;
    // Repère de la surface puis lobe ramené au cosinus.
    let to_lobe = mat3x3<f32>(vec3<f32>(k.x, 0.0, k.w), vec3<f32>(0.0, k.z, 0.0), vec3<f32>(k.y, 0.0, 1.0))
        * transpose(mat3x3<f32>(t, b, n));
    let sharp = lamp_quad_factor(to_lobe * c, to_lobe * seen.side, to_lobe * seen.up, vec3<f32>(0.0, 0.0, 1.0)) / area;
    out.specular = m.specular_albedo * color * mix(sharp, e / LAMP_PI, lobe.tail);
    return out;
}

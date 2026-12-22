// Phase 121 — lampes : projecteurs, panneaux, tubes et profils mesurés (IES), les mêmes formules
// pour tous les rendus. Le fichier qui l'inclut fournit `fn lamp_word(i: u32) -> f32` (formes, puis
// profils, écrits par `lamp.rs`), et `falloff.wgsl`.

const LAMP_POINT: u32 = 0u;
const LAMP_SPOT: u32 = 1u;
const LAMP_PANEL: u32 = 2u;
const LAMP_TUBE: u32 = 3u;
const LAMP_WORDS: u32 = 12u;
const LAMP_PROFILE_ROWS: u32 = 16u;
const LAMP_PROFILE_STEPS: u32 = 64u;
const LAMP_PI: f32 = 3.14159265;

struct LampShape {
    kind: u32,
    // Direction éclairée (projecteur, panneau) ou axe du tube.
    axis: vec3<f32>,
    // Demi-largeur du panneau, demi-longueur du tube, ou repère horizontal du profil.
    side: vec3<f32>,
    // Demi-hauteur du panneau (perpendiculaire à `side`), nulle sinon.
    up: vec3<f32>,
    cos_inner: f32,
    cos_outer: f32,
    // Premier mot du profil + 1 ; 0 : sans profil.
    profile: u32,
    // Rayon du tube ou de l'ampoule (m).
    radius: f32,
    // Les reflets tracés montrent cette lampe (`lamp_seen_share`).
    seen: bool,
};

// Forme n° `index` (à partir de 1 ; 0 : ampoule qui éclaire partout pareil).
fn lamp_shape(index: u32) -> LampShape {
    var s: LampShape;
    s.radius = LIGHT_MIN_RADIUS;
    if index == 0u {
        return s;
    }
    let b = (index - 1u) * LAMP_WORDS;
    s.axis = vec3<f32>(lamp_word(b), lamp_word(b + 1u), lamp_word(b + 2u));
    let kind = u32(lamp_word(b + 3u) + 0.5);
    s.kind = kind & 7u;
    s.seen = kind >= 8u;
    s.side = vec3<f32>(lamp_word(b + 4u), lamp_word(b + 5u), lamp_word(b + 6u));
    s.up = cross(s.axis, normalize(s.side)) * lamp_word(b + 7u);
    s.cos_inner = lamp_word(b + 8u);
    s.cos_outer = lamp_word(b + 9u);
    s.profile = u32(lamp_word(b + 10u) + 0.5);
    s.radius = lamp_word(b + 11u);
    return s;
}

// Intensité mesurée dans la direction `dir`, de 0 à 1 (1 : la plus forte du luminaire).
fn lamp_profile(s: LampShape, dir: vec3<f32>) -> f32 {
    let down = clamp(dot(dir, s.axis), -1.0, 1.0);
    let front = normalize(s.side);
    let turn = atan2(dot(dir, cross(s.axis, front)), dot(dir, front)) / (2.0 * LAMP_PI);
    let x = acos(down) / LAMP_PI * f32(LAMP_PROFILE_STEPS - 1u);
    let y = fract(turn + 1.0) * f32(LAMP_PROFILE_ROWS);
    let i = min(u32(x), LAMP_PROFILE_STEPS - 2u);
    let j = u32(y) % LAMP_PROFILE_ROWS;
    let a = s.profile - 1u + j * LAMP_PROFILE_STEPS + i;
    let b = s.profile - 1u + ((j + 1u) % LAMP_PROFILE_ROWS) * LAMP_PROFILE_STEPS + i;
    let f = x - f32(i);
    return mix(mix(lamp_word(a), lamp_word(a + 1u), f), mix(lamp_word(b), lamp_word(b + 1u), f), fract(y));
}

// Part de l'intensité de la lampe envoyée dans la direction `dir` (unitaire, partant d'elle), vue
// d'assez loin pour qu'elle paraisse un point.
fn lamp_beam(s: LampShape, dir: vec3<f32>) -> f32 {
    var beam = 1.0;
    switch s.kind {
        case 1u: {
            let edge = clamp((dot(dir, s.axis) - s.cos_outer) / max(s.cos_inner - s.cos_outer, 1e-4), 0.0, 1.0);
            beam = edge * edge * (3.0 - 2.0 * edge);
        }
        case 2u: { beam = max(dot(dir, s.axis), 0.0); }
        case 3u: {
            let along = dot(dir, s.axis);
            beam = sqrt(max(1.0 - along * along, 0.0));
        }
        default: {}
    }
    if s.profile > 0u && beam > 0.0 {
        beam *= lamp_profile(s, dir);
    }
    return beam;
}

fn lamp_window(dist2: f32, range: f32) -> f32 {
    let r2 = dist2 / max(range * range, 1e-8);
    let window = clamp(1.0 - r2 * r2, 0.0, 1.0);
    return window * window;
}

// Un point de la lampe tiré au hasard (`u` : deux nombres de 0 à 1), pour des ombres à bord doux.
fn lamp_surface_point(s: LampShape, center: vec3<f32>, toward: vec3<f32>, u: vec2<f32>) -> vec3<f32> {
    if s.kind == LAMP_PANEL {
        return center + s.side * (2.0 * u.x - 1.0) + s.up * (2.0 * u.y - 1.0);
    }
    var p = center;
    if s.kind == LAMP_TUBE {
        p += s.side * (2.0 * u.x - 1.0);
    }
    // Disque face au point éclairé.
    let n = normalize(toward);
    let t = normalize(cross(n, select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9)));
    let r = s.radius * sqrt(fract(u.y * 7.0 + u.x));
    let a = 2.0 * LAMP_PI * u.y;
    return p + (t * cos(a) + cross(n, t) * sin(a)) * r;
}

// --- Panneaux et tubes : éclairement exact d'une surface mate ------------------------------

// Arête d'un polygone vu depuis l'origine : sa part de la formule de Lambert (1760).
fn lamp_edge(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    let c = cross(a, b);
    let len = length(c);
    // Angle précis même entre deux directions presque égales.
    return c * select(atan2(len, dot(a, b)) / max(len, 1e-12), 1.0, len < 1e-7);
}

// Part de l'hémisphère de `n` couverte par un quadrilatère vu depuis l'origine (0 à 1), pondérée
// par le cosinus : il est coupé à l'horizon de la surface.
fn lamp_polygon_factor(corners: array<vec3<f32>, 4>, n: vec3<f32>) -> f32 {
    var sum = 0.0;
    // Arête qui referme le polygone coupé, le long de l'horizon.
    var enters = vec3<f32>(0.0);
    var leaves = vec3<f32>(0.0);
    for (var i = 0u; i < 4u; i++) {
        let a = corners[i];
        let b = corners[(i + 1u) % 4u];
        let ha = dot(a, n);
        let hb = dot(b, n);
        if ha < 0.0 && hb < 0.0 {
            continue;
        }
        var from_point = a;
        var to_point = b;
        if ha < 0.0 {
            from_point = mix(a, b, ha / (ha - hb));
            enters = normalize(from_point);
        }
        if hb < 0.0 {
            to_point = mix(a, b, ha / (ha - hb));
            leaves = normalize(to_point);
        }
        from_point = normalize(from_point);
        to_point = normalize(to_point);
        sum += dot(lamp_edge(from_point, to_point), n);
    }
    if dot(enters, enters) > 0.0 {
        sum += dot(lamp_edge(leaves, enters), n);
    }
    return abs(sum) / (2.0 * LAMP_PI);
}

fn lamp_panel_corners(s: LampShape, c: vec3<f32>) -> array<vec3<f32>, 4> {
    return array<vec3<f32>, 4>(
        c - s.side - s.up, c + s.side - s.up, c + s.side + s.up, c - s.side + s.up,
    );
}

fn lamp_panel_factor(s: LampShape, center: vec3<f32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let c = center - p;
    if dot(c, s.axis) >= 0.0 {
        return 0.0;
    }
    return lamp_polygon_factor(lamp_panel_corners(s, c), n);
}

fn lamp_line_part(d: f32, l: f32) -> vec2<f32> {
    let r2 = d * d + l * l;
    return vec2<f32>(l / (d * r2) + atan(l / d) / (d * d), l * l / (d * r2));
}

// Éclairement d'un tube fin d'intensité 1 (mesurée perpendiculairement à son axe).
fn lamp_tube_irradiance(s: LampShape, center: vec3<f32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    var a = center - s.side - p;
    var b = center + s.side - p;
    let ha = dot(a, n);
    let hb = dot(b, n);
    if ha <= 0.0 && hb <= 0.0 {
        return 0.0;
    }
    if ha < 0.0 {
        a = mix(a, b, ha / (ha - hb));
    } else if hb < 0.0 {
        b = mix(a, b, ha / (ha - hb));
    }
    let along = s.axis;
    let l1 = dot(a, along);
    let l2 = dot(b, along);
    let foot = a - along * l1;
    let d = max(length(foot), s.radius);
    let part = lamp_line_part(d, l2) - lamp_line_part(d, l1);
    let e = 0.5 * (part.x * dot(foot, n) + part.y * dot(along, n));
    return max(e, 0.0) / (2.0 * length(s.side));
}

// Éclairement (÷ intensité de face) d'une surface de normale `n` par un panneau ou un tube.
fn lamp_area_irradiance(s: LampShape, center: vec3<f32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    if s.kind == LAMP_PANEL {
        let area = 4.0 * length(s.side) * length(s.up);
        return lamp_panel_factor(s, center, p, n) * LAMP_PI / max(area, 1e-8);
    }
    return lamp_tube_irradiance(s, center, p, n);
}

// Éclairement d'une surface de normale `n` par la lampe n° `index`, sans ombre.
fn lamp_irradiance(index: u32, pos_range: vec4<f32>, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let to = pos_range.xyz - p;
    let dist2 = dot(to, to);
    if dist2 >= pos_range.w * pos_range.w {
        return 0.0;
    }
    if index > 0u {
        let s = lamp_shape(index);
        if s.kind >= LAMP_PANEL {
            return lamp_area_irradiance(s, pos_range.xyz, p, n) * lamp_window(dist2, pos_range.w);
        }
        let l = to / max(sqrt(dist2), 1e-4);
        return light_falloff(dist2, pos_range.w) * max(dot(n, l), 0.0) * lamp_beam(s, -l);
    }
    return light_falloff(dist2, pos_range.w) * max(dot(n, to), 0.0) / max(sqrt(dist2), 1e-4);
}

// Part du reflet d'une lampe visible (panneau, tube) montrée par un rayon plutôt que calculée :
// les surfaces lisses la voient nette, les mates n'en ont pas le bruit.
fn lamp_seen_share(roughness: f32) -> f32 {
    return 1.0 - smoothstep(0.3, 0.45, roughness);
}

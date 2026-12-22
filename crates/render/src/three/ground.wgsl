// Grain des sols vus de près : une image étirée sur tout un terrain (un pixel pour 0,4 à 1 m) ne
// montre rien sous les roues ou les pieds. Bruit calculé en mètres dans le repère du modèle,
// sans image ; chaque taille de grain disparaît avant d'être plus fine que le pixel.

fn ground_hash(c: vec3<i32>) -> f32 {
    let q = bitcast<vec3<u32>>(c) * vec3<u32>(1597334677u, 3812015801u, 2798796415u);
    let h = (q.x ^ q.y ^ q.z) * 1597334677u;
    return f32(h >> 8u) / 16777215.0 * 2.0 - 1.0;
}

// Bruit de valeur (−1 à 1) en x, sa pente en yzw.
fn ground_noise(p: vec3<f32>) -> vec4<f32> {
    let cell = floor(p);
    let i = vec3<i32>(cell);
    let f = p - cell;
    let u = f * f * (3.0 - 2.0 * f);
    let du = 6.0 * f * (1.0 - f);
    let a = ground_hash(i);
    let b = ground_hash(i + vec3<i32>(1, 0, 0));
    let c = ground_hash(i + vec3<i32>(0, 1, 0));
    let d = ground_hash(i + vec3<i32>(1, 1, 0));
    let e = ground_hash(i + vec3<i32>(0, 0, 1));
    let g = ground_hash(i + vec3<i32>(1, 0, 1));
    let h = ground_hash(i + vec3<i32>(0, 1, 1));
    let k = ground_hash(i + vec3<i32>(1, 1, 1));
    let near = mix(vec2<f32>(a, c), vec2<f32>(b, d), u.x);
    let far = mix(vec2<f32>(e, h), vec2<f32>(g, k), u.x);
    let low = mix(near.x, near.y, u.y);
    let high = mix(far.x, far.y, u.y);
    let sx = mix(mix(b - a, d - c, u.y), mix(g - e, k - h, u.y), u.z);
    let sy = mix(near.y - near.x, far.y - far.x, u.z);
    return vec4<f32>(mix(low, high, u.z), vec3<f32>(sx, sy, high - low) * du);
}

struct GroundGrain {
    // Clair ou sombre, −1 à 1, moyenne nulle.
    tone: f32,
    // Pente du relief, dans le repère du modèle.
    slope: vec3<f32>,
};

// `p` : place sur le modèle (m). `pixel` : taille du pixel sur le sol (m). `coarsest` : plus gros
// grain (m).
fn ground_grain(p: vec3<f32>, pixel: f32, coarsest: f32) -> GroundGrain {
    var out = GroundGrain(0.0, vec3<f32>(0.0));
    var size = coarsest;
    // Les grandes taches restent discrètes, le grain fin domine.
    var weight = 0.2;
    var q = p;
    for (var i = 0; i < 4; i++) {
        let seen = 1.0 - smoothstep(0.2, 0.45, pixel / size);
        if seen <= 0.0 {
            break;
        }
        let n = ground_noise(q / size);
        out.tone += weight * seen * n.x;
        out.slope += weight * seen * n.yzw;
        size *= 0.31;
        weight = min(weight * 1.7, 0.5);
        // Les tailles ne s'alignent pas entre elles.
        q = vec3<f32>(0.8 * q.x - 0.6 * q.z, q.y + 0.37, 0.6 * q.x + 0.8 * q.z);
    }
    out.tone = clamp(out.tone, -1.0, 1.0);
    return out;
}

// Couleur et normale du sol avec son grain. `strength` : 1 pour la terre et l'herbe, moins
// pour une route.
fn grained_ground(s: ptr<function, Surface>, p: vec3<f32>, footprint: mat2x3<f32>, strength: f32) {
    // Un pixel vu en biais est long et étroit : entre sa longueur, trop floue, et sa largeur, qui
    // scintille.
    let w = length(footprint[0]);
    let h = length(footprint[1]);
    let pixel = max(sqrt(w * h), 0.45 * max(w, h));
    // Une route n'a que des gravillons, un pré a aussi des touffes.
    let grain = ground_grain(p, pixel, select(0.9, 0.12, strength < 0.5));
    let c = (*s).base_color.rgb;
    // Une herbe claire tire vers le jaune, une herbe à l'ombre vers le vert sombre.
    let green = clamp((c.g - max(c.r, c.b)) / max(c.g, 1e-4) * 3.0, 0.0, 1.0);
    let hue = mix(vec3<f32>(1.0), vec3<f32>(1.25, 1.0, 0.75), green * max(grain.tone, 0.0));
    let tone = 1.0 + 0.6 * strength * grain.tone;
    (*s).base_color = vec4<f32>(c * hue * tone, (*s).base_color.a);
    let n = (*s).normal;
    let slope = grain.slope * 0.3 * strength;
    (*s).normal = normalize(n - (slope - n * dot(slope, n)));
}

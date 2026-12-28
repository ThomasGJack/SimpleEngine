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

// Bruit à pentes (−1 à 1 environ) en x, sa pente en yzw : moins de carrés que `ground_noise`.
fn rock_noise(p: vec3<f32>) -> vec4<f32> {
    let cell = floor(p);
    let f = p - cell;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let du = 30.0 * f * f * (f * (f - 2.0) + 1.0);
    let c = bitcast<vec3<u32>>(vec3<i32>(cell));
    let k = vec3<u32>(1597334677u, 3812015801u, 2798796415u);
    let lo = c * k;
    let hi = lo + k;
    let a = rock_corner(lo.x ^ lo.y ^ lo.z, f);
    let b = rock_corner(hi.x ^ lo.y ^ lo.z, f - vec3<f32>(1.0, 0.0, 0.0));
    let d = rock_corner(lo.x ^ hi.y ^ lo.z, f - vec3<f32>(0.0, 1.0, 0.0));
    let e = rock_corner(hi.x ^ hi.y ^ lo.z, f - vec3<f32>(1.0, 1.0, 0.0));
    let g = rock_corner(lo.x ^ lo.y ^ hi.z, f - vec3<f32>(0.0, 0.0, 1.0));
    let h = rock_corner(hi.x ^ lo.y ^ hi.z, f - vec3<f32>(1.0, 0.0, 1.0));
    let i = rock_corner(lo.x ^ hi.y ^ hi.z, f - vec3<f32>(0.0, 1.0, 1.0));
    let j = rock_corner(hi.x ^ hi.y ^ hi.z, f - vec3<f32>(1.0, 1.0, 1.0));
    let low = mix(mix(a, b, u.x), mix(d, e, u.x), u.y);
    let high = mix(mix(g, h, u.x), mix(i, j, u.x), u.y);
    let all = mix(low, high, u.z);
    let sx = mix(mix(b.x - a.x, e.x - d.x, u.y), mix(h.x - g.x, j.x - i.x, u.y), u.z);
    let sy = mix(mix(d.x, e.x, u.x) - mix(a.x, b.x, u.x), mix(i.x, j.x, u.x) - mix(g.x, h.x, u.x), u.z);
    return vec4<f32>(all.x, all.yzw + vec3<f32>(sx, sy, high.x - low.x) * du) * 1.5;
}

// Ce qu'un coin de case apporte : sa pente tirée au sort, et sa valeur en `f`.
fn rock_corner(mixed: u32, f: vec3<f32>) -> vec4<f32> {
    let h = (mixed ^ (mixed >> 15u)) * 1597334677u;
    let g = vec3<f32>(vec3<u32>(h >> 22u, h >> 12u, h >> 2u) & vec3<u32>(1023u)) / 511.5 - 1.0;
    return vec4<f32>(dot(g, f), g);
}

// Part encore visible d'un détail large de `size` mètres, un pixel couvrant `pixel` mètres.
fn rock_seen(pixel: f32, size: f32) -> f32 {
    return 1.0 - smoothstep(0.25, 0.55, pixel / size);
}

// Roche vue de près : cassures, éclats, lits et grains, calculés en mètres. `bed` : hauteur dans
// l'empilement des couches (m), puis part feuilletée (0 : roche massive à cristaux, 1 : feuillets).
fn rough_rock(s: ptr<function, Surface>, p: vec3<f32>, footprint: mat2x3<f32>, bed: vec2<f32>) {
    let w = length(footprint[0]);
    let h = length(footprint[1]);
    let pixel = max(sqrt(w * h), 0.45 * max(w, h));
    let n = (*s).normal;
    var hollow = 0.0;

    // Grandes taches.
    let large = rock_noise(p / 1.3);
    var tone = 0.10 * large.x;
    var slope = 0.15 * large.yzw;

    // Éclats : arêtes vives entre des creux, allongées le long des lits.
    let squash = vec3<f32>(1.0, 1.0 + bed.y, 1.0);
    let turned = vec3<f32>(0.8 * p.x - 0.6 * p.z, p.y, 0.6 * p.x + 0.8 * p.z) * squash;
    var size = 0.31;
    var chip = 0.0;
    // Une paroi a des endroits lisses et d'autres éclatés : partout pareil, elle ferait papier peint.
    let broken = 0.45 + 0.6 * smoothstep(-0.35, 0.45, large.x);
    // Sans le grain qui les casse, des arêtes vives feraient des écailles : de loin, des bosses.
    let crisp = rock_seen(pixel, 0.03);
    let steep = mix(0.2, 0.45, crisp);
    let gentle = mix(-0.2, -0.28, crisp);
    for (var i = 0; i < 2; i++) {
        let seen = broken * rock_seen(1.7 * pixel, size);
        if seen <= 0.0 {
            break;
        }
        let c = rock_noise(turned / size + 7.3);
        let g = vec3<f32>(0.8 * c.y + 0.6 * c.w, c.z, -0.6 * c.y + 0.8 * c.w);
        tone += seen * 0.18 * c.x;
        // Un versant raide, l'autre doux : un éclat parti, pas une bosse.
        slope += seen * select(steep, gentle, c.x > 0.0) * g;
        chip += c.x * size;
        size *= 0.29;
    }

    // Grain : du gravillon au grain de sable. Le plus fin compte autant que le gros.
    size = 0.03;
    var speck = 0.0;
    var jag = 0.0;
    for (var i = 0; i < 4; i++) {
        let seen = rock_seen(pixel, size);
        if seen <= 0.0 {
            break;
        }
        let c = rock_noise(p / size + 3.1 * f32(i));
        tone += seen * 0.24 * c.x;
        slope += seen * 0.34 * c.yzw;
        jag += c.x * size;
        if i == 2 {
            // Cristaux clairs et sombres d'une roche massive, de quelques millimètres.
            speck = seen * (smoothstep(0.1, 0.4, c.x) * 0.2 - smoothstep(0.25, 0.45, -c.x) * 0.38);
        }
        if i == 1 {
            // Petits trous d'une roche en lits.
            hollow += seen * bed.y * 0.5 * broken * smoothstep(0.52, 0.66, -c.x);
        }
        size *= 0.42;
    }
    let luma = dot((*s).base_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    tone += speck * (1.0 - bed.y) * smoothstep(0.02, 0.2, luma);

    // Joints : deux familles de fissures presque droites et presque debout, ouvertes par endroits.
    if pixel < 0.1 {
        for (var i = 0; i < 2; i++) {
            let toward = select(vec3<f32>(0.92, 0.14, 0.366), vec3<f32>(-0.36, 0.1, 0.928), i == 1);
            let t = dot(p, toward) + 0.12 * large.x + 0.12 * chip + 0.3 * jag;
            let k = floor(t / 0.8);
            let place = (k + 0.5 + 0.35 * ground_hash(vec3<i32>(i32(k), i, 53))) * 0.8;
            let away = abs(t - place);
            let gap = 0.007 * smoothstep(-0.02, 0.4, large[i + 1] * 0.35 + 0.4 * ground_hash(vec3<i32>(i32(k), i, 71)));
            let line = max(gap, pixel);
            let share = min(gap / line, 1.0) * sqrt(max(1.0 - pow(dot(n, toward), 2.0), 0.0));
            hollow += share * (1.0 - smoothstep(0.3 * line, line, away));
            // Bords cassés, un peu rentrants.
            slope -= 0.9 * share * sign(t - place) * toward * (1.0 - smoothstep(line, 4.0 * line, away));
        }
    }

    // Lits : chaque dépôt a sa teinte, et certains joints se creusent. Rien sur le dessus d'un banc.
    let across = bed.y * (1.0 - n.y * n.y);
    if across > 0.01 {
        let at = bed.x + 0.06 * large.x + 0.1 * chip + 0.3 * jag;
        var thick = 0.23;
        for (var i = 0; i < 2; i++) {
            let seen = rock_seen(pixel, thick);
            if seen <= 0.0 {
                break;
            }
            let k = floor(at / thick);
            let here = ground_hash(vec3<i32>(i32(k), i, 11));
            tone += seen * across * 0.10 * here;
            let up = at - k * thick;
            let gap = thick * 0.09 * max(ground_hash(vec3<i32>(i32(k), i, 29)) + 0.5 * large.w, 0.0);
            let line = max(gap, pixel);
            let share = across * min(gap / line, 1.0);
            hollow += 0.8 * share * (1.0 - smoothstep(0.3 * line, line, up));
            // Le bas d'un banc rentre, son dessus dépasse.
            slope.y += across * seen * 0.45 * here * (1.0 - smoothstep(0.0, 0.4 * thick, up));
            thick *= 0.23;
        }
    }

    let dark = 1.0 - 0.65 * clamp(hollow, 0.0, 1.0);
    (*s).base_color = vec4<f32>((*s).base_color.rgb * clamp(1.0 + tone, 0.2, 1.7) * dark, (*s).base_color.a);
    (*s).normal = normalize(n - (slope - n * dot(slope, n)));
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
    var slope = grain.slope * 0.3 * strength;
    // Terre nue : gravier et sable, aux bords nets. L'herbe cache le sien.
    let bare = strength * (1.0 - green);
    if bare > 0.05 && pixel < 0.02 {
        var size = 0.055;
        for (var i = 0; i < 3; i++) {
            let seen = bare * rock_seen(pixel, size);
            if seen <= 0.0 {
                break;
            }
            let c = rock_noise(p / size + 5.7 * f32(i));
            // Une pierre dépasse là où le bruit est haut ; son bord est raide, son dessus rond.
            let stone = smoothstep(0.12, 0.2, c.x);
            let rim = stone * (1.0 - smoothstep(0.2, 0.5, c.x));
            let shade = seen * (0.17 * stone - 0.18 * smoothstep(0.02, 0.12, c.x) * (1.0 - stone) + 0.12 * c.x);
            (*s).base_color = vec4<f32>((*s).base_color.rgb * (1.0 + shade), (*s).base_color.a);
            slope += seen * (0.15 + 0.3 * rim) * c.yzw;
            size *= 0.36;
        }
    }
    (*s).normal = normalize(n - (slope - n * dot(slope, n)));
}

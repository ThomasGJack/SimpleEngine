// Phase 211 — étoiles, voie lactée, planètes, lunes, soleil et étoiles filantes. Derrière
// `common.wgsl`, dont `celestial` complète le ciel. Luminances dans l'échelle de la scène.

struct MoonDisk {
    // xyz : direction ; w : rayon apparent (rad), 0 sans lune.
    at: vec4<f32>,
    // xyz : son nord, perpendiculaire à `at` ; w : aplatissement près de l'horizon.
    north: vec4<f32>,
    // xyz : de la lune vers le soleil ; w : luminance de la pleine lune.
    lit: vec4<f32>,
    // rgb : couleur ; w : lumière cendrée (part de la pleine lune).
    color: vec4<f32>,
    // xyz : centre de l'ombre de la Terre, vu depuis `at` ; w : son rayon (rad), 0 sans éclipse.
    shadow: vec4<f32>,
};

struct Heavens {
    // Lignes de la rotation du monde vers l'équateur de l'an 2000. w de la première : lumière
    // des étoiles (0 : aucune) ; de la deuxième : pixel (rad) ; de la troisième : temps (s).
    turn: array<vec4<f32>, 3>,
    // rgb : lueur des villes à l'horizon ; w : largeur de la pénombre (rad).
    town: vec4<f32>,
    // xyz : direction ; w : éclairement.
    planets: array<vec4<f32>, 5>,
    // Indices de couleur des planètes : quatre, puis un ; halo des deux lunes (y, z) ; w : 0 en
    // plein jour, quand seul le disque du soleil est à dessiner, 2 pendant une éclipse totale.
    planet_colors: array<vec4<f32>, 2>,
    // Directions des quatre premières planètes, rangées par axe, pour les essayer d'un coup.
    planet_rows: array<vec4<f32>, 3>,
    moons: array<MoonDisk, 2>,
    // Étoile filante. xyz : départ et arrivée ; w : éclairement, puis avancement (0 à 1).
    meteor: array<vec4<f32>, 2>,
};

@group(0) @binding(2) var<uniform> heavens: Heavens;
// Étoiles rangées par case, puis voie lactée et carte de la lune (`heavens.rs`).
@group(0) @binding(3) var heavens_map: texture_2d<f32>;
@group(0) @binding(4) var heavens_smooth: sampler;

const CELLS: i32 = STAR_CELLS;
const PER_CELL: i32 = STARS_PER_CELL;
const MILKY: f32 = MILKY_SIDE.0;
const MOON_MAP: f32 = 128.0;

// Lecture lissée de la carte, en pixels.
fn map_at(p: vec2<f32>) -> vec3<f32> {
    let size = vec2<f32>(4.0 * MILKY, f32(6 * CELLS) + 2.0 * MILKY);
    return textureSampleLevel(heavens_map, heavens_smooth, p / size, 0.0).rgb;
}

// Couleur (luminance 1) d'un indice B−V, proche de `se_astro::stars::color`.
fn star_color(bv: f32) -> vec3<f32> {
    let warm = clamp((bv - 0.4) / 1.4, 0.0, 1.0);
    let cool = clamp((0.4 - bv) / 0.7, 0.0, 1.0);
    return vec3<f32>(1.0) + warm * vec3<f32>(0.62, -0.1, -0.78) + cool * vec3<f32>(-0.3, 0.02, 0.6);
}

// Lumière d'un point étalée sur l'image : la même quelle que soit la taille des pixels.
// `d2` : carré de l'angle.
fn point_glow(d2: f32) -> f32 {
    let size = clamp(0.62 * heavens.turn[1].w, 0.00005, 0.0011);
    // Un cinquième de la lumière s'étale autour : l'œil juge les astres vifs plus gros.
    let halo = max(1.0 - d2 / 0.00002, 0.0);
    return exp(-0.5 * d2 / (size * size)) / (2.0 * PI * size * size) + 12000.0 * halo * halo * halo;
}

fn stars_at(rd: vec3<f32>, shake: f32) -> vec3<f32> {
    let d = vec3<f32>(dot(heavens.turn[0].xyz, rd), dot(heavens.turn[1].xyz, rd), dot(heavens.turn[2].xyz, rd));
    // Face du cube, puis case de la face.
    let a = abs(d);
    var face = 0;
    var p = d.yzx;
    if a.y >= a.x && a.y >= a.z {
        face = 2;
        p = d.zxy;
    } else if a.z > a.x {
        face = 4;
        p = d.xyz;
    }
    face += select(0, 1, p.z < 0.0);
    let uv = p.xy / abs(p.z);
    let cell = clamp(vec2<i32>(floor((uv * 0.5 + 0.5) * f32(CELLS))), vec2<i32>(0), vec2<i32>(CELLS - 1));
    let place = uv - ((vec2<f32>(cell) + 0.5) * 2.0 / f32(CELLS) - 1.0);
    let r2 = 1.0 + dot(uv, uv);
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < PER_CELL; i++) {
        let star = textureLoad(heavens_map, vec2<i32>(cell.x * PER_CELL + i, face * CELLS + cell.y), 0);
        if star.z <= 0.0 {
            break;
        }
        // Écart sur la face du cube, ramené à un angle.
        let gap = place - star.xy;
        let along = dot(uv, gap);
        let d2 = (dot(gap, gap) * r2 - along * along) / (r2 * r2);
        if d2 < 0.00002 {
            let beat = heavens.turn[2].w * vec2<f32>(17.0, 26.3) + star.xy * 9000.0;
            let twinkle = 1.0 + shake * sin(beat.x) * sin(beat.y);
            sum += star_color(star.w) * (star.z * point_glow(d2) * twinkle);
        }
    }
    // Voie lactée : une petite carte lissée, sur le même cube.
    let corner = vec2<f32>(f32(face % 4) * MILKY, f32(6 * CELLS) + f32(face / 4) * MILKY);
    let glow = map_at(corner + (uv * 0.5 + 0.5) * (MILKY - 1.0) + 0.5);
    return (sum + glow) * heavens.turn[0].w;
}

fn meteor_at(rd: vec3<f32>) -> f32 {
    let from_dir = heavens.meteor[0].xyz;
    let path = heavens.meteor[1].xyz - from_dir;
    let along = dot(rd - from_dir, path) / max(dot(path, path), 1e-9);
    let head = heavens.meteor[1].w;
    // La traînée s'éteint derrière la tête.
    let behind = head - along;
    if behind < 0.0 || along < 0.0 || behind > 0.6 {
        return 0.0;
    }
    let off = rd - normalize(from_dir + path * along);
    let size = max(0.7 * heavens.turn[1].w, 0.0004);
    return heavens.meteor[0].w * exp(-0.5 * dot(off, off) / (size * size) - behind * 9.0) / size;
}

// Lumière de la lune `m` dans la direction `rd` (rgb), et part du pixel qu'elle couvre (a).
fn moon_at(m: MoonDisk, rd: vec3<f32>) -> vec4<f32> {
    var d = rd - m.at.xyz;
    let edge = heavens.turn[1].w;
    let reach = m.at.w + edge;
    if m.at.w <= 0.0 || dot(d, d) > reach * reach || dot(rd, m.at.xyz) < 0.0 {
        return vec4<f32>(0.0);
    }
    d.y /= m.north.w;
    let right = cross(m.at.xyz, m.north.xyz);
    let p = vec2<f32>(dot(d, right), dot(d, m.north.xyz)) / m.at.w;
    let r = length(p);
    let cover = clamp((1.0 - r) * m.at.w / edge + 0.5, 0.0, 1.0);
    let flat_p = p * min(1.0, 0.999 / max(r, 1e-4));
    let toward = sqrt(max(1.0 - dot(flat_p, flat_p), 0.0));
    let n = right * flat_p.x + m.north.xyz * flat_p.y - m.at.xyz * toward;
    let sun = dot(n, m.lit.xyz);
    // Sol poudreux : la pleine lune est aussi claire au bord qu'au centre (Lommel-Seeliger).
    let day = 2.0 * max(sun, 0.0) / (max(sun, 0.0) + toward + 0.02) + m.color.w;
    let q = clamp((flat_p * vec2<f32>(0.5, -0.5) + 0.5) * MOON_MAP, vec2<f32>(0.5), vec2<f32>(MOON_MAP - 0.5));
    let albedo = map_at(vec2<f32>(2.0 * MILKY, f32(6 * CELLS) + MILKY) + q).r;
    var light = m.color.rgb * (albedo * day * m.lit.w);
    if m.shadow.w > 0.0 {
        // Éclipse : pénombre, puis ombre rougie par l'air de la Terre, plus claire au bord.
        let depth = (m.shadow.w - length(d - m.shadow.xyz)) / m.at.w;
        let half_shade = clamp(1.0 + depth * m.at.w / heavens.town.w, 0.0, 1.0);
        let red = vec3<f32>(0.075, 0.018, 0.006) * exp(-0.35 * max(depth, 0.0));
        light *= mix(vec3<f32>(1.0 - 0.9 * half_shade), red, smoothstep(-0.03, 0.06, depth));
    }
    return vec4<f32>(light, cover);
}

// Halo d'une lune dans l'air humide et dans l'œil.
fn moon_glow(m: MoonDisk, power: f32, rd: vec3<f32>) -> vec3<f32> {
    if power <= 0.0 {
        return vec3<f32>(0.0);
    }
    let away = length(rd - m.at.xyz);
    return m.color.rgb * vec3<f32>(0.85, 0.93, 1.0) * (power * (0.5 * exp(-away * 38.0) + 0.09 * exp(-away * 6.0)));
}

// Ajoute les astres au ciel `sky` (air et lueur de la nuit). `disk` : luminance du soleil.
fn celestial(rd: vec3<f32>, sky: vec3<f32>, disk: f32) -> vec3<f32> {
    let vacuum = nature.origin.w;
    if rd.y < -0.01 && vacuum <= 0.5 {
        return sky;
    }
    let off_sun = rd - nature.sun.xyz;
    let near_sun = dot(off_sun, off_sun) < nature.sun_look.w * nature.sun_look.w;
    if heavens.planet_colors[1].w == 0.0 && !near_sun {
        return sky;
    }
    // Masse d'air traversée (1 au zénith, 38 à l'horizon) : elle éteint et rougit les astres.
    let up = max(rd.y, 0.0);
    let mass = 1.0 / (up + 0.025 * exp(-11.0 * up));
    let through = mix(exp(-vec3<f32>(0.09, 0.15, 0.29) * mass), vec3<f32>(1.0), vacuum);
    var behind = vec3<f32>(0.0);
    var front = sky;
    if heavens.town.g > 0.0 {
        front += heavens.town.rgb * exp(-5.0 * up);
    }
    if heavens.turn[0].w > 0.0 {
        behind = stars_at(rd, min(0.05 * mass, 0.6) * (1.0 - vacuum));
        let rows = heavens.planet_rows[0] * rd.x + heavens.planet_rows[1] * rd.y + heavens.planet_rows[2] * rd.z;
        let last = dot(heavens.planets[4].xyz, rd);
        let near_planet = max(max(max(rows.x, rows.y), max(rows.z, rows.w)), last) > 0.99998;
        for (var i = 0; i < 5 && near_planet; i++) {
            let planet = heavens.planets[i];
            let off = rd - planet.xyz;
            let d2 = dot(off, off);
            if d2 < 0.00002 {
                let color = star_color(heavens.planet_colors[i / 4][i % 4]);
                behind += color * (planet.w * point_glow(d2));
            }
        }
        front += moon_glow(heavens.moons[0], heavens.planet_colors[1].y, rd);
        front += moon_glow(heavens.moons[1], heavens.planet_colors[1].z, rd);
        if heavens.meteor[0].w > 0.0 {
            front += meteor_at(rd) * vec3<f32>(0.85, 1.0, 0.95) * through;
        }
    }
    if near_sun {
        behind += sun_disk(rd) * disk / max(through, vec3<f32>(1e-6));
    }
    if heavens.planet_colors[1].w > 1.5 {
        let power = max(nature.sun_look.r, max(nature.sun_look.g, nature.sun_look.b)) / nature.tint.w;
        // Éclipse totale : la couronne du soleil, un million de fois plus pâle que lui.
        let r = max(length(rd - nature.sun.xyz) / nature.sun_look.w, 1.0);
        behind += vec3<f32>(0.6, 0.63, 0.68) * pow(r, -4.5) * (1.0 - power * 50.0) * nature.tint.w;
    }
    for (var i = 0; i < 2; i++) {
        let moon = moon_at(heavens.moons[i], rd);
        behind = behind * (1.0 - moon.a) + moon.rgb * moon.a;
    }
    return front + behind * through;
}

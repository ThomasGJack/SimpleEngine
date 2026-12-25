// Phase 159 — état des nuages et leur ombre, partagés par tout ce qu'éclaire le soleil.
// `CLOUDS` et les numéros de liaison sont remplacés à l'assemblage (`clouds::data_source`).

struct Clouds {
    // xy : centre de la carte proche (X, Z), z : son demi-côté, w : base des nuages (m).
    near_map: vec4<f32>,
    // xy : centre de la carte lointaine, z : son demi-côté, w : altitude du gel (m).
    far_map: vec4<f32>,
    // xy : centre de la carte du sol mouillé, z : son demi-côté, w : première ligne de la carte
    // d'ombre refaite dans cette image.
    wet_map: vec4<f32>,
    // x : couverture de stratus, y : sa base, z : son sommet (m), w : sa pluie (mm/h).
    stratus: vec4<f32>,
    // x : couverture de cirrus, y : altitude (m), z : base des enclumes, w : leur sommet (m).
    cirrus: vec4<f32>,
    // Dérive de l'air (X, Z), modulo le bruit : xy basse altitude, zw haute altitude.
    drift: vec4<f32>,
    // rgb : soleil au-dessus de l'atmosphère, w : pas de marche.
    sun: vec4<f32>,
    // xyz : vers l'astre qui éclaire (soleil, ou lune la nuit), w : 1 si le ciel vit.
    toward: vec4<f32>,
    // rgb : lumière du ciel (luminance moyenne), w : numéro d'image pour le bruit, 0 sinon.
    sky: vec4<f32>,
    // rgb : lumière renvoyée par le sol (luminance), w : 1 s'il pleut quelque part.
    ground: vec4<f32>,
    // Phase 194, eau au sol. `water` xy : place de l'origine de l'image, modulo 4096 m ; z : niveau
    // des flaques hors de la carte (mm) ; w : part des cases où un rond s'ouvre.
    water: vec4<f32>,
    // xy : centre de la carte, z : son demi-côté (m).
    water_near: vec4<f32>,
    // xy : pluie qui frappe les murs, z : temps (s), w : hauteur de l'origine de l'image.
    walls: vec4<f32>,
    // xyz : caméra.
    eye: vec4<f32>,
    // Éclairs : xyz position, w intensité.
    flashes: array<vec4<f32>, 4>,
    // xy : pied de l'éclair (X, Z), z : graine de sa forme, w : 1 s'il touche le sol.
    bolts: array<vec4<f32>, 4>,
};

@group(CLOUDS) @binding(B_DATA) var<uniform> cloud_data: Clouds;
@group(CLOUDS) @binding(B_SHADOW) var cloud_shadow_tex: texture_2d<f32>;
@group(CLOUDS) @binding(B_EDGE) var cloud_edge: sampler;

const SHADOW_CELLS: f32 = 512.0;

// La carte d'ombre est la moitié haute de la texture, l'eau au sol la moitié basse.
fn shadow_place(uv: vec2<f32>) -> vec2<f32> {
    let edge = 0.5 / SHADOW_CELLS;
    return vec2<f32>(uv.x, 0.5 * clamp(uv.y, edge, 1.0 - edge));
}

// Part du soleil que les nuages laissent passer jusqu'à `p`.
fn cloud_shadow(p: vec3<f32>) -> f32 {
    if cloud_data.toward.w < 0.5 {
        return 1.0;
    }
    let sun = cloud_data.toward.xyz;
    let base = cloud_data.near_map.w;
    let at = p.xz + sun.xz / max(sun.y, 0.05) * (base - p.y);
    let uv = (at - cloud_data.near_map.xy) / (2.0 * cloud_data.near_map.z) + 0.5;
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let passed = textureSampleLevel(cloud_shadow_tex, cloud_edge, shadow_place(uv), 0.0).r;
    // Au bord de la carte et au-dessus des nuages, plus d'ombre.
    let faded = mix(passed, 1.0, smoothstep(0.44, 0.5, edge));
    return mix(faded, 1.0, smoothstep(base, max(cloud_data.cirrus.w, base + 1.0), p.y));
}

// Part (0 à 1) du film d'eau que la pluie a laissé au sol en `p`.
fn ground_wet(p: vec3<f32>) -> f32 {
    if cloud_data.toward.w < 0.5 {
        return 0.0;
    }
    let uv = (p.xz - cloud_data.near_map.xy) / (2.0 * cloud_data.near_map.z) + 0.5;
    return textureSampleLevel(cloud_shadow_tex, cloud_edge, shadow_place(uv), 0.0).b;
}

// Hasard d'un coin de case : `corner` de `soil.rs`.
fn relief_corner(i: u32, j: u32, wave: u32) -> f32 {
    var h = (i * 0x9e3779b1u) ^ (j * 0x85ebca77u) ^ (wave * 0xc2b2ae3du);
    h = (h ^ (h >> 15u)) * 0x2c1b3c6du;
    h = (h ^ (h >> 12u)) * 0x297a2d39u;
    h = h ^ (h >> 15u);
    return f32(h >> 8u) / 16777216.0 - 0.5;
}

// Défauts du sol en `p` (0 à 4096 m), en écarts types : `relief` de `soil.rs`.
fn ground_relief(p: vec2<f32>) -> f32 {
    var sum = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let wave = 8u >> k;
        let q = p / f32(wave);
        let i = vec2<u32>(floor(q));
        let t = fract(q);
        let f = t * t * (3.0 - 2.0 * t);
        let mask = 4096u / wave - 1u;
        let a = i & vec2<u32>(mask);
        let b = (i + 1u) & vec2<u32>(mask);
        let low = mix(relief_corner(a.x, a.y, wave), relief_corner(b.x, a.y, wave), f.x);
        let high = mix(relief_corner(a.x, b.y, wave), relief_corner(b.x, b.y, wave), f.x);
        sum += mix(low, high, f.y) * sqrt(f32(wave) / 15.0);
    }
    return sum / 0.2145;
}

fn water_cell(i: vec2<i32>) -> vec4<f32> {
    return textureLoad(cloud_shadow_tex, vec2<i32>(i.x & 511, 512 + (i.y & 511)), 0);
}

// Eau au sol en `p`. x : film (0 à 1), y : profondeur (mm), négative au-dessus de l'eau.
fn ground_water(p: vec3<f32>, around: f32) -> vec2<f32> {
    let place = p.xz + cloud_data.water.xy;
    let at = place - floor(place / 4096.0) * 4096.0;
    // Loin de la caméra : la même route plate partout.
    var level = cloud_data.water.z;
    var rough = 2.2;
    var film = around;
    let off = abs(p.xz - cloud_data.water_near.xy);
    if max(off.x, off.y) < cloud_data.water_near.z {
        let q = at * 2.0 - 0.5;
        let i = vec2<i32>(floor(q));
        let f = fract(q);
        let near = mix(water_cell(i), water_cell(i + vec2<i32>(1, 0)), f.x);
        let far = mix(water_cell(i + vec2<i32>(0, 1)), water_cell(i + vec2<i32>(1, 1)), f.x);
        let here = mix(near, far, f.y);
        film = here.z;
        level = here.x;
        rough = here.y;
        // Un toit, un capot : pas de creux.
        if p.y + cloud_data.walls.w > here.w + 0.6 {
            level = -100.0;
            film = around;
        }
    }
    if level < -3.5 * rough {
        return vec2<f32>(film, -100.0);
    }
    return vec2<f32>(film, level - rough * ground_relief(at));
}

// Pente de l'eau sous les gouttes qui tombent : chaque goutte ouvre un rond de vaguelettes, qui
// court à 30 cm/s et meurt en un tiers de seconde.
fn rain_rings(place: vec2<f32>) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var k = 0u; k < 3u; k++) {
        let shift = f32(k) * vec2<f32>(0.37, 0.61);
        let q = place * 4.0 + shift;
        let cell = floor(q);
        let c = vec2<u32>(vec2<i32>(cell) + 64);
        let turns = cloud_data.walls.z / 0.37 + relief_corner(c.x, c.y, 90u + k);
        let once = u32(floor(turns)) + 7u * k;
        if relief_corner(c.x + once * 31u, c.y, 50u + k) + 0.5 > cloud_data.water.w {
            continue;
        }
        let jitter = vec2<f32>(relief_corner(c.x, c.y + once * 17u, 60u), relief_corner(c.x + once, c.y, 70u));
        let gap = (q - cell - 0.5 - 0.2 * jitter) * 0.25;
        let r = length(gap);
        let age = fract(turns);
        let front = 0.3 * 0.37 * age;
        let behind = (front - r) / 0.016;
        if r < 0.1 && behind > -1.0 && behind < 3.0 {
            let wave = sin(6.2831853 * behind) * exp(-0.9 * abs(behind)) * (1.0 - age) * (1.0 - r / 0.1);
            slope += gap / max(r, 1e-3) * wave * 0.4;
        }
    }
    return slope;
}

struct WetSurface {
    base: vec3<f32>,
    roughness: f32,
    // Part de flaque (0 à 1) : la surface y est un miroir d'eau à plat.
    puddle: f32,
    // Pente (X, Z) de cette eau, sous les gouttes.
    slope: vec2<f32>,
};

// Couleur d'une matière poreuse mouillée. L'eau entre les grains renvoie la lumière vers l'avant :
// elle s'enfonce, rebondit plus et ressort moins (Twomey, Bohren et Mergenthaler, 1986). La part
// 0,45 est réglée sur les sols mesurés par Ångström : `wet_color` de `soil.rs`.
fn soaked_color(dry: vec3<f32>) -> vec3<f32> {
    let depth = (1.0 - dry) / (1.0 + dry);
    let absorbed = depth * depth;
    let wet = sqrt(absorbed / (0.45 + 0.55 * absorbed));
    return (1.0 - wet) / (1.0 + wet);
}

// Part mouillée d'un mur : l'eau y descend en coulures qui se rejoignent.
fn wall_runs(p: vec3<f32>, n: vec3<f32>, soaked: f32) -> f32 {
    let caught = clamp(dot(cloud_data.walls.xy, -n.xz), 0.0, 1.0) * soaked;
    if caught < 0.01 {
        return 0.0;
    }
    let across = dot(p.xz + cloud_data.water.xy, normalize(vec2<f32>(-n.z, n.x) + 1e-5));
    var run = 0.0;
    for (var k = 0u; k < 2u; k++) {
        let q = vec2<f32>(across * (5.0 + 6.0 * f32(k)), p.y * 0.35);
        let i = floor(q);
        let c = vec2<u32>(vec2<i32>(i) + 32768);
        let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), q - i);
        let a = mix(relief_corner(c.x, c.y, 11u + k), relief_corner(c.x + 1u, c.y, 11u + k), f.x);
        let b = mix(relief_corner(c.x, c.y + 1u, 11u + k), relief_corner(c.x + 1u, c.y + 1u, 11u + k), f.x);
        run += 0.5 + mix(a, b, f.y);
    }
    return smoothstep(0.75 - 0.75 * caught, 1.25 - 0.75 * caught, 0.5 * run + 0.5 * caught);
}

// Aspect d'une surface sous la pluie. `open` : part de la pluie qui l'atteint (0 sous un toit).
fn wet_surface(p: vec3<f32>, n: vec3<f32>, base: vec3<f32>, roughness: f32, metallic: f32, open: f32) -> WetSurface {
    let dry = WetSurface(base, roughness, 0.0, vec2<f32>(0.0));
    if cloud_data.toward.w < 0.5 || open <= 0.0 {
        return dry;
    }
    let around = ground_wet(p);
    let near = max(abs(p.x - cloud_data.water_near.x), abs(p.z - cloud_data.water_near.y)) < cloud_data.water_near.z;
    if around < 0.002 && cloud_data.water.z < -7.7 && !near {
        return dry;
    }
    var wet = 0.0;
    var depth = -100.0;
    if n.y > 0.2 {
        let ground = ground_water(p, around);
        depth = select(-100.0, ground.y, n.y > 0.97);
        // Le bord d'une flaque reste humide : la route sèche de ses bosses vers ses creux.
        wet = max(ground.x, 0.8 * smoothstep(-0.7, 0.0, depth)) * open * smoothstep(0.2, 0.6, n.y);
    } else if n.y > -0.3 {
        wet = wall_runs(p, n, around) * open;
    }
    if wet < 0.002 {
        return dry;
    }
    let porous = clamp((roughness - 0.35) / 0.4, 0.0, 1.0) * (1.0 - metallic);
    let soaked = soaked_color(clamp(base, vec3<f32>(0.0), vec3<f32>(1.0)));
    let film = smoothstep(0.0, 0.5, wet);
    var out = WetSurface(mix(base, soaked, film * porous), mix(roughness, min(roughness, 0.25), film * 0.75), 0.0, vec2<f32>(0.0));
    if depth > 0.0 {
        // Une lame d'eau noie les grains du sol, puis fait miroir. De loin, son bord se lisse.
        let away = distance(p, cloud_data.eye.xyz);
        out.puddle = smoothstep(0.0, 0.6 + 0.01 * away, depth) * open;
        out.roughness = mix(out.roughness, 0.03, out.puddle);
        if cloud_data.water.w > 0.0 {
            let seen = 1.0 - smoothstep(8.0, 22.0, away);
            // Trop loin pour voir les ronds, l'eau n'est plus qu'un miroir trouble.
            out.roughness = max(out.roughness, 0.16 * sqrt(cloud_data.water.w) * (1.0 - seen) * out.puddle);
            if seen > 0.0 {
                out.slope = rain_rings(p.xz + cloud_data.water.xy) * seen * smoothstep(0.2, 1.5, depth);
            }
        }
    }
    return out;
}

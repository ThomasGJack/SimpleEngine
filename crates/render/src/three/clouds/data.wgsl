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
    // x : pluie (mm/h), y : buée des vitres (0 à 1).
    glass: vec4<f32>,
    // Essuie-glaces, trois lignes chacun. xyz : pied, w : longueur ; xyz : axe, w : angle le plus
    // grand ; xyz : direction au repos, w : passages par seconde × 100 et place dans l'aller-retour.
    wipers: array<vec4<f32>, 12>,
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

// Un étage des défauts du sol, de `wave` mètres, en écarts types.
fn relief_wave(p: vec2<f32>, wave: u32) -> f32 {
    let q = p / f32(wave);
    let i = vec2<u32>(floor(q));
    let t = fract(q);
    let f = t * t * (3.0 - 2.0 * t);
    let mask = 4096u / wave - 1u;
    let a = i & vec2<u32>(mask);
    let b = (i + 1u) & vec2<u32>(mask);
    let low = mix(relief_corner(a.x, a.y, wave), relief_corner(b.x, a.y, wave), f.x);
    let high = mix(relief_corner(a.x, b.y, wave), relief_corner(b.x, b.y, wave), f.x);
    return mix(low, high, f.y) * sqrt(f32(wave) / 15.0) / 0.2145;
}

// Profondeurs (mm) au-delà desquelles une flaque ne change plus d'aspect : sèche, ou pleine.
const POOL_DRY: f32 = -0.7;
const POOL_FULL: f32 = 1.5;

// Profondeur d'eau (mm) sur les défauts du sol en `p` (0 à 4096 m) : `level` moins `rough` fois
// `relief` de `soil.rs`. Les grands défauts d'abord : dès que les petits ne peuvent plus rien changer
// à l'image, ils ne sont pas cherchés. `full` : profondeur où la flaque est pleine.
fn pool_depth(p: vec2<f32>, level: f32, rough: f32, full: f32) -> f32 {
    // Ce que les étages qui restent peuvent encore ajouter ou retirer, au plus (écarts types).
    var left = array<f32, 4>(2.6587, 1.4549, 0.6037, 0.0);
    var depth = level;
    for (var k = 0u; k < 4u; k++) {
        depth -= rough * relief_wave(p, 8u >> k);
        let margin = rough * left[k];
        if depth + margin < POOL_DRY || depth - margin > full {
            break;
        }
    }
    return depth;
}

fn water_cell(i: vec2<i32>) -> vec4<f32> {
    return textureLoad(cloud_shadow_tex, vec2<i32>(i.x & 511, 512 + (i.y & 511)), 0);
}

// Eau au sol en `p`. x : film (0 à 1), y : profondeur (mm), négative au-dessus de l'eau.
fn ground_water(p: vec3<f32>, around: f32, away: f32) -> vec2<f32> {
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
    return vec2<f32>(film, pool_depth(at, level, rough, max(POOL_FULL, 0.6 + 0.01 * away)));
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

// Eau sur une vitre. xy : pente vers la droite et le haut, z : goutte (0 à 1).
fn glass_beads(at: vec2<f32>, size: f32, amount: f32, seed: u32) -> vec3<f32> {
    var q = at / size;
    // Colonnes décalées : aucune rangée ne se voit.
    q.y += 7.0 * relief_corner(u32(i32(floor(q.x)) + 1048576), 5u, seed);
    let cell = floor(q);
    let c = vec2<u32>(vec2<i32>(cell) + 1048576);
    if relief_corner(c.x, c.y, seed) + 0.5 > amount {
        return vec3<f32>(0.0);
    }
    let h = vec2<f32>(relief_corner(c.x, c.y, seed + 1u), relief_corner(c.x, c.y, seed + 2u));
    let radius = 0.08 + 0.26 * pow(relief_corner(c.x, c.y, seed + 3u) + 0.5, 2.0);
    let gap = (q - cell - 0.5 - h * (1.0 - 2.2 * radius)) / radius;
    let r = length(gap * vec2<f32>(1.0, 0.85));
    if r >= 1.0 {
        return vec3<f32>(0.0);
    }
    return vec3<f32>(gap * 0.75, smoothstep(1.0, 0.8, r));
}

// Secondes écoulées depuis le dernier passage d'un balai en `p` ; 1000 hors de leur portée.
fn since_wiped(p: vec3<f32>) -> f32 {
    var since = 1000.0;
    for (var k = 0u; k < 4u; k++) {
        let foot = cloud_data.wipers[3u * k];
        if foot.w <= 0.0 {
            break;
        }
        let axis = cloud_data.wipers[3u * k + 1u];
        let rest = cloud_data.wipers[3u * k + 2u];
        let d = p - foot.xyz;
        let high = dot(d, axis.xyz);
        let flat_way = d - axis.xyz * high;
        let r = length(flat_way);
        if abs(high) > 0.2 || r > foot.w || r < 0.22 * foot.w {
            continue;
        }
        let turned = atan2(dot(cross(rest.xyz, flat_way), axis.xyz), dot(rest.xyz, flat_way)) / axis.w;
        if turned < 0.0 || turned > 1.0 {
            continue;
        }
        let up = acos(1.0 - 2.0 * turned) / 6.2831853;
        let turn = fract(rest.w);
        since = min(since, min(fract(turn - up), fract(turn + up)) * 100.0 / floor(rest.w));
    }
    return since;
}

// Gouttes et coulures sur une vitre dressée en `p`. `at` : place sur la vitre (m, vers la droite et
// le haut), `pixel` : taille d'un pixel (m).
fn glass_rain(p: vec3<f32>, at: vec2<f32>, pixel: f32) -> vec3<f32> {
    let film = ground_wet(p);
    let seen = 1.0 - smoothstep(0.0012, 0.004, pixel);
    if film < 0.01 || seen <= 0.0 {
        return vec3<f32>(0.0);
    }
    let rain = cloud_data.glass.x;
    // À 10 mm/h, il tombe chaque seconde une goutte sur une case de vitre sur douze.
    let amount = 0.75 * film * (1.0 - exp(-since_wiped(p) * max(rain, 0.5) / 120.0));
    var out = glass_beads(at, 0.011, amount, 20u);
    let small = glass_beads(at + 0.37, 0.0047, 0.8 * amount, 30u);
    out = select(small, out, out.z > small.z);
    // Une goutte trop lourde descend, et laisse derrière elle un sillon propre.
    let column = floor(at.x / 0.034);
    let c = u32(i32(column) + 1048576);
    let h = vec3<f32>(relief_corner(c, 1u, 40u), relief_corner(c, 2u, 40u), relief_corner(c, 3u, 40u)) + 0.5;
    if h.x < 0.6 * amount * clamp(rain / 6.0, 0.0, 1.0) {
        let way = 0.7;
        let down = fract(at.y / way + cloud_data.walls.z * (0.08 + 0.3 * h.y) / way + h.z) * way;
        let bend = 0.004 * sin(at.y * 38.0 + 20.0 * h.y) + 0.0022 * sin(at.y * 97.0);
        let off = at.x - (column + 0.5) * 0.034 - bend;
        let head = vec2<f32>(off, down - 0.006) / vec2<f32>(0.0038, 0.006);
        if length(head) < 1.0 {
            out = vec3<f32>(head * 0.75, 1.0);
        } else if abs(off) < 0.0034 && down < 0.45 {
            out = vec3<f32>(off * 90.0, 0.0, 0.25) * (1.0 - down / 0.45);
        }
    }
    return out * seen;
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
    let away = distance(p, cloud_data.eye.xyz);
    if n.y > 0.2 {
        let ground = ground_water(p, around, away);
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

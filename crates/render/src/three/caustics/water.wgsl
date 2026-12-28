// Phase 212 — étendues d'eau et cuves vues par les photons et par l'image de référence : la même
// surface que `liquid.wgsl` (`gerstner` et `rippled` en viennent mot pour mot), traversée selon Snell
// et Fresnel, avec l'absorption de Beer-Lambert.

struct Water {
    // Centre de la surface ; w : indice de réfraction (raie d, 587,6 nm).
    center: vec4<f32>,
    // Largeur, profondeur, longueur ; w : 1 pour une cuve, dont les six faces dévient la lumière.
    size: vec4<f32>,
    // Courant, hauteur des vagues ; w : 1 pour une rivière (rides sans houle).
    flow: vec4<f32>,
    // Absorption par mètre.
    sigma: vec4<f32>,
};

struct Job {
    center: vec3<f32>,
    radius: f32,
    // Objet visé, ou `JOB_WATER` + numéro de l'étendue.
    aim: u32,
    // 0 : soleil ; sinon numéro de la lampe + 1.
    light: u32,
    first: u32,
    count: u32,
};

const MOST_WATERS: u32 = 4u;
const MOST_JOBS: u32 = 64u;
const JOB_WATER: u32 = 0x80000000u;

struct Caustics {
    // x : côté d'une case (m) ; y : unités entières par unité de lumière ; z : 1 si les photons sont
    // rangés par pixel de l'écran, 2 si « ultra » éclaire cette image ; w : tangente du demi-angle d'un pixel.
    grid: vec4<f32>,
    // xyz : décalage de la grille, w : celui de l'épaisseur des tranches ; différents à chaque lancer.
    shift: vec4<f32>,
    // Travaux, étendues, photons, cases de la table - 1.
    counts: vec4<u32>,
    // Largeur et hauteur de l'écran ; z : numéro du lancer.
    screen: vec4<u32>,
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // xyz : caméra.
    camera: vec4<f32>,
    // xy : vent.
    wind: vec4<f32>,
    // xyz : origine de l'image dans le monde ; w : temps (s).
    origin: vec4<f32>,
    // Carré du plan d'eau d'où partent les photons : centre (x, z), demi-côté.
    window: vec4<f32>,
    waters: array<Water, MOST_WATERS>,
    jobs: array<Job, MOST_JOBS>,
};

@group(1) @binding(0) var<uniform> caustics: Caustics;
@group(1) @binding(2) var seen_depth: texture_2d<f32>;

//#waves

struct WaterFace {
    height: f32,
    normal: vec3<f32>,
};

fn water_face(w: Water, at: vec2<f32>) -> WaterFace {
    var out = WaterFace(w.center.y, vec3<f32>(0.0, 1.0, 0.0));
    if w.size.w > 0.5 {
        return out;
    }
    let time = caustics.origin.w;
    if w.flow.w < 0.5 && w.flow.z > 0.0 {
        // Une variable à part : naga ne sait pas passer l'adresse d'un champ.
        var normal = out.normal;
        out.height += gerstner(at, time, caustics.wind.xy, caustics.origin.xz, w.flow.z, &normal).y;
        out.normal = normal;
    }
    let calm = clamp(w.flow.z * 4.0 + length(w.flow.xy) * 0.3, 0.0, 1.0);
    if calm > 0.0 {
        out.normal = rippled(out.normal, at, time, w.flow.xy, caustics.wind.xy, caustics.origin.xyz, calm);
    }
    return out;
}

// Part de la lumière que les photons apportent en ce point de la surface ; le reste la traverse tout
// droit, comme sans caustiques. Le passage de l'un à l'autre est progressif : aucun bord ne se voit.
fn water_share(w: Water, at: vec2<f32>) -> f32 {
    if w.size.w > 0.5 {
        return 1.0;
    }
    let d = abs(at - caustics.window.xy) / caustics.window.z;
    return 1.0 - smoothstep(0.75, 1.0, max(d.x, d.y));
}

struct WaterMeet {
    found: bool,
    t: f32,
    // Vers le côté d'où vient le rayon.
    normal: vec3<f32>,
    // Le rayon vient de l'eau.
    inside: bool,
    water: u32,
};

fn box_faces(origin: vec3<f32>, dir: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let slope = 1.0 / select(dir, vec3<f32>(1e-9), abs(dir) < vec3<f32>(1e-9));
    let a = (lo - origin) * slope;
    let b = (hi - origin) * slope;
    let near = min(a, b);
    let far = max(a, b);
    return vec2<f32>(max(near.x, max(near.y, near.z)), min(far.x, min(far.y, far.z)));
}

// Jeu au-dessous duquel une paroi touche le liquide d'une cuve (m) ; un rayon qui en sort repart de
// deux fois plus loin.
const CONTACT: f32 = 1e-3;

// Première surface d'eau avant `reach`.
fn water_meet(origin: vec3<f32>, dir: vec3<f32>, reach: f32) -> WaterMeet {
    var out: WaterMeet;
    out.t = reach;
    for (var i = 0u; i < caustics.counts.y; i++) {
        let w = caustics.waters[i];
        let half = w.size.xyz * 0.5;
        if w.size.w > 0.5 {
            let middle = w.center.xyz - vec3<f32>(0.0, half.y, 0.0);
            let t = box_faces(origin, dir, middle - half, middle + half);
            if t.x > t.y || t.y <= 1e-5 {
                continue;
            }
            // Une paroi collée contre le liquide le touche : il n'y a pas d'air entre eux, donc ni reflet
            // ni déviation. Sans cette marge, l'arrondi en déciderait point par point.
            let touch = half + CONTACT;
            let inside = t.x < 1e-5 || all(abs(origin - middle) <= touch);
            let at = select(t.x, t.y, inside);
            if at >= out.t || (inside && all(abs(origin + dir * reach - middle) <= touch)) {
                continue;
            }
            let q = (origin + dir * at - middle) / half;
            let a = abs(q);
            var n = vec3<f32>(0.0, sign(q.y), 0.0);
            if a.x > a.y && a.x > a.z {
                n = vec3<f32>(sign(q.x), 0.0, 0.0);
            } else if a.z > a.y {
                n = vec3<f32>(0.0, 0.0, sign(q.z));
            }
            out = WaterMeet(true, at, select(n, -n, inside), inside, i);
            continue;
        }
        let far = abs(origin.xz - w.center.xz) - half.xz;
        if abs(dir.y) < 1e-6 || (max(far.x, far.y) > 0.0 && reach < max(far.x, far.y)) {
            continue;
        }
        let here = water_face(w, origin.xz).height;
        let inside = origin.y < here;
        // Une surface presque plate : on ne la rejoint qu'en allant vers elle.
        if inside == (dir.y < 0.0) || origin.y < w.center.y - w.size.y - 0.5 {
            continue;
        }
        var t = (w.center.y - origin.y) / dir.y;
        var face = water_face(w, origin.xz + dir.xz * max(t, 0.0));
        for (var k = 0; k < 3 && w.flow.z > 0.0; k++) {
            t = (face.height - origin.y) / dir.y;
            face = water_face(w, origin.xz + dir.xz * max(t, 0.0));
        }
        if t <= 0.0 || t >= out.t {
            continue;
        }
        let at = origin.xz + dir.xz * t;
        if any(abs(at - w.center.xz) > half.xz) {
            continue;
        }
        out = WaterMeet(true, t, select(face.normal, -face.normal, inside), inside, i);
    }
    return out;
}

fn water_ior(i: u32) -> f32 {
    return caustics.waters[i].center.w;
}

// Étendue ou cuve qui contient `p`, ou `MOST_WATERS`.
fn water_around(p: vec3<f32>) -> u32 {
    for (var i = 0u; i < caustics.counts.y; i++) {
        let w = caustics.waters[i];
        let below = select(0.02, CONTACT, w.size.w > 0.5);
        if all(abs(p.xz - w.center.xz) <= w.size.xz * 0.5) && p.y > w.center.y - w.size.y - below
            && p.y < water_face(w, p.xz).height {
            return i;
        }
    }
    return MOST_WATERS;
}

// 1/n² sous l'eau, 1 dans l'air (voir `water_dims`).
fn water_thins(p: vec3<f32>) -> f32 {
    let i = water_around(p);
    if i >= MOST_WATERS {
        return 1.0;
    }
    let n = max(caustics.waters[i].center.w, 1.0);
    return 1.0 / (n * n);
}

// Ce que l'eau laisse d'une lumière qui y fait `d` mètres depuis `p`.
fn water_kept(p: vec3<f32>, d: f32) -> vec3<f32> {
    let i = water_around(p);
    if i >= MOST_WATERS {
        return vec3<f32>(1.0);
    }
    return exp(-caustics.waters[i].sigma.rgb * d);
}

// Lumière d'une source qui passe tout droit entre `origin` et elle : rien là où les photons
// l'apportent, une traversée sans déviation ailleurs.
fn water_straight(origin: vec3<f32>, dir: vec3<f32>, reach: f32) -> vec3<f32> {
    let meet = water_meet(origin, dir, reach);
    if !meet.found {
        return water_kept(origin, min(reach, 1000.0));
    }
    let w = caustics.waters[meet.water];
    let left = 1.0 - water_share(w, (origin + dir * meet.t).xz);
    if left <= 0.0 {
        return vec3<f32>(0.0);
    }
    let wet = select(reach - meet.t, meet.t, meet.inside);
    let f = fresnel_dielectric(abs(dot(meet.normal, dir)), max(w.center.w, 1.0));
    return left * (1.0 - f) * exp(-w.sigma.rgb * min(wet, 1000.0));
}

// --- Couleurs séparées ----------------------------------------------------------------------

// Longueur d'onde (µm) d'un tirage de 0 à 1.
fn wave_of(u: f32) -> f32 {
    return 0.4 + 0.3 * u;
}

fn wave_lobe(x: f32, middle: f32, low: f32, high: f32) -> f32 {
    let t = (x - middle) * select(high, low, x < middle);
    return exp(-0.5 * t * t);
}

// Rouge, vert et bleu d'une lumière d'une seule longueur d'onde : fonctions CIE 1931 (approchées par
// Wyman, Sloan et Shirley 2013) en sRGB linéaire. Leur moyenne sur `wave_of` vaut 1 : une lumière
// blanche reste blanche.
fn wave_color(wave: f32) -> vec3<f32> {
    let l = wave * 1000.0;
    let x = 1.056 * wave_lobe(l, 599.8, 0.0264, 0.0323) + 0.362 * wave_lobe(l, 442.0, 0.0624, 0.0374)
        - 0.065 * wave_lobe(l, 501.1, 0.0490, 0.0382);
    let y = 0.821 * wave_lobe(l, 568.8, 0.0213, 0.0247) + 0.286 * wave_lobe(l, 530.9, 0.0613, 0.0322);
    let z = 1.217 * wave_lobe(l, 437.0, 0.0845, 0.0278) + 0.681 * wave_lobe(l, 459.0, 0.0385, 0.0725);
    return vec3<f32>(
        3.2406 * x - 1.5372 * y - 0.4986 * z,
        -0.9689 * x + 1.8758 * y + 0.0415 * z,
        0.0557 * x - 0.2040 * y + 1.0570 * z,
    ) * vec3<f32>(2.34109, 2.95235, 3.10855);
}

// Constance (nombre d'Abbe) d'un verre dont on ne connaît que l'indice : du crown (64) au flint
// lourd (28), le long de la droite des verres ordinaires.
fn abbe_of(ior: f32) -> f32 {
    if ior > 2.2 {
        return 55.3;
    }
    return clamp(64.2 - 168.0 * (ior - 1.5168), 28.0, 64.2);
}

// Indice à la longueur d'onde `wave` (loi de Cauchy), depuis celui de la raie d et le nombre d'Abbe.
fn ior_at(ior: f32, abbe: f32, wave: f32) -> f32 {
    return ior + (ior - 1.0) / (abbe * 1.9103) * (1.0 / (wave * wave) - 2.8963);
}

fn glass_ior(ior: f32, wave: f32) -> f32 {
    return ior_at(ior, abbe_of(ior), wave);
}

const WATER_ABBE: f32 = 55.7;

// Part des photons renvoyée vers l'œil. Un reflet très rugueux part dans toutes les directions : il
// compte comme de la lumière diffuse. Celui d'une surface polie n'est pas rendu.
fn photon_albedo(m: BrdfView) -> vec3<f32> {
    return m.diffuse_albedo + m.specular_albedo * smoothstep(0.3, 0.9, m.roughness);
}

// --- Photons rangés dans le monde -----------------------------------------------------------

// Une case est un carré vu de l'axe dominant de la surface, sur une tranche trois fois plus épaisse :
// l'aire de la surface qui y tient est connue exactement, `case² / |n.axe|`. Une surface penchée
// traverse deux tranches : la lecture prend les deux plus proches.
const CELL_WORDS: u32 = 4u;
const CELL_TRIES: u32 = 16u;

struct Spot {
    cell: vec3<i32>,
    face: u32,
    // Tranche voisine la plus proche.
    beside: i32,
    slope: f32,
};

fn spot_of(p: vec3<f32>, n: vec3<f32>) -> Spot {
    let a = abs(n);
    let q = p / caustics.grid.x + caustics.shift.xyz;
    let on_x = a.x > a.y && a.x > a.z;
    let on_z = !on_x && a.z > a.y;
    let flat = select(select(q.xz, q.xy, on_z), q.yz, on_x);
    let tall = select(select(q.y, q.z, on_z), q.x, on_x);
    let slope = select(select(a.y, a.z, on_z), a.x, on_x);
    let along = select(select(n.y, n.z, on_z), n.x, on_x);
    let face = select(select(2u, 4u, on_z), 0u, on_x) + select(0u, 1u, along > 0.0);
    let slab = tall / 3.0 + caustics.shift.w;
    let beside = select(1, -1, fract(slab) < 0.5);
    return Spot(vec3<i32>(vec2<i32>(floor(flat)), i32(floor(slab))), face, beside, slope);
}

fn spot_key(cell: vec3<i32>, face: u32) -> vec2<u32> {
    let c = bitcast<vec3<u32>>(cell);
    let a = hash_u(c.x + hash_u(c.y + hash_u(c.z * 8u + face)));
    return vec2<u32>(a & caustics.counts.w, clamp(hash_u(a ^ (c.x * 73856093u) ^ (c.y * 19349663u) ^ (c.z * 83492791u)), 1u, 0xfffffffeu));
}

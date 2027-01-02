// Phase 70 — Lueur : structures et fonctions partagées par les passes de calcul
// (lueur.wgsl) et par le shader PBR (lecture du cache de radiance, reflets).
//
// Les variables `lueur`, `lueur_field`, `lueur_cache`, `lueur_irr`, `lueur_vis`,
// `lueur_probes` et `lueur_sampler` sont déclarées par le shader qui inclut ce fichier
// (numéros de liaison différents dans le PBR et dans les passes de calcul).
//
// Repères :
// - un volume (« cascade ») c couvre FIELD_X × FIELD_Y × FIELD_Z voxels de côté
//   `lueur.cascades[c].w`, à partir du coin `lueur.cascades[c].xyz` ;
// - les sondes sont au centre de cellules de PROBE_STEP voxels (16 × 8 × 16 par cascade),
//   adressées de façon torique (coordonnée monde modulo le nombre de sondes) : quand la
//   caméra avance, seules les sondes qui entrent sont recalculées ;
// - texture du champ : x = voxel x, y = voxel y + FIELD_Y × c, z = voxel z ;
// - cache monde (6 faces par voxel) : x = voxel x + FIELD_X × (face % 3),
//   y = voxel y + FIELD_Y × c, z = voxel z + FIELD_Z × (face / 3) ;
// - atlas des sondes : tuile de TILE × TILE texels (TILE_IN intérieurs + bordure),
//   tuile x = sonde x + PROBE_X × sonde y, tuile y = sonde z + PROBE_Z × c.

const FIELD_X: i32 = 64;
const FIELD_Y: i32 = 32;
const FIELD_Z: i32 = 64;
const MAX_LUEUR_CASCADES: i32 = 3;
const PROBE_X: i32 = 16;
const PROBE_Y: i32 = 8;
const PROBE_Z: i32 = 16;
const PROBES_PER_CASCADE: i32 = 2048;
const PROBE_STEP: f32 = 4.0;
const TILE: i32 = 8;
const TILE_IN: f32 = 6.0;
const ATLAS_W: f32 = 1024.0;
const ATLAS_H: f32 = 384.0;
const LUEUR_PI: f32 = 3.14159265;

struct LueurParams {
    // xyz : coin minimal, w : côté d'un voxel (m).
    cascades: array<vec4<f32>, 3>,
    // xyz : coordonnée monde (en sondes) de la sonde locale (0, 0, 0) ; w : 1 = actif.
    bases: array<vec4<i32>, 3>,
    // xyz : direction de la lumière du soleil (vers la scène), w : 1 = soleil allumé.
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // Ciel (rayons perdus) : rgb, w : force.
    sky: vec4<f32>,
    // Sol sous l'horizon (rayons perdus vers le bas).
    ground: vec4<f32>,
    // x : nombre de cascades, y : rayons par sonde, z : poids de la nouvelle valeur,
    // w : force de la lumière indirecte.
    settings: vec4<f32>,
    // x : épaississement des surfaces (voxels), y : seuil de contact (voxels),
    // z : marge des boîtes d'instances (voxels), w : nombre de pas maximal d'un rayon.
    misc: vec4<f32>,
    // x : n° d'image, y : options (1 actif, 2 reflets, 4 RT matériel, 128 rebonds de l'image
    // calculés pour chaque pixel), z : lumières
    // ponctuelles, w : cascades à reconstruire (bits).
    frame: vec4<u32>,
    // x : travaux d'assemblage, y : voxels à assembler, z : groupes en x, w : libre.
    jobs: vec4<u32>,
    // 8 lampes : (position, portée), (couleur × intensité, forme).
    points: array<vec4<f32>, 16>,
    // Formes des lampes (3 lignes chacune), puis profils moyens (4 lignes chacune).
    lamp_rows: array<vec4<f32>, 56>,
    // Blocs de 4³ voxels à reconstruire dans chaque cascade : un bit par bloc, rangés en x, z, y.
    dirty_blocks: array<vec4<u32>, 48>,
};

struct ProbeState {
    // xyz : décalage de la sonde (sortie des murs), w : 1 = active, 0 = dans un mur.
    offset: vec4<f32>,
    // xyz : coordonnée monde de la sonde, w : 1 = à remettre à zéro (vient d'entrer).
    coord: vec4<i32>,
};

fn lueur_voxel(c: i32) -> f32 {
    return lueur.cascades[c].w;
}

fn lueur_cascade_count() -> i32 {
    return i32(lueur.settings.x);
}

fn lueur_extent(c: i32) -> vec3<f32> {
    return vec3<f32>(f32(FIELD_X), f32(FIELD_Y), f32(FIELD_Z)) * lueur_voxel(c);
}

// Plus petite cascade qui contient `p` à `margin` voxels du bord ; -1 sinon.
fn lueur_cascade_at(p: vec3<f32>, margin: f32) -> i32 {
    let count = lueur_cascade_count();
    for (var c = 0; c < count; c++) {
        let v = (p - lueur.cascades[c].xyz) / lueur_voxel(c);
        let dims = vec3<f32>(f32(FIELD_X), f32(FIELD_Y), f32(FIELD_Z));
        if all(v >= vec3<f32>(margin)) && all(v <= dims - vec3<f32>(margin)) {
            return c;
        }
    }
    return -1;
}

// Coordonnées de texture du champ pour le point `p` dans la cascade `c` (y borné à la
// tranche de la cascade pour ne pas filtrer avec la voisine).
fn lueur_field_uvw(c: i32, p: vec3<f32>) -> vec3<f32> {
    var v = (p - lueur.cascades[c].xyz) / lueur_voxel(c);
    v.y = clamp(v.y, 0.5, f32(FIELD_Y) - 0.5);
    return vec3<f32>(
        v.x / f32(FIELD_X),
        (v.y + f32(FIELD_Y * c)) / f32(FIELD_Y * MAX_LUEUR_CASCADES),
        v.z / f32(FIELD_Z),
    );
}

// Distance à la scène (m) et côté du voxel de la cascade utilisée ; (1e9, 0) hors de tout.
fn lueur_distance(p: vec3<f32>) -> vec2<f32> {
    let c = lueur_cascade_at(p, 0.5);
    if c < 0 {
        return vec2<f32>(1e9, 0.0);
    }
    let d = textureSampleLevel(lueur_field, lueur_sampler, lueur_field_uvw(c, p), 0.0).r;
    return vec2<f32>(d, lueur_voxel(c));
}

// Marche dans le champ de distance : distance du premier contact, ou -1 (sorti / trop loin).
fn lueur_march(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var t = 0.0;
    for (var i = 0; i < steps; i++) {
        let s = lueur_distance(origin + dir * t);
        if s.y == 0.0 {
            return -1.0;
        }
        if s.x < s.y * lueur.misc.y {
            return t;
        }
        t += max(s.x, s.y * 0.4);
        if t > max_t {
            return -1.0;
        }
    }
    // Pas épuisés (rayon rasant un mur, coin) : compté comme touché. Le compter comme
    // ciel ferait fuir la lumière dans une pièce fermée.
    return t;
}

// Ombre douce dans le champ (1 = visible).
fn lueur_soft_visibility(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var t = 0.0;
    var vis = 1.0;
    for (var i = 0; i < steps; i++) {
        let s = lueur_distance(origin + dir * t);
        if s.y == 0.0 {
            return vis;
        }
        if s.x < s.y * lueur.misc.y {
            return 0.0;
        }
        vis = min(vis, 6.0 * s.x / max(t, s.y));
        t += max(s.x, s.y * 0.4);
        if t > max_t {
            return vis;
        }
    }
    // Pas épuisés : à l'ombre (même raison que `lueur_march`).
    return 0.0;
}

// --- Couleurs compactes (rgb9e5, comme le format GPU du même nom) -----------------------

// 2 puissance `e`, exact et sans la fonction lente `exp2` : un pixel lit jusqu'à 24 couleurs.
fn lueur_power_of_two(e: i32) -> f32 {
    return bitcast<f32>(u32(e + 127) << 23u);
}

fn lueur_pack_rgb9e5(c: vec3<f32>) -> u32 {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(65408.0));
    let m = max(max(v.x, v.y), v.z);
    if m < 1e-7 {
        return 0u;
    }
    let e = max(-16, i32(floor(log2(m))) + 1);
    var scale = lueur_power_of_two(9 - e);
    var mant = vec3<u32>(round(v * scale));
    var ex = e;
    if max(max(mant.x, mant.y), mant.z) > 511u {
        ex += 1;
        scale = lueur_power_of_two(9 - ex);
        mant = vec3<u32>(round(v * scale));
    }
    let biased = u32(clamp(ex + 15, 0, 31));
    return min(mant.x, 511u) | (min(mant.y, 511u) << 9u) | (min(mant.z, 511u) << 18u) | (biased << 27u);
}

fn lueur_unpack_rgb9e5(v: u32) -> vec3<f32> {
    let e = i32(v >> 27u) - 15 - 9;
    let s = lueur_power_of_two(e);
    return vec3<f32>(f32(v & 511u), f32((v >> 9u) & 511u), f32((v >> 18u) & 511u)) * s;
}

// --- Cache monde ------------------------------------------------------------------------

// Face enfouie dans la géométrie (ignorée à la lecture).
const LUEUR_BURIED: u32 = 0xFFFFFFFFu;

fn lueur_cache_face(c: i32, v: vec3<i32>, face: i32, w: f32, acc: ptr<function, vec4<f32>>) {
    if w <= 0.0 {
        return;
    }
    let raw = textureLoad(lueur_cache, lueur_cache_texel(c, v, face), 0).r;
    if raw == LUEUR_BURIED {
        return;
    }
    *acc += vec4<f32>(lueur_unpack_rgb9e5(raw) * w, w);
}

// Faces 0 à 5 : radiance sortante ; 6 à 11 : irradiance indirecte de la même face.
fn lueur_cache_texel(c: i32, v: vec3<i32>, face: i32) -> vec3<i32> {
    return vec3<i32>(v.x + FIELD_X * (face % 3), v.y + FIELD_Y * c, v.z + FIELD_Z * (face / 3));
}

fn lueur_axis(face: i32) -> vec3<f32> {
    switch face {
        case 0: { return vec3<f32>(1.0, 0.0, 0.0); }
        case 1: { return vec3<f32>(0.0, 1.0, 0.0); }
        case 2: { return vec3<f32>(0.0, 0.0, 1.0); }
        case 3: { return vec3<f32>(-1.0, 0.0, 0.0); }
        case 4: { return vec3<f32>(0.0, -1.0, 0.0); }
        default: { return vec3<f32>(0.0, 0.0, -1.0); }
    }
}

// Lumière renvoyée vers `-dir` par la surface au point `p` (lu dans le cache monde : faces
// tournées vers l'arrivée du rayon). Voxel le plus proche dans la plus petite cascade.
fn lueur_cache_radiance(p: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let c = lueur_cascade_at(p, 0.0);
    if c < 0 {
        return vec3<f32>(0.0);
    }
    var acc = lueur_cache_towards(c, p, dir);
    if acc.a <= 0.0 {
        // Coin : aucune face de ce voxel ne regarde le rayon, le voxel d'avant répond.
        acc = lueur_cache_towards(c, p - dir * lueur_voxel(c), dir);
    }
    return acc.rgb / max(acc.a, 1e-4);
}

// Faces du voxel de `p` tournées vers l'arrivée du rayon, pondérées par le carré du cosinus.
fn lueur_cache_towards(c: i32, p: vec3<f32>, dir: vec3<f32>) -> vec4<f32> {
    let v = clamp(
        vec3<i32>(floor((p - lueur.cascades[c].xyz) / lueur_voxel(c))),
        vec3<i32>(0),
        vec3<i32>(FIELD_X - 1, FIELD_Y - 1, FIELD_Z - 1),
    );
    let w = max(-dir, vec3<f32>(0.0));
    let wn = max(dir, vec3<f32>(0.0));
    var acc = vec4<f32>(0.0);
    lueur_cache_face(c, v, 0, w.x * w.x, &acc);
    lueur_cache_face(c, v, 1, w.y * w.y, &acc);
    lueur_cache_face(c, v, 2, w.z * w.z, &acc);
    lueur_cache_face(c, v, 3, wn.x * wn.x, &acc);
    lueur_cache_face(c, v, 4, wn.y * wn.y, &acc);
    lueur_cache_face(c, v, 5, wn.z * wn.z, &acc);
    return acc;
}

// Lumière du ciel pour un rayon perdu.
fn lueur_sky(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y, -1.0, 1.0);
    let sky = lueur.sky.rgb * (0.65 + 0.35 * max(up, 0.0));
    return select(lueur.ground.rgb, sky, up >= 0.0) * lueur.sky.w;
}

// --- Sondes ------------------------------------------------------------------------------

fn lueur_spacing(c: i32) -> f32 {
    return lueur_voxel(c) * PROBE_STEP;
}

fn lueur_mod(a: i32, n: i32) -> i32 {
    return ((a % n) + n) % n;
}

// Emplacement (x, y, z) de stockage de la sonde locale `i` de la cascade `c`.
fn lueur_probe_slot(c: i32, i: vec3<i32>) -> vec3<i32> {
    let g = lueur.bases[c].xyz + i;
    return vec3<i32>(lueur_mod(g.x, PROBE_X), lueur_mod(g.y, PROBE_Y), lueur_mod(g.z, PROBE_Z));
}

fn lueur_probe_index(c: i32, slot: vec3<i32>) -> i32 {
    return c * PROBES_PER_CASCADE + slot.x + PROBE_X * (slot.y + PROBE_Y * slot.z);
}

fn lueur_probe_center(c: i32, i: vec3<i32>) -> vec3<f32> {
    return lueur.cascades[c].xyz + (vec3<f32>(i) + vec3<f32>(0.5)) * lueur_spacing(c);
}

// Octaèdre : direction unitaire ↔ carré [-1, 1]².
fn lueur_oct_encode(n: vec3<f32>) -> vec2<f32> {
    let l1 = abs(n.x) + abs(n.y) + abs(n.z);
    var p = n.xz / max(l1, 1e-6);
    if n.y < 0.0 {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
        p = (vec2<f32>(1.0) - abs(p.yx)) * s;
    }
    return p;
}

fn lueur_oct_decode(e: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(e.x, 1.0 - abs(e.x) - abs(e.y), e.y);
    if n.y < 0.0 {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), n.xz >= vec2<f32>(0.0));
        let xz = (vec2<f32>(1.0) - abs(n.zx)) * s;
        n = vec3<f32>(xz.x, n.y, xz.y);
    }
    return normalize(n);
}

// Coordonnées UV, dans l'atlas, de la direction `dir` de la sonde rangée en `slot`.
fn lueur_atlas_uv(c: i32, slot: vec3<i32>, dir: vec3<f32>) -> vec2<f32> {
    let tile = vec2<f32>(f32(slot.x + PROBE_X * slot.y), f32(slot.z + PROBE_Z * c));
    let o = lueur_oct_encode(dir) * 0.5 + vec2<f32>(0.5);
    let px = tile * f32(TILE) + vec2<f32>(1.0) + o * TILE_IN;
    return px / vec2<f32>(ATLAS_W, ATLAS_H);
}

// Irradiance d'une cascade au point `p` de normale `n` (`bias_dir` : décalage anti-fuite,
// normale + vue). Pondération : trilinéaire × orientation × visibilité de Tchebychev.
// Vrai si le segment a → b ne traverse pas de géométrie (petite marche dans le champ).
// Coupe les fuites des sondes situées derrière un sol ou un mur mince.
// `grace` (en voxels) : début du segment ignoré s'il démarre dans une surface voisine (coin).
fn lueur_segment_open(a: vec3<f32>, b: vec3<f32>, voxel: f32, grace: f32) -> bool {
    let delta = b - a;
    let len = length(delta);
    if len < 1e-4 {
        return true;
    }
    let dir = delta / len;
    var t = 0.0;
    for (var k = 0; k < 8; k++) {
        // Pas minimal : demi-voxel du champ le plus fin à cet endroit (pas celui de la
        // cascade des sondes, trop gros pour voir un mur mince).
        // « Dedans » franc seulement : près d'une surface, le champ grossi est un peu
        // négatif sans qu'il y ait de mur entre les deux (coins, bas des murs).
        let s = lueur_distance(a + dir * t);
        if s.x < 0.0 && t >= grace * min(s.y, voxel) {
            return false;
        }
        t += max(s.x, min(s.y, voxel) * 0.5);
        if t >= len {
            return true;
        }
    }
    return true;
}

fn lueur_cascade_irradiance(c: i32, p: vec3<f32>, n: vec3<f32>, bias_dir: vec3<f32>, grace: f32) -> vec4<f32> {
    let spacing = lueur_spacing(c);
    let counts = vec3<i32>(PROBE_X, PROBE_Y, PROBE_Z);
    let pb = p + bias_dir * (0.25 * spacing);
    let g = clamp(
        (pb - lueur.cascades[c].xyz) / spacing - vec3<f32>(0.5),
        vec3<f32>(0.0),
        vec3<f32>(counts - vec3<i32>(1)),
    );
    let base = min(vec3<i32>(floor(g)), counts - vec3<i32>(2));
    let f = g - vec3<f32>(base);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    // Repli sans test de Chebyshev (sondes vues par le test de segment seulement).
    var open_sum = vec3<f32>(0.0);
    var open_weight = 0.0;
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let i = base + o;
        let slot = lueur_probe_slot(c, i);
        let state = lueur_probes[lueur_probe_index(c, slot)];
        if state.offset.w < 0.5 {
            continue;
        }
        let probe = lueur_probe_center(c, i) + state.offset.xyz;
        if grace >= 0.0 && !lueur_segment_open(p + n * (lueur_voxel(c) * 0.5), probe, lueur_voxel(c), grace) {
            continue;
        }
        let tri = mix(vec3<f32>(1.0) - f, f, vec3<f32>(o));
        var w = max(tri.x * tri.y * tri.z, 1e-4);
        let to_probe = probe - p;
        let back = (dot(normalize(to_probe + vec3<f32>(1e-5)), n) + 1.0) * 0.5;
        w *= back * back + 0.2;
        let e = textureSampleLevel(lueur_irr, lueur_sampler, lueur_atlas_uv(c, slot, n), 0.0).rgb;
        open_sum += e * w;
        open_weight += w;
        // Visibilité : distance moyenne aux obstacles vue de la sonde vers le point.
        let from_probe = pb - probe;
        let r = length(from_probe);
        let m = textureSampleLevel(lueur_vis, lueur_sampler, lueur_atlas_uv(c, slot, from_probe / max(r, 1e-5)), 0.0).rg;
        if r > m.x {
            let variance = abs(m.y - m.x * m.x);
            let dd = r - m.x;
            let cheb = variance / (variance + dd * dd);
            w *= max(cheb * cheb * cheb, 0.0);
        }
        // Écrase les poids très faibles (évite le voile des sondes cachées).
        if w < 0.2 {
            w = w * w * w * 25.0;
        }
        sum += e * w;
        weight += w;
    }
    // Coins, bas des murs : Chebyshev peut refuser toutes les sondes (les moments sont
    // trop grossiers si près d'une surface). On retombe alors sur les sondes que le test
    // de segment voit, qui ne fuient pas à travers les murs.
    let fallback = open_sum / max(open_weight, 1e-5);
    let strict = sum / max(weight, 1e-5);
    let trust = clamp(weight / 0.05, 0.0, 1.0);
    let e = select(mix(fallback, strict, trust), vec3<f32>(0.0), open_weight <= 0.0);
    return vec4<f32>(e, max(weight, open_weight));
}

// Irradiance indirecte (W/m²) au point `p` de normale `n` ; alpha 0 = hors des cascades.
// Fondu vers la cascade suivante près des bords.
// `grace` : 0 dans le cache monde (strict, sinon la lumière fuit par rebonds) ; négatif :
// pas de test de segment (repli de l'image pour les objets loin des surfaces, moins cher).
fn lueur_irradiance(p: vec3<f32>, n: vec3<f32>, bias_dir: vec3<f32>, grace: f32) -> vec4<f32> {
    let c = lueur_cascade_at(p, PROBE_STEP);
    if c < 0 {
        return vec4<f32>(0.0);
    }
    let a = lueur_cascade_irradiance(c, p, n, bias_dir, grace);
    // Distance au bord de la cascade, en sondes.
    let v = (p - lueur.cascades[c].xyz) / lueur_spacing(c);
    let dims = vec3<f32>(f32(PROBE_X), f32(PROBE_Y), f32(PROBE_Z));
    let edge = min(min(v.x, dims.x - v.x), min(min(v.y, dims.y - v.y), min(v.z, dims.z - v.z)));
    let fade = clamp(edge - 1.0, 0.0, 1.0);
    if fade >= 1.0 || c + 1 >= lueur_cascade_count() {
        return vec4<f32>(a.rgb, 1.0);
    }
    let b = lueur_cascade_irradiance(c + 1, p, n, bias_dir, grace);
    return vec4<f32>(mix(b.rgb, a.rgb, fade), 1.0);
}

// Reflet brillant : rayon dans le champ depuis `p` (normale `n`) dans la direction `r` ;
// alpha 0 si le rayon se perd (le ciel / la sonde de réflexion prennent le relais).
fn lueur_reflection(p: vec3<f32>, n: vec3<f32>, r: vec3<f32>) -> vec4<f32> {
    let c = lueur_cascade_at(p, 0.5);
    if c < 0 {
        return vec4<f32>(0.0);
    }
    let origin = p + n * lueur_voxel(c) * 1.5;
    let far = length(lueur_extent(lueur_cascade_count() - 1));
    let t = lueur_march(origin, r, far, 48);
    if t < 0.0 {
        return vec4<f32>(0.0);
    }
    return vec4<f32>(lueur_cache_radiance(origin + r * t, r), 1.0);
}

// Irradiance indirecte lue dans le cache monde (faces 6 à 11), interpolée entre les 8
// voxels voisins ; alpha = poids des voxels valides (0 loin des surfaces : objet mobile).
// Bien moins cher que les sondes pour chaque pixel ; le test de fuite est déjà fait.
fn lueur_surface_irradiance(p: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let c = lueur_cascade_at(p, 1.0);
    if c < 0 {
        return vec4<f32>(0.0);
    }
    let voxel = lueur_voxel(c);
    let q = (p + n * (voxel * 0.5) - lueur.cascades[c].xyz) / voxel - vec3<f32>(0.5);
    let base = vec3<i32>(floor(q));
    let f = q - vec3<f32>(base);
    let nw = n * n;
    let fx = select(9, 6, n.x >= 0.0);
    let fy = select(10, 7, n.y >= 0.0);
    let fz = select(11, 8, n.z >= 0.0);
    let hi = vec3<i32>(FIELD_X - 1, FIELD_Y - 1, FIELD_Z - 1);
    var acc = vec4<f32>(0.0);
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let v = clamp(base + o, vec3<i32>(0), hi);
        let tri = mix(vec3<f32>(1.0) - f, f, vec3<f32>(o));
        let w = tri.x * tri.y * tri.z;
        lueur_cache_face(c, v, fx, w * nw.x, &acc);
        lueur_cache_face(c, v, fy, w * nw.y, &acc);
        lueur_cache_face(c, v, fz, w * nw.z, &acc);
    }
    return vec4<f32>(acc.rgb / max(acc.a, 1e-4), acc.a);
}

// Éclairement approché et sans à-coup d'un pixel à l'autre : les huit sondes voisines, sans test de
// visibilité (celles qui sont derrière la surface comptent à peine). Le shader des surfaces le met
// dans l'image quand des rayons calculent ensuite les rebonds de chaque pixel : ils disent de
// combien il s'en écarte (`bounced`). Des taches ou un coin noir se verraient dans leur rapport.
// Fondu d'une cascade à la suivante ; hors de la dernière, ses sondes du bord répondent. Un saut se
// lirait des deux côtés d'un mur posé juste dessus, un pixel sur deux.
fn lueur_ambient(p: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let last = lueur_cascade_count() - 1;
    let c = lueur_cascade_at(p, PROBE_STEP);
    if c < 0 {
        return lueur_ambient_in(last, p, n);
    }
    let near = lueur_ambient_in(c, p, n);
    let v = (p - lueur.cascades[c].xyz) / lueur_spacing(c);
    let dims = vec3<f32>(f32(PROBE_X), f32(PROBE_Y), f32(PROBE_Z));
    let edge = min(min(v.x, dims.x - v.x), min(min(v.y, dims.y - v.y), min(v.z, dims.z - v.z)));
    let fade = clamp(edge - 1.0, 0.0, 1.0);
    if c == last || fade >= 1.0 {
        return near;
    }
    let far = lueur_ambient_in(c + 1, p, n);
    return mix(far, near, fade);
}

fn lueur_ambient_in(c: i32, p: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let spacing = lueur_spacing(c);
    let counts = vec3<i32>(PROBE_X, PROBE_Y, PROBE_Z);
    let g = (p - lueur.cascades[c].xyz) / spacing - vec3<f32>(0.5);
    let base = clamp(vec3<i32>(floor(g)), vec3<i32>(0), counts - vec3<i32>(2));
    let f = clamp(g - vec3<f32>(base), vec3<f32>(0.0), vec3<f32>(1.0));
    var sum = vec4<f32>(0.0);
    for (var k = 0; k < 8; k++) {
        let o = vec3<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1);
        let slot = lueur_probe_slot(c, base + o);
        let state = lueur_probes[lueur_probe_index(c, slot)];
        if state.offset.w < 0.5 {
            continue;
        }
        let tri = mix(vec3<f32>(1.0) - f, f, vec3<f32>(o));
        let to = lueur_probe_center(c, base + o) + state.offset.xyz - p;
        let front = smoothstep(-0.1, 0.4, dot(to, n) / spacing) + 0.01;
        let w = tri.x * tri.y * tri.z * front;
        sum += vec4<f32>(textureSampleLevel(lueur_irr, lueur_sampler, lueur_atlas_uv(c, slot, n), 0.0).rgb, 1.0) * w;
    }
    // Aucune sonde utile autour : le ciel. Il compte un peu partout, pour que rien ne saute au passage
    // d'une maille à l'autre, où quatre des huit sondes changent.
    sum += vec4<f32>(lueur.sky.rgb * lueur.sky.w * 3.14159265 + 1e-3, 1.0) * 2e-3;
    return vec4<f32>(sum.rgb / sum.a, 1.0);
}

// Irradiance de Lueur au point donné (a : confiance).
// Surfaces de la scène : irradiance du cache monde (8 voxels), sans fuite à travers les murs. Objets
// sans champ (personnages, loin des surfaces) : sondes du cache de radiance.
fn lueur_known(p: vec3<f32>, n: vec3<f32>, v: vec3<f32>) -> vec4<f32> {
    let li = lueur_surface_irradiance(p, n);
    if li.a >= 0.25 {
        return li;
    }
    let probes = lueur_irradiance(p, n, normalize(n * 0.6 + v * 0.4), -1.0);
    return vec4<f32>(mix(probes.rgb, li.rgb, li.a * 4.0), probes.a);
}

// Irradiance mise dans l'image par le shader des surfaces (a : confiance).
fn lueur_received(p: vec3<f32>, n: vec3<f32>, v: vec3<f32>) -> vec4<f32> {
    if (lueur.frame.y & 128u) != 0u {
        return lueur_ambient(p, n);
    }
    return lueur_known(p, n, v);
}

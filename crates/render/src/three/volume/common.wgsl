// Phase 123 — fumée et feu volumétriques : grandeurs communes à la simulation et à
// l'affichage. Unités SI ; températures en kelvins.

// Maillage : cellules cubiques de côté `h` de l'indice `lo` à l'indice `hi` de chaque axe, puis
// de plus en plus larges vers les bords (phase 191 : fin dans la flamme, gros dans la fumée).
struct Mesh {
    // xyz : coin bas de la grille (monde), w : côté d'une cellule fine (m).
    origin_h: vec4<f32>,
    // Premier et dernier indices de la partie fine.
    lo: vec4<f32>,
    hi: vec4<f32>,
    // Taux de croissance des cellules par indice, hors de la partie fine ; 0 : grille régulière.
    growth: vec4<f32>,
    // Décalage (m) qui met l'indice 0 au coin de la grille.
    base: vec4<f32>,
};

struct VolumeParams {
    mesh: Mesh,
    // Maillage de l'état repris (`cs_inherit`) ; lo.w : unité de la quantité de mouvement (entière),
    // hi.w : mélange par les tourbillons plus petits qu'une cellule (voir `mixed`).
    past: Mesh,
    // xyz : cellules, w : nombre d'obstacles.
    dims: vec4<u32>,
    // dt (s), temps simulé (s), pondération SOR, graine.
    time: vec4<f32>,
    // xyz : centre de la source (repère de la grille, m), w : rayon (m).
    source: vec4<f32>,
    // Ajouts de ce pas, en kg par cellule source : combustible, aérosol ; z : combustible
    // de la bouffée ; w : rayon de la bouffée (m).
    feed: vec4<f32>,
    // x : chaleur de combustion / cp (K), y : kg d'O₂ par kg de combustible,
    // z : suie formée par kg brûlé, w : durée de mélange (s).
    fuel: vec4<f32>,
    // x : enthalpie de la fumée émise (K), y : tourbillons, z : hauteur de la source (m),
    // w : 1 si le bas de la grille est un sol.
    misc: vec4<f32>,
    // xyz : vent (m/s), w : taille du foyer, pour ce que la fumée retient de son
    // propre rayonnement (m).
    wind: vec4<f32>,
    // rgb : albédo de la fumée, w : éclat des flammes.
    look: vec4<f32>,
    // xyz : position de la lumière tirée de ce volume (exclue de son propre éclairage),
    // w : fraction de pas écoulée depuis le dernier état (s).
    light: vec4<f32>,
    // Unités des sommes entières (par kg) : enthalpie, suie, combustible, mélange.
    units: vec4<f32>,
    // x : température de la suie dans les flammes (K), y : numéro du pas.
    glow: vec4<f32>,
    // Vent selon la hauteur — x : rugosité du sol (m), y : 1 / ln((h + z0) / z0) à la hauteur h où
    // `wind` est donné (0 : vent égal partout), z : hauteur du sol (repère de la grille, m),
    // w : 1 si l'état repris donne aussi sa pression.
    air: vec4<f32>,
};

// Position (repère de la grille, m) de l'indice `i`, entier sur les faces basses des cellules.
fn mesh_place(m: Mesh, i: vec3<f32>) -> vec3<f32> {
    let k = max(m.growth.xyz, vec3<f32>(1e-6));
    let up = max(i - m.hi.xyz, vec3<f32>(0.0));
    let down = max(m.lo.xyz - i, vec3<f32>(0.0));
    let far = select(up - down, (exp(k * up) - exp(k * down)) / k, m.growth.xyz > vec3<f32>(0.0));
    return m.base.xyz + m.origin_h.w * (clamp(i, m.lo.xyz, m.hi.xyz) + far);
}

// Inverse de `mesh_place`.
fn mesh_index(m: Mesh, p: vec3<f32>) -> vec3<f32> {
    let q = (p - m.base.xyz) / m.origin_h.w;
    let k = max(m.growth.xyz, vec3<f32>(1e-6));
    let up = max(q - m.hi.xyz, vec3<f32>(0.0));
    let down = max(m.lo.xyz - q, vec3<f32>(0.0));
    let far = select(up - down, (log(1.0 + k * up) - log(1.0 + k * down)) / k, m.growth.xyz > vec3<f32>(0.0));
    return clamp(q, m.lo.xyz, m.hi.xyz) + far;
}

fn place_of(i: vec3<f32>) -> vec3<f32> {
    return mesh_place(P.mesh, i);
}

fn index_of(p: vec3<f32>) -> vec3<f32> {
    return mesh_index(P.mesh, p);
}

// Côtés de la cellule `c` (m).
fn widths(c: vec3<i32>) -> vec3<f32> {
    let i = vec3<f32>(c);
    return place_of(i + 1.0) - place_of(i);
}

// Distance (m) du centre de la cellule `c` à celui de sa voisine d'en dessous, par axe.
fn spans(c: vec3<i32>) -> vec3<f32> {
    let i = vec3<f32>(c);
    return place_of(i + 0.5) - place_of(i - 0.5);
}

fn grid_size() -> vec3<f32> {
    return place_of(vec3<f32>(P.dims.xyz));
}

// Vent à la hauteur du point `p` (repère de la grille) : profil logarithmique au-dessus du sol.
fn wind_at(p: vec3<f32>) -> vec3<f32> {
    if P.air.y <= 0.0 {
        return P.wind.xyz;
    }
    return P.wind.xyz * log(1.0 + max(p.y - P.air.z, 0.0) / P.air.x) * P.air.y;
}

// Paquet de cellules lumineuses, relu aussi par le CPU (lumière de la scène, mesures).
struct Cluster {
    // xyz : centre de l'émission (repère de la grille), w : dispersion (m²).
    center: vec4<f32>,
    // rgb : intensité émise (par stéradian), w : suie (kg).
    emission: vec4<f32>,
    // rgb : intensité qui sort du nuage, w : enthalpie (J).
    escaped: vec4<f32>,
    // x : chaleur dégagée (W), y : rayonnement perdu (W), z : divergence restante (max, 1/s),
    // w : volume de gaz chaud (m³, plus de 600 K au-dessus de l'air).
    power: vec4<f32>,
    // Plus grandes valeurs — x : hauteur d'une flamme (m, plus de 500 K au-dessus de l'air),
    // y : vitesse verticale (m/s), z : température (K).
    peak: vec4<f32>,
};

const CLUSTERS: vec3<u32> = vec3<u32>(4u, 6u, 4u);

// Tranches horizontales du volume : l'affichage ne parcourt que ce qu'elles contiennent. Chacune
// garde, en LAYER_UNITS-ièmes de la taille de la grille, l'écart de sa boîte au coin bas (LAYER_UNITS
// moins le coin bas) puis son coin haut ; zéro partout : tranche vide.
const LAYERS: u32 = 16u;
const LAYER_UNITS: f32 = 65535.0;

const T0: f32 = 293.15;
const RHO0: f32 = 1.204;
const GRAVITY: f32 = 9.81;
const CP0: f32 = 1005.0;
// Extinction massique de la suie (Mulholland et Croarkin, 2000), m²/kg.
const SOOT_EXTINCTION: f32 = 8700.0;
// Albédo de la suie dans la flamme.
const SOOT_ALBEDO: f32 = 0.2;
// Part de la chaleur d'une flamme qui part en rayonnement (0,3 à 0,35 pour la plupart des
// combustibles, manuel SFPE).
const RADIATIVE_FRACTION: f32 = 0.3;
const TAU4: f32 = 12.5663706;
const PLANCK_MIN: f32 = 700.0;
const PLANCK_STEP: f32 = 40.0;
const PLANCK_LAST: f32 = 62.0;

// Le scalaire « enthalpie » e = h / cp0 (K) ; cp croît avec la température
// (cp = 1005 + 0,4 ΔT), d'où l'écart de température ΔT.
fn temperature_excess(e: f32) -> f32 {
    return (sqrt(max(CP0 * CP0 + 804.0 * e, 0.0)) - CP0) / 0.4;
}

fn enthalpy(dt: f32) -> f32 {
    return dt + 0.2 * dt * dt / CP0;
}

// Coefficients optiques d'un gaz : extinction (1/m), et part absorbée.
struct Medium {
    extinction: f32,
    temperature: f32,
    albedo: vec3<f32>,
};

// s : enthalpie, suie, combustible, fraction de mélange.
fn medium(s: vec4<f32>, smoke_albedo: vec3<f32>) -> Medium {
    var m: Medium;
    m.temperature = T0 + temperature_excess(s.x);
    m.extinction = SOOT_EXTINCTION * max(s.y, 0.0) * RHO0 * T0 / m.temperature;
    // Dans la flamme, c'est de la suie nue ; refroidie, elle se charge et s'éclaircit.
    m.albedo = mix(smoke_albedo, vec3<f32>(SOOT_ALBEDO), smoothstep(600.0, 1000.0, m.temperature));
    return m;
}

fn hash31(p: vec3<f32>) -> f32 {
    let q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(hash31(i), hash31(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(hash31(i + vec3<f32>(0.0, 1.0, 0.0)), hash31(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(hash31(i + vec3<f32>(0.0, 0.0, 1.0)), hash31(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(hash31(i + vec3<f32>(0.0, 1.0, 1.0)), hash31(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

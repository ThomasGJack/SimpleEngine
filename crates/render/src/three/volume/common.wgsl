// Phase 123 — fumée et feu volumétriques : grandeurs communes à la simulation et à
// l'affichage. Unités SI ; températures en kelvins.

struct VolumeParams {
    // xyz : coin bas de la grille (monde), w : côté d'une cellule (m).
    origin_h: vec4<f32>,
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
    // x : température de la suie dans les flammes (K).
    glow: vec4<f32>,
};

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

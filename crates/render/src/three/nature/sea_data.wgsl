// Mer réelle (phase 196) : ce que partagent le calcul des nappes et le dessin. Les lois sont
// celles de `crates/sea`, que lisent aussi les bateaux.

const SEA_LEVELS: i32 = 9;
const SEA_GRAVITY: f32 = 9.81;

struct SeaWave {
    // xy : nombre d'onde au large (rad/m) ; z : demi-hauteur (m) ; w : phase à l'origine de l'image.
    wave: vec4<f32>,
    // x : couche de la carte de la côte ; yz : cosinus et sinus de ce dont sa phase a tourné
    // depuis le troisième instant passé ; w : taille du nombre d'onde.
    more: vec4<f32>,
    // De même pour les deux premiers.
    past: vec4<f32>,
};

struct SeaSheet {
    // xy : coin de la nappe ; z : pas (m) ; w : vagues à compter.
    place: vec4<f32>,
    // x : variance des pentes laissées de côté ; y : part de la hauteur gardée ; z : écart
    // type de la cambrure gardée ; w : part de la cambrure entière.
    lost: vec4<f32>,
    // x : âge de la nappe (s). Une nappe lointaine sert plusieurs images : ses vagues sont
    // calculées à l'instant où elle a été faite.
    clock: vec4<f32>,
};

struct Sea {
    // xy : centre ; zw : demi-taille de l'étendue.
    extent: vec4<f32>,
    // x : niveau ; y : hauteur significative ; z : longueur au large ; w : pulsation moyenne.
    state: vec4<f32>,
    // xy : vent ; zw : sens moyen de la marche.
    wind: vec4<f32>,
    // x : cambrure où une vague du large moutonne, en écarts types ; y : part de la mer blanche ;
    // z : points par côté d'une nappe ; w : taille d'un pixel à un mètre (m).
    white: vec4<f32>,
    // xy : coin de la carte de la côte ; z : pas des trajets ; w : pas du relevé.
    coast: vec4<f32>,
    // Points des trajets, puis du relevé ; zéro : pas de côte.
    grids: vec4<f32>,
    // Dessin. x : angle du premier rayon ; y : ouverture ; zw : plus petite et plus grande distance.
    fan: vec4<f32>,
    // x : rayons ; y : anneaux ; z : pas entre deux points, en part de la distance ;
    // w : variance des pentes trop fines pour les motifs.
    mesh: vec4<f32>,
    // x : image dans la suite que l'anticrénelage temporel réunit ; 0 sans lui ;
    // y : nappe la plus fine dont la plus courte vague a besoin.
    look: vec4<f32>,
    // Place de l'origine dans chaque motif de rides, deux par vecteur.
    tiles: array<vec4<f32>, 2>,
    // Variance des pentes de chaque motif.
    fine: vec4<f32>,
    sheets: array<SeaSheet, 9>,
    waves: array<SeaWave, 96>,
    // Rides : xy : nombre d'onde ; z : demi-hauteur ; w : phase. 32 par motif.
    ripples: array<vec4<f32>, 128>,
};

// Pas (m) d'une nappe qui sait encore porter les plus longues rides.
const CHOP_CELL: f32 = 1.2;
// Motifs de rides, des plus longues aux plus courtes : côté (m), et taille d'un pixel qui
// commence à les couvrir.
const TILES: i32 = 4;

fn tile_side(i: i32) -> f32 {
    return vec4<f32>(97.0, 23.0, 6.1, 1.9)[i];
}

fn tile_blur(i: i32) -> f32 {
    return vec4<f32>(1.2, 0.35, 0.09, 0.02)[i];
}

fn sea_step(from_: f32, to: f32, x: f32) -> f32 {
    let t = clamp((x - from_) / (to - from_), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

fn iribarren(slope: f32, height: f32, length_: f32) -> f32 {
    return slope / sqrt(max(height / max(length_, 1e-3), 1e-9));
}

fn breaker_index(xi: f32) -> f32 {
    return 1.06 + 0.14 * log(clamp(xi, 0.05, 2.0));
}

// Niveau moyen et va-et-vient sur la plage (Stockdon et al., 2006).
fn run_up(slope: f32, height: f32, length_: f32) -> vec2<f32> {
    let s = clamp(slope, 0.0, 0.2);
    let size = height * length_;
    return vec2<f32>(0.35 * s * sqrt(size), sqrt(size * (0.563 * s * s + 0.004)));
}

struct SeaForm {
    limit: f32,
    swash: f32,
    setup: f32,
    number: f32,
    depth: f32,
    shallow: bool,
};

fn sea_form(state: vec4<f32>, depth: f32, slope: f32, spread: f32) -> SeaForm {
    var f: SeaForm;
    f.depth = depth;
    // Le sol boit le dernier film d'eau (SOAK de surf.rs).
    let soaked = max(0.03 - max(depth, 0.0), 0.0);
    if depth > state.z || spread < 1e-4 {
        f.limit = 1e6;
        f.swash = 0.0;
        f.setup = -soaked;
        f.number = state.w * state.w / SEA_GRAVITY;
        f.shallow = false;
        return f;
    }
    let index = breaker_index(iribarren(slope, state.y, state.z));
    let height = state.y * min(4.0 * spread / max(state.y, 1e-4), 1.0);
    let beach = run_up(slope, height, state.z);
    let wet = max(depth, 0.0);
    f.limit = index * wet / 2.0;
    f.swash = 0.55 / 1.4 * beach.y / (2.0 * spread);
    f.setup = 1.1 * beach.x * clamp(1.0 - wet / max(height / index, 1e-3), 0.0, 1.0) - soaked;
    let x = state.w * sqrt(max(wet, 0.1) / SEA_GRAVITY);
    f.number = state.w * state.w / SEA_GRAVITY * pow(max(1.0 - exp(-pow(x, 2.5)), 1e-6), -0.4);
    f.shallow = true;
    return f;
}

const SEA_MOST: f32 = 0.857;

// Déformation et dissymétrie d'une vague (Ruessink et al., 2012).
fn sea_bend(ursell: f32) -> vec2<f32> {
    let u = max(ursell, 1e-6);
    let much = SEA_MOST / (1.0 + exp((-0.471 - log2(u) * 0.30103) / 0.297));
    return vec2<f32>(much, -PI / 2.0 + PI / 2.0 * tanh(min(0.815 / pow(u, 0.672), 20.0)));
}

fn sea_ursell(f: SeaForm, a: f32) -> f32 {
    let kh = f.number * max(f.depth, 0.1);
    return 0.75 * a * f.number / (kh * kh * kh);
}

fn sea_loose(f: SeaForm) -> f32 {
    if !f.shallow {
        return 1.0;
    }
    return 1.0 - min(sea_bend(sea_ursell(f, min(f.limit, 1e3) * 0.5)).x / SEA_MOST, 1.0);
}

// Hauteur, puis rapport de la vague à sa limite.
fn sea_surface(f: SeaForm, c: f32, s: f32) -> vec2<f32> {
    if !f.shallow {
        return vec2<f32>(c + f.setup, 0.0);
    }
    let size = length(vec2<f32>(c, s));
    if size < 1e-5 {
        return vec2<f32>(f.setup, 0.0);
    }
    let limit = max(length(vec2<f32>(f.limit, f.swash * size)), 1e-4);
    let over = size / limit;
    // Même raccord que `Form::surface`, sans dépasser les nombres d'une carte graphique.
    let soft = select(over * pow(1.0 + pow(1.0 / max(over, 1e-3), 16.0), 0.0625), pow(1.0 + pow(over, 16.0), 0.0625), over < 1.0);
    let kept = size / soft;
    let cosine = c / size;
    let sine = s / size;
    let b = sea_bend(sea_ursell(f, kept));
    let b2 = 2.0 * b.x * b.x / (9.0 + 2.0 * b.x * b.x);
    let r = 2.0 * sqrt(b2) / (1.0 + b2);
    let phi = -b.y - PI / 2.0;
    let q = sqrt(1.0 - r * r);
    let shape = q * (cosine + r * sin(phi) / (1.0 + q)) / (1.0 - r * (sine * cos(phi) - cosine * sin(phi)));
    return vec2<f32>(f.setup + kept * shape, over);
}

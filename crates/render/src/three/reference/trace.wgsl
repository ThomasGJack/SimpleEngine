// Phase 149 — image de référence : path tracing complet de la scène.
//
// Résout l'équation du rendu par tirage au sort, sans réglage artistique : mêmes matériaux que
// le rendu temps réel (`brdf.wgsl`), textures, normales lissées, lampes en 1/d², objets
// lumineux, soleil avec son diamètre, ciel physique, verre réfracté et surfaces à alpha.
// Technique : à chaque impact, tirage d'une direction selon le matériau et tirage d'un point
// sur une source, réunis par pondération (Veach, « multiple importance sampling »).
enable wgpu_ray_query;

struct Params {
    inv_view_proj: mat4x4<f32>,
    // xyz : caméra ; w : luminance maximale d'un échantillon (0 = aucune limite).
    camera: vec4<f32>,
    // xyz : direction de propagation du soleil ; w : cosinus de son rayon apparent.
    sun_dir: vec4<f32>,
    // rgb : éclairement du soleil face à lui ; w : 1 si actif.
    sun_color: vec4<f32>,
    // rgb : fond uniforme ; w : 1 si le ciel vient de la table.
    sky: vec4<f32>,
    // Largeur, hauteur, échantillons déjà accumulés, échantillons à tracer.
    size: vec4<u32>,
    // Rebonds, lampes, objets lumineux, 1 si la scène a des surfaces transparentes.
    scene: vec4<u32>,
    // x : neige ; y : 1 si les tirages sont répartis entre images et pixels voisins ; z : 1 si chaque échantillon vise un point au hasard du pixel
    // (« ultra »).
    misc: vec4<f32>,
    // Cache de lumière : x : 1 s'il sert ; y : taille d'une case par mètre de distance.
    // Arbres des sources : z : première ligne de celui des objets lumineux, w : de celui des lampes
    // (0 : tirage selon la seule puissance).
    cache: vec4<f32>,
    // Réemploi des tirages : vues sans gigue, maintenant et à l'image précédente ; caméra
    // précédente, et w : 0 sans réemploi, 1 si les réservoirs sont à remplir, 2 s'ils sont aussi
    // à lire.
    steady_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    prev_camera: vec4<f32>,
    // x : 1 si des objets bougent (`tlas_moving` n'est pas vide) ; y : 1 si `cs_surface` s'occupe des
    // pixels qui ne sont pas éclairés à cette image ; z : lumière d'un blanc dessiné sans éclairage
    // (nombre à virgule) ; w : taille d'un pixel à un mètre (nombre à virgule).
    rays: vec4<u32>,
    // Phase 212 — eau dont la lumière est lancée en photons (`caustics/shade.wgsl`).
    water: array<vec4<f32>, 13>,
    // Phase 210 — objectif réel (`cs_trace`) : demi-largeur et demi-hauteur de l'ouverture dans le
    // monde (vers la droite et vers le bas de l'image), axe de visée. w : distance nette, lamelles,
    // 0. Ouverture nulle : sténopé.
    lens: array<vec4<f32>, 3>,
    // Vitres plates qui renvoient le soleil (`pane_seen`) : nombre, puis quatre lignes chacune
    // (`panes.rs`).
    pane_count: vec4<u32>,
    panes: array<vec4<f32>, 64>,
    brdf_table: array<vec4<u32>, 264>,
};

//#override

struct Instance {
    // Lignes de la matrice modèle → monde.
    rows: array<vec4<f32>, 3>,
    // Colonnes de la matrice des normales ; w : probabilité de tirage comme source.
    normal: array<vec4<f32>, 3>,
    tint: vec4<f32>,
    base_color: vec4<f32>,
    // rgb : émission du matériau.
    emissive: vec4<f32>,
    // metallic, roughness.
    params: vec4<f32>,
    // Premier mot des sommets, premier mot des indices, triangles, drapeaux
    // (1 transparent, 2 matériau d'instance, 4 matériau rendu avec le modèle standard, 8 lampe : ne
    // brille que du côté de ses normales, 64 feuille sans épaisseur, 128 vitre ou pneu, qui se salit
    // sans s'user, 256 et 512 : la lumière du soleil, celle des lampes, y est lancée en photons).
    mesh: vec4<u32>,
    // Premier texel, largeur, hauteur (0 = sans texture).
    texture: vec4<u32>,
    // `outline.w` : place de sa carte d'usure plus un (0 : neuf).
    material: Override,
};

// Phase 206 : tampon des matériaux de l'image tramée, où sont les cartes d'usure.
@group(0) @binding(20) var<storage, read> worn_objects: array<vec4<f32>>;
@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var tlas: acceleration_structure;
// Objets qui bougent : chaque rayon interroge les deux structures, sauf si celle-ci est vide.
@group(0) @binding(13) var tlas_moving: acceleration_structure;
@group(0) @binding(2) var<storage, read> instances: array<Instance>;
// Sommets (8 mots : position, normale, uv) puis indices de chaque maillage.
@group(0) @binding(3) var<storage, read> geometry: array<u32>;
// Texels sRGB des textures de couleur.
@group(0) @binding(4) var<storage, read> texels: array<u32>;
// Lampes (position + couleur et forme), objets lumineux (instance, probabilité cumulée), puis
// formes et profils des lampes (`lamp.wgsl`) à la ligne `misc.w`.
@group(0) @binding(5) var<storage, read> lights: array<vec4<f32>>;
@group(0) @binding(6) var<storage, read> sky_table: array<vec4<f32>>;
@group(0) @binding(7) var accum_in: texture_2d<f32>;
@group(0) @binding(8) var accum_out: texture_storage_2d<rgba32float, write>;
// Sorties de `cs_light` (préréglage « ultra »), décrites dans `raytrace/light.wgsl`.
@group(0) @binding(9) var diffuse_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(10) var specular_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(11) var direct_out: texture_storage_2d<rgba32float, write>;
@group(0) @binding(12) var guide_out: texture_storage_2d<rgba32uint, write>;
// Pixels à éclairer (x), et ceux qui viennent d'apparaître (y), selon `cs_plan` ; un seul texel de côté : tous, à chaque image.
@group(0) @binding(14) var plan_tex: texture_2d<f32>;
// Cache de lumière, `CACHE_WORDS` mots par case : clé, dépôts de l'image (rgb, nombre), moyenne
// (rgb, nombre), âge.
@group(0) @binding(15) var<storage, read_write> cache: array<atomic<u32>>;
// Réemploi des tirages (`reuse.wgsl`) : repère de l'image précédente, vitesse des objets,
// réservoirs d'avant et de maintenant.
@group(0) @binding(16) var past_guide: texture_2d<u32>;
@group(0) @binding(17) var velocity_tex: texture_2d<f32>;
@group(0) @binding(18) var<storage, read> past_reservoirs: array<u32>;
// Sans réemploi, sa place sert à la liste des pixels à éclairer : groupes à lancer (x, y, z), nombre
// de pixels, puis leurs places (x, y sur 16 bits).
@group(0) @binding(19) var<storage, read_write> reservoirs: array<atomic<u32>>;

// Réemploi des tirages (`REUSE`) et parties utiles à la scène (`HAS_…`, voir `fitted.rs`). Du code
// jamais exécuté ralentit quand même chaque rayon : ce qu'une scène n'a pas sort du programme.
//#kept

const PI: f32 = 3.14159265;
const FAR: f32 = 100000.0;
const MASK_OPAQUE: u32 = 1u;
const MASK_TRANSPARENT: u32 = 2u;
const MASK_ALL: u32 = 0xFFu;
// Objets que cherche le rayon de la caméra.
var<private> sight: u32 = MASK_ALL;
// Rugosité minimale des reflets d'une lampe ou du soleil vus après un rebond mat. Ces taches de
// lumière (caustiques) sont trop fines pour être trouvées au hasard : elles sont un peu
// floutées, sans perte d'énergie, au lieu de laisser des points blancs dans l'image.
const CAUSTIC_ROUGHNESS: f32 = 0.35;
// Points candidats par tirage d'objet lumineux.
const EMITTER_CANDIDATES: u32 = 8u;
const TREE_CANDIDATES: u32 = 4u;
// Traversées de verre ou d'alpha au plus par chemin et par rayon d'ombre.
const MAX_CROSSINGS: u32 = 24u;
// Phase 212 : un métal plus rugueux étale trop la lumière pour la concentrer.
const MIRROR_ROUGHNESS: f32 = 0.25;

fn brdf_table(i: u32) -> u32 {
    return params.brdf_table[i / 4u][i % 4u];
}
//#brdf

//#falloff

fn lamp_word(i: u32) -> f32 {
    return lights[u32(params.misc.w) + i / 4u][i % 4u];
}

//#lamp

//#surface

//#pattern

var<private> seed: u32;

fn rand() -> f32 {
    // PCG ; résultat dans [0, 1[.
    seed = seed * 747796405u + 2891336453u;
    var w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    w = (w >> 22u) ^ w;
    return f32(w >> 8u) / 16777216.0;
}

fn hash_u(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

// Phase 151 — tirages répartis : au lieu de nombres sans lien, les images successives d'un pixel
// et les pixels voisins se partagent les cas possibles. Suite de Sobol en deux dimensions,
// mélangée par arbre (Owen 1995 ; Burley 2020, « Practical Hash-based Owen Scrambling »), pixels
// rangés en ordre Z (Ahmed et Wonka 2020). Chaque nombre reste uniforme : la moyenne ne change
// pas, le grain baisse.
var<private> spread: bool;
var<private> spread_index: u32;
var<private> spread_seed: u32;
// Rebond en cours ; au-delà de `SPREAD_BOUNCES`, tirages ordinaires.
var<private> spread_bounce: u32;

const SPREAD_BOUNCES: u32 = 3u;
// Paires de nombres d'un rebond.
const DRAW_SUN: u32 = 0u;
const DRAW_LAMP: u32 = 1u;
const DRAW_LAMP_POINT: u32 = 2u;
const DRAW_EMITTER: u32 = 3u;
const DRAW_EMITTER_POINT: u32 = 4u;
const DRAW_LOBE: u32 = 5u;
const DRAW_DIRECTION: u32 = 6u;
const DRAW_GLASS: u32 = 7u;
const DRAWS: u32 = 8u;

// Mélange d'arbre d'un nombre dont les bits sont renversés.
fn tree_shuffle(v: u32, key: u32) -> u32 {
    var x = v ^ (v * 0x3d20adeau);
    x += key;
    x *= (key >> 16u) | 1u;
    x ^= x * 0x05526c56u;
    x ^= x * 0x53a22864u;
    return x;
}

// Un bit sur deux.
fn part_bits(v: u32) -> u32 {
    var x = v & 0xffu;
    x = (x | (x << 4u)) & 0x0f0fu;
    x = (x | (x << 2u)) & 0x3333u;
    return (x | (x << 1u)) & 0x5555u;
}

// Prépare les tirages du pixel `p` à l'image `image`, éclairé toutes les `turn` images : le rang
// compte ses tirages à lui, sinon il ne verrait qu'une partie de la suite.
fn start_spread(p: vec2<u32>, image: u32, turn: u32) {
    let n = image / max(turn, 1u);
    spread = params.misc.y > 0.5;
    spread_index = ((part_bits(p.x) | (part_bits(p.y) << 1u)) << 11u) | (n & 2047u);
    spread_seed = hash_u((p.x >> 8u) + 64u * (p.y >> 8u) + 4096u * (n >> 11u) + 0x10000000u * turn);
    spread_bounce = 0u;
}

// Deux nombres dans [0, 1[ pour le choix `draw` ; `k` : candidat (0 à 7).
fn spread2(draw: u32, k: u32) -> vec2<f32> {
    if !spread || spread_bounce >= SPREAD_BOUNCES {
        return vec2<f32>(rand(), rand());
    }
    let key = hash_u(spread_seed + (spread_bounce * DRAWS + draw) * 0x9e3779b9u);
    let x = tree_shuffle(reverseBits((spread_index << 3u) | k), key);
    // Deuxième dimension de Sobol : matrice de Pascal modulo 2.
    var y = x ^ ((x & 0x0000ffffu) << 16u);
    y ^= (y & 0x00ff00ffu) << 8u;
    y ^= (y & 0x0f0f0f0fu) << 4u;
    y ^= (y & 0x33333333u) << 2u;
    y ^= (y & 0x55555555u) << 1u;
    let a = reverseBits(tree_shuffle(reverseBits(x), hash_u(key + 1u)));
    let b = reverseBits(tree_shuffle(reverseBits(y), hash_u(key + 2u)));
    return vec2<f32>(vec2<u32>(a, b) >> vec2<u32>(8u)) / 16777216.0;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// --- Rayons -------------------------------------------------------------------------------

struct RayHit {
    found: bool,
    instance: u32,
    triangle: u32,
    barycentrics: vec2<f32>,
    t: f32,
};

fn read_hit(h: RayIntersection) -> RayHit {
    var out: RayHit;
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    out.found = true;
    out.instance = h.instance_custom_data + h.geometry_index;
    out.triangle = h.primitive_index;
    out.barycentrics = h.barycentrics;
    out.t = h.t;
    return out;
}

fn trace_ray(origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> RayHit {
    var rq: ray_query;
    rayQueryInitialize(&rq, tlas, RayDesc(1u, mask, 0.0, t_max, origin, dir));
    rayQueryProceed(&rq);
    let still = read_hit(rayQueryGetCommittedIntersection(&rq));
    if !HAS_MOVING || params.rays.x == 0u {
        return still;
    }
    var rq_moving: ray_query;
    let reach = select(t_max, still.t, still.found);
    rayQueryInitialize(&rq_moving, tlas_moving, RayDesc(1u, mask, 0.0, reach, origin, dir));
    rayQueryProceed(&rq_moving);
    let moving = read_hit(rayQueryGetCommittedIntersection(&rq_moving));
    if moving.found && (!still.found || moving.t < still.t) {
        return moving;
    }
    return still;
}

fn blocked(origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> bool {
    var rq: ray_query;
    // 1 opaque | 4 arrêt au premier obstacle.
    rayQueryInitialize(&rq, tlas, RayDesc(5u, mask, 0.0, t_max, origin, dir));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return true;
    }
    if !HAS_MOVING || params.rays.x == 0u {
        return false;
    }
    var rq_moving: ray_query;
    rayQueryInitialize(&rq_moving, tlas_moving, RayDesc(5u, mask, 0.0, t_max, origin, dir));
    rayQueryProceed(&rq_moving);
    return rayQueryGetCommittedIntersection(&rq_moving).kind != RAY_QUERY_INTERSECTION_NONE;
}

// --- Surfaces -----------------------------------------------------------------------------

struct Vertex {
    position: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
};

fn load_vertex(mesh: vec4<u32>, corner: u32) -> Vertex {
    let b = mesh.x + geometry[mesh.y + corner] * 8u;
    var v: Vertex;
    v.position = vec3<f32>(bitcast<f32>(geometry[b]), bitcast<f32>(geometry[b + 1u]), bitcast<f32>(geometry[b + 2u]));
    v.normal = vec3<f32>(bitcast<f32>(geometry[b + 3u]), bitcast<f32>(geometry[b + 4u]), bitcast<f32>(geometry[b + 5u]));
    v.uv = vec2<f32>(bitcast<f32>(geometry[b + 6u]), bitcast<f32>(geometry[b + 7u]));
    return v;
}

fn srgb_to_linear3(c: vec3<f32>) -> vec3<f32> {
    return select(pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c / 12.92, c <= vec3<f32>(0.04045));
}

fn texel(tex: vec4<u32>, p: vec2<i32>) -> vec4<f32> {
    let size = vec2<i32>(tex.yz);
    let q = ((p % size) + size) % size;
    let c = unpack4x8unorm(texels[tex.x + u32(q.y) * tex.y + u32(q.x)]);
    return vec4<f32>(srgb_to_linear3(c.rgb), c.a);
}

// Filtrage bilinéaire et répétition, comme l'échantillonneur du rendu temps réel.
fn sample_texture(tex: vec4<u32>, uv: vec2<f32>) -> vec4<f32> {
    let p = fract(uv) * vec2<f32>(tex.yz) - 0.5;
    let base = vec2<i32>(floor(p));
    let f = p - floor(p);
    let top = mix(texel(tex, base), texel(tex, base + vec2<i32>(1, 0)), f.x);
    let bottom = mix(texel(tex, base + vec2<i32>(0, 1)), texel(tex, base + vec2<i32>(1, 1)), f.x);
    return mix(top, bottom, f.y);
}

struct Point {
    // Peau, œil, poils ou dents (`living.wgsl`) ; 0 : matière ordinaire.
    nature: u32,
    // Normale de ce qui diffuse ; `normal` est celle du reflet.
    inner: vec3<f32>,
    // Négatif : la lumière ressort d'ici, sans reflet.
    f0: f32,
    // La lumière s'étale sous la surface.
    deep: bool,
    // Fibre : direction, place en travers (−1 à 1).
    fiber: vec3<f32>,
    across: f32,
    // Pigment en plus d'un sourcil ou d'un cil (`living_fiber`).
    dark: f32,
    position: vec3<f32>,
    // Normale géométrique et normale lissée, du côté du rayon.
    geometric: vec3<f32>,
    normal: vec3<f32>,
    // Aire du triangle dans le monde (m²).
    area: f32,
    // Faux si le rayon arrive par l'arrière du triangle.
    front: bool,
    // Vitre sans épaisseur : la lumière la traverse sans être déviée.
    thin: bool,
    base: vec3<f32>,
    alpha: f32,
    emission: vec3<f32>,
    metallic: f32,
    roughness: f32,
    // 0 standard, 4 verre, 5 sans éclairage (voir `Override`).
    shading: u32,
    opacity: f32,
    ior: f32,
    // Vernis posé sur la surface : force, rugosité et normale, sans le relief du dessous.
    coat: f32,
    coat_roughness: f32,
    smooth_normal: vec3<f32>,
};

fn is_glass(p: Point) -> bool {
    return HAS_GLASS && p.shading == 4u;
}

// Cartes d'une matière, à la suite des sommets dans `geometry` : premier mot des détails de
// sommets, trois textures (premier texel, largeur, hauteur), puis `places`, `factors`, `glow` et
// `finish` de `Material` (pbr.wgsl).
fn map_row(block: u32, row: u32) -> vec4<f32> {
    let b = block + 10u + 4u * row;
    return bitcast<vec4<f32>>(vec4<u32>(geometry[b], geometry[b + 1u], geometry[b + 2u], geometry[b + 3u]));
}

// Image `map` (0 couleur, 1 relief, 2 surface, 3 émission) ; `none` si elle n'existe pas.
fn map_sample(block: u32, map: u32, color: vec4<u32>, uv: vec2<f32>, uv1: vec2<f32>, none: vec4<f32>) -> vec4<f32> {
    var tex = color;
    if map > 0u {
        let b = block + 3u * map - 2u;
        tex = vec4<u32>(geometry[b], geometry[b + 1u], geometry[b + 2u], 0u);
    }
    if tex.y == 0u {
        return none;
    }
    let u = map_row(block, 2u * map);
    let at = vec3<f32>(select(uv, uv1, u.w > 0.5), 1.0);
    return sample_texture(tex, vec2<f32>(dot(u.xyz, at), dot(map_row(block, 2u * map + 1u).xyz, at)));
}

// Détail d'un sommet : tangente (w : sens), couleur, second jeu de coordonnées.
struct DetailVertex {
    tangent: vec4<f32>,
    color: vec4<f32>,
    uv: vec2<f32>,
};

fn load_detail(mesh: vec4<u32>, block: u32, corner: u32) -> DetailVertex {
    let b = geometry[block] + geometry[mesh.y + corner] * 4u;
    let packed = geometry[b];
    let e = vec2<f32>(vec2<u32>(packed & 0x7fffu, (packed >> 15u) & 0x7fffu)) / 16383.0 - 1.0;
    let z = 1.0 - abs(e.x) - abs(e.y);
    let fold = max(-z, 0.0);
    let t = vec3<f32>(e.x - select(-fold, fold, e.x >= 0.0), e.y - select(-fold, fold, e.y >= 0.0), z);
    let c = unpack4x8unorm(geometry[b + 1u]);
    return DetailVertex(
        vec4<f32>(normalize(t), select(1.0, -1.0, ((packed >> 30u) & 1u) == 1u)),
        c * c,
        vec2<f32>(bitcast<f32>(geometry[b + 2u]), bitcast<f32>(geometry[b + 3u])),
    );
}

//#living

// Forme de la surface à un endroit d'un triangle, sans sa matière.
struct Shape {
    // Dans le modèle, puis dans le monde.
    local: vec3<f32>,
    position: vec3<f32>,
    // Normale géométrique et normale lissée, vers l'extérieur du modèle.
    outward: vec3<f32>,
    normal: vec3<f32>,
    uv: vec2<f32>,
    // Aire du triangle dans le monde (m²).
    area: f32,
};

fn shape_at(index: u32, triangle: u32, bary: vec2<f32>) -> Shape {
    let mesh = instances[index].mesh;
    let a = load_vertex(mesh, triangle * 3u);
    let b = load_vertex(mesh, triangle * 3u + 1u);
    let c = load_vertex(mesh, triangle * 3u + 2u);
    let w = 1.0 - bary.x - bary.y;
    let local = a.position * w + b.position * bary.x + c.position * bary.y;
    let r0 = instances[index].rows[0];
    let r1 = instances[index].rows[1];
    let r2 = instances[index].rows[2];
    var p: Shape;
    p.local = local;
    p.position = vec3<f32>(dot(r0.xyz, local) + r0.w, dot(r1.xyz, local) + r1.w, dot(r2.xyz, local) + r2.w);
    let e1 = b.position - a.position;
    let e2 = c.position - a.position;
    let g = cross(
        vec3<f32>(dot(r0.xyz, e1), dot(r1.xyz, e1), dot(r2.xyz, e1)),
        vec3<f32>(dot(r0.xyz, e2), dot(r1.xyz, e2), dot(r2.xyz, e2)),
    );
    let twice = length(g);
    p.area = twice * 0.5;
    p.outward = g / max(twice, 1e-20);
    let n = a.normal * w + b.normal * bary.x + c.normal * bary.y;
    let nw = instances[index].normal[0].xyz * n.x + instances[index].normal[1].xyz * n.y + instances[index].normal[2].xyz * n.z;
    p.normal = select(p.outward, normalize(nw), dot(nw, nw) > 1e-20);
    // Le sens du triangle peut être inversé par une échelle négative : la normale du modèle
    // dit où est l'extérieur.
    if dot(p.outward, p.normal) < 0.0 {
        p.outward = -p.outward;
    }
    p.uv = a.uv * w + b.uv * bary.x + c.uv * bary.y;
    return p;
}

fn surface_point(index: u32, triangle: u32, bary: vec2<f32>, dir: vec3<f32>) -> Point {
    return surface_of(shape_at(index, triangle, bary), index, triangle, bary, dir);
}

// Ligne `row` des cartes d'usure, dans le tampon des matériaux de l'image tramée.
fn wear_row(row: u32) -> vec4<f32> {
    return worn_objects[7u + row];
}

//#wear

// Usure d'un objet (phase 206), comme `shade` de `pbr.wgsl`. Ce que l'œil voit est dessiné au
// grain du pixel ; un rebond de lumière n'a besoin que de la couleur moyenne de l'endroit.
fn wear_surface(s: ptr<function, Surface>, p: ptr<function, Point>, index: u32, local: vec3<f32>) {
    let glass = (*p).shading == 4u;
    let clear = (*s).opacity;
    let polish = (*s).roughness;
    if !glass {
        (*s).opacity = 1.0;
    }
    let n = (*p).geometric;
    let r0 = instances[index].rows[0].xyz;
    let r1 = instances[index].rows[1].xyz;
    let r2 = instances[index].rows[2].xyz;
    let side = r0 * n.x + r1 * n.y + r2 * n.z;
    var grain = 0.05;
    if HAS_METER || !first.seen || first.glass {
        let gap = params.camera.xyz - (*p).position;
        let far = length(gap);
        let slant = max(abs(dot(gap, n)) / max(far, 1e-6), 0.05);
        grain = far * bitcast<f32>(params.rays.w) / sqrt(slant);
    }
    (*p).coat = apply_wear(
        s, u32(instances[index].material.outline.w + 0.5) - 1u, local, side / max(length(side), 1e-20), (*p).normal.y,
        grain, 0.0, (*p).coat, (instances[index].mesh.w & 128u) != 0u,
    );
    if glass {
        // Entre les saletés, le verre reste poli.
        (*s).roughness = polish;
    } else {
        (*s).opacity = clear;
    }
}

fn surface_of(shape: Shape, index: u32, triangle: u32, bary: vec2<f32>, dir: vec3<f32>) -> Point {
    let mesh = instances[index].mesh;
    let w = 1.0 - bary.x - bary.y;
    let raised = shape.normal;
    let uv = shape.uv;
    var p: Point;
    p.position = shape.position;
    p.area = shape.area;
    p.front = dot(shape.outward, dir) <= 0.0;
    p.geometric = select(-shape.outward, shape.outward, p.front);
    p.normal = select(-raised, raised, p.front);
    p.smooth_normal = p.normal;

    let tint = instances[index].tint;
    let tex = instances[index].texture;
    var tex_color = vec4<f32>(1.0);
    let block = select(0u, tex.w, HAS_MAPS);
    if block == 0u && tex.y > 0u {
        tex_color = sample_texture(tex, uv);
    }
    var glow = vec4<f32>(0.0);
    var factors = vec4<f32>(0.0);
    var finish = vec4<f32>(0.0);
    if block > 0u {
        let da = load_detail(mesh, block, triangle * 3u);
        let db = load_detail(mesh, block, triangle * 3u + 1u);
        let dc = load_detail(mesh, block, triangle * 3u + 2u);
        let uv1 = da.uv * w + db.uv * bary.x + dc.uv * bary.y;
        factors = map_row(block, 8u);
        glow = map_row(block, 9u);
        finish = map_row(block, 10u);
        tex_color = map_sample(block, 0u, tex, uv, uv1, vec4<f32>(1.0))
            * (da.color * w + db.color * bary.x + dc.color * bary.y);
        let surface_tex = map_sample(block, 2u, tex, uv, uv1, vec4<f32>(1.0));
        factors = vec4<f32>(factors.x * surface_tex.b, factors.y * surface_tex.g, factors.zw);
        glow = vec4<f32>(glow.rgb * map_sample(block, 3u, tex, uv, uv1, vec4<f32>(1.0)).rgb, glow.w);
        if factors.z != 0.0 {
            let bump = map_sample(block, 1u, tex, uv, uv1, vec4<f32>(0.5, 0.5, 1.0, 1.0)).xy * 2.0 - 1.0;
            let t = da.tangent.xyz * w + db.tangent.xyz * bary.x + dc.tangent.xyz * bary.y;
            let r0 = instances[index].rows[0];
            let r1 = instances[index].rows[1];
            let r2 = instances[index].rows[2];
            let tw = vec3<f32>(dot(r0.xyz, t), dot(r1.xyz, t), dot(r2.xyz, t));
            let mirror = select(1.0, -1.0, dot(cross(r0.xyz, r1.xyz), r2.xyz) < 0.0);
            let side = cross(raised, tw) * da.tangent.w * mirror;
            let xy = bump * factors.z;
            let mapped = normalize(tw * xy.x + side * xy.y + raised * sqrt(max(1.0 - dot(bump, bump), 0.0)));
            p.normal = select(-mapped, mapped, p.front);
        }
    }
    if HAS_LIVING && instances[index].params.w > 0.5 && (mesh.w & 2u) == 0u {
        living_surface(&p, index, triangle, bary, shape.local, uv, dir);
        return p;
    }
    var s: Surface;
    s.base_color = instances[index].base_color * tint * tex_color;
    s.emissive = instances[index].emissive.rgb;
    s.metallic = instances[index].params.x;
    s.roughness = instances[index].params.y;
    s.opacity = 1.0;
    p.ior = 1.5;
    if block > 0u {
        s.emissive = glow.rgb;
        s.metallic = factors.x;
        s.roughness = factors.y;
        p.ior = max(glow.w, 1.0001);
        p.coat = finish.x;
        p.coat_roughness = max(finish.y, BRDF_MIN_ROUGHNESS);
        if finish.w < -1.5 {
            p.shading = 5u;
        } else if finish.z > 0.0 {
            p.shading = 4u;
            s.opacity = 1.0 - finish.z;
        }
        if finish.w > 0.0 {
            s.base_color.a = step(finish.w, s.base_color.a);
        }
    }
    if (mesh.w & 2u) != 0u {
        let o = instances[index].material;
        p.coat = 0.0;
        s.base_color = o.base_color * tint * tex_color;
        s.emissive = o.emissive.rgb;
        s.metallic = o.params.x;
        s.roughness = o.params.y;
        s.opacity = o.params.z;
        p.ior = max(o.params.w, 1.0001);
        p.shading = u32(o.emissive.w + 0.5);
        if HAS_PATTERNS {
            apply_pattern(&s, o, shape.local);
        }
    }
    if HAS_WEAR && instances[index].material.outline.w > 0.5 {
        wear_surface(&s, &p, index, shape.local);
    }
    // Une vitre faite d'une simple feuille n'a ni dedans ni dehors : vue de derrière comme de devant,
    // le rayon y entre depuis l'air. Prise pour la sortie d'un bloc de verre, elle réfléchissait tout
    // au-delà de 41° : un pare-brise vu du volant montrait l'habitacle.
    if is_glass(p) && (mesh.w & 64u) != 0u {
        p.thin = true;
        p.front = true;
    }
    p.base = clamp(s.base_color.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    p.alpha = select(1.0, clamp(s.base_color.a, 0.0, 1.0), (mesh.w & 1u) != 0u && !is_glass(p));
    p.emission = max(s.emissive, vec3<f32>(0.0));
    if p.shading == 5u {
        p.emission = (p.emission + max(s.base_color.rgb, vec3<f32>(0.0))) * bitcast<f32>(params.rays.z);
        p.base = vec3<f32>(0.0);
    } else {
        if HAS_SNOW {
            var snow = params.misc.x * smoothstep(0.55, 0.9, p.normal.y);
            // Sous un toit, pas de neige (même règle que `open_sky` du temps réel).
            if snow > 0.0 && blocked(p.position + p.normal * 0.3 + vec3<f32>(0.0, 0.45, 0.0), vec3<f32>(0.0, 1.0, 0.0), 200.0, MASK_OPAQUE) {
                snow = 0.0;
            }
            p.base = mix(p.base, vec3<f32>(0.92, 0.94, 0.97), snow);
        }
    }
    if (!p.front || (HAS_METER && lamps_hidden)) && (mesh.w & 8u) != 0u {
        p.emission = vec3<f32>(0.0);
    }
    p.metallic = clamp(s.metallic, 0.0, 1.0);
    p.roughness = clamp(s.roughness, BRDF_MIN_ROUGHNESS, 1.0);
    p.opacity = clamp(s.opacity, 0.0, 1.0);
    return p;
}

// Départ d'un rayon décollé de la surface, selon la précision des nombres à cet endroit.
fn leave(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let size = max(abs(p.x), max(abs(p.y), abs(p.z)));
    return p + n * (1e-4 + size * 2e-6);
}

// Fresnel exact d'un diélectrique ; `eta` = indice d'arrivée / indice de départ.
fn fresnel_dielectric(cos_i: f32, eta: f32) -> f32 {
    let sin2_t = (1.0 - cos_i * cos_i) / (eta * eta);
    if sin2_t >= 1.0 {
        return 1.0;
    }
    let cos_t = sqrt(1.0 - sin2_t);
    let rs = (cos_i - eta * cos_t) / (cos_i + eta * cos_t);
    let rp = (eta * cos_i - cos_t) / (eta * cos_i + cos_t);
    return 0.5 * (rs * rs + rp * rp);
}

// Phase 212 — lumière cherchée par un rayon d'ombre : 256 le soleil, 512 une lampe, 0 une autre. Une
// surface qui porte ce drapeau (`Instance.mesh`) l'arrête : des photons apportent cette lumière.
var<private> photon_bit: u32;
// Part du reflet du soleil que `direct_ideal` doit encore compter sur une vitre.
var<private> sun_mirrored: f32 = 1.0;

fn water_row(i: u32) -> vec4<f32> {
    return params.water[i];
}

//#shade

struct WaterOut {
    t: f32,
    refracts: bool,
    kept: f32,
    dir: vec3<f32>,
};

// Ce que l'eau laisse d'une lumière qui fait `reach` mètres depuis `p`.
fn water_fades(p: vec3<f32>, dir: vec3<f32>, reach: f32) -> vec3<f32> {
    for (var i = 0u; i < u32(water_row(0u).w); i++) {
        let center = water_row(1u + 2u * i);
        let half = water_row(2u + 2u * i).xyz * 0.5;
        let middle = center.xyz - vec3<f32>(0.0, half.y, 0.0);
        if any(abs(p - middle) > half + vec3<f32>(0.01)) {
            continue;
        }
        let slope = 1.0 / select(dir, vec3<f32>(1e-9), abs(dir) < vec3<f32>(1e-9));
        let far = max((middle - half - p) * slope, (middle + half - p) * slope);
        let wet = max(min(reach, min(far.x, min(far.y, far.z))), 0.0);
        return exp(-water_row(9u + i).rgb * wet);
    }
    return vec3<f32>(1.0);
}

// Lumière directe renvoyée par une surface en `p`, comparée à l'air. Les rayons comptent la luminance
// divisée par n², qui ne change pas en passant la surface : le ciel suivi depuis le fond y arrive déjà
// resserré, le soleil et les lampes, comptés en éclairement, doivent l'être ici.
fn water_dims(p: vec3<f32>) -> f32 {
    if HAS_CAUSTICS {
        return water_thins(p);
    }
    if HAS_WATER {
        for (var i = 0u; i < u32(water_row(0u).w); i++) {
            let center = water_row(1u + 2u * i);
            let half = water_row(2u + 2u * i).xyz * 0.5;
            let away = abs(p - (center.xyz - vec3<f32>(0.0, half.y, 0.0)));
            if center.w < 0.5 && all(away <= half + vec3<f32>(0.0, 0.02, 0.0)) {
                return 1.0 / (1.333 * 1.333);
            }
        }
    }
    return 1.0;
}

// Sortie d'un rayon par la surface d'une étendue d'eau, supposée plate.
fn water_leaves(p: vec3<f32>, dir: vec3<f32>) -> WaterOut {
    var out = WaterOut(-1.0, true, 1.0, dir);
    if dir.y <= 1e-4 {
        return out;
    }
    for (var i = 0u; i < u32(water_row(0u).w); i++) {
        let center = water_row(1u + 2u * i);
        let size = water_row(2u + 2u * i).xyz;
        let t = (center.y - p.y) / dir.y;
        if center.w > 0.5 || t <= 0.0 || p.y < center.y - size.y - 0.5
            || any(abs(p.xz + dir.xz * t - center.xz) > size.xz * 0.5) {
            continue;
        }
        let ior = 1.333;
        out.t = t;
        out.kept = 1.0 - fresnel_dielectric(dir.y, 1.0 / ior);
        out.refracts = ior * ior * (1.0 - dir.y * dir.y) < 1.0;
        if out.refracts {
            out.dir = refract(dir, vec3<f32>(0.0, -1.0, 0.0), ior);
        }
        return out;
    }
    return out;
}

//#caustics

fn casts_photons(instance: u32) -> bool {
    return HAS_CASTERS && (instances[instance].mesh.w & 768u) != 0u;
}

// Métal poli courbe, dont les photons suivent le reflet.
fn is_mirror(instance: u32, s: Point) -> bool {
    return casts_photons(instance) && !is_glass(s) && s.metallic > 0.5 && s.roughness < MIRROR_ROUGHNESS;
}

// Part de lumière qui arrive de la source, à travers le verre et l'alpha (en ligne droite : exact pour
// une vitre plane ; les verres courbes et l'eau dévient la lumière, voir `caustics/photons.wgsl`).
fn transmittance(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    if blocked(origin, dir, t_max, MASK_OPAQUE) {
        return vec3<f32>(0.0);
    }
    var through = vec3<f32>(1.0);
    if HAS_CAUSTICS {
        through = water_straight(origin, dir, t_max);
    } else if HAS_WATER {
        // Après un rebond, la lumière est suivie tout droit jusqu'au fond : l'eau l'absorbe quand même.
        through *= water_fades(origin, dir, t_max);
        if photon_bit != 0u {
            through *= water_lets(origin, dir, t_max);
        }
    }
    if (HAS_CAUSTICS || HAS_WATER) && all(through <= vec3<f32>(0.0)) {
        return through;
    }
    if !HAS_CLEAR || params.scene.w == 0u {
        return through;
    }
    var o = origin;
    var left = t_max;
    for (var i = 0u; i < MAX_CROSSINGS; i++) {
        let hit = trace_ray(o, dir, left, MASK_TRANSPARENT);
        if !hit.found {
            return through;
        }
        if HAS_CASTERS && (instances[hit.instance].mesh.w & photon_bit) != 0u {
            return vec3<f32>(0.0);
        }
        let s = surface_point(hit.instance, hit.triangle, hit.barycentrics, dir);
        if is_glass(s) {
            let eta = select(1.0 / s.ior, s.ior, s.front);
            // En sortie, l'angle est celui du rayon non réfracté : même Fresnel qu'à l'entrée.
            let f = fresnel_dielectric(abs(dot(s.normal, dir)), max(eta, 1.0 / eta));
            through *= (1.0 - f) * (1.0 - s.opacity) * sqrt(s.base);
        } else {
            through *= 1.0 - s.alpha;
        }
        if max(through.r, max(through.g, through.b)) < 1e-4 {
            return vec3<f32>(0.0);
        }
        let next = leave(s.position, -s.geometric);
        left -= distance(next, o);
        o = next;
        if left <= 0.0 {
            return through;
        }
    }
    return vec3<f32>(0.0);
}

// Une lampe posée dans son ampoule, un globe ou un phare fermé : sa lumière en sort. Au-delà de cette
// distance (m), l'objet qui l'entoure est une pièce ou un meuble, et il l'arrête.
const LAMP_CASE: f32 = 0.3;

// Comme `transmittance` jusqu'à une lampe, sans l'objet fermé qui la contient : vu d'elle, il montre
// d'abord l'envers d'une face. Même règle que les cartes d'ombre, qui ne dessinent pas l'envers.
fn lamp_transmittance(origin: vec3<f32>, dir: vec3<f32>, dist: f32) -> vec3<f32> {
    var reach = dist;
    var light = vec3<f32>(0.0);
    // Une seule place dans le programme pour les deux essais : chaque copie de ce calcul coûte.
    for (var i = 0u; i < 2u; i++) {
        light = transmittance(origin, dir, reach);
        if i == 1u || any(light > vec3<f32>(0.0)) {
            break;
        }
        let hit = trace_ray(origin + dir * dist, -dir, min(LAMP_CASE, dist), MASK_OPAQUE);
        if !hit.found {
            break;
        }
        // Une vitre sans épaisseur n'a pas d'envers : il faut sa matière pour la reconnaître.
        var front = dot(shape_at(hit.instance, hit.triangle, hit.barycentrics).outward, dir) >= 0.0;
        if HAS_GLASS {
            front = surface_point(hit.instance, hit.triangle, hit.barycentrics, -dir).front;
        }
        if front {
            break;
        }
        reach = dist - hit.t * 1.001 - 1e-4;
    }
    return light;
}

// --- Ciel ---------------------------------------------------------------------------------

//#sky_lookup

fn sky(dir: vec3<f32>) -> vec3<f32> {
    if params.sky.w < 0.5 {
        return params.sky.rgb;
    }
    return sky_lookup(dir);
}

// --- Tirages ------------------------------------------------------------------------------

fn basis(n: vec3<f32>) -> mat3x3<f32> {
    // Duff et al. 2017 : base orthonormée sans branche.
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3<f32>(
        vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x),
        vec3<f32>(b, s + n.y * n.y * a, -n.y),
        n,
    );
}

fn cosine_direction(n: vec3<f32>, u: vec2<f32>) -> vec3<f32> {
    let r2 = u.x;
    let phi = 2.0 * PI * u.y;
    let r = sqrt(r2);
    return normalize(basis(n) * vec3<f32>(r * cos(phi), r * sin(phi), sqrt(max(1.0 - r2, 0.0))));
}

// Normale de microfacette visible depuis `v` (Heitz 2018).
fn visible_normal(n: vec3<f32>, v: vec3<f32>, alpha: f32, u: vec2<f32>) -> vec3<f32> {
    let m = basis(n);
    let ve = vec3<f32>(dot(v, m[0]), dot(v, m[1]), dot(v, m[2]));
    let vh = normalize(vec3<f32>(alpha * ve.x, alpha * ve.y, ve.z));
    let len2 = vh.x * vh.x + vh.y * vh.y;
    var t1 = vec3<f32>(1.0, 0.0, 0.0);
    if len2 > 1e-12 {
        t1 = vec3<f32>(-vh.y, vh.x, 0.0) / sqrt(len2);
    }
    let t2 = cross(vh, t1);
    let r = sqrt(u.x);
    let phi = 2.0 * PI * u.y;
    let p1 = r * cos(phi);
    let s = 0.5 * (1.0 + vh.z);
    let p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * r * sin(phi);
    let nh = p1 * t1 + p2 * t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
    return normalize(m * vec3<f32>(alpha * nh.x, alpha * nh.y, max(nh.z, 1e-6)));
}

// Probabilité de choisir le reflet plutôt que le diffus.
fn specular_choice(m: BrdfView) -> f32 {
    let s = luminance(m.specular_albedo);
    let d = luminance(m.diffuse_albedo);
    return clamp(s / max(s + d, 1e-6), 0.05, 1.0);
}

// Vrai pendant l'éclairage direct d'un luxmètre (`cs_meter`) : la surface renvoie toute la lumière
// reçue, la même dans toutes les directions.
var<private> sensing: bool;

// Densité (par stéradian) du tirage de `l` par le matériau.
fn material_pdf(m: BrdfView, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> f32 {
    if HAS_LIVING && on_fiber {
        return fiber_pdf(v, l);
    }
    let n_dot_l = dot(n, l);
    if n_dot_l <= 0.0 {
        return 0.0;
    }
    if HAS_METER && sensing {
        return n_dot_l / PI;
    }
    let h = normalize(v + l);
    let c = cross(n, h);
    let alpha = m.roughness * m.roughness;
    let a2 = alpha * alpha;
    // Normales visibles : G1(v) D(h) / (4 n·v).
    let g1 = 2.0 / (m.n_dot_v + sqrt(a2 + (1.0 - a2) * m.n_dot_v * m.n_dot_v));
    let spec = brdf_ggx(max(dot(n, h), 0.0), dot(c, c), alpha) * g1 * 0.25;
    let ps = specular_choice(m);
    return ps * spec + (1.0 - ps) * n_dot_l / PI;
}

// Phase 186 — d'où vient la lumière : de loin, une fenêtre est petite et un rebond tiré selon le seul
// matériau la manque presque toujours. Des cases du cache retiennent la direction moyenne de la
// lumière trouvée, celle du ciel et celle des surfaces éclairées à part ; une partie des rebonds
// part autour d'elles (loi de von Mises et Fisher). La densité du tirage compte les deux façons de
// viser : la moyenne reste exacte.
struct Lobe {
    axis: vec3<f32>,
    // Resserrement autour de l'axe ; part des rebonds tirés ainsi (0 : direction inconnue).
    tight: f32,
    part: f32,
};
const LOBES: u32 = 2u;
var<private> lobes: array<Lobe, LOBES>;

fn lobe_pdf(i: u32, l: vec3<f32>) -> f32 {
    let k = lobes[i].tight;
    return k / (2.0 * PI * (1.0 - exp(-2.0 * k))) * exp(k * (dot(lobes[i].axis, l) - 1.0));
}

fn lobe_direction(i: u32, u: vec2<f32>) -> vec3<f32> {
    let k = lobes[i].tight;
    let z = clamp(1.0 + log(u.x + (1.0 - u.x) * exp(-2.0 * k)) / k, -1.0, 1.0);
    let r = sqrt(max(1.0 - z * z, 0.0));
    let phi = 2.0 * PI * u.y;
    return normalize(basis(lobes[i].axis) * vec3<f32>(r * cos(phi), r * sin(phi), z));
}

// Densité du rebond suivant, toutes façons de viser comprises.
fn next_pdf(m: BrdfView, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> f32 {
    var pdf = material_pdf(m, n, v, l);
    let left = 1.0 - lobes[0].part - lobes[1].part;
    if HAS_AIMS && left < 1.0 {
        pdf *= left;
        for (var i = 0u; i < LOBES; i++) {
            if lobes[i].part > 0.0 {
                pdf += lobes[i].part * lobe_pdf(i, l);
            }
        }
    }
    return pdf;
}

// Réponse du matériau (cosinus compris), nulle sous la surface réelle.
fn material_eval(m: BrdfView, s: Point, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    if HAS_LIVING && on_fiber {
        return fiber_eval(fiber, fiber_x, fiber_y, fiber_z, fiber_h, v, l);
    }
    if dot(s.geometric, l) <= 0.0 {
        return vec3<f32>(0.0);
    }
    if HAS_METER && sensing {
        return vec3<f32>(max(dot(s.normal, l), 0.0) / PI);
    }
    let parts = brdf_eval(m, s.normal, v, l);
    return parts.diffuse + select(parts.specular, vec3<f32>(0.0), matte);
}

// Première surface vue par la caméra, et sa lumière partagée entre diffus et reflet (utilisé par
// `cs_light` pour débruiter chaque part sans toucher aux textures).
struct First {
    seen: bool,
    glass: bool,
    instance: u32,
    // Distance à la caméra (m).
    t: f32,
    // Distance du point vu dans le reflet ; 0 si l'échantillon n'en a pas cherché.
    reflected_t: f32,
    // Distance de ce qui éclaire le reflet, pesée par sa lumière : poids, puis poids / distance.
    reach: vec2<f32>,
    normal: vec3<f32>,
    roughness: f32,
    diffuse_albedo: vec3<f32>,
    specular_albedo: vec3<f32>,
    // Lumière qui vient de la surface elle-même.
    direct: vec3<f32>,
    diffuse: vec3<f32>,
    specular: vec3<f32>,
};
var<private> first: First;
// Vrai pendant l'éclairage direct de cette surface.
var<private> splitting: bool;
// Vrai si un tirage du soleil atteint cette première surface.
var<private> sun_reaches: bool;
// Vrai si les surfaces à alpha devant elle sont dessinées par une autre passe.
var<private> skip_alpha: bool;

// Vrai pour s'arrêter à la première surface, sans calculer sa lumière.
var<private> surface_only: bool;

// Part diffuse de la lumière venue de `l`.
fn diffuse_share(m: BrdfView, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    if matte {
        return vec3<f32>(1.0);
    }
    let parts = brdf_eval(m, n, v, l);
    return parts.diffuse / max(parts.diffuse + parts.specular, vec3<f32>(1e-12));
}

// `dist` : distance de la source (m).
fn split_light(m: BrdfView, s: Point, v: vec3<f32>, l: vec3<f32>, light: vec3<f32>, dist: f32) {
    if splitting {
        let share = diffuse_share(m, s.normal, v, l);
        first.diffuse += light * share;
        let shine = light * (1.0 - share);
        first.specular += shine;
        first.reach += luminance(shine) * vec2<f32>(1.0, 1.0 / max(dist, 1e-3));
    }
}

// --- Sources ------------------------------------------------------------------------------

fn pane_row(i: u32) -> vec4<f32> {
    return params.panes[i];
}

//#panes

// S'il y a plusieurs vitres, une est tirée au sort selon ce qu'elle renvoie.
fn pane_seen(p: vec3<f32>, l: vec3<f32>) -> PaneSun {
    var out: PaneSun;
    var total = 0.0;
    var chosen = 0.0;
    for (var i = 0u; i < min(params.pane_count.x, 16u); i++) {
        let one = pane_sun(i, p, l);
        let weight = luminance(one.kept);
        total += weight;
        if weight > 0.0 && (chosen <= 0.0 || rand() * total < weight) {
            chosen = weight;
            out = one;
        }
    }
    if chosen > 0.0 {
        out.kept *= total / chosen;
    }
    return out;
}

// Part du reflet de la vitre touchée en `p` que `pane_seen` compte déjà.
fn pane_counted(p: vec3<f32>) -> f32 {
    var share = 0.0;
    for (var i = 0u; HAS_PANES && i < min(params.pane_count.x, 16u); i++) {
        let center = pane_row(4u * i);
        let u = pane_row(4u * i + 1u);
        let v = pane_row(4u * i + 2u);
        let at = p - center.xyz;
        let n = normalize(cross(u.xyz, v.xyz));
        if abs(dot(at, n)) < center.w * 1.05 + 1e-4
            && abs(dot(at, u.xyz)) < 1.01 * dot(u.xyz, u.xyz)
            && abs(dot(at, v.xyz)) < 1.01 * dot(v.xyz, v.xyz) {
            share = max(share, u.w);
        }
    }
    return share;
}

// Lumière directe du soleil et d'une lampe ponctuelle tirée au sort. Ces sources n'ont pas de
// surface dans la scène : elles ne sont jamais touchées par un rayon.
fn direct_ideal(s: Point, v: vec3<f32>, m: BrdfView) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let origin = leave(s.position, s.geometric);
    if HAS_SUN && params.sun_color.w > 0.5 {
        // Direction dans le disque du soleil.
        let axis = -params.sun_dir.xyz;
        let u = spread2(DRAW_SUN, 0u);
        let cos_t = 1.0 - u.x * (1.0 - params.sun_dir.w);
        let sin_t = sqrt(max(1.0 - cos_t * cos_t, 0.0));
        let phi = 2.0 * PI * u.y;
        let l = normalize(basis(axis) * vec3<f32>(sin_t * cos(phi), sin_t * sin(phi), cos_t));
        // Une image en temps réel ne connaît les photons que sur ce que voit la caméra.
        photon_bit = select(0u, 256u, HAS_CAUSTICS || spread_bounce == 0u);
        var lit = m;
        if HAS_PANES {
            lit.f0 *= sun_mirrored;
        }
        var f = vec3<f32>(0.0);
        var start = origin;
        var toward = l;
        var reach = FAR;
        var kept = vec3<f32>(1.0);
        var pane: PaneSun;
        // Droit vers le soleil, puis vers une vitre qui le renvoie, puis d'elle au soleil. Chaque calcul
        // n'est écrit qu'une fois pour les trois : une copie de plus coûte à tout le programme, même
        // dans une scène sans vitre.
        for (var leg = 0u; leg < select(1u, 3u, HAS_PANES && params.pane_count.x > 0u); leg++) {
            if leg == 1u {
                pane = pane_seen(origin, l);
                if pane.dist <= 0.0 {
                    break;
                }
                lit.f0 = m.f0;
                kept = pane.kept;
                toward = pane.dir;
                reach = max(pane.dist * 0.999 - 1e-4, 0.0);
            }
            if leg < 2u {
                f = material_eval(lit, s, v, toward) * params.sun_color.rgb * kept;
                start = fiber_leave(origin, s.position, toward);
            } else {
                start = leave(origin + pane.dir * pane.dist, pane.side);
                toward = l;
                reach = FAR;
            }
            if max(f.r, max(f.g, f.b)) <= 0.0 {
                continue;
            }
            let open = transmittance(start, toward, reach);
            let light = f * open;
            if leg == 1u {
                f = light;
                continue;
            }
            sun_reaches = sun_reaches || (leg == 0u && splitting && luminance(open) > 0.1);
            split_light(m, s, v, select(pane.dir, l, leg == 0u), light, FAR * 0.5);
            sum += light;
        }
    }
    let count = params.scene.y;
    if HAS_LAMPS && count > 0u {
        // Réservoir : lampe tirée selon sa contribution sans ombre. Toutes les lampes sont
        // candidates jusqu'à 64, sinon 64 tirées au hasard, ou 16 choisies par l'arbre.
        let by_tree = HAS_TREES && count > 64u && params.cache.w > 0.0;
        let tries = select(min(count, 64u), 16u, by_tree);
        var total = 0.0;
        var chosen = vec3<f32>(0.0);
        var chosen_w = 0.0;
        var chosen_to = vec3<f32>(0.0);
        // Un seul nombre décide de tout le réservoir : ce qu'il en reste après chaque choix est
        // encore uniforme.
        var pick = spread2(DRAW_LAMP, 0u).x;
        let on_lamp = spread2(DRAW_LAMP_POINT, 0u);
        for (var i = 0u; i < tries; i++) {
            var k = i;
            // Poids d'une candidate : l'inverse de sa probabilité, à `count` près.
            var rarity = 1.0;
            if by_tree {
                let picked = tree_pick(u32(params.cache.w), origin, s.geometric, rand());
                if picked.chance <= 0.0 {
                    continue;
                }
                k = picked.index;
                rarity = 1.0 / (picked.chance * f32(count));
            } else if count > tries {
                k = min(u32(rand() * f32(count)), count - 1u);
            }
            var to = lights[k * 2u].xyz - s.position;
            var beam = 1.0;
            let shape = u32(lights[k * 2u + 1u].w + 0.5);
            if HAS_LAMP_SHAPES && shape > 0u {
                let lamp = lamp_shape(shape);
                if lamp.kind >= LAMP_PANEL {
                    to = lamp_surface_point(lamp, lights[k * 2u].xyz, -to, on_lamp) - s.position;
                }
                beam = lamp_beam(lamp, -normalize(to));
            }
            let d2 = max(dot(to, to), 1e-8);
            let f = material_eval(m, s, v, to / sqrt(d2)) * lights[k * 2u + 1u].rgb * (beam * rarity / d2);
            let w = luminance(f);
            if w <= 0.0 {
                continue;
            }
            total += w;
            let part = w / total;
            if pick < part {
                pick /= part;
                chosen = f;
                chosen_w = w;
                chosen_to = to;
            } else {
                pick = (pick - part) / (1.0 - part);
            }
            pick = min(pick, 0.99999994);
        }
        if chosen_w > 0.0 {
            let start = fiber_leave(origin, s.position, normalize(chosen_to));
            let to = s.position + chosen_to - start;
            let dist = length(to);
            photon_bit = select(0u, 512u, HAS_CAUSTICS || spread_bounce == 0u);
            let light = chosen * (total / chosen_w) * (f32(count) / f32(tries)) * lamp_transmittance(start, to / dist, dist);
            split_light(m, s, v, normalize(chosen_to), light, dist);
            sum += light;
        }
    }
    return sum;
}

// Arbre des sources (`tree.rs`) : tirage selon la puissance et la distance.
const TREE_LEAF: u32 = 0x80000000u;
const TREE_DEPTH: u32 = 32u;

// Lumière qu'un nœud peut envoyer en `p`, à une constante près ; 0 si sa boîte est tout entière
// derrière la surface de normale `n`.
fn node_weight(row: u32, p: vec3<f32>, n: vec3<f32>) -> f32 {
    let low = lights[row];
    let high = lights[row + 1u].xyz;
    let extent = (high - low.xyz) * 0.5;
    let to = low.xyz + extent - p;
    if dot(n, to) + dot(abs(n), extent) <= 0.0 {
        return 0.0;
    }
    return low.w / max(max(dot(to, to), dot(extent, extent)), 1e-6);
}

struct Picked {
    index: u32,
    // Probabilité de ce choix (0 : aucune source n'éclaire ce côté de la surface).
    chance: f32,
};

// Descend l'arbre qui commence à la ligne `root`, du côté qui éclaire le plus `p`.
fn tree_pick(root: u32, p: vec3<f32>, n: vec3<f32>, draw: f32) -> Picked {
    var u = draw;
    var chance = 1.0;
    var row = root;
    for (var i = 0u; i < TREE_DEPTH; i++) {
        let child = bitcast<u32>(lights[row + 1u].w);
        if (child & TREE_LEAF) != 0u {
            return Picked(child & 0x7fffffffu, chance);
        }
        row = root + child * 2u;
        let a = node_weight(row, p, n);
        let b = node_weight(row + 2u, p, n);
        if a + b <= 0.0 {
            break;
        }
        let part = a / (a + b);
        if u < part {
            u /= part;
            chance *= part;
        } else {
            u = (u - part) / max(1.0 - part, 1e-7);
            chance *= 1.0 - part;
            row += 2u;
        }
        u = clamp(u, 0.0, 0.99999994);
    }
    return Picked(0u, 0.0);
}

// Probabilité que `tree_pick` choisisse la source au bout du chemin `trail`.
fn tree_chance(root: u32, trail: u32, p: vec3<f32>, n: vec3<f32>) -> f32 {
    var chance = 1.0;
    var row = root;
    for (var i = 0u; i < TREE_DEPTH; i++) {
        let child = bitcast<u32>(lights[row + 1u].w);
        if (child & TREE_LEAF) != 0u {
            return chance;
        }
        row = root + child * 2u;
        let a = node_weight(row, p, n);
        let b = node_weight(row + 2u, p, n);
        if a + b <= 0.0 {
            break;
        }
        let part = a / (a + b);
        if ((trail >> i) & 1u) == 0u {
            chance *= part;
        } else {
            chance *= 1.0 - part;
            row += 2u;
        }
    }
    return 0.0;
}

// Densité (par stéradian) du tirage d'un point d'un objet lumineux par `emitter_candidate`, depuis
// `p` sur une surface de normale `n`.
fn emitter_pdf(index: u32, area: f32, dist2: f32, cos_light: f32, p: vec3<f32>, n: vec3<f32>) -> f32 {
    var pick = instances[index].normal[0].w;
    if HAS_TREES && params.cache.z > 0.0 && pick > 0.0 {
        pick = tree_chance(u32(params.cache.z), bitcast<u32>(instances[index].normal[1].w), p, n);
    }
    return pick * dist2 / (f32(instances[index].mesh.z) * max(area * cos_light, 1e-12));
}

struct EmitterSample {
    // Contribution déjà pondérée, sans l'ombre.
    light: vec3<f32>,
    dir: vec3<f32>,
    dist: f32,
    // Priorité face aux autres candidats (0 : tirage inutile).
    weight: f32,
};

// Un point tiré sur les objets lumineux.
fn emitter_candidate(s: Point, origin: vec3<f32>, v: vec3<f32>, m: BrdfView, count: u32, k: u32) -> EmitterSample {
    var out: EmitterSample;
    let first = params.scene.y * 2u;
    let choice = spread2(DRAW_EMITTER, k);
    let r = choice.x;
    var index = 0u;
    if HAS_TREES && params.cache.z > 0.0 {
        let picked = tree_pick(u32(params.cache.z), origin, s.geometric, r);
        if picked.chance <= 0.0 {
            return out;
        }
        index = picked.index;
    } else {
        var lo = 0u;
        var hi = count - 1u;
        while lo < hi {
            let mid = (lo + hi) / 2u;
            if lights[first + mid].y > r {
                hi = mid;
            } else {
                lo = mid + 1u;
            }
        }
        index = bitcast<u32>(lights[first + lo].x);
    }
    let triangles = instances[index].mesh.z;
    let triangle = min(u32(choice.y * f32(triangles)), triangles - 1u);
    let point = spread2(DRAW_EMITTER_POINT, k);
    let q = sqrt(point.x);
    let u = point.y;
    let bary = vec2<f32>(q * (1.0 - u), q * u);
    // Position d'abord : le côté éclairant dépend de la direction.
    let shape = shape_at(index, triangle, bary);
    let to = shape.position - origin;
    let d2 = dot(to, to);
    if d2 < 1e-10 {
        return out;
    }
    let dist = sqrt(d2);
    let l = to / dist;
    let cos_light = abs(dot(shape.outward, l));
    let reply = material_eval(m, s, v, l);
    if cos_light <= 1e-6 || max(reply.r, max(reply.g, reply.b)) <= 0.0 {
        return out;
    }
    let e = surface_of(shape, index, triangle, bary, l);
    let f = reply * e.emission * e.alpha;
    if max(f.r, max(f.g, f.b)) <= 0.0 {
        return out;
    }
    let pdf = emitter_pdf(index, e.area, d2, cos_light, origin, s.geometric);
    out.light = f / (pdf + next_pdf(m, s.normal, v, l));
    out.dir = l;
    out.dist = dist;
    // Un objet fermé se cache lui-même : ses faces vues de dos sont presque toujours à l'ombre,
    // elles passent après les autres (sans être exclues : un plan éclaire des deux côtés).
    out.weight = luminance(out.light) * select(1.0, 0.05, dot(shape.outward, l) > 0.0);
    return out;
}

// Lumière directe des objets lumineux : plusieurs points candidats, un seul gardé selon ce
// qu'il apporte (Talbot 2005), un seul rayon d'ombre. La pondération avec le tirage du matériau
// est appliquée à chaque candidat : le résultat reste exact en moyenne.
fn direct_emitters(s: Point, v: vec3<f32>, m: BrdfView) -> vec3<f32> {
    let count = params.scene.z;
    if !HAS_GLOW || count == 0u {
        return vec3<f32>(0.0);
    }
    let origin = leave(s.position, s.geometric);
    // L'arbre propose déjà les bonnes sources : moins de candidats suffisent.
    let candidates = select(EMITTER_CANDIDATES, TREE_CANDIDATES, HAS_TREES && params.cache.z > 0.0);
    var kept: EmitterSample;
    var total = 0.0;
    for (var i = 0u; i < candidates; i++) {
        let c = emitter_candidate(s, origin, v, m, count, i);
        if c.weight <= 0.0 {
            continue;
        }
        total += c.weight;
        if rand() * total < c.weight {
            kept = c;
        }
    }
    if kept.weight <= 0.0 || blocked(origin, kept.dir, kept.dist * (1.0 - 1e-4) - 2e-4, MASK_ALL) {
        return vec3<f32>(0.0);
    }
    let light = kept.light * (total / (kept.weight * f32(candidates)));
    split_light(m, s, v, kept.dir, light, kept.dist);
    return light;
}

// --- Cache de lumière ---------------------------------------------------------------------

const CACHE_CELLS: u32 = 524288u;
const CACHE_WORDS: u32 = 10u;
const CACHE_SCALE: f32 = 4096.0;
const CACHE_BRIGHTEST: f32 = 64.0;
// Dépôts gardés entre deux rangements : au-delà, la somme déborderait.
const CACHE_FULL: u32 = 8192u;
// Cases essayées quand la première est prise.
const CACHE_PROBES: u32 = 8u;
const CACHE_NONE: u32 = 0xffffffffu;
// Tirages à partir desquels une case est fiable.
const CACHE_ENOUGH: f32 = 24.0;
// Vue dans un reflet net, où rien ne lisse son grain ; en attendant, une case large répond.
const CACHE_SURE: f32 = 256.0;
// Part des chemins qui continuent quand même, pour tenir la case à jour.
const CACHE_REFRESH: f32 = 0.125;
// Rugosité à partir de laquelle la lumière qui repart ne dépend presque plus du regard.
const CACHE_ROUGHNESS: f32 = 0.5;
// Premier genre de case d'un quart d'espace (`cache_side`). Quatre fois plus de cases, donc deux
// fois plus larges : elles se remplissent presque aussi vite.
const CACHE_SIDES: u32 = 8u;
const CACHE_SIDED: f32 = 2.0;
// Côté d'une case large, en cases ordinaires.
const CACHE_WIDE: f32 = 8.0;
// Côté des plus grandes, en cases larges.
const CACHE_WIDER: f32 = 4.0;
// Derrière une vitre, presque chaque pixel visite le mur qu'il montre : des cases de taille normale se
// remplissent vite, alors que des cases larges y effaçaient les ombres.
const CACHE_PANE: f32 = 1.0;
// Rugosité à partir de laquelle une case large sert : l'éclat, qui suit le regard, vient surtout de
// l'éclairage direct, qu'elle ne contient pas.
const WIDE_ROUGHNESS: f32 = 0.25;
// Tirages à partir desquels une case large vaut mieux que le seul tirage du chemin.
const WIDE_ENOUGH: f32 = 8.0;

fn cache_size(p: vec3<f32>) -> f32 {
    return exp2(ceil(log2(max(distance(p, params.camera.xyz), 0.5) * params.cache.y)));
}

// Case de `p` sur une surface de normale `n`, `kind` 1 pour une case large,
// `CACHE_SIDES` et suivants pour un quart d'espace (place dans la table, clé jamais nulle).
fn cache_place(p: vec3<f32>, n: vec3<f32>, size: f32, kind: u32) -> vec2<u32> {
    let cell = vec3<u32>(vec3<i32>(floor(p / size)));
    let a = abs(n);
    var side = select(4u, 5u, n.z < 0.0);
    if a.x >= a.y && a.x >= a.z {
        side = select(0u, 1u, n.x < 0.0);
    } else if a.y >= a.z {
        side = select(2u, 3u, n.y < 0.0);
    }
    let level = u32(i32(round(log2(size))) + 64 + i32(kind) * 256) * 8u + side;
    let h = hash_u(cell.x + hash_u(cell.y + hash_u(cell.z + hash_u(level))));
    let key = hash_u(cell.z + 31u * hash_u(cell.x + 17u * hash_u(cell.y + 7u * level)));
    return vec2<u32>(h & (CACHE_CELLS - 1u), max(key, 1u));
}

// Quart d'espace d'où un point est regardé. Une surface à relief (Oren-Nayar) renvoie plus de
// lumière vers sa source : une seule moyenne pour tous les regards éclaircissait de 3 % un mur vu
// de l'autre côté.
fn cache_side(n: vec3<f32>, v: vec3<f32>) -> u32 {
    let m = basis(n);
    return u32(dot(v, m[0]) > 0.0) + 2u * u32(dot(v, m[1]) > 0.0);
}

// Premier mot de la case, `CACHE_NONE` si elle n'existe pas (et que `create` est faux ou que la
// table est pleine à cet endroit).
fn cache_find(place: vec2<u32>, create: bool) -> u32 {
    for (var i = 0u; i < CACHE_PROBES; i++) {
        let at = ((place.x + i) & (CACHE_CELLS - 1u)) * CACHE_WORDS;
        if atomicLoad(&cache[at]) == place.y {
            return at;
        }
    }
    if !create {
        return CACHE_NONE;
    }
    for (var i = 0u; i < CACHE_PROBES; i++) {
        let at = ((place.x + i) & (CACHE_CELLS - 1u)) * CACHE_WORDS;
        let taken = atomicCompareExchangeWeak(&cache[at], 0u, place.y);
        if taken.exchanged || taken.old_value == place.y {
            return at;
        }
    }
    return CACHE_NONE;
}

// Moyenne d'une case (rgb) et nombre de tirages (w).
fn cache_read(at: u32) -> vec4<f32> {
    let light = vec3<f32>(
        bitcast<f32>(atomicLoad(&cache[at + 5u])),
        bitcast<f32>(atomicLoad(&cache[at + 6u])),
        bitcast<f32>(atomicLoad(&cache[at + 7u])),
    );
    return vec4<f32>(light * daylight_scale(), bitcast<f32>(atomicLoad(&cache[at + 8u])));
}

fn cache_add(at: u32, light: vec3<f32>) {
    if atomicLoad(&cache[at + 4u]) >= CACHE_FULL {
        return;
    }
    // Arrondi au hasard : une lumière très faible garde sa moyenne.
    let kept = finite_or_zero(light) / daylight_scale();
    let v = vec3<u32>(kept * min(1.0, CACHE_BRIGHTEST / max(max(kept.r, max(kept.g, kept.b)), 1e-6)) * CACHE_SCALE + vec3<f32>(rand(), rand(), rand()));
    atomicAdd(&cache[at + 1u], v.x);
    atomicAdd(&cache[at + 2u], v.y);
    atomicAdd(&cache[at + 3u], v.z);
    atomicAdd(&cache[at + 4u], 1u);
}

// Vrai dans `cs_light` quand le cache sert.
var<private> cached: bool;
// Vrai si les rebonds sont tirés vers la lumière déjà trouvée.
var<private> aiming: bool;

// Rugosité à partir de laquelle un rebond peut viser ainsi : un reflet net sait déjà où il va.
const LOBE_ROUGHNESS: f32 = 0.15;
// Rebonds qui visent : les suivants comptent peu et s'arrêtent dans le cache.
const LOBE_BOUNCES: u32 = 2u;
// Côté d'une case de directions, en cases ordinaires.
const LOBE_CELL: f32 = 16.0;
// Poids d'un dépôt de lumière 1, et le plus grand : la somme tient sur 32 bits.
const LOBE_WEIGHT: f32 = 256.0;
const LOBE_HEAVIEST: f32 = 64.0;
// Poids à partir duquel une direction est connue.
const LOBE_KNOWN: f32 = 64.0;
// Lumière trop étalée pour être visée : le tirage du matériau fait aussi bien.
const LOBE_LOOSE: f32 = 2.0;
const LOBE_TIGHTEST: f32 = 200.0;
// Part des rebonds tirés vers le ciel, et vers les surfaces éclairées.
const LOBE_PARTS: vec2<f32> = vec2<f32>(0.3, 0.3);

// Direction moyenne connue près de `s` (sorte `i`) ; la case voisine est lue parfois : les bords
// disparaissent.
fn lobe_find(s: Point, i: u32) -> Lobe {
    var lobe: Lobe;
    let size = cache_size(s.position) * LOBE_CELL;
    let shake = vec3<f32>(rand(), rand(), rand()) - 0.5;
    let near = s.position + (shake - s.geometric * dot(shake, s.geometric)) * size;
    let at = cache_find(cache_place(near, s.geometric, size, 2u + i), false);
    if at == CACHE_NONE || bitcast<f32>(atomicLoad(&cache[at + 8u])) < LOBE_KNOWN {
        return lobe;
    }
    let mean = 2.0 * vec3<f32>(
        bitcast<f32>(atomicLoad(&cache[at + 5u])),
        bitcast<f32>(atomicLoad(&cache[at + 6u])),
        bitcast<f32>(atomicLoad(&cache[at + 7u])),
    ) - 1.0;
    let r = min(length(mean), 0.999);
    let tight = min(r * (3.0 - r * r) / (1.0 - r * r), LOBE_TIGHTEST);
    if tight < LOBE_LOOSE {
        return lobe;
    }
    lobe.axis = mean / max(length(mean), 1e-6);
    lobe.tight = tight;
    lobe.part = LOBE_PARTS[i];
    return lobe;
}

// Note que le rebond parti de `position` (normale `n`) vers `dir` a trouvé cette lumière. `gain` : part
// que la surface en renvoie, une fois la direction tirée.
fn lobe_add(position: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, gain: f32, i: u32, light: vec3<f32>) {
    // Au carré : ce qui fait le grain, ce sont les tirages rares et très clairs.
    let back = gain * luminance(finite_or_zero(light)) / daylight_scale();
    let weight = min(back * back * LOBE_WEIGHT, LOBE_HEAVIEST);
    let units = u32(max(weight, 0.0) + rand());
    if units == 0u {
        return;
    }
    let at = cache_find(cache_place(position, n, cache_size(position) * LOBE_CELL, 2u + i), true);
    if at == CACHE_NONE || atomicLoad(&cache[at + 4u]) >= CACHE_FULL * 16u {
        return;
    }
    let v = vec3<u32>((dir * 0.5 + 0.5) * CACHE_SCALE * f32(units) + 0.5);
    atomicAdd(&cache[at + 1u], v.x);
    atomicAdd(&cache[at + 2u], v.y);
    atomicAdd(&cache[at + 3u], v.z);
    atomicAdd(&cache[at + 4u], units);
}

// Points du chemin dont la lumière est à déposer dans le cache.
struct Deposit {
    at: u32,
    // Lumière du chemin en arrivant, et ce qu'un watt reparti d'ici apporte à la caméra.
    before: vec3<f32>,
    through: vec3<f32>,
};
const DEPOSITS: u32 = 5u;

// --- Réemploi des tirages ------------------------------------------------------------------

//#reuse

// Vrai dans `cs_light` quand les tirages servent aussi aux voisins.
var<private> reusing: bool;

// Premier rebond du chemin, tenu à part de la lumière de `first`.
struct Found {
    // Vrai si le premier rebond a été tiré sur une surface qui s'y prête.
    asked: bool,
    // Vrai si le point atteint peut servir ailleurs : vu directement, et mat.
    usable: bool,
    surface: Point,
    material: BrdfView,
    view: vec3<f32>,
    pdf: f32,
    sample: Reservoir,
};
var<private> found: Found;

// --- Chemin -------------------------------------------------------------------------------

// Départ d'un chemin ailleurs qu'à la caméra (`cs_meter`) : rebonds déjà comptés, densité du tirage
// de sa direction et surface d'où il part.
var<private> start_bounce: u32;
var<private> start_pdf: f32;
var<private> start_normal: vec3<f32>;
// Rugosité minimale des reflets de sources ponctuelles dès le départ (voir CAUSTIC_ROUGHNESS).
var<private> start_floor: f32;
// Les surfaces des lampes n'éclairent pas : ce que le jeu calcule en direct n'est pas mesuré. Cesse à
// la première surface touchée, dont les rebonds comptent toutes les lampes.
var<private> lamps_hidden: bool;

fn path(origin_in: vec3<f32>, dir_in: vec3<f32>) -> vec3<f32> {
    var origin = origin_in;
    var dir = dir_in;
    var through = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    // Densité du dernier tirage ; 0 : direction imposée (caméra, verre), sans autre tirage.
    var last_pdf = start_pdf;
    // Position d'où part la direction tirée (les traversées d'alpha ne la changent pas).
    var from_point = origin;
    var from_normal = start_normal;
    var bounce = start_bounce;
    var crossings = 0u;
    // Rugosité minimale des reflets de sources ponctuelles sur la suite du chemin.
    var floor_roughness = select(0.0, start_floor, HAS_METER);
    // Longueur d'onde du chemin (µm), tirée au premier verre qui sépare les couleurs.
    var wave = 0.0;
    let max_bounces = params.scene.x;
    // Lumière trouvée avant de quitter la première surface, et part diffuse de la suite.
    var before = vec3<f32>(0.0);
    var share = vec3<f32>(0.0);
    var leaving = false;
    first = First();
    var deposits: array<Deposit, DEPOSITS>;
    var deposit_count = 0u;
    var answered = false;
    var answer = vec3<f32>(0.0);
    // Lumière du chemin en arrivant au premier rebond, et ce qu'il en revient à la caméra.
    // Rebond qui attend de savoir ce qu'il trouve : part renvoyée par la surface d'où il part (0 : aucun).
    var aim_gain = 0.0;
    var bounce_before = vec3<f32>(0.0);
    var bounce_through = vec3<f32>(1.0);
    var awaiting = false;
    var through_mirror = false;
    found.asked = false;
    found.usable = false;
    // Reflet d'une vitre vue par la caméra, suivi après ce qu'on voit au travers.
    var mirror_waits = false;
    var mirror_origin = vec3<f32>(0.0);
    var mirror_dir = vec3<f32>(0.0);
    var mirror_through = vec3<f32>(0.0);
    loop {
        loop {
            let hit = trace_ray(origin, dir, FAR, select(sight, MASK_ALL, first.seen));
            if HAS_CAUSTICS {
                let reach = select(FAR, hit.t, hit.found);
                let meet = water_meet(origin, dir, reach);
                through *= water_kept(origin + dir * min(1e-3, meet.t * 0.5), min(meet.t, 1000.0));
                if meet.found {
                    let ior = water_ior(meet.water);
                    let eta = select(ior, 1.0 / ior, meet.inside);
                    let f = fresnel_dielectric(clamp(-dot(dir, meet.normal), 0.0, 1.0), eta);
                    var w: Point;
                    w.position = origin + dir * meet.t;
                    w.normal = meet.normal;
                    w.geometric = meet.normal;
                    if !meet.inside && floor_roughness <= 0.0 {
                        // Éclat du soleil et des lampes, que ne touche aucun rayon.
                        var shine = brdf_view(vec3<f32>(0.0), 0.0, 0.05, -dot(dir, meet.normal));
                        let r0 = (ior - 1.0) / (ior + 1.0);
                        shine.f0 = vec3<f32>(r0 * r0);
                        shine.multi = vec3<f32>(0.0);
                        shine.diffuse = vec3<f32>(0.0);
                        radiance += through * direct_ideal(w, -dir, shine);
                    }
                    crossings += 1u;
                    if crossings > MAX_CROSSINGS {
                        break;
                    }
                    if rand() < f {
                        dir = reflect(dir, meet.normal);
                        origin = w.position + meet.normal * 2e-3;
                    } else {
                        dir = normalize(refract(dir, meet.normal, 1.0 / eta));
                        origin = w.position - meet.normal * 2e-3;
                    }
                    last_pdf = 0.0;
                    aim_gain = 0.0;
                    continue;
                }
            }
            if leaving {
                first.reflected_t += select(FAR * 0.5, hit.t, hit.found);
                // À travers une vitre, jusqu'au premier objet qui n'est pas en verre.
                leaving = first.glass && hit.found;
            }
            // L'eau entre l'œil et ce qu'il voit est dessinée à part (`liquid.wgsl`).
            if !HAS_CAUSTICS && HAS_WATER && bounce > 0u {
                through *= water_fades(origin, dir, select(FAR, hit.t, hit.found));
            }
            if !HAS_CAUSTICS && HAS_WATER && bounce > 0u && !hit.found && crossings < MAX_CROSSINGS {
                // Le ciel vu de sous l'eau : hors de son cercle, la surface est un miroir.
                let out = water_leaves(origin, dir);
                if out.t > 0.0 {
                    crossings += 1u;
                    if !out.refracts || rand() >= out.kept {
                        origin += dir * out.t - vec3<f32>(0.0, 2e-3, 0.0);
                        dir.y = -dir.y;
                        last_pdf = 0.0;
                        aim_gain = 0.0;
                        continue;
                    }
                    dir = out.dir;
                }
            }
            if !hit.found {
                if HAS_AIMS && aim_gain > 0.0 {
                    lobe_add(from_point, from_normal, dir, aim_gain, 0u, sky(dir));
                }
                if REUSE && awaiting {
                    found.usable = true;
                    found.sample.sky = true;
                    found.sample.at = dir;
                    bounce_before = radiance;
                    bounce_through = through;
                }
                radiance += through * sky(dir);
                break;
            }
            var s = surface_point(hit.instance, hit.triangle, hit.barycentrics, dir);
            var lit_glass = false;
            let v = -dir;
            // Normale lissée tournée vers l'œil même sur la silhouette.
            let facing = dot(s.normal, v);
            if facing < 1e-3 {
                s.normal = normalize(s.normal + v * (1e-3 - facing));
            }
            if HAS_METER && !is_glass(s) && s.alpha >= 1.0 {
                lamps_hidden = false;
            }
            let veil = skip_alpha && !first.seen && !is_glass(s) && (instances[hit.instance].mesh.w & 17u) == 1u;
            if HAS_CLEAR && (veil || (s.alpha < 1.0 && rand() >= s.alpha)) {
                crossings += 1u;
                awaiting = false;
                if crossings > MAX_CROSSINGS {
                    break;
                }
                origin = leave(s.position, -s.geometric);
                // Le tirage de sources s'arrête aux surfaces transparentes : la lumière vue à
                // travers elles n'a que ce chemin.
                last_pdf = 0.0;
                continue;
            }
            if HAS_GLOW && max(s.emission.r, max(s.emission.g, s.emission.b)) > 0.0 {
                var weight = 1.0;
                if last_pdf > 0.0 {
                    let d = s.position - from_point;
                    let light = emitter_pdf(hit.instance, s.area, dot(d, d), abs(dot(s.geometric, dir)), from_point, from_normal);
                    weight = last_pdf / (last_pdf + light);
                }
                radiance += through * s.emission * weight;
            }
            if REUSE && awaiting {
                awaiting = false;
                if s.shading < 4u && s.roughness >= REUSE_ROUGHNESS {
                    found.usable = true;
                    found.sample.sky = false;
                    found.sample.at = s.position;
                    found.sample.normal = s.geometric;
                    bounce_before = radiance;
                    bounce_through = through;
                }
            }
            let is_first = !first.seen;
            if is_first {
                first.seen = true;
                first.glass = is_glass(s);
                first.instance = hit.instance;
                first.t = distance(s.position, origin_in);
                first.normal = s.normal;
                first.roughness = s.roughness;
                first.direct = radiance;
                before = radiance;
                // Verre : tout ce qui est vu à travers ou dedans passe pour un reflet non teinté.
                first.specular_albedo = vec3<f32>(f32(first.glass));
                leaving = first.glass && s.roughness < 0.1;
                if surface_only {
                    let m = brdf_view(s.base, s.metallic, s.roughness, dot(s.normal, v));
                    if !first.glass {
                        first.diffuse_albedo = m.diffuse_albedo;
                        first.specular_albedo = m.specular_albedo;
                    }
                    break;
                }
            }
            if s.shading == 5u {
                break;
            }

            leaving = leaving && is_glass(s);
            if is_glass(s) {
                // Verre : reflet ou réfraction selon Fresnel, sur une microfacette.
                let m = brdf_view(vec3<f32>(0.0), 0.0, max(s.roughness, floor_roughness), dot(s.normal, v));
                let alpha = s.roughness * s.roughness;
                let h = visible_normal(s.normal, v, alpha, vec2<f32>(rand(), rand()));
                var ior = s.ior;
                if HAS_CAUSTICS && casts_photons(hit.instance) {
                    if wave <= 0.0 {
                        wave = wave_of(rand());
                        through *= wave_color(wave);
                    }
                    ior = glass_ior(s.ior, wave);
                }
                let eta = select(1.0 / ior, ior, s.front);
                let f = fresnel_dielectric(clamp(dot(v, h), 0.0, 1.0), eta);
                // Soleil et lampes dans le reflet de la face avant (jamais touchés par un rayon).
                if s.front && bounce <= max_bounces {
                    var g = m;
                    let r0 = (s.ior - 1.0) / (s.ior + 1.0);
                    // Après un rebond mat, ce reflet est une caustique : les photons la portent, ou
                    // `pane_seen` devant une vitre plate, pour le soleil seulement.
                    let caustic = floor_roughness > 0.0 && (HAS_CAUSTICS || bounce == 1u) && casts_photons(hit.instance);
                    g.f0 = vec3<f32>(select(r0 * r0, 0.0, caustic));
                    g.multi = vec3<f32>(0.0);
                    // La part opaque du verre reçoit aussi le soleil : quelques centièmes seulement,
                    // qui mouchetaient la vitre quand un chemin sur cinquante les trouvait.
                    let body = brdf_view(s.base, 0.0, 1.0, dot(s.normal, v));
                    g.diffuse = body.diffuse * ((1.0 - f) * s.opacity);
                    g.diffuse_scale = body.diffuse_scale;
                    g.relief = body.relief;
                    if HAS_PANES && floor_roughness > 0.0 {
                        sun_mirrored = 1.0 - pane_counted(s.position);
                    }
                    radiance += through * direct_ideal(s, v, g);
                    sun_mirrored = 1.0;
                }
                crossings += 1u;
                if crossings > MAX_CROSSINGS {
                    break;
                }
                // Ce qu'on voit dans une vitre lisse est lu comme dans un miroir.
                through_mirror = s.roughness < 0.15 && bounce == 0u && (is_first || through_mirror);
                let side = spread2(DRAW_GLASS, min(crossings, 7u));
                if is_first && f < 1.0 {
                    // Vitre vue par la caméra : son reflet et la vue au travers sont suivis tous les
                    // deux. Tirés au hasard, les rares reflets du ciel la mouchetaient.
                    let l = reflect(dir, h);
                    mirror_waits = dot(l, s.geometric) > 0.0;
                    mirror_origin = leave(s.position, s.geometric);
                    mirror_dir = l;
                    mirror_through = through * f;
                    through *= 1.0 - f;
                } else if side.x < f {
                    if leaving {
                        // Reflet dans l'épaisseur du verre : la distance ne serait pas la bonne.
                        leaving = false;
                        first.reflected_t = 0.0;
                    }
                    dir = reflect(dir, h);
                    aim_gain = 0.0;
                    if dot(dir, s.geometric) <= 0.0 {
                        break;
                    }
                    origin = leave(s.position, s.geometric);
                    last_pdf = 0.0;
                    continue;
                }
                if side.y >= s.opacity {
                    var refracted = refract(dir, h, 1.0 / eta);
                    if s.thin {
                        // La seconde face, parallèle, rend au rayon sa direction.
                        refracted = refract(refracted, s.normal, eta);
                    }
                    if dot(refracted, s.geometric) >= 0.0 {
                        break;
                    }
                    if !s.thin {
                        aim_gain = 0.0;
                    }
                    dir = normalize(refracted);
                    through *= sqrt(s.base);
                    origin = leave(s.position, -s.geometric);
                    last_pdf = 0.0;
                    continue;
                }
                // Part opaque du verre : diffus simple, déjà éclairé plus haut par ces sources.
                lit_glass = s.front && bounce <= max_bounces;
                if leaving {
                    leaving = false;
                    first.reflected_t = 0.0;
                }
                s.metallic = 0.0;
                s.roughness = 1.0;
            }

            if bounce > max_bounces {
                break;
            }
            if HAS_COATS && s.coat > 0.0 {
                // Vernis : le chemin suit soit son reflet, soit la surface qu'il recouvre, chacun
                // compté à l'inverse de sa probabilité.
                let c = brdf_view(vec3<f32>(0.0), 0.0, s.coat_roughness, max(dot(s.smooth_normal, v), 1e-3));
                let shine = c.specular_albedo.x * s.coat;
                let pick = clamp(shine / (shine + (1.0 - shine) * max(luminance(s.base), 0.05)), 0.1, 0.9);
                if rand() < pick {
                    through *= s.coat / pick;
                    s.base = vec3<f32>(0.0);
                    s.metallic = 0.0;
                    s.roughness = s.coat_roughness;
                    s.normal = s.smooth_normal;
                    s.nature = 0u;
                } else {
                    through *= (1.0 - shine) / (1.0 - pick);
                }
            }
            matte = false;
            if HAS_LIVING && s.nature == LIVING_HAIR {
                enter_fiber(s, v);
            } else if HAS_LIVING && s.nature > 0u {
                // Reflet de la surface, ou lumière qui entre, s'étale et ressort ailleurs : l'un des
                // deux, compté à l'inverse de sa probabilité.
                let surface_view = living_view(s.base, s.f0, s.roughness, dot(s.normal, v));
                let shine = surface_view.specular_albedo.x;
                let pick = clamp(shine / (shine + 0.8 * max(luminance(s.base), 0.05)), 0.15, 0.85);
                if rand() < pick {
                    through /= pick;
                    s.base = vec3<f32>(0.0);
                } else {
                    through *= surface_view.diffuse_scale * PI / (1.0 - pick);
                    if s.deep && !cached {
                        through *= skin_walk(&s);
                    } else {
                        through *= s.base;
                    }
                    s.base = vec3<f32>(1.0);
                    s.f0 = -1.0;
                    s.normal = s.inner;
                    matte = true;
                }
            }
            var m = brdf_view(s.base, s.metallic, s.roughness, dot(s.normal, v));
            if HAS_LIVING && s.nature > 0u && !on_fiber {
                m = living_part(s, v);
            }
            if cached && bounce > 0u && !is_glass(s) && s.roughness >= CACHE_ROUGHNESS && s.metallic < 0.5 {
                let size = cache_size(s.position) * CACHE_SIDED;
                let side = CACHE_SIDES + cache_side(s.geometric, v);
                let albedo = max(m.diffuse_albedo + m.specular_albedo, vec3<f32>(0.01));
                let gain = through * albedo;
                // Un point trop proche du précédent verrait le grain des cases. Le premier rebond, qui
                // éclaire directement ce qu'on voit, suit toujours son chemin : lu dans le cache, il
                // rendait un mur jusqu'à 15 % trop clair et un autre 10 % trop sombre.
                // Vu dans un reflet net, un point garde lui aussi son éclairage direct, calculé plus bas :
                // lu ici, le bord des ombres reflétées était flou.
                if bounce > 1u && !through_mirror && distance(s.position, from_point) > size * 1.5 {
                    // Lecture décalée au hasard dans le plan : les bords des cases disparaissent.
                    let shake = vec3<f32>(rand(), rand(), rand()) - 0.5;
                    let near = s.position + (shake - s.geometric * dot(shake, s.geometric)) * size;
                    let at = cache_find(cache_place(near, s.geometric, size, side), false);
                    if at != CACHE_NONE {
                        let known = cache_read(at);
                        if known.w >= CACHE_ENOUGH {
                            // Le chemin qui continue tient la case à jour, sans ramener son grain.
                            if !answered {
                                answered = true;
                                answer = radiance + gain * known.rgb;
                            }
                            if rand() >= CACHE_REFRESH {
                                radiance += gain * known.rgb;
                                break;
                            }
                        }
                    }
                }
                if deposit_count < DEPOSITS && min(gain.r, min(gain.g, gain.b)) > 1e-3 {
                    let at = cache_find(cache_place(s.position, s.geometric, size, side), true);
                    if at != CACHE_NONE {
                        deposits[deposit_count] = Deposit(at, radiance, gain);
                        deposit_count += 1u;
                    }
                }
            }
            var ideal = m;
            if m.roughness < floor_roughness {
                ideal = brdf_view(s.base, s.metallic, floor_roughness, dot(s.normal, v));
                if HAS_LIVING && s.nature > 0u && !on_fiber {
                    var wide = s;
                    wide.roughness = floor_roughness;
                    ideal = living_part(wide, v);
                }
            }
            if lit_glass {
                ideal.diffuse = vec3<f32>(0.0);
            }
            let split_here = is_first && !first.glass;
            if split_here {
                first.diffuse_albedo = m.diffuse_albedo;
                first.specular_albedo = m.specular_albedo;
            }
            let mirrored = through_mirror;
            through_mirror = is_first && m.roughness < 0.15;
            if HAS_AIMS {
                lobes[0].part = 0.0;
                lobes[1].part = 0.0;
            }
            let aims = HAS_AIMS && aiming && bounce < LOBE_BOUNCES && m.roughness >= LOBE_ROUGHNESS && s.metallic < 0.5
                && !(HAS_LIVING && on_fiber);
            if aims {
                lobes[0] = lobe_find(s, 0u);
                lobes[1] = lobe_find(s, 1u);
            }
            splitting = split_here;
            let photons_seen = floor_roughness > 0.0 && (HAS_CAUSTICS || bounce == 1u);
            var struck = vec3<f32>(0.0);
            // Après un rebond mat, ce reflet est une caustique : les photons la portent.
            if !(photons_seen && is_mirror(hit.instance, s)) {
                struck = direct_ideal(s, v, ideal);
            }
            if !on_fiber {
                struck += direct_emitters(s, v, m);
            }
            if HAS_CAUSTICS && !on_fiber {
                struck += photon_light(s.position, s.geometric) * photon_albedo(m) / PI;
            }
            struck *= water_dims(s.position);
            radiance += through * struck;
            splitting = false;
            if split_here {
                // Noté avant de tirer la direction suivante : un chemin qui s'arrête faute de direction
                // comptait deux fois cette lumière, et un métal mat était 6 % trop clair.
                before = radiance;
            }
            if HAS_AIMS && aim_gain > 0.0 {
                // Lumière que la surface touchée renvoie du premier coup.
                lobe_add(from_point, from_normal, dir, aim_gain, 1u, struck);
                aim_gain = 0.0;
            }
            if cached && mirrored && !is_glass(s) && s.roughness >= WIDE_ROUGHNESS && s.metallic < 0.5 {
                // Une boule de chrome montre en quelques pixels toute une pièce, dont des murs que rien
                // d'autre ne visite : leurs cases fines ne se remplissent jamais. Des cases larges ne
                // gardent que la lumière qui rebondit, sans l'éclairage direct, calculé juste au-dessus.
                var stop = false;
                let gain = through * max(m.diffuse_albedo + m.specular_albedo, vec3<f32>(0.01));
                var size = cache_size(s.position) * select(CACHE_WIDE, CACHE_PANE, bounce == 0u);
                // Deux largeurs : la plus grande est connue dès les premières images et sert en
                // attendant l'autre.
                for (var level = 0u; level < 3u; level++) {
                    if !answered {
                        let shake = vec3<f32>(rand(), rand(), rand()) - 0.5;
                        // Les cases sont lues avec un décalage au hasard, qui efface leurs bords. Décalée,
                        // la lecture de la plus grande tombe souvent à côté de l'objet : le dernier tour
                        // la reprend au point même.
                        let aside = (shake - s.geometric * dot(shake, s.geometric)) * size;
                        let near = s.position + aside * f32(level < 2u);
                        let at = cache_find(cache_place(near, s.geometric, size, 1u), false);
                        if at != CACHE_NONE {
                            let known = cache_read(at);
                            if known.w >= select(WIDE_ENOUGH, CACHE_SURE, level == 0u) {
                                answered = true;
                                answer = radiance + gain * known.rgb;
                                // Sur la plus grande, le chemin continue toujours, pour remplir l'autre.
                                if level == 0u && rand() >= CACHE_REFRESH {
                                    stop = true;
                                    break;
                                }
                            }
                        }
                    }
                    if level < 2u && deposit_count < DEPOSITS && min(gain.r, min(gain.g, gain.b)) > 1e-3 {
                        let own = cache_find(cache_place(s.position, s.geometric, size, 1u), true);
                        if own != CACHE_NONE {
                            deposits[deposit_count] = Deposit(own, radiance, gain);
                            deposit_count += 1u;
                        }
                    }
                    if level == 0u {
                        size *= CACHE_WIDER;
                    }
                }
                if stop {
                    break;
                }
            }

            // Direction suivante, tirée selon le matériau.
            var l: vec3<f32>;
            let choice = spread2(DRAW_LOBE, 0u);
            let reflected = choice.x < specular_choice(m) && (!HAS_AIMS || choice.y >= lobes[0].part + lobes[1].part);
            let aim = spread2(DRAW_DIRECTION, 0u);
            if HAS_AIMS && choice.y < lobes[0].part + lobes[1].part {
                l = lobe_direction(select(1u, 0u, choice.y < lobes[0].part), aim);
                floor_roughness = CAUSTIC_ROUGHNESS;
            } else if reflected {
                l = reflect(dir, visible_normal(s.normal, v, m.roughness * m.roughness, aim));
            } else {
                l = cosine_direction(s.normal, aim);
                floor_roughness = CAUSTIC_ROUGHNESS;
            }
            if m.roughness >= CAUSTIC_ROUGHNESS {
                floor_roughness = CAUSTIC_ROUGHNESS;
            }
            var pdf: f32;
            if HAS_LIVING && on_fiber {
                // Un cheveu renvoie la lumière à sa façon : il ne vise pas la fenêtre.
                l = fiber_sample(v);
                pdf = fiber_pdf(v, l);
            } else {
                pdf = next_pdf(m, s.normal, v, l);
            }
            if pdf <= 0.0 {
                break;
            }
            if split_here {
                share = diffuse_share(m, s.normal, v, l);
                leaving = reflected;
                through_mirror = through_mirror && reflected;
                if REUSE && reusing && m.roughness >= REUSE_ROUGHNESS {
                    awaiting = true;
                    found.asked = true;
                    found.surface = s;
                    found.material = m;
                    found.view = v;
                    found.pdf = pdf;
                }
            }
            let gain = material_eval(m, s, v, l) / pdf;
            if aims {
                aim_gain = luminance(gain);
            }
            through *= gain;
            let strongest = max(through.r, max(through.g, through.b));
            if strongest <= 0.0 {
                break;
            }
            // Roulette russe : les chemins faibles s'arrêtent, les autres compensent.
            if bounce >= 3u {
                let keep = clamp(strongest, 0.05, 0.98);
                if rand() > keep {
                    break;
                }
                through /= keep;
            }
            origin = fiber_leave(leave(s.position, s.geometric), s.position, l);
            from_point = origin;
            from_normal = s.geometric;
            dir = l;
            // Une fibre ne tire pas les surfaces lumineuses : elles comptent quand le rayon les touche.
            last_pdf = select(pdf, 0.0, on_fiber);
            on_fiber = false;
            bounce += 1u;
            spread_bounce = bounce;
        }
        for (var i = 0u; i < deposit_count; i++) {
            cache_add(deposits[i].at, (radiance - deposits[i].before) / deposits[i].through);
        }
        if answered {
            // Le chemin n'a continué que pour tenir la case à jour.
            radiance = answer;
        }
        if !HAS_GLASS || !mirror_waits {
            break;
        }
        mirror_waits = false;
        origin = mirror_origin;
        dir = mirror_dir;
        through = mirror_through;
        last_pdf = 0.0;
        floor_roughness = 0.0;
        bounce = start_bounce;
        crossings = 1u;
        through_mirror = true;
        awaiting = false;
        deposit_count = 0u;
        answered = false;
        aim_gain = 0.0;
        // Tirages sans lien avec ceux de l'autre chemin.
        spread_seed = hash_u(spread_seed);
        spread_bounce = 0u;
    }
    if first.seen {
        var rest = radiance - before;
        if found.usable {
            let bounced = radiance - bounce_before;
            found.sample.light = bounded(bounced / max(bounce_through, vec3<f32>(1e-6)));
            rest -= bounced;
        }
        first.diffuse += rest * share;
        let shine = rest * (1.0 - share);
        first.specular += shine;
        if first.reflected_t > 0.0 {
            // Sans lumière, le point touché compte quand même un peu : un reflet noir a sa distance.
            first.reach += (luminance(shine) + 1e-4) * vec2<f32>(1.0, 1.0 / first.reflected_t);
        }
    }
    return radiance;
}

// Point au hasard d'un diaphragme de surface π, le même que `iris` (`post/lens.wgsl`).
fn lens_point(blades: f32) -> vec2<f32> {
    let angle = rand() * 6.2831853;
    let r = sqrt(rand());
    if blades < 2.5 {
        return vec2<f32>(cos(angle), sin(angle)) * r;
    }
    // Un triangle du polygone, puis un point dans ce triangle.
    let half_side = PI / blades;
    let apothem = sqrt(half_side / tan(half_side));
    let side = floor(angle / (2.0 * half_side));
    let along = (2.0 * rand() - 1.0) * tan(half_side);
    let middle = (2.0 * side + 1.0) * half_side - 0.2;
    let axis = vec2<f32>(cos(middle), sin(middle));
    return apothem * r * (axis + along * vec2<f32>(-axis.y, axis.x));
}

@compute @workgroup_size(8, 8)
fn cs_trace(@builtin(global_invocation_id) id: vec3<u32>) {
    if !grid_is_bound() {
        return;
    }
    if id.x >= params.size.x || id.y >= params.size.y {
        return;
    }
    let done = params.size.z;
    let count = max(params.size.w, 1u);
    var total = vec3<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        seed = hash_u(id.x + hash_u(id.y + hash_u(done + i)));
        let uv = (vec2<f32>(id.xy) + vec2<f32>(rand(), rand())) / vec2<f32>(params.size.xy);
        let far = params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
        var dir = normalize(far.xyz / far.w - params.camera.xyz);
        var eye = params.camera.xyz;
        if params.lens[0].w > 0.0 {
            // Tous les rayons d'un pixel se croisent sur le plan net.
            let sharp = dir * (params.lens[0].w / dot(dir, params.lens[2].xyz));
            let p = lens_point(params.lens[1].w);
            let start = params.lens[0].xyz * p.x + params.lens[1].xyz * p.y;
            dir = normalize(sharp - start);
            eye += start;
        }
        var c = path(eye, dir);
        // Un nombre invalide ne doit pas contaminer la moyenne.
        if !(dot(c, c) < 1e30) {
            c = vec3<f32>(0.0);
        }
        if params.camera.w > 0.0 {
            c *= min(1.0, params.camera.w * daylight_scale() / max(max(c.r, max(c.g, c.b)), 1e-6));
        }
        total += c;
    }
    let n = f32(done);
    let m = f32(count);
    var mean = total / m;
    if done > 0u {
        mean = mix(textureLoad(accum_in, vec2<i32>(id.xy), 0).rgb, mean, m / (n + m));
    }
    textureStore(accum_out, vec2<i32>(id.xy), vec4<f32>(mean, 1.0));
}

// Phase 186 — luxmètre et luminancemètre. `accum_in` : une colonne par mesure, lignes :
// position et sorte (0 : lumière reçue, 1 : lumière renvoyée vers l'œil, 2 et 3 : place et normale
// de ce que l'œil voit dans cette direction, 4 : lumière indirecte reçue, 5 : alentours), normale, œil.
// Chaque mesure remplit un carré de `METER_TILE` texels, tous indépendants : leur dispersion donne
// l'incertitude. Lumière reçue : éclairement / π.
const METER_TILE: u32 = 32u;
const METER_ROW: u32 = 64u;

// Lumière indirecte reçue en `at` par une surface de normale `n`, divisée par π : ciel, surfaces
// lumineuses et rebonds, sans ce que le jeu calcule lui-même (soleil et lampes en direct).
fn light_bounced(at: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var s: Point;
    s.position = at;
    s.normal = n;
    s.geometric = n;
    sensing = true;
    lamps_hidden = true;
    var sum = direct_emitters(s, n, brdf_view(vec3<f32>(1.0), 0.0, 1.0, 1.0));
    sensing = false;
    let l = cosine_direction(n, vec2<f32>(rand(), rand()));
    start_bounce = 1u;
    start_pdf = max(dot(n, l), 1e-6) / PI;
    start_normal = n;
    start_floor = CAUSTIC_ROUGHNESS;
    sum += path(leave(at, n), l) / water_dims(at);
    return sum;
}

// Ce qui entoure `at` du côté de `n`, par un rayon tiré dans un cône de 30° : x, 1 si le rayon voit
// le dedans d'un objet fermé (le point est enfoui) ; y, puissance huitième de la distance libre le
// long de `n`, en part de METER_REACH : sa moyenne retient les rayons les plus longs.
const METER_REACH: f32 = 60.0;
fn surroundings(at: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let z = 1.0 - rand() * 0.134;
    let phi = 2.0 * PI * rand();
    let r = sqrt(max(1.0 - z * z, 0.0));
    let dir = normalize(basis(n) * vec3<f32>(r * cos(phi), r * sin(phi), z));
    let hit = trace_ray(leave(at, n), dir, METER_REACH, MASK_OPAQUE);
    if !hit.found {
        return vec3<f32>(0.0, 1.0, 0.0);
    }
    let s = surface_point(hit.instance, hit.triangle, hit.barycentrics, dir);
    let inside = !s.front && (instances[hit.instance].mesh.w & 64u) == 0u;
    return vec3<f32>(select(0.0, 1.0, inside), pow(hit.t * z / METER_REACH, 8.0), 0.0);
}

// Lumière reçue en `at` par une surface de normale `n`, divisée par π.
fn light_received(at: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var s: Point;
    s.position = at;
    s.normal = n;
    s.geometric = n;
    let m = brdf_view(vec3<f32>(1.0), 0.0, 1.0, 1.0);
    sensing = true;
    var sum = direct_ideal(s, n, m) + direct_emitters(s, n, m);
    if HAS_CAUSTICS {
        sum += photon_light(at, n) / PI;
    }
    sensing = false;
    let l = cosine_direction(n, vec2<f32>(rand(), rand()));
    start_bounce = 1u;
    start_pdf = max(dot(n, l), 1e-6) / PI;
    start_normal = n;
    // L'appareil baigne dans l'eau : il reçoit tout l'éclairement (voir `water_dims`).
    sum += path(leave(at, n), l) / water_dims(at);
    return sum;
}

// Ce que voit `eye` vers `toward` : place par rapport à `eye`, ou normale. 0 : rien.
fn aimed(eye: vec3<f32>, toward: vec3<f32>, normal: bool) -> vec3<f32> {
    let dir = normalize(toward - eye);
    let hit = trace_ray(eye, dir, FAR, MASK_OPAQUE);
    if !hit.found {
        return vec3<f32>(0.0);
    }
    let s = surface_point(hit.instance, hit.triangle, hit.barycentrics, dir);
    return select(s.position - eye, s.geometric, normal);
}

@compute @workgroup_size(8, 8)
fn cs_meter(@builtin(global_invocation_id) id: vec3<u32>) {
    if !grid_is_bound() {
        return;
    }
    let tile = id.xy / METER_TILE;
    let index = tile.y * METER_ROW + tile.x;
    if index >= textureDimensions(accum_in).x || tile.x >= METER_ROW {
        return;
    }
    let at = textureLoad(accum_in, vec2<u32>(index, 0u), 0);
    let facing = textureLoad(accum_in, vec2<u32>(index, 1u), 0);
    let eye = textureLoad(accum_in, vec2<u32>(index, 2u), 0).xyz;
    var total = vec3<f32>(0.0);
    let count = max(params.size.w, 1u);
    for (var i = 0u; i < count; i++) {
        seed = hash_u(id.x + hash_u(id.y + hash_u(params.size.z + i)));
        var c: vec3<f32>;
        if at.w > 4.5 {
            c = surroundings(at.xyz, facing.xyz);
        } else if at.w > 3.5 {
            c = light_bounced(at.xyz, facing.xyz);
        } else if at.w > 1.5 {
            c = aimed(eye, at.xyz, at.w > 2.5);
        } else if at.w > 0.5 {
            start_bounce = 0u;
            start_pdf = 0.0;
            c = path(eye, normalize(at.xyz - eye));
        } else {
            c = light_received(at.xyz, facing.xyz);
        }
        total += finite_or_zero(c);
    }
    textureStore(accum_out, id.xy, vec4<f32>(total / f32(count), 1.0));
}

fn finite_or_zero(c: vec3<f32>) -> vec3<f32> {
    return select(vec3<f32>(0.0), c, dot(c, c) < 1e30);
}

// Couleur ramenée sous la luminance maximale d'un échantillon.
fn bounded(c: vec3<f32>) -> vec3<f32> {
    let f = finite_or_zero(c);
    if params.camera.w <= 0.0 {
        return f;
    }
    return f * min(1.0, params.camera.w * daylight_scale() / max(max(f.r, max(f.g, f.b)), 1e-6));
}

// Phase 186 : force du jour dans l'unité de la scène. Les plafonds et les nombres à 16 bits, prévus
// pour un jour ordinaire, sont comptés dans cette unité (1 : échelle d'origine, ou nuit).
fn daylight_scale() -> f32 {
    return max(bitcast<f32>(params.rays.z), 1.0);
}

fn octahedral(n: vec3<f32>) -> u32 {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    let folded = (1.0 - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    let q = vec2<u32>((select(folded, p, n.z >= 0.0) * 0.5 + 0.5) * 4095.0 + 0.5);
    return q.x | (q.y << 12u);
}

// Trois composantes de 0 à 1 sur 10 bits, plus fines dans le sombre.
fn packed_color(c: vec3<f32>) -> u32 {
    let q = vec3<u32>(sqrt(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0))) * 1023.0 + 0.5);
    return q.x | (q.y << 10u) | (q.z << 20u);
}

// Phase 121, « ultra » : même calcul que l'image de référence, séparé en lumière diffuse,
// reflet et lumière de la surface elle-même, avec de quoi débruiter les deux premières.
//
// Quand `cs_plan` en laisse de côté, les pixels viennent de la liste de `cs_surface`. Sinon, chaque
// exécution s'occupe de deux pixels voisins, à éclairer d'abord : aucune ne reste sans travail.
@compute @workgroup_size(4, 8)
fn cs_light(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    var pair: array<vec2<u32>, 2>;
    var turns = vec2<u32>(0u);
    if params.rays.y == 1u {
        // Deux pixels par exécution ici aussi : avec un seul, une vue où presque tout est à
        // éclairer coûtait un tiers de plus que sans liste.
        let first_at = (group.x * LIST_ROWS + group.y) * LIST_GROUP + local * 2u;
        let listed_count = atomicLoad(&reservoirs[3]);
        for (var k = 0u; k < 2u; k++) {
            if first_at + k < listed_count {
                let word = atomicLoad(&reservoirs[LIST_HEAD + first_at + k]);
                pair[k] = vec2<u32>(word & 0xffffu, word >> 16u);
                turns[k] = turn_of(pair[k]);
            } else {
                // Hors de l'image : rien à faire.
                pair[k] = params.size.xy;
            }
        }
    } else {
        pair = array<vec2<u32>, 2>(vec2<u32>(id.x * 2u, id.y), vec2<u32>(id.x * 2u + 1u, id.y));
        turns = vec2<u32>(turn_of(pair[0]), turn_of(pair[1]));
    }
    let swap = u32(turns.x == 0u && turns.y != 0u);
    // Une boucle, et non deux appels : le pilote recopiait tout le calcul deux fois, et mettait
    // deux fois plus de temps à le compiler.
    for (var k = 0u; k < 2u; k++) {
        light_pixel(pair[k ^ swap], turns[k ^ swap]);
    }
}

// Tous les combien d'images le pixel est éclairé ; 0 : pas à celle-ci.
fn turn_of(p: vec2<u32>) -> u32 {
    if textureDimensions(plan_tex).x == 1u {
        return 1u;
    }
    return u32(textureLoad(plan_tex, vec2<i32>(p), 0).x);
}

// Vrai si `cs_plan` n'a presque rien retrouvé des images précédentes pour ce pixel.
fn is_fresh(p: vec2<u32>) -> bool {
    return textureDimensions(plan_tex).x > 1u && textureLoad(plan_tex, vec2<i32>(p), 0).y == 1.0;
}

// Vrai si la scène tramée n'a rien dessiné dans ce pixel : seul du verre peut s'y trouver.
fn is_sky(p: vec2<u32>) -> bool {
    return textureDimensions(plan_tex).x > 1u && textureLoad(plan_tex, vec2<i32>(p), 0).y == 2.0;
}

// Mots avant la liste des pixels à éclairer, et rangées de groupes lancées (`cs_light`) : une seule
// dépasserait le nombre de groupes permis en 4K.
const LIST_HEAD: u32 = 4u;
const LIST_ROWS: u32 = 8u;
// Pixels de la liste par groupe de `cs_light`.
const LIST_GROUP: u32 = 64u;

// Pixels à éclairer d'un carré de 8 × 8, et leur place dans la liste.
var<workgroup> listed: atomic<u32>;
var<workgroup> list_start: u32;

// Range les pixels d'un même carré côte à côte : dispersés, leurs rayons partaient en désordre et
// coûtaient jusqu'à un cinquième de plus.
fn list_pixels(p: vec2<u32>, lighted: bool, lane: u32) {
    var slot = 0u;
    if lighted {
        slot = atomicAdd(&listed, 1u);
    }
    workgroupBarrier();
    if lane == 0u {
        let count = atomicLoad(&listed);
        if count > 0u {
            list_start = atomicAdd(&reservoirs[3], count);
            atomicMax(&reservoirs[0], (list_start + count - 1u) / (LIST_GROUP * LIST_ROWS) + 1u);
        }
    }
    workgroupBarrier();
    if lighted {
        atomicStore(&reservoirs[LIST_HEAD + list_start + slot], p.x | (p.y << 16u));
    }
}

// Pixels laissés de côté par `cs_plan` : leur surface seulement, pour retrouver la lumière des
// images précédentes. À part de `cs_light`, dont le programme est si gros que ces pixels coûtaient
// 4 ms à eux seuls sur une RTX 5070 Ti en 1080p.
@compute @workgroup_size(8, 8)
fn cs_surface(
    @builtin(global_invocation_id) id: vec3<u32>,
    @builtin(local_invocation_index) lane: u32,
) {
    let inside = id.x < params.size.x && id.y < params.size.y;
    let uv = (vec2<f32>(id.xy) + 0.5) / vec2<f32>(params.size.xy);
    let far = params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
    let dir = normalize(far.xyz / far.w - params.camera.xyz);
    let sky_only = inside && is_sky(id.xy);
    // Dans le ciel, seulement ce qui est transparent : du verre, s'il y en a.
    var lighted = inside && turn_of(id.xy) != 0u;
    if sky_only {
        lighted = params.scene.w == 1u && trace_ray(params.camera.xyz, dir, FAR, MASK_TRANSPARENT).found;
    }
    list_pixels(id.xy, lighted, lane);
    if lighted || !inside {
        return;
    }
    let p = vec2<i32>(id.xy);
    var guide = vec4<u32>(0u);
    var direct = vec4<f32>(0.0);
    var lit = vec4<f32>(0.0);
    if !sky_only {
        seed = hash_u(id.x + hash_u(id.y + hash_u(params.size.z)));
        var origin = params.camera.xyz;
        for (var crossings = 0u; crossings <= MAX_CROSSINGS; crossings++) {
            let hit = trace_ray(origin, dir, FAR, MASK_ALL);
            if !hit.found {
                break;
            }
            var s = surface_point(hit.instance, hit.triangle, hit.barycentrics, dir);
            let flags = instances[hit.instance].mesh.w;
            // Mêmes surfaces traversées que dans `path`.
            if (!is_glass(s) && (flags & 17u) == 1u) || (s.alpha < 1.0 && rand() >= s.alpha) {
                origin = leave(s.position, -s.geometric);
                continue;
            }
            let facing = dot(s.normal, -dir);
            if facing < 1e-3 {
                s.normal = normalize(s.normal - dir * (1e-3 - facing));
            }
            let glass = is_glass(s);
            var diffuse_albedo = vec3<f32>(0.0);
            var specular_albedo = vec3<f32>(f32(glass));
            if !glass {
                let m = brdf_view(s.base, s.metallic, s.roughness, dot(s.normal, -dir));
                diffuse_albedo = m.diffuse_albedo;
                specular_albedo = m.specular_albedo;
            }
            let approximate = !glass && (flags & 36u) != 0u;
            guide = vec4<u32>(
                octahedral(s.normal) | (u32(s.roughness * 255.0 + 0.5) << 24u),
                bitcast<u32>(distance(s.position, params.camera.xyz)),
                packed_color(diffuse_albedo) | (select(1u, 3u, approximate) << 30u),
                packed_color(specular_albedo) | (select(0u, 1u, glass) << 30u),
            );
            direct = vec4<f32>(finite_or_zero(s.emission), 0.99);
            lit.a = -1.0;
            break;
        }
    }
    textureStore(guide_out, p, guide);
    textureStore(diffuse_out, p, lit);
    textureStore(specular_out, p, vec4<f32>(0.0));
    textureStore(direct_out, p, direct);
}

fn light_pixel(id: vec2<u32>, turn: u32) {
    if id.x >= params.size.x || id.y >= params.size.y {
        return;
    }
    skip_alpha = true;
    let lit = turn > 0u;
    surface_only = !lit;
    sight = select(MASK_ALL, MASK_TRANSPARENT, is_sky(id));
    cached = params.cache.x > 0.5;
    aiming = cached && params.cache.x > 1.5;
    reusing = REUSE && params.prev_camera.w > 0.5;
    let fresh = reusing && is_fresh(id);
    let count = max(params.size.w, 1u);
    var center: First;
    var diffuse = vec3<f32>(0.0);
    var specular = vec3<f32>(0.0);
    var direct = vec3<f32>(0.0);
    var diffuse_albedo = vec3<f32>(0.0);
    var specular_albedo = vec3<f32>(0.0);
    // Carrés des luminances : le débruitage en tire le grain.
    var moments = vec2<f32>(0.0);
    var reach = vec2<f32>(0.0);
    var same = 0.0;
    var sunny = 0.0;
    for (var i = 0u; i < count; i++) {
        sun_reaches = false;
        seed = hash_u(id.x + hash_u(id.y + hash_u(params.size.z + i)));
        start_spread(id, params.size.z + i, turn);
        // Le premier échantillon vise le centre du pixel, comme la scène tramée.
        var at = vec2<f32>(0.5);
        if i > 0u && params.misc.z > 0.5 {
            at = vec2<f32>(rand(), rand());
        }
        let uv = (vec2<f32>(id) + at) / vec2<f32>(params.size.xy);
        let far = params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 1.0, 1.0);
        let dir = normalize(far.xyz / far.w - params.camera.xyz);
        let all_light = path(params.camera.xyz, dir);
        if REUSE && reusing {
            reuse_light(vec2<i32>(id), uv, dir, lit, fresh);
        }
        if !center.seen && first.seen {
            // Image isolée : un objet qui ne couvre pas le centre du pixel compte aussi.
            center = first;
        }
        if !center.seen && params.misc.z <= 0.5 {
            break;
        }
        if first.seen && first.instance == center.instance {
            same += 1.0;
            sunny += f32(sun_reaches);
            diffuse_albedo += first.diffuse_albedo;
            specular_albedo += first.specular_albedo;
            let d = bounded(first.diffuse / max(first.diffuse_albedo, vec3<f32>(1e-3)));
            let s = bounded(first.specular / max(first.specular_albedo, vec3<f32>(1e-3)));
            diffuse += d;
            specular += s;
            moments += vec2<f32>(luminance(d), luminance(s)) * vec2<f32>(luminance(d), luminance(s));
            direct += finite_or_zero(first.direct);
            reach += max(finite_or_zero(vec3<f32>(first.reach, 0.0)), vec3<f32>(0.0)).xy;
        } else {
            // Autre surface dans le même pixel (bord d'un objet).
            // La lumière qu'elle émet n'est pas bornée : une ampoule lointaine garde son éclat.
            let own = finite_or_zero(first.direct);
            direct += own + bounded(max(all_light - own, vec3<f32>(0.0)));
        }
    }
    let p = vec2<i32>(id);
    if !center.seen {
        textureStore(guide_out, p, vec4<u32>(0u));
        textureStore(diffuse_out, p, vec4<f32>(0.0));
        textureStore(specular_out, p, vec4<f32>(0.0));
        textureStore(direct_out, p, vec4<f32>(0.0));
        return;
    }
    let part = same / f32(count);
    // Matériau que les rayons ne connaissent qu'à peu près : la scène tramée reste.
    let approximate = !center.glass && (instances[center.instance].mesh.w & 36u) != 0u;
    let mean_distance = select(0.0, reach.x / max(reach.y, reach.x * 1e-3), reach.x > 0.0);
    // Rangé dans l'unité du jour ; `fs_compose` défait la division.
    let unit = 1.0 / daylight_scale();
    let squares = moments * unit * unit / same;
    textureStore(diffuse_out, p, vec4<f32>(diffuse * unit / same, select(-1.0, squares.x, lit)));
    textureStore(specular_out, p, vec4<f32>(specular * unit / same, squares.y));
    // Alpha : distance du point reflété (1/64 m) + part du pixel couverte par la surface du
    // centre (moins de 1). Négatif si le soleil atteint la surface.
    let packed = floor(min(mean_distance, 1000.0) * 64.0) + part * 0.99;
    textureStore(direct_out, p, vec4<f32>(direct / f32(count), select(packed, -packed, sunny > 0.5 * same)));
    textureStore(guide_out, p, vec4<u32>(
        octahedral(center.normal) | (u32(center.roughness * 255.0 + 0.5) << 24u),
        bitcast<u32>(center.t),
        packed_color(diffuse_albedo / same) | (select(1u, 3u, approximate) << 30u),
        packed_color(specular_albedo / same) | (select(0u, 1u, center.glass) << 30u),
    ));
}

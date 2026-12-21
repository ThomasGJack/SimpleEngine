// Maille (phase 72) : déclarations communes au parcours, à la rastérisation logicielle et au
// dessin. Les nombres sont ceux de `gpu.rs` (tests de taille dans ce fichier).

struct Params {
    planes: array<vec4<f32>, 6>,
    view_proj: mat4x4<f32>,
    // xyz : caméra ; w : pixels par radian (hauteur / (2 tan(fov/2))).
    camera: vec4<f32>,
    // x : seuil d'erreur (px), y : rayon max d'un cluster logiciel (px), z : distance minimale,
    // w : temps (vent, phase 73).
    lod: vec4<f32>,
    // x, y : taille de l'image ; zw : vent (X, Z) en m/s (phase 73).
    screen: vec4<f32>,
    // x : racines, y : occurrences, z : niveau résident le plus fin, w : capacité de la file.
    info: vec4<u32>,
    // x : capacité d'une liste visible, y : pixels, z : largeur, w : base des identifiants
    // logiciels de ce modèle dans le tampon de visibilité.
    info2: vec4<u32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    // x : force du vent sur ce modèle (0 = rigide), y : hauteur de référence ; z : rayon (px)
    // sous lequel l'objet entier passe à son volume (0 = jamais), w : niveau du volume (phase 73).
    wind: vec4<f32>,
    // x : 1 = deux faces (feuillage), 0 = faces arrière éliminées.
    flags: vec4<u32>,
    // Phase 73 : vue-projection de l'image qui a produit la pyramide de profondeur.
    prev_view_proj: mat4x4<f32>,
    // x : niveaux de la pyramide (0 = pas d'élimination des objets cachés) ; y : distance max
    // d'une occurrence (0 = sans limite).
    occlusion: vec4<f32>,
};

struct Node {
    sphere: vec4<f32>,
    error: f32,
    level: u32,
    first_child: u32,
    child_count: u32,
    first_cluster: u32,
    cluster_count: u32,
    pad0: u32,
    pad1: u32,
};

struct Cluster {
    sphere: vec4<f32>,
    first_index: u32,
    triangles: u32,
    level: u32,
    pad: u32,
};

struct Instance {
    m: mat4x4<f32>,
};

// Compteurs (u32) : 0, 1 = files A et B ; 2 = clusters logiciels ; 3 = débordement ;
// 4..8 = arguments de dessin indirect (sommets, instances = clusters matériels, 0, 0) ;
// 16 = triangles dessinés ; 17 = nœuds dessinés ; 18 = triangles logiciels ;
// 20..24 = arguments de dessin des clusters logiciels en matériel (ombres, phase 73).
const C_SW: u32 = 2u;
const C_OVERFLOW: u32 = 3u;
const C_HW: u32 = 5u;
const C_TRIS: u32 = 16u;
const C_NODES: u32 = 17u;
const C_SW_TRIS: u32 = 18u;
const CLUSTER_TRIS: u32 = 128u;
const PI: f32 = 3.14159265;

fn inst_scale(m: mat4x4<f32>) -> f32 {
    return length(m[0].xyz);
}

// Phase 73 : balancement dû au vent, croissant avec la hauteur dans le modèle (le pied ne
// bouge pas). Même fonction pour le dessin matériel, logiciel et la résolution.
fn wind_offset(p: Params, base: vec3<f32>, local_height: f32, scale: f32) -> vec3<f32> {
    if p.wind.x <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = max(local_height, 0.0) / max(p.wind.y, 0.01);
    let phase = dot(base.xz, vec2<f32>(0.11, 0.07)) - p.lod.w * 1.6;
    let gust = 0.6 + 0.4 * sin(phase) + 0.15 * sin(phase * 3.7 + local_height * 2.0);
    let sway = gust * h * h * p.wind.x * scale;
    return vec3<f32>(p.screen.z, 0.0, p.screen.w) * sway;
}

fn world_position(p: Params, m: mat4x4<f32>, local: vec3<f32>) -> vec3<f32> {
    let w = (m * vec4<f32>(local, 1.0)).xyz;
    return w + wind_offset(p, m[3].xyz, local.y, inst_scale(m));
}

fn shade(p: Params, albedo: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let l = normalize(-p.light_dir.xyz);
    let direct = albedo / PI * p.light_color.rgb * max(dot(n, l), 0.0);
    let ambient = p.ambient.rgb * (0.75 + 0.25 * n.y) * albedo;
    // HDR linéaire : le tone mapping est fait par le post-traitement (phase 19).
    return direct + ambient;
}

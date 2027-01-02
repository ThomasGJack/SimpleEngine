// Rendu 3D de SimpleEngine : PBR metallic-roughness simplifié. Phase 20 : soleil avec ombres
// en cascades (PCF / PCSS), lumières ponctuelles avec ombres (cubemaps), GI par sondes (SH L1),
// reflets par sonde (cubemap). Sortie HDR linéaire (le tone mapping est
// fait par le post-traitement) + normales monde et rugosité pour SSAO / SSR.

struct Scene {
    view_proj: mat4x4<f32>,
    // Dernière cascade du soleil (ombre simple des foules).
    light_view_proj: mat4x4<f32>,
    // w : 1 pendant la capture d'une sonde (pas de reflets de la sonde elle-même).
    camera_pos: vec4<f32>,
    // xyz : direction de propagation de la lumière ; w : 1 si les ombres sont actives.
    light_dir: vec4<f32>,
    // rgb × intensité.
    light_color: vec4<f32>,
    // w : éclair en cours (ciel vivant).
    ambient: vec4<f32>,
    // x : 1 / taille de la carte d'ombre ; y : neige accumulée (phase 22) ; z : temps (s) ;
    // w : couche de la dernière cascade du soleil.
    shadow: vec4<f32>,
};

//#override

struct PointLightRaw {
    // xyz : position, w : portée.
    pos_range: vec4<f32>,
    // rgb : couleur × intensité, w : indice d'ombre (−1 sans ombre).
    color_shadow: vec4<f32>,
    // x : numéro de forme (`lamp.wgsl`).
    shape: vec4<f32>,
};

// Toutes les lumières de l'image (phase 20).
struct Lights {
    // xyz : direction de propagation du soleil (ou de la lune) ; w : 1 si ombres, 2 si des
    // objets animés complètent les ombres par rayons (cartes rangées après les cascades).
    sun_dir: vec4<f32>,
    // rgb × intensité ; w : pas du relief creusé (négatif : sans ombre, 0 : coupé).
    sun_color: vec4<f32>,
    // rgb : ambiante, w : 1 si GI par sondes, 2 si lumière précalculée (`baked.wgsl`).
    ambient: vec4<f32>,
    // rgb : ciel, w : force des reflets de la sonde (0 = sans sonde).
    sky: vec4<f32>,
    // Caméra principale (choix de la cascade) — xyz : position, w : nombre de cascades.
    main_cam_pos: vec4<f32>,
    // xyz : direction de visée, w : filtre (0 PCF, 1 PCSS).
    main_cam_fwd: vec4<f32>,
    cascade_vp: array<mat4x4<f32>, 4>,
    cascade_far: vec4<f32>,
    cascade_texel: vec4<f32>,
    // x : 1 / taille d'une cascade, y : douceur, z : nombre de lumières ponctuelles,
    // w : 1 / taille d'une face d'ombre ponctuelle.
    shadow: vec4<f32>,
    points: array<PointLightRaw, 16>,
    point_vp: array<mat4x4<f32>, 96>,
    // xyz : première sonde de GI, w : force.
    gi_origin: vec4<f32>,
    // xyz : écart des sondes, w : rugosité maximale des reflets ray tracés (0 : sans ;
    // négative : aucun liquide ne relit leur luminance).
    gi_spacing: vec4<f32>,
    // xyz : nombre de sondes, w : 1 si la lumière indirecte diffuse est tracée depuis l'écran.
    gi_counts: vec4<f32>,
    // Lumière précalculée : `gi_origin` est alors le coin de la grille et l'échelle, `gi_spacing` le
    // côté d'un voxel, l'écart des points dans l'air et leur premier texel, `gi_counts` les briques.
    // Ici, xyz : premier point dans l'air, puis leur nombre par axe.
    baked_air: vec4<f32>,
    baked_counts: vec4<u32>,
    // xyz : sonde de réflexion, w : dernier niveau de mip.
    probe: vec4<f32>,
    // Phase 149 : table d'énergie des matériaux (`brdf.wgsl`), 4 valeurs par vec4.
    brdf_table: array<vec4<u32>, 264>,
    // Phase 212 : étendue d'eau la plus proche ; milieu de sa surface (w : 0 si elle manque, sinon 1 plus
    // le rouge que le bassin garde à chaque rebond), puis largeur, profondeur, longueur (w : son vert).
    pool_center: vec4<f32>,
    pool_size: vec4<f32>,
    // Part de la lumière absorbée par mètre d'eau ; w : bleu du bassin.
    pool_sigma: vec4<f32>,
    // xy : place du coin de chaque cascade dans sa carte, qui se referme sur elle-même.
    cascade_turn: array<vec4<f32>, 4>,
    // Eau la plus proche, rivières et lacs compris : xy : milieu (X, Z), z : niveau, w : 1 si elle
    // existe ; puis demi-largeur et demi-longueur.
    drowned: vec4<f32>,
    drowned_half: vec4<f32>,
};

// Point `uv` de la cascade `layer` (0 à 1, bords compris), là où sa carte le garde : à lire avec un
// échantillonneur qui se répète. Les couches à part des objets animés ne tournent pas.
fn sun_map_uv(uv: vec2<f32>, layer: i32) -> vec2<f32> {
    let edge = vec2<f32>(0.5 * lights.shadow.x);
    return clamp(uv, edge, 1.0 - edge) + lights.cascade_turn[layer & 3].xy;
}

// Coin de la cascade `layer` en texels, pour une carte de `size` texels de côté.
fn sun_map_turn(layer: i32, size: i32) -> vec2<i32> {
    return vec2<i32>(round(lights.cascade_turn[layer & 3].xy * f32(size)));
}

// Texel `at` de la cascade, là où sa carte le garde. `turn` : `sun_map_turn`, demandé une fois avant
// une boucle.
fn sun_map_texel(at: vec2<i32>, turn: vec2<i32>, size: i32) -> vec2<i32> {
    let moved = clamp(at, vec2<i32>(0), vec2<i32>(size - 1)) + turn;
    return select(moved, moved - size, moved >= vec2<i32>(size));
}

struct Material {
    base_color: vec4<f32>,
    // rgb : émission ; w : creux du relief, en part du côté de l'image (`hollow.wgsl`) ; négatif :
    // feuille mince, part de lumière qui la traverse (`leaf.wgsl`). Un relief demande l'opaque.
    emissive: vec4<f32>,
    // x : metallic, y : roughness, z : 1 si texture de couleur. Avec des cartes, moyennes de
    // la matière (captures de sondes). w : grain du sol vu de près (`ground.wgsl`).
    params: vec4<f32>,
    // Cartes des modèles glTF (`fs_detail`). x : metallic, y : roughness, z : force du relief,
    // w : force de l'occlusion.
    factors: vec4<f32>,
    // rgb : émission, w : indice de réfraction.
    glow: vec4<f32>,
    // x : vernis, y : sa rugosité, z : part transmise, w : alpha (0 ordinaire, > 0 seuil de
    // découpe, −1 mélange, −2 sans lumière).
    finish: vec4<f32>,
    // Pose de la couleur, du relief, de la surface et de l'émission : deux lignes chacune ;
    // le w de la première est le jeu de coordonnées.
    places: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
// Matrices des os de toutes les instances animées (une pose par instance, à la suite).
@group(0) @binding(3) var<storage, read> joints: array<mat4x4<f32>>;
// Formes actives de chaque instance (phases 32 et 200) : `joint_info.y` désigne leur nombre, suivi du
// numéro et du poids de chacune.
@group(0) @binding(4) var<storage, read> morph_weights: array<f32>;

// Blend shapes d'un maillage (pipelines « morph » seulement).
struct MorphInfo {
    // x : nombre de sommets ; y : nombre de formes qui touchent ce maillage.
    counts: vec4<u32>,
    // Place dans `morph_deltas` de chaque forme du modèle, plus un ; 0 : elle ne touche pas ce maillage.
    map: array<vec4<u32>, 16>,
};
@group(2) @binding(0) var<uniform> morph: MorphInfo;
// Par blend shape puis par sommet : décalage de position, puis décalage de normale.
@group(2) @binding(1) var<storage, read> morph_deltas: array<vec4<f32>>;
// Matériaux d'instance, par entrées de 7 vec4 (`Override`). Un matériau à couches ou stylisé
// est suivi de deux entrées de compléments : un matériau ordinaire ne les lit jamais.
@group(0) @binding(5) var<storage, read> overrides: array<vec4<f32>>;

fn load_override(index: u32) -> Override {
    let b = 7u * index;
    return Override(
        overrides[b],
        overrides[b + 1u],
        overrides[b + 2u],
        overrides[b + 3u],
        overrides[b + 4u],
        overrides[b + 5u],
        overrides[b + 6u],
    );
}

// Compléments du matériau `index` :
// 0 à 7, Alliage (phase 74) : 2 vec4 par couche — (rgb, quantité), (nature, masque, échelle,
//   douceur). Natures : 0 peinture, 1 vernis, 2 rouille, 3 poussière, 4 neige, 5 peinture
//   écaillée, 6 mouillé, 7 boue. Masques : 0 partout, 1 bas, 2 dessus, 3 taches, 4 arêtes,
//   5 haut ;
// 8 : x bas, y haut du modèle (repère du modèle), pour les masques bas / haut ;
// 9, Trait (phase 76) : rgb encre / hachures, w finesse des traits ;
// 10 : x style (0 aucun, 1 hachures, 2 aquarelle, 3 encre, 4 PS1, 5 peinture), y part du
//   style mélangée au PBR, z 1 = couleur, métal et rugosité du modèle gardés ;
// 11, chaleur (phase 154) : x début du modèle sur l'axe, y inverse de sa longueur, z axe,
//   w part noircie ;
// 12 et 13 : huit températures (K) à intervalles égaux le long de cet axe.
fn override_extra(index: u32, row: u32) -> vec4<f32> {
    return overrides[7u * (index + 1u) + row];
}
// Phase 20 : lumières, cascades du soleil, ombres ponctuelles, sondes de GI et de réflexion.
@group(0) @binding(6) var<uniform> lights: Lights;
@group(0) @binding(7) var shadow_map: texture_depth_2d_array;
@group(0) @binding(33) var sun_tint_map: texture_2d_array<f32>;
@group(0) @binding(8) var point_shadow_map: texture_depth_2d_array;
// Harmoniques sphériques L1 des sondes : colonne = sonde, ligne = canal (R, G, B).
@group(0) @binding(9) var gi_tex: texture_2d<f32>;
@group(0) @binding(10) var env_cube: texture_cube<f32>;
@group(0) @binding(11) var env_sampler: sampler;
// Phase 70 : Lueur (cache de radiance, champ de la scène, cache monde), liaisons 13 à 19.
//#lueur

//#baked

// Phase 159 : ombre des nuages (`cloud_shadow`), liaisons 24 à 26.
//#clouds

// Phase 71 : Myriade (grappes de lumières, ombres par lancer de rayons), liaisons 20 et 21.
struct MyriadeParams {
    // x, y, z : grille ; w : drapeaux (1 actif, 2 tirage au sort, 4 champ de rayons,
    // 8 rayons en pleine résolution, 16 diagnostic SE_MYRIADE_DEBUG=1).
    grid: vec4<u32>,
    // x, y : taille de la cible ; z : plan proche ; w : tranches / ln(lointain / proche).
    screen: vec4<f32>,
    // x : rayons par pixel ; y : pas par rayon ; z : numéro d'image ; w : lumières.
    shadow: vec4<u32>,
};

struct MyriadeLight {
    // xyz : position, w : portée.
    pos_range: vec4<f32>,
    // rgb : couleur × intensité, w : 1 si ombre par rayon, + 2 × numéro de forme.
    color_shadow: vec4<f32>,
};

@group(0) @binding(20) var<uniform> myriade: MyriadeParams;
// Un seul tampon (limite de 4 tampons de stockage par étape sur certains GPU) : lumières
// (8 mots chacune), puis [début, nombre] par grappe, puis indices.
@group(0) @binding(21) var<storage, read> myriade_data: array<u32>;
const MYRIADE_LIGHT_WORDS: u32 = 32768u;
// Puis formes des lampes et profils mesurés (phase 121).
const MYRIADE_LAMP_WORDS: u32 = 260864u;

fn lamp_word(i: u32) -> f32 {
    return bitcast<f32>(myriade_data[MYRIADE_LAMP_WORDS + i]);
}

fn myriade_light(i: u32) -> MyriadeLight {
    let b = i * 8u;
    var l: MyriadeLight;
    l.pos_range = bitcast<vec4<f32>>(vec4<u32>(myriade_data[b], myriade_data[b + 1u], myriade_data[b + 2u], myriade_data[b + 3u]));
    l.color_shadow = bitcast<vec4<f32>>(vec4<u32>(myriade_data[b + 4u], myriade_data[b + 5u], myriade_data[b + 6u], myriade_data[b + 7u]));
    return l;
}

const MYRIADE_MAX_RAYS: u32 = 4u;
// Part de la lumière ombrée sous laquelle les lampes sans rayon à elles n'en reçoivent pas.
const MYRIADE_FAINT: f32 = 0.02;
const LUMA: vec3<f32> = vec3<f32>(0.2126, 0.7152, 0.0722);

// Caméra principale seulement (les captures de sondes gardent les 8 lumières de la phase 20).
fn myriade_active() -> bool {
    return (myriade.grid.w & 1u) != 0u && scene.camera_pos.w < 0.5;
}

// Grappe du pixel `frag` (coordonnées de la cible) au point `p` ; −1 devant le plan proche.
fn myriade_cluster(frag: vec2<f32>, p: vec3<f32>) -> i32 {
    let depth = dot(p - lights.main_cam_pos.xyz, lights.main_cam_fwd.xyz);
    if depth < myriade.screen.z {
        return -1;
    }
    let z = min(u32(max(log(depth / myriade.screen.z) * myriade.screen.w, 0.0)), myriade.grid.z - 1u);
    let x = min(u32(max(frag.x / myriade.screen.x, 0.0) * f32(myriade.grid.x)), myriade.grid.x - 1u);
    let y = min(u32(max(frag.y / myriade.screen.y, 0.0) * f32(myriade.grid.y)), myriade.grid.y - 1u);
    return i32((z * myriade.grid.y + y) * myriade.grid.x + x);
}

fn myriade_hash(v: u32) -> u32 {
    let state = v * 747796405u + 2891336453u;
    let word = ((state >> ((state >> 28u) + 4u)) ^ state) * 277803737u;
    return (word >> 22u) ^ word;
}

fn myriade_rand(seed: ptr<function, u32>) -> f32 {
    *seed = myriade_hash(*seed);
    return f32(*seed >> 8u) / 16777216.0;
}

// Rayon de la source lumineuse (m) : fixe la largeur de la pénombre, qui grandit du point
// éclairé vers la lumière (cône du point vers la sphère de la lumière).
const MYRIADE_LIGHT_RADIUS: f32 = 0.15;
// Flou ajouté à la pénombre, en voxels du champ : cache les marches des voxels.
const MYRIADE_VOXEL_BLUR: f32 = 0.5;
// Autour d'une lumière (abat-jour, bras, poteau), les obstacles comptent de moins en moins :
// plus du tout à moins de la moitié de cette distance (au moins 1,5 voxel du champ),
// pleinement au-delà (m). Progressif :
// une coupure franche dessinait des disques à bord net autour des lampes.
const MYRIADE_LIGHT_CLEARANCE: f32 = 0.9;

// Visibilité de la lumière en `light_pos` : rayon dans le champ de distance de Lueur.
// Ombre douce seulement (pas de seuil « touché » au voxel près, qui donnait des marches
// d'escalier) ; s'arrête dès que l'ombre est complète.
fn myriade_visibility(p: vec3<f32>, n: vec3<f32>, light_pos: vec3<f32>) -> f32 {
    let c = lueur_cascade_at(p, 0.5);
    if c < 0 {
        return 1.0;
    }
    let voxel = lueur_voxel(c);
    let to_light0 = light_pos - p;
    let dist0 = length(to_light0);
    let l = to_light0 / max(dist0, 1e-4);
    // Départ décollé de la surface (normale + vers la lumière), sans dépasser la lumière.
    let lift = min(voxel * 0.75, dist0 * 0.25);
    let origin = p + n * lift + l * lift;
    let to_light = light_pos - origin;
    let dist = length(to_light);
    let dir = to_light / max(dist, 1e-4);
    // Plus d'obstacle cherché dans la moitié de la garde autour de la lumière.
    let max_t = dist - MYRIADE_LIGHT_CLEARANCE * 0.5;
    if max_t <= 0.0 {
        return 1.0;
    }
    // Surface où est fixée la lampe (mur, plafond) : plan tangent au champ près de la
    // lumière. Comme pour la surface de départ, une distance qu'elle explique n'est pas un
    // obstacle (dans un champ grossier, une enseigne à 60 cm d'un mur est « dans » le mur).
    var mount_n = vec3<f32>(0.0);
    var mount_d = 1e9;
    let lc = lueur_distance(light_pos);
    if lc.y > 0.0 {
        let e = lc.y * 0.5;
        let k0 = vec3<f32>(1.0, -1.0, -1.0);
        let k1 = vec3<f32>(-1.0, -1.0, 1.0);
        let k2 = vec3<f32>(-1.0, 1.0, -1.0);
        let k3 = vec3<f32>(1.0, 1.0, 1.0);
        let g = k0 * lueur_distance(light_pos + k0 * e).x + k1 * lueur_distance(light_pos + k1 * e).x
            + k2 * lueur_distance(light_pos + k2 * e).x + k3 * lueur_distance(light_pos + k3 * e).x;
        if dot(g, g) > 1e-8 {
            mount_n = normalize(g);
            mount_d = lc.x + 0.5 * lueur.misc.x * lc.y;
        }
    }
    var t = 0.0;
    var vis = 1.0;
    let min_step = max_t / f32(max(myriade.shadow.y, 1u));
    for (var i = 0u; i < myriade.shadow.y; i++) {
        let q = origin + dir * t;
        let s0 = lueur_distance(q);
        if s0.y == 0.0 {
            break;
        }
        // Distance sans l'épaississement des surfaces du champ (fait pour les rayons de
        // Lueur) : sinon un poteau fin devenait une tache ronde d'un mètre au loin.
        let s = vec2<f32>(s0.x + 0.5 * lueur.misc.x * s0.y, s0.y);
        // Hauteur au-dessus du plan de départ : une distance qu'explique la surface de
        // départ elle-même (rayon rasant le mur où est fixée la lampe) n'est pas un
        // obstacle. Le premier voxel parcouru ne compte pas non plus (surface épaissie).
        // Ce test est progressif (sur un voxel) : un seuil franc dessinait des arcs.
        let h = dot(q - p, n);
        let limit = min(h - s.y, h * 0.5);
        let hl = mount_d + dot(q - light_pos, mount_n);
        let limit_l = min(hl - s.y, hl * 0.5);
        let gate = select(0.0, 1.0 - smoothstep(0.75, 1.0, s.x / limit), limit > 0.0)
            // Derrière la surface de la lampe (le rayon vient de l'autre côté) : obstacle.
            * select(smoothstep(0.0, s.y, -hl), 1.0 - smoothstep(0.75, 1.0, s.x / limit_l), limit_l > 0.0)
            * clamp(2.0 * (t / s.y - 1.0), 0.0, 1.0)
            // Garde autour de la lumière, au moins 1,5 voxel : dans un champ grossier, une
            // lampe fixée à moins d'un voxel d'un mur est « dans » le mur épaissi.
            * smoothstep(0.5, 1.0, (dist - t) / max(MYRIADE_LIGHT_CLEARANCE, 1.5 * s.y));
        if gate > 0.0 {
            // Pénombre : largeur du cône vers la lumière à cette distance, plus un flou en
            // voxels (champ grossier).
            let width = MYRIADE_LIGHT_RADIUS * t / dist + MYRIADE_VOXEL_BLUR * s.y;
            let nv = mix(1.0, clamp(s.x / width, 0.0, 1.0), gate);
            vis = min(vis, nv);
            if vis < 0.02 {
                vis = 0.0;
                break;
            }
        }
        // Pas minimal : le rayon atteint toujours la lumière dans le nombre de pas donné.
        t += max(s.x, max(s.y * 0.6, min_step));
        if t >= max_t {
            break;
        }
    }
    let v = vis * vis * (3.0 - 2.0 * vis);
    // Tout près de la lumière : pas d'ombre (progressif).
    return mix(1.0, v, smoothstep(MYRIADE_LIGHT_CLEARANCE * 0.5, MYRIADE_LIGHT_CLEARANCE, dist0));
}

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;
@group(1) @binding(3) var normal_texture: texture_2d<f32>;
// Rouge : occlusion, vert : rugosité, bleu : métal, alpha : hauteur du relief.
@group(1) @binding(4) var surface_texture: texture_2d<f32>;
@group(1) @binding(5) var emissive_texture: texture_2d<f32>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) normal_0: vec4<f32>,
    @location(8) normal_1: vec4<f32>,
    @location(9) normal_2: vec4<f32>,
    @location(10) tint: vec4<f32>,
    // x : premier os de l'instance dans `joints` ; y : premier poids de blend shape ;
    // z : matériau d'instance (0 = aucun) ; w : chair dans `joints` (0 = aucune).
    @location(11) joint_info: vec4<u32>,
};

struct SkinIn {
    @location(12) joint_ids: vec4<u32>,
    @location(13) weights: vec4<f32>,
};

struct VertexOut {
    // Même profondeur au bit près dans la pré-passe (`depth_prepass`).
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>,
    // Position dans le repère du modèle (motifs qui suivent l'objet).
    @location(4) local_pos: vec3<f32>,
    @location(5) @interpolate(flat) material_index: u32,
    // 1 : surface que les rayons ne voient pas (voir `seen_by_rays`).
    @location(9) @interpolate(flat) unseen: u32,
};

// `joint_info.w` d'un modèle dont un calcul écrit les sommets (`finish_instance_raw`).
const LIVE_MESH: u32 = 0xffffffffu;

// `outline` > 0 : coque de contour (sommet poussé le long de la normale, en mètres).
fn transform_vertex(in: VertexIn, position: vec3<f32>, normal: vec3<f32>, outline: f32) -> VertexOut {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    let normal_matrix = mat3x3<f32>(in.normal_0.xyz, in.normal_1.xyz, in.normal_2.xyz);
    let world_normal = normalize(normal_matrix * normal);
    let world = model * vec4<f32>(position, 1.0) + vec4<f32>(world_normal * outline, 0.0);
    var out: VertexOut;
    out.clip = scene.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normal_matrix * normal;
    out.uv = in.uv;
    out.tint = in.tint;
    out.local_pos = position;
    out.material_index = in.joint_info.z;
    out.unseen = u32(in.joint_info.w == LIVE_MESH);
    return out;
}

//#flesh

fn skin_matrix(in: VertexIn, skin: SkinIn) -> mat4x4<f32> {
    let base = in.joint_info.x;
    let ids = flesh_bones(skin.joint_ids);
    return joints[base + ids.x] * skin.weights.x
        + joints[base + ids.y] * skin.weights.y
        + joints[base + ids.z] * skin.weights.z
        + joints[base + ids.w] * skin.weights.w;
}

// Os d'un sommet, inutiles si sa peau est déjà calculée.
fn posing_matrix(in: VertexIn, skin: SkinIn) -> mat4x4<f32> {
    if (in.joint_info.w & FLESH_READY) != 0u {
        return mat4x4<f32>();
    }
    return skin_matrix(in, skin);
}

// Peau placée par les os `m`, puis par la chair.
fn flesh_over(in: VertexIn, skin: SkinIn, m: mat4x4<f32>, position: vec3<f32>, normal: vec3<f32>) -> Fleshed {
    return flesh(
        in.joint_info.w, in.joint_info.x, position, normal, skin.joint_ids, skin.weights,
        (m * vec4<f32>(position, 1.0)).xyz, (m * vec4<f32>(normal, 0.0)).xyz,
    );
}

// Teinte d'un sommet, celle de la carte de déformation si elle est demandée.
fn flesh_tint(f: Fleshed, tint: vec4<f32>) -> vec4<f32> {
    return select(tint, vec4<f32>(strain_color(f.strain), 1.0), f.strain >= 0.0);
}

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    return transform_vertex(in, in.position, in.normal, 0.0);
}

// Sommet déformé par jusqu'à 4 os (skinning linéaire).
@vertex
fn vs_skinned(in: VertexIn, skin: SkinIn) -> VertexOut {
    let m = posing_matrix(in, skin);
    let f = flesh_over(in, skin, m, in.position, in.normal);
    var out = transform_vertex(in, f.position, f.normal, 0.0);
    out.tint = flesh_tint(f, out.tint);
    out.unseen = 1u;
    return out;
}

// Maillage dont la matière a des cartes ou des couleurs de sommets.
struct DetailOut {
    // Même profondeur au bit près dans la pré-passe (`depth_prepass`).
    @builtin(position) @invariant clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>,
    @location(4) local_pos: vec3<f32>,
    @location(5) @interpolate(flat) material_index: u32,
    // w : sens de la bitangente.
    @location(6) tangent: vec4<f32>,
    @location(7) color: vec4<f32>,
    @location(8) uv1: vec2<f32>,
    @location(9) @interpolate(flat) unseen: u32,
};

// Tangente rangée par `DetailVertex` (maps.rs).
fn unpack_tangent(packed: u32) -> vec4<f32> {
    let e = vec2<f32>(vec2<u32>(packed & 0x7fffu, (packed >> 15u) & 0x7fffu)) / 16383.0 - 1.0;
    let z = 1.0 - abs(e.x) - abs(e.y);
    let fold = max(-z, 0.0);
    let v = vec3<f32>(e.x - select(-fold, fold, e.x >= 0.0), e.y - select(-fold, fold, e.y >= 0.0), z);
    return vec4<f32>(normalize(v), select(1.0, -1.0, ((packed >> 30u) & 1u) == 1u));
}

// `turn` : rotation des os.
fn detail_vertex(in: VertexIn, position: vec3<f32>, normal: vec3<f32>, turn: mat3x3<f32>, detail: vec4<u32>) -> DetailOut {
    let v = transform_vertex(in, position, normal, 0.0);
    let model = mat3x3<f32>(in.model_0.xyz, in.model_1.xyz, in.model_2.xyz);
    let t = unpack_tangent(detail.x);
    let mirror = select(1.0, -1.0, determinant(model) < 0.0);
    let color = unpack4x8unorm(detail.y);
    return DetailOut(
        v.clip, v.world_pos, v.normal, v.uv, v.tint, v.local_pos, v.material_index,
        vec4<f32>(model * (turn * t.xyz), t.w * mirror),
        color * color,
        bitcast<vec2<f32>>(detail.zw),
        v.unseen,
    );
}

const NO_TURN: mat3x3<f32> = mat3x3<f32>(1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0);

@vertex
fn vs_detail(in: VertexIn, @location(14) detail: vec4<u32>) -> DetailOut {
    return detail_vertex(in, in.position, in.normal, NO_TURN, detail);
}

@vertex
fn vs_detail_skinned(in: VertexIn, skin: SkinIn, @location(14) detail: vec4<u32>) -> DetailOut {
    let m = skin_matrix(in, skin);
    let turn = mat3x3<f32>(m[0].xyz, m[1].xyz, m[2].xyz);
    let f = flesh_over(in, skin, m, in.position, in.normal);
    var out = detail_vertex(in, f.position, f.normal, turn, detail);
    out.tint = flesh_tint(f, out.tint);
    out.unseen = 1u;
    return out;
}

@vertex
fn vs_detail_morph(in: VertexIn, @location(14) detail: vec4<u32>, @builtin(vertex_index) vertex: u32) -> DetailOut {
    let m = apply_morphs(in, vertex);
    var out = detail_vertex(in, m.position, m.normal, NO_TURN, detail);
    out.unseen = 1u;
    return out;
}

@vertex
fn vs_detail_morph_skinned(in: VertexIn, skin: SkinIn, @location(14) detail: vec4<u32>, @builtin(vertex_index) vertex: u32) -> DetailOut {
    let morphed = apply_morphs(in, vertex);
    let m = skin_matrix(in, skin);
    let turn = mat3x3<f32>(m[0].xyz, m[1].xyz, m[2].xyz);
    let f = flesh_over(in, skin, m, morphed.position, morphed.normal);
    var out = detail_vertex(in, f.position, f.normal, turn, detail);
    // Les pores et les plis d'un visage restent sur sa peau quand la tête tourne.
    out.local_pos = morphed.position;
    out.tint = flesh_tint(f, out.tint);
    out.unseen = 1u;
    return out;
}

// Coque de contour (matériaux avec `outline`).
@vertex
fn vs_outline(in: VertexIn) -> VertexOut {
    return transform_vertex(in, in.position, in.normal, overrides[7u * in.joint_info.z + 5u].w);
}

@vertex
fn vs_outline_skinned(in: VertexIn, skin: SkinIn) -> VertexOut {
    let m = posing_matrix(in, skin);
    let f = flesh_over(in, skin, m, in.position, in.normal);
    return transform_vertex(in, f.position, f.normal, overrides[7u * in.joint_info.z + 5u].w);
}

// Surface sans occlusion ni reflet ajoutés après coup : les cibles 2 et 3 restent à 0.
struct FlatOut {
    @location(0) color: vec4<f32>,
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

fn flat_out(color: vec4<f32>) -> FlatOut {
    return FlatOut(color, vec4<f32>(0.0), vec4<f32>(0.0));
}

@fragment
fn fs_outline(in: VertexOut) -> FlatOut {
    return flat_out(vec4<f32>(overrides[7u * in.material_index + 6u].rgb, 1.0));
}

struct Morphed {
    position: vec3<f32>,
    normal: vec3<f32>,
};

// Ajoute les blend shapes pondérées (avant le skinning).
fn apply_morphs(in: VertexIn, vertex: u32) -> Morphed {
    var out: Morphed;
    out.position = in.position;
    out.normal = in.normal;
    let base = in.joint_info.y;
    let count = morph.counts.x;
    // Liste des formes actives : leur nombre, puis numéro et poids de chacune.
    let moving = u32(morph_weights[base]);
    for (var k = 0u; k < moving; k++) {
        let shape = u32(morph_weights[base + 1u + 2u * k]);
        let place = morph.map[shape / 4u][shape % 4u];
        if place != 0u {
            let w = morph_weights[base + 2u + 2u * k];
            let i = ((place - 1u) * count + vertex) * 2u;
            out.position += morph_deltas[i].xyz * w;
            out.normal += morph_deltas[i + 1u].xyz * w;
        }
    }
    return out;
}

@vertex
fn vs_morph(in: VertexIn, @builtin(vertex_index) vertex: u32) -> VertexOut {
    let m = apply_morphs(in, vertex);
    var out = transform_vertex(in, m.position, m.normal, 0.0);
    out.unseen = 1u;
    return out;
}

@vertex
fn vs_morph_skinned(in: VertexIn, skin: SkinIn, @builtin(vertex_index) vertex: u32) -> VertexOut {
    let morphed = apply_morphs(in, vertex);
    let m = posing_matrix(in, skin);
    let f = flesh_over(in, skin, m, morphed.position, morphed.normal);
    var out = transform_vertex(in, f.position, f.normal, 0.0);
    out.tint = flesh_tint(f, out.tint);
    out.unseen = 1u;
    return out;
}

const PI: f32 = 3.14159265;

// Phase 24 : ombres ray tracées (variante RT) ou -1 = cascades.
// Soleil renvoyé par une vitre : direction d'où il arrive, et part qui en reste.
struct PaneLight {
    dir: vec3<f32>,
    kept: vec3<f32>,
};

//#raytrace

// Disque de Poisson (16 points) pour PCF / PCSS.
const POISSON = array<vec2<f32>, 16>(
    vec2<f32>(-0.94201624, -0.39906216), vec2<f32>(0.94558609, -0.76890725),
    vec2<f32>(-0.09418410, -0.92938870), vec2<f32>(0.34495938, 0.29387760),
    vec2<f32>(-0.91588581, 0.45771432), vec2<f32>(-0.81544232, -0.87912464),
    vec2<f32>(-0.38277543, 0.27676845), vec2<f32>(0.97484398, 0.75648379),
    vec2<f32>(0.44323325, -0.97511554), vec2<f32>(0.53742981, -0.47373420),
    vec2<f32>(-0.26496911, -0.41893023), vec2<f32>(0.79197514, 0.19090188),
    vec2<f32>(-0.24188840, 0.99706507), vec2<f32>(-0.81409955, 0.91437590),
    vec2<f32>(0.19984126, 0.78641367), vec2<f32>(0.14383161, -0.14100790),
);

fn rotate2(v: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(v.x * c - v.y * s, v.x * s + v.y * c);
}

// `plane` : profondeur du plan de la surface, par texel d'écart. Chaque échantillon est comparé
// au plan là où il tombe : une surface inclinée ne se cache pas elle-même, sans marge qui
// décollerait l'ombre du pied des objets. Là où le plan s'éloigne du soleil, il passe sous la
// surface voisine (le sol au bas d'un mur) : on garde alors la profondeur du centre.
fn pcf(uv: vec2<f32>, depth: f32, layer: i32, radius: f32, angle: f32, plane: vec2<f32>) -> f32 {
    // Une fois pour toutes les lectures : la boucle reste aussi courte à préparer pour le pilote.
    let edge = vec2<f32>((0.5 + 1.42 * radius) * lights.shadow.x);
    let at = clamp(uv, edge, 1.0 - edge) + lights.cascade_turn[layer & 3].xy;
    var lit = 0.0;
    for (var i = 0; i < 16; i++) {
        let o = rotate2(POISSON[i], angle) * radius;
        lit += textureSampleCompareLevel(
            shadow_map,
            shadow_sampler,
            at + o * lights.shadow.x,
            layer,
            depth + min(dot(o, plane), 0.0),
        );
    }
    return lit / 16.0;
}

// PCSS : recherche des bloqueurs, puis pénombre proportionnelle à l'écart receveur-bloqueur.
// `range` : profondeur de la cascade (m), `texel` : taille d'un texel (m), `plane` : voir `pcf`.
fn pcss(uv: vec2<f32>, depth: f32, layer: i32, angle: f32, range: f32, texel: f32, plane: vec2<f32>) -> f32 {
    let size = f32(textureDimensions(shadow_map).x);
    let search = 4.0 + lights.shadow.y * 24.0;
    let edge = vec2<f32>(1.42 * search + 1.0);
    let wrap = vec2<i32>(i32(size));
    let at = clamp(uv * size, edge, size - edge) + vec2<f32>(sun_map_turn(layer, i32(size)));
    var blockers = 0.0;
    var sum = 0.0;
    for (var i = 0; i < 16; i++) {
        let o = rotate2(POISSON[i], angle) * search;
        let p = vec2<i32>(at + o);
        let d = textureLoad(shadow_map, select(p, p - wrap, p >= wrap), layer, 0);
        if d < depth + min(dot(o, plane), 0.0) {
            blockers += 1.0;
            sum += d;
        }
    }
    if blockers < 0.5 {
        return 1.0;
    }
    let blocker = sum / blockers;
    // Largeur réelle : distance au bloqueur × demi-angle du soleil (0,27° pour la douceur 0,3).
    let penumbra = clamp((depth - blocker) * range * lights.shadow.y * 0.0155 / texel, 1.0, 24.0);
    return pcf(uv, depth, layer, penumbra, angle, plane);
}

// Part (0..1) de la lumière directe du soleil dans la couleur d'un pixel.
fn sun_share(sunlight: vec3<f32>, color: vec3<f32>) -> f32 {
    let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
    return clamp(dot(sunlight, weights) / max(dot(color, weights), 1e-5), 0.0, 1.0);
}

// Couleur du soleil qui arrive (noir : à l'ombre) : cascade choisie selon la distance à la caméra principale.
fn sun_shadow(world_pos: vec3<f32>, n: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>) -> vec3<f32> {
    return sun_shadow_over(world_pos, n, n_dot_l, pixel, mat2x3<f32>(dpdx(world_pos), dpdy(world_pos)));
}

// Départ des rayons d'ombre, en part du décalage habituel : un visage garde l'ombre de ses paupières.
var<private> ray_start: f32 = 1.0;
// Normale lissée du maillage, sans le relief de la matière ; nulle : celle donnée à `sun_shadow_over`.
var<private> shell: vec3<f32> = vec3<f32>(0.0);

fn smooth_normal(n: vec3<f32>) -> vec3<f32> {
    return select(n, shell, any(shell != vec3<f32>(0.0)));
}

// Part du soleil sous laquelle un nuage le cache tout à fait : ni son ombre ni son retour par les
// vitres ne sont cherchés.
const SUNLESS: f32 = 0.002;

// `footprint` : dérivées de `world_pos` à l'écran, à calculer avant toute condition.
fn sun_shadow_over(
    world_pos: vec3<f32>,
    n: vec3<f32>,
    n_dot_l: f32,
    pixel: vec2<f32>,
    footprint: mat2x3<f32>,
) -> vec3<f32> {
    if lights.sun_dir.w < 0.5 {
        return vec3<f32>(1.0);
    }
    let traced = rt_shadow(world_pos, n, n_dot_l, pixel, footprint);
    if traced.r >= 0.0 {
        // Les rayons ne voient pas les objets animés (os, foules) : leur ombre vient de
        // cartes à part, rangées après les cascades.
        if lights.sun_dir.w < 1.5 || all(traced <= vec3<f32>(0.0)) {
            return traced;
        }
        return traced * cascade_shadow(world_pos, n, n_dot_l, pixel, i32(lights.main_cam_pos.w));
    }
    let mapped = cascade_shadow(world_pos, n, n_dot_l, pixel, 0) * sun_tint(world_pos, n);
    if dot(world_pos - lights.main_cam_pos.xyz, lights.main_cam_fwd.xyz) < last_cascade_far() {
        return mapped;
    }
    // Au-delà des cartes, une face dos au soleil reste au moins dans sa propre ombre : le relief de
    // sa texture y allumait des éclats sur le versant sombre d'une montagne.
    let face = cross(footprint[0], footprint[1]);
    let toward = dot(face, normalize(-scene.light_dir.xyz)) * sign(dot(face, n) + 1e-20);
    return mapped * smoothstep(0.0, 0.15, toward / max(length(face), 1e-20));
}

fn last_cascade_far() -> f32 {
    return lights.cascade_far[max(i32(lights.main_cam_pos.w) - 1, 0)];
}

// Phase 121 : teinte prise par le soleil dans les objets transparents (cartes d'ombre).
fn sun_tint(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if textureDimensions(sun_tint_map).x <= 1u {
        return vec3<f32>(1.0);
    }
    let count = i32(lights.main_cam_pos.w);
    let dist = dot(world_pos - lights.main_cam_pos.xyz, lights.main_cam_fwd.xyz);
    for (var i = 0; i < count; i++) {
        if dist < lights.cascade_far[i] {
            let p = lights.cascade_vp[i] * vec4<f32>(world_pos, 1.0);
            let uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
            if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
                return vec3<f32>(1.0);
            }
            let size = vec2<f32>(textureDimensions(sun_tint_map));
            let m = lights.cascade_vp[i];
            // 2 cm, plus la précision de la carte.
            let forward = vec3<f32>(m[0].z, m[1].z, m[2].z);
            let scale = length(forward);
            let bias = 0.0006 + 0.02 * scale;
            let cell = floor(uv * size);
            let wrap = i32(size.x);
            let at = sun_map_texel(vec2<i32>(cell), sun_map_turn(i, wrap), wrap);
            let near = textureLoad(sun_tint_map, at, i, 0).a;
            // La carte donne la profondeur au milieu du texel. Sur une vitre inclinée, celle d'ici
            // en diffère : on la suit jusque-là, sinon la vitre se fait de l'ombre par endroits.
            let right = normalize(vec3<f32>(m[0].x, m[1].x, m[2].x));
            let up = normalize(vec3<f32>(m[0].y, m[1].y, m[2].y));
            let facing = -dot(n, forward) / scale;
            let slope = vec2<f32>(dot(n, right), -dot(n, up))
                / select(min(facing, -0.05), max(facing, 0.05), facing >= 0.0);
            // Largeur de la carte (m) : elle a moins de texels que celle des ombres.
            let wide = 2.0 / length(vec3<f32>(m[0].x, m[1].x, m[2].x));
            let there = p.z + dot(slope, (cell + 0.5) / size - uv) * wide * scale;
            // Devant la vitre (la surface de la vitre comprise) : lumière intacte.
            if there <= near + bias {
                return vec3<f32>(1.0);
            }
            let edge = 0.5 / size;
            let turned = clamp(uv, edge, 1.0 - edge) + lights.cascade_turn[i].xy;
            return textureSampleLevel(sun_tint_map, env_sampler, turned, i, 0.0).rgb;
        }
    }
    return vec3<f32>(1.0);
}

// Demi-largeur du bord adouci d'une ombre à filtre simple (m).
const SOFT_EDGE: f32 = 0.05;

// Ombre lue dans les cartes en cascades, à partir de la couche `first`.
fn cascade_shadow(world_pos: vec3<f32>, n: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>, first: i32) -> f32 {
    let count = i32(lights.main_cam_pos.w);
    let dist = dot(world_pos - lights.main_cam_pos.xyz, lights.main_cam_fwd.xyz);
    var index = count;
    for (var i = 0; i < count; i++) {
        if dist < lights.cascade_far[i] {
            index = i;
            break;
        }
    }
    if index >= count {
        return 1.0;
    }
    // Décalage selon la normale, pour l'écart d'un texel entre la carte et la surface : il
    // grandit avec l'inclinaison, sans rien coûter face au soleil.
    let texel = lights.cascade_texel[index];
    let sine = sqrt(max(1.0 - n_dot_l * n_dot_l, 0.0));
    let offset = world_pos + n * texel * (0.25 + 1.5 * sine);
    let p = lights.cascade_vp[index] * vec4<f32>(offset, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
        return 1.0;
    }
    let angle = fract(sin(dot(pixel, vec2<f32>(12.9898, 78.233))) * 43758.5453) * 6.2831853;
    // Biais en mètres, quelle que soit la profondeur de la cascade (elle suit la taille du
    // monde). En fraction de profondeur, l'ombre d'un personnage disparaissait dans une ville.
    let m = lights.cascade_vp[index];
    let range = 1.0 / max(length(vec3<f32>(m[0].z, m[1].z, m[2].z)), 1e-6);
    // Une carte serrée sur un visage est assez fine pour l'ombre d'une paupière (phase 193).
    let depth = ndc.z - min(0.01, 0.0012 + 6.0 * texel) / range;
    // Plan de la surface vu du soleil : profondeur gagnée par texel vers la droite et vers le
    // bas de la carte.
    let right = normalize(vec3<f32>(m[0].x, m[1].x, m[2].x));
    let up = normalize(vec3<f32>(m[0].y, m[1].y, m[2].y));
    let tilt = vec2<f32>(dot(n, right), -dot(n, up)) / max(n_dot_l, 0.1);
    let plane = tilt * texel / range;
    if lights.main_cam_fwd.w > 0.5 {
        return pcss(uv, depth, first + index, angle, range, texel, plane);
    }
    // Bord adouci sur quelques texels, sans dépasser `SOFT_EDGE` : dans une carte grossière, il
    // éclaircirait l'ombre jusque sous un objet bas. Un texel reste le minimum contre l'escalier.
    let radius = clamp(SOFT_EDGE / texel, 1.0, 1.0 + lights.shadow.y * 3.0);
    return pcf(uv, depth, first + index, radius, angle, plane);
}

// Ombre d'une lumière ponctuelle : face de la cubemap selon l'axe dominant.
fn point_shadow(slot: i32, light_pos: vec3<f32>, world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let d = world_pos - light_pos;
    let a = abs(d);
    var face = 0;
    if a.x >= a.y && a.x >= a.z {
        face = select(1, 0, d.x > 0.0);
    } else if a.y >= a.z {
        face = select(3, 2, d.y > 0.0);
    } else {
        face = select(5, 4, d.z > 0.0);
    }
    let layer = slot * 6 + face;
    // Sur un visage, trois centimètres effaceraient l'ombre du nez : un texel et demi suffit.
    let far = max(length(d), 1.0);
    let away = select(0.03 * far, 0.001 + 3.0 * length(d) * lights.shadow.w, ray_start < 1.0);
    let offset = world_pos + n * away;
    let p = lights.point_vp[layer] * vec4<f32>(offset, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let t = lights.shadow.w;
    var lit = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = POISSON[i * 4] * t * 1.5;
        let at = clamp(uv + o, vec2<f32>(0.5 * t), vec2<f32>(1.0 - 0.5 * t));
        lit += textureSampleCompareLevel(point_shadow_map, shadow_sampler, at, layer, ndc.z - 0.0005);
    }
    return lit / 4.0;
}

// Irradiance des sondes de GI (interpolation trilinéaire, sondes « derrière » atténuées).
fn gi_irradiance(world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let counts = vec3<i32>(lights.gi_counts.xyz);
    let g = clamp(
        (world_pos + n * 0.3 - lights.gi_origin.xyz) / lights.gi_spacing.xyz,
        vec3<f32>(0.0),
        vec3<f32>(counts - vec3<i32>(1)),
    );
    let base = min(vec3<i32>(floor(g)), counts - vec3<i32>(2));
    let f = g - vec3<f32>(base);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    // Poids de toutes les sondes, vues ou non.
    var every = 0.0;
    for (var i = 0; i < 8; i++) {
        let o = vec3<i32>(i & 1, (i >> 1) & 1, (i >> 2) & 1);
        let c = max(base + o, vec3<i32>(0));
        let tri = mix(1.0 - f, f, vec3<f32>(o));
        var w = tri.x * tri.y * tri.z;
        let probe_pos = lights.gi_origin.xyz + vec3<f32>(c) * lights.gi_spacing.xyz;
        let to_probe = normalize(probe_pos - world_pos + vec3<f32>(1e-4));
        let facing = (dot(to_probe, n) + 1.0) * 0.5;
        w *= facing * facing + 0.05;
        let index = c.x + c.z * counts.x + c.y * counts.x * counts.z;
        // Derrière un mur vu de la sonde : elle ne sait rien de ce côté.
        let away = world_pos + n * 0.05 - probe_pos;
        let reach = select(
            textureLoad(gi_tex, vec2<i32>(index, 4), 0).xyz,
            textureLoad(gi_tex, vec2<i32>(index, 3), 0).xyz,
            away >= vec3<f32>(0.0),
        );
        // Fondu sur 20 cm, l'épaisseur d'un mur : pas de bord net sur les surfaces.
        let beyond = max(abs(away) - reach, vec3<f32>(0.0)) / 0.2;
        let seen = max(1.0 - max(beyond.x, max(beyond.y, beyond.z)), 0.0);
        every += w;
        w *= seen * seen;
        if w <= 0.0 {
            continue;
        }
        let r = textureLoad(gi_tex, vec2<i32>(index, 0), 0);
        let gg = textureLoad(gi_tex, vec2<i32>(index, 1), 0);
        let b = textureLoad(gi_tex, vec2<i32>(index, 2), 0);
        // E(n) = π·Y00·c0 + (2π/3)·Y1·(c1 · n), Y00 = 0.282095, Y1 = 0.488603.
        let e = vec3<f32>(
            0.886227 * r.x + 1.023327 * dot(r.yzw, n),
            0.886227 * gg.x + 1.023327 * dot(gg.yzw, n),
            0.886227 * b.x + 1.023327 * dot(b.yzw, n),
        );
        sum += max(e, vec3<f32>(0.0)) * w;
        weight += w;
    }
    // Presque aucune sonde du bon côté : la lumière s'éteint au lieu de sauter.
    return sum / max(max(weight, every * 0.1), 1e-4);
}

// Vernis d'un modèle (`KHR_materials_clearcoat`) : couche lisse posée sur le relief et les
// paillettes de la peinture. Son reflet est le plus net : c'est lui que les passes de l'écran
// et les rayons remplacent par le vrai décor.
fn varnished(in: VertexOut, cn: vec3<f32>, v: vec3<f32>, l: vec3<f32>, alpha: f32, coat: f32, coat_roughness: f32, shadow: vec3<f32>, lit: vec3<f32>, sunlight: vec3<f32>, n: vec3<f32>, m: BrdfView, light: Indirect) -> FragmentOut {
    let varnish = brdf_view(vec3<f32>(0.0), 0.0, coat_roughness, max(dot(cn, v), 1e-4));
    let fc = varnish.specular_albedo.x * coat;
    let under = 1.0 - fc;
    mirror_shown = coat < 0.25;
    let env = indirect_light(in.world_pos, cn, v, varnish, vec3<f32>(0.0), 0.0, coat_roughness).env;
    let shine = (brdf_eval(varnish, cn, v, l).specular * shadow * scene.light_color.rgb
        + mapped_point_lights(in.world_pos, cn, v, varnish, false, vec3<f32>(0.0))) * coat;
    let diffuse = light.diffuse * under;
    let below = (lit + light.env * m.specular_albedo) * under + diffuse + shine;
    if coat < 0.25 {
        // Vernis à peine présent : la surface du dessous garde ses reflets précis.
        return scene_out_lit(lit * under + shine + env * fc, sunlight * under, alpha, n, m, light, under);
    }
    let kept = reflection_kept(coat_roughness);
    var out = scene_out(below + env * fc * kept, alpha, cn, coat_roughness);
    out.indirect = vec4<f32>(diffuse, dot(env, LUMA) * kept);
    out.specular = vec4<f32>(vec3<f32>(fc), reflection_left(dot(env, LUMA) * (1.0 - kept)));
    out.normal = vec4<f32>(cn * (1.0 + sun_share(sunlight * under, out.color.rgb)), coat_roughness);
    return out;
}

// Phase 149 : modèle de matériau commun avec l'image de référence.
fn brdf_table(i: u32) -> u32 {
    return lights.brdf_table[i / 4u][i % 4u];
}
//#brdf

struct FragmentOut {
    @location(0) color: vec4<f32>,
    // xyz : normale monde, w : rugosité. Longueur de la normale moins 1 : part du soleil
    // dans la couleur (voir `sun_share`), seule lumière qu'une ombre de contact retire.
    @location(1) normal: vec4<f32>,
    // rgb : lumière indirecte diffuse comprise dans la couleur, ou part diffuse de la surface
    // quand les rayons de l'écran apportent cette lumière ; a : luminance du reflet compris
    // dans la couleur.
    @location(2) indirect: vec4<f32>,
    // rgb : part de lumière réfléchie par la surface.
    @location(3) specular: vec4<f32>,
};

// Matières vivantes : part du diffus et du reflet que comptent les lampes (`living_pbr.wgsl`).
var<private> living_parts: vec2<f32> = vec2<f32>(1.0);

// Lampe (phases 20 et 121) : matériau × couleur × éclairement en 1/d² (phase 149), selon sa forme.
fn point_contrib(pos_range: vec4<f32>, color: vec3<f32>, shape: u32, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView) -> vec3<f32> {
    let to_light = pos_range.xyz - p;
    let dist2 = dot(to_light, to_light);
    let range = pos_range.w;
    if dist2 >= range * range {
        return vec3<f32>(0.0);
    }
    let pl = to_light / max(sqrt(dist2), 1e-4);
    var beam = 1.0;
    if shape > 0u {
        let lamp = lamp_shape(shape);
        if lamp.kind >= LAMP_PANEL {
            let area = lamp_area_light(lamp, pos_range.xyz, color, p, n, v, m);
            let shown = select(1.0, 1.0 - lamp_seen_share(m.roughness), lamp.seen);
            if LIVING {
                return (area.diffuse * living_parts.x + area.specular * (shown * living_parts.y)) * lamp_window(dist2, range);
            }
            return (area.diffuse + area.specular * shown) * lamp_window(dist2, range);
        }
        beam = lamp_beam(lamp, -pl);
    }
    if dot(n, pl) <= 0.0 || beam <= 0.0 {
        return vec3<f32>(0.0);
    }
    let parts = brdf_eval(m, n, v, pl);
    if LIVING {
        return (parts.diffuse * living_parts.x + parts.specular * living_parts.y) * color * (light_falloff(dist2, range) * beam);
    }
    return (parts.diffuse + parts.specular) * color * (light_falloff(dist2, range) * beam);
}

// Phase 71 : toutes les lumières de la grappe du pixel. Celles qui ont une ombre par rayon
// partagent `rays` rayons. Sans TAA : les plus fortes. Avec TAA, qui débruite : les plus fortes
// aussi, sauf le dernier rayon, qui tire une lampe parmi toutes les autres et parle pour elles.
// Tirer tous les rayons au sort visait souvent deux fois la même lampe, la plus forte.
struct MyriadeShade {
    // Lumière sûre (sans ombre par rayon, ou lumières visées par les rayons du pixel).
    lit: vec3<f32>,
    // Lumière ombrée restante, à multiplier par `vis`.
    rest: vec3<f32>,
    // Visibilité moyenne des rayons (1 sans rayon).
    vis: f32,
};

fn myriade_direct(frag: vec2<f32>, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView, trace: bool) -> MyriadeShade {
    var out: MyriadeShade;
    out.vis = 1.0;
    let cl = myriade_cluster(frag, p);
    if cl < 0 {
        return out;
    }
    let head = MYRIADE_LIGHT_WORDS + u32(cl) * 2u;
    let start = myriade_data[head];
    let count = myriade_data[head + 1u];
    let rays = select(0u, min(myriade.shadow.x, MYRIADE_MAX_RAYS), (myriade.grid.w & 4u) != 0u);
    let stochastic = (myriade.grid.w & 2u) != 0u;
    var seed = myriade_hash(u32(frag.x) + u32(frag.y) * 8192u + myriade_hash(myriade.shadow.z));
    var direct = vec3<f32>(0.0);
    var shadowed = vec3<f32>(0.0);
    var total_w = 0.0;
    var pick_pos: array<vec3<f32>, 4>;
    var pick_u: array<vec3<f32>, 4>;
    var pick_w: array<f32, 4>;
    // Plus forte lumière ombrée non visée (fondu au changement de lumière visée).
    var unpicked_w = 0.0;
    // Rayons des lumières les plus fortes, et contribution de toutes les autres.
    let sorted = select(rays, rays - 1u, stochastic && rays > 0u);
    var left_w = 0.0;
    for (var k = 0u; k < count; k++) {
        let light = myriade_light(myriade_data[start + k]);
        let packed = u32(light.color_shadow.w + 0.5);
        let u = point_contrib(light.pos_range, light.color_shadow.rgb, packed >> 1u, p, n, v, m);
        let w = dot(u, LUMA);
        if w <= 0.0 {
            continue;
        }
        if (packed & 1u) == 0u || rays == 0u {
            direct += u;
            continue;
        }
        shadowed += u;
        total_w += w;
        // Les lumières les plus fortes du pixel, triées ; celle qui n'y tient plus en sort.
        var cur_pos = light.pos_range.xyz;
        var cur_u = u;
        var cur_w = w;
        for (var r = 0u; r < sorted; r++) {
            if cur_w > pick_w[r] {
                let tp = pick_pos[r];
                let tu = pick_u[r];
                let tw = pick_w[r];
                pick_pos[r] = cur_pos;
                pick_u[r] = cur_u;
                pick_w[r] = cur_w;
                cur_pos = tp;
                cur_u = tu;
                cur_w = tw;
            }
        }
        unpicked_w = max(unpicked_w, cur_w);
        if stochastic && cur_w > 0.0 {
            // Réservoir : chaque lumière restante remplace le choix avec la probabilité
            // w / somme des w (tirage proportionnel à la contribution).
            left_w += cur_w;
            if myriade_rand(&seed) * left_w < cur_w {
                pick_pos[sorted] = cur_pos;
            }
        }
    }
    if total_w <= 0.0 {
        out.lit = direct;
        return out;
    }
    // Poids de chaque lumière visée dans la visibilité moyenne : sa contribution.
    var pick_k = pick_w;
    if stochastic {
        // Les plus fortes parlent pour elles, la lumière tirée au sort pour toutes les autres ;
        // le TAA moyenne les tirages d'une image à l'autre.
        if left_w > MYRIADE_FAINT * total_w {
            pick_k[sorted] = left_w;
        }
        out.lit = direct;
        out.rest = shadowed;
    } else {
        // Les lumières visées ont leur rayon ; les autres (plus faibles) restent sans
        // ombre : appliquer la visibilité des plus fortes à toutes faisait des disques
        // sombres à bord franc (la sphère d'une lumière cachée).
        // La dernière lumière visée perd son ombre en douceur quand la suivante a presque
        // la même force : sans ce fondu, le changement de lumière visée d'un pixel à
        // l'autre dessinait des disques à bord franc.
        var last = 0u;
        var picked_u = vec3<f32>(0.0);
        for (var r = 0u; r < rays; r++) {
            if pick_w[r] > 0.0 {
                last = r;
                picked_u += pick_u[r];
            }
        }
        let keep = clamp((pick_w[last] - unpicked_w) / max(pick_w[last] * 0.5, 1e-6), 0.0, 1.0);
        let faded = pick_u[last] * (1.0 - keep);
        out.lit = direct + max(shadowed - picked_u, vec3<f32>(0.0)) + faded;
        out.rest = max(picked_u - faded, vec3<f32>(0.0));
        // Visibilité pondérée par la contribution de chaque lumière (et le fondu de la
        // dernière) : une moyenne simple sautait au changement de lumière visée et
        // dessinait des arcs de disques à bord franc.
        pick_k[last] *= keep;
    }
    if !trace {
        // Pas de rayon ici : la visibilité vient du pixel voisin (demi-résolution).
        out.vis = 0.0;
        return out;
    }
    var vis_sum = 0.0;
    var picked = 0.0;
    for (var r = 0u; r < rays; r++) {
        if pick_k[r] <= 0.0 {
            continue;
        }
        vis_sum += pick_k[r] * myriade_visibility(p, n, pick_pos[r]);
        picked += pick_k[r];
    }
    out.vis = select(1.0, vis_sum / picked, picked > 0.0);
    return out;
}

// Ombres par rayon en demi-résolution horizontale : le pixel de gauche de chaque paire
// trace, celui de droite reprend sa visibilité par la dérivée fine (même quad), sauf au
// bord d'un objet où il trace lui-même. Appelé en flot de contrôle uniforme.
fn myriade_shade(frag: vec2<f32>, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView) -> vec3<f32> {
    let right = (u32(frag.x) & 1u) == 1u;
    let dp = dpdxFine(p);
    let dn = dpdxFine(n);
    let edge = dot(dp, dp) > 0.09 || dot(dn, dn) > 0.04;
    let full = (myriade.grid.w & 8u) != 0u;
    let r = myriade_direct(frag, p, n, v, m, !right || edge || full);
    let dv = dpdxFine(r.vis);
    var vis = r.vis;
    if right && !edge && !full {
        vis = clamp(r.vis - dv, 0.0, 1.0);
    }
    if (myriade.grid.w & 16u) != 0u {
        // Diagnostic (SE_MYRIADE_DEBUG=1) : visibilité des rayons (rouge : pas de rayon).
        if dot(r.rest, r.rest) <= 0.0 {
            return vec3<f32>(0.3, 0.0, 0.0);
        }
        return vec3<f32>(vis * vis * vis * vis * 0.3);
    }
    return r.lit + r.rest * vis;
}

fn scene_out(color: vec3<f32>, alpha: f32, n: vec3<f32>, roughness: f32) -> FragmentOut {
    var out: FragmentOut;
    out.color = vec4<f32>(max(color, vec3<f32>(0.0)), alpha);
    out.normal = vec4<f32>(n, roughness);
    out.indirect = vec4<f32>(0.0);
    out.specular = vec4<f32>(0.0);
    return out;
}

// Part du reflet que ce shader ajoute lui-même : les reflets ray tracés apportent le reste
// (surfaces assez lisses).
fn reflection_kept(roughness: f32) -> f32 {
    let limit = abs(lights.gi_spacing.w);
    if limit == 0.0 || scene.camera_pos.w > 0.5 {
        return 1.0;
    }
    return select(smoothstep(limit * 0.75, limit, roughness), 0.0, limit >= 1.0);
}

// Vrai si la recherche du reflet dans la scène (`lueur_reflection`) sert à quelque chose : ce shader
// en garde une part, ou un liquide de l'image doit la refléter (`gi_spacing.w` positif). Sinon les
// rayons la remplacent en entier, et ses 48 pas sur chaque pixel d'un sol mouillé seraient perdus.
fn mirror_searched(roughness: f32) -> bool {
    return mirror_shown || lights.gi_spacing.w >= 0.0 || reflection_kept(roughness) > 0.0;
}

// Luminance du reflet laissé aux rayons, sur 8 bits et jamais nulle. Il n'est ajouté qu'après les
// liquides : `liquid_copy.wgsl` le remet dans l'image qu'ils reflètent.
fn reflection_left(luminance: f32) -> f32 {
    let left = 254.0 * sqrt(luminance / (1.0 + luminance));
    if glass_is_traced() {
        return max(2.0 * floor(0.5 * left + 0.5), 2.0) / 255.0;
    }
    return (1.0 + left) / 255.0;
}

// En « ultra », le dernier bit de cette part dit que les rayons connaissent la surface : leur
// lumière peut la remplacer (`cs_temporal`). Pair, donc par défaut, elle reste telle quelle : un
// sabot posé sur l'herbe en est trop près pour que la distance seule les distingue.
fn seen_by_rays(shaded: FragmentOut, unseen: u32) -> FragmentOut {
    var out = shaded;
    if unseen == 0u && glass_is_traced() {
        out.specular.a = (2.0 * floor(max(out.specular.a, 0.0) * 127.5 + 0.25) + 1.0) / 255.0;
    }
    return out;
}

// Vrai si l'éclairage « ultra » dessine lui-même le verre, réfraction comprise.
fn glass_is_traced() -> bool {
    return lights.gi_counts.w > 0.5 && scene.camera_pos.w < 0.5;
}

// Lumière indirecte d'une surface : ce qui entre dans la couleur, et ce que les passes de
// l'écran doivent en savoir (occlusion ambiante, reflets). `under` : part visible sous un vernis.
fn scene_out_lit(direct: vec3<f32>, sunlight: vec3<f32>, alpha: f32, n: vec3<f32>, m: BrdfView, light: Indirect, under: f32) -> FragmentOut {
    let kept = reflection_kept(m.roughness);
    let diffuse = light.diffuse * under;
    let specular = m.specular_albedo * under;
    var out = scene_out(direct + light.env * specular * kept + diffuse, alpha, n, m.roughness);
    let luminance = dot(light.env, vec3<f32>(0.2126, 0.7152, 0.0722));
    out.indirect = vec4<f32>(diffuse, luminance * kept);
    out.specular = vec4<f32>(specular, reflection_left(luminance * (1.0 - kept)));
    out.normal = vec4<f32>(n * (1.0 + sun_share(sunlight, out.color.rgb)), m.roughness);
    return out;
}


// Prélude des matériaux (`Surface`, se_noise, se_fbm) + fonction `surface` du shader
// personnalisé (ou celle par défaut), insérés par `se_shader::compose`.
//#surface

//#pattern
//#ground
//#leaf

// Une lampe à carte d'ombre vue d'un point : sa lumière sans ombre et sa force.
struct MappedLamp {
    index: i32,
    light: vec3<f32>,
    strength: f32,
};

// Part de la lumière d'une lampe qui arrive, lue dans sa carte d'ombre.
fn mapped_lamp_visibility(index: i32, world_pos: vec3<f32>, n: vec3<f32>) -> f32 {
    let light = lights.points[index];
    return point_shadow(i32(light.color_shadow.w), light.pos_range.xyz, world_pos, n);
}

// La même par rayons, avec les objets animés qu'ils ne voient pas.
fn traced_lamp_visibility(index: i32, world_pos: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let light = lights.points[index];
    let traced = rt_lamp_shadow(u32(light.shape.x + 0.5), light.pos_range.xyz, world_pos, n, u32(index));
    if traced.r < 0.0 || rt_misses_animated() {
        return abs(traced) * mapped_lamp_visibility(index, world_pos, n);
    }
    return traced;
}

// Lumières ponctuelles directes. Avec Myriade (`clustered`), seulement celles à cubemap. Les deux
// plus fortes du point ont une ombre par rayons (si la carte graphique sait en lancer), les
// autres lisent leur carte d'ombre : le coût ne dépend pas du nombre de lampes. `lit` : lumière
// déjà reçue ; une lampe qui n'y ajoute presque rien (en plein soleil) se passe de rayon.
fn mapped_point_lights(world_pos: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView, clustered: bool, lit: vec3<f32>) -> vec3<f32> {
    var total = vec3<f32>(0.0);
    var first = MappedLamp(-1, vec3<f32>(0.0), 0.0);
    var second = first;
    let point_count = i32(lights.shadow.z);
    for (var i = 0; i < point_count; i++) {
        let light = lights.points[i];
        let mapped = light.color_shadow.w >= 0.0;
        if clustered && !mapped {
            continue;
        }
        // Hors de portée ou derrière la surface : rien à calculer.
        let to_point = light.pos_range.xyz - world_pos;
        let shape = u32(light.shape.x + 0.5);
        if dot(to_point, to_point) >= light.pos_range.w * light.pos_range.w || (shape == 0u && dot(n, to_point) <= 0.0) {
            continue;
        }
        let color = point_contrib(light.pos_range, light.color_shadow.rgb, shape, world_pos, n, v, m);
        let strength = dot(color, LUMA);
        if strength <= 0.0 {
            continue;
        }
        if !mapped {
            total += color;
            continue;
        }
        var weaker = MappedLamp(i, color, strength);
        if weaker.strength > first.strength {
            let swapped = first;
            first = weaker;
            weaker = swapped;
        }
        if weaker.strength > second.strength {
            let swapped = second;
            second = weaker;
            weaker = swapped;
        }
        if weaker.index >= 0 {
            total += weaker.light * mapped_lamp_visibility(weaker.index, world_pos, n);
        }
    }
    let enough = 0.01 * dot(lit + total, LUMA);
    if first.strength > enough {
        total += first.light * traced_lamp_visibility(first.index, world_pos, n);
    } else if first.index >= 0 {
        total += first.light * mapped_lamp_visibility(first.index, world_pos, n);
    }
    if second.strength > max(enough, 0.05 * first.strength) {
        total += second.light * traced_lamp_visibility(second.index, world_pos, n);
    } else if second.index >= 0 {
        total += second.light * mapped_lamp_visibility(second.index, world_pos, n);
    }
    return total;
}

// Profondeur d'un habitacle ou d'une petite pièce (m).
const GLASS_ROOM: f32 = 3.0;

// Phase 121 : reflet du verre. Tracé pour la vitre la plus proche du pixel, et gardé pour ce qui
// la touche (sa face intérieure). Une vitre vue à travers elle, de l'autre côté d'un habitacle ou
// d'une pièce, reflète cet intérieur, sombre ; plus loin, ou en verre dépoli, l'image d'ambiance.
fn glass_mirror(in: VertexOut, env: vec3<f32>, roughness: f32) -> vec3<f32> {
    if scene.camera_pos.w > 0.5 {
        return env;
    }
    let seen = traced_glass(vec2<i32>(in.clip.xy));
    let dist = distance(in.world_pos, scene.camera_pos.xyz);
    if seen.a <= 0.0 {
        return env;
    }
    let behind = dist - seen.a * 1.02;
    if behind > 0.1 {
        return env * smoothstep(GLASS_ROOM, 2.0 * GLASS_ROOM, behind);
    }
    return mix(seen.rgb, env, smoothstep(0.15, 0.4, roughness));
}

// Vitre la plus proche : normale tournée vers la caméra et rugosité, pour les rayons.
@fragment
fn fs_glass_front(in: VertexOut) -> @location(0) vec4<f32> {
    var roughness = material.params.y;
    var glass = material.finish.w > -1.5 && material.finish.z > 0.0;
    // 32 : l'entrée porte un aspect vivant (`living.rs`), le matériau du modèle reste.
    if in.material_index > 0u && overrides[7u * in.material_index + 6u].w < 31.5 {
        let o = load_override(in.material_index);
        roughness = o.params.y;
        glass = u32(o.emissive.w + 0.5) == 4u;
    }
    if !glass || roughness > 0.4 {
        discard;
    }
    let n = normalize(in.normal);
    let toward = scene.camera_pos.xyz - in.world_pos;
    return vec4<f32>(select(n, -n, dot(n, toward) < 0.0), roughness);
}

// Couleur d'un éclair (la même dans `Sky::light`).
const FLASH_COLOR: vec3<f32> = vec3<f32>(0.72, 0.8, 1.0);

struct Indirect {
    diffuse: vec3<f32>,
    // Lumière venant de la direction du reflet.
    env: vec3<f32>,
};

// Lumière indirecte d'une surface (objets et foules) : Lueur, sondes de GI ou ambiante, et
// lumière du reflet.
/// Voile presque transparent (phase 183) : ciel, soleil et reflet des bords, d'une formule.
fn veil(world_pos: vec3<f32>, normal: vec3<f32>, base: vec4<f32>, glow: vec3<f32>, roughness: f32) -> FragmentOut {
    let v = normalize(scene.camera_pos.xyz - world_pos);
    let n = select(normal, -normal, dot(normal, v) < 0.0);
    let sun = max(dot(n, normalize(-scene.light_dir.xyz)), 0.0) / PI;
    // Un gaz ou une matière tout à fait mate n'a pas de reflet au bord.
    let shine = select(1.0, 0.0, roughness >= 1.0);
    let edge = shine * (0.04 + 0.96 * pow(1.0 - clamp(dot(n, v), 0.0, 1.0), 5.0));
    let sky = scene.ambient.rgb * (0.75 + 0.25 * n.y);
    let light = base.rgb * (sky + scene.light_color.rgb * sun) + sky * edge + glow;
    return scene_out(light, base.a, n, roughness);
}

// Phase 212 : lumière indirecte `light` d'une surface, comme l'eau la laisse arriver.
// `open` : ce que le ciel donnerait seul au même endroit ; le reste est renvoyé par le décor.
//
// Le ciel tient sous l'eau dans un cône de 48,6° (Snell) : un fond plat en reçoit autant, à 7 % de
// reflet près, une paroi 2,5 fois moins, un plafond rien. La lumière renvoyée par le fond et les parois
// reste dans l'eau : le dessous de la surface et les parois en rendent six dixièmes (reflet total, moyenne sur les
// directions), et l'eau l'absorbe en route. L'absorption jusqu'à la surface est comptée avec le liquide.
fn under_water(p: vec3<f32>, up: f32, light: vec3<f32>, open: vec3<f32>) -> vec3<f32> {
    let away = abs(p - lights.pool_center.xyz);
    let size = lights.pool_size.xyz;
    if lights.pool_center.w < 0.5 || p.y > lights.pool_center.y || away.y > size.y + 0.5
        || away.x > size.x * 0.5 + 0.01 || away.z > size.z * 0.5 + 0.01 {
        return light;
    }
    let seen = select(max(0.4 + 0.6 * up, 0.0), 2.0 * up / (1.0 + up), up > 0.66);
    // Dans l'air, les parois cacheraient au fond une part du ciel (un disque de même aire que l'eau, vu
    // de cette profondeur) ; sous l'eau, le cône passe presque toujours entre elles.
    let opening = size.x * size.z / PI;
    let clear = opening / (opening + away.y * away.y);
    let own = min(light, open * clear);
    // Dans ce cône, la lumière du ciel fait en moyenne un chemin d'un cinquième plus long que la verticale.
    let from_sky = own * exp(-0.205 * away.y * lights.pool_sigma.rgb);
    // Du soleil au fond, puis du fond jusqu'ici.
    let path = size.y + min(0.55 * min(size.x, size.z), 2.0 * size.y);
    let bounced = (light - own) * exp(-lights.pool_sigma.rgb * max(path - away.y, 0.0));
    if scene.camera_pos.y > lights.pool_center.y {
        // Vu du bord, le liquide compte lui-même la surface (`soaking`).
        return from_sky / clear * seen + bounced;
    }
    let around = vec3<f32>(lights.pool_center.w - 1.0, lights.pool_size.w, lights.pool_sigma.w);
    let kept = 1.0 / (vec3<f32>(1.0) - around);
    return 0.934 * (from_sky / clear * seen + bounced * kept);
}

// Un fond de lac ne renvoie pas l'éclat du soleil ni des lampes : l'eau a presque le même indice que
// lui, et un non-métal y reflète dix fois moins que dans l'air. Sans cela, le soleil bas dessinait
// sur le fond une tache éblouissante, que l'eau traversée teintait en vert.
fn polish_at(p: vec3<f32>, metallic: f32) -> f32 {
    let away = abs(p.xz - lights.drowned.xy);
    let inside = lights.drowned.w > 0.5 && p.y < lights.drowned.z && all(away < lights.drowned_half.xy);
    return select(1.0, metallic, inside);
}

// Part de lumière réfléchie sous laquelle une matière vivante ne cherche pas son reflet par un rayon
// (`living_pbr.wgsl`) ; 0 : elle le cherche toujours.
var<private> mirror_least: f32;
// Le reflet entre tel quel dans la couleur (verre, dessin stylisé, dessous d'un vernis) : les rayons
// ne le remplacent pas.
var<private> mirror_shown: bool;


// Distance (m) de ce que la sonde de réflexion voit vers `toward`. Le ciel est très loin, comme ce qui
// est à plus de 60 m : un nombre à 16 bits n'y suffit plus, et le reflet se couvrirait de rayures.
// `mip` : flou, pour ce qui n'a pas besoin du bord des objets.
fn probe_distance(toward: vec3<f32>, mip: f32) -> f32 {
    let near = textureSampleLevel(env_cube, env_sampler, toward, mip).a - 1.0;
    return select(1e4, 1.0 / max(near, 1e-3) - 1.0, near > 1.0 / 61.0);
}

// Vrai si `p`, depuis la sonde, est derrière ce qu'elle voit. Vue en biais, la surface d'où part le
// rayon (en `start`, tournée vers `n`) semble lui barrer la route : ce qui est à sa hauteur ne compte
// pas.
fn probe_hides(p: vec3<f32>, start: vec3<f32>, n: vec3<f32>) -> bool {
    let far = length(p);
    let shown = probe_distance(p, 0.0);
    return far > shown && dot(p * (shown / far) - start, n) > 0.5 * dot(p - start, n);
}

// Ce que la sonde montre à un rayon parti de `world_pos` : la couleur du point qu'il touche, cherché
// dans les distances qu'elle connaît. Lue comme si tout était très loin, le pied d'un mur reflétait la
// fenêtre d'à côté. a : 0 si la sonde ne voit pas `world_pos`.
fn probe_seen(world_pos: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, mip: f32) -> vec4<f32> {
    let start = world_pos - lights.probe.xyz;
    let away = length(start);
    // La sonde voit l'endroit si rien n'est devant, ou si ce qui y est tient dans le même plan : un sol
    // vu en biais tombe rarement à la bonne distance.
    let shown = probe_distance(start, 0.0) / max(away, 1e-3);
    let aside = abs((shown - 1.0) * dot(start, n)) / max(away, 1e-3);
    let sure = max(smoothstep(0.75, 0.95, shown), 1.0 - smoothstep(0.03, 0.08, aside));
    if sure <= 0.0 {
        return vec4<f32>(0.0);
    }
    // Jusqu'à deux fois plus flou que l'image d'ambiance : sa largeur est alors celle du reflet réel.
    let soft = mip * clamp(mip, 1.0, 2.0);
    let rough = mip / max(lights.probe.w, 1.0);
    let wide = 1.3 * rough * rough;
    if wide < 0.05 {
        return vec4<f32>(probe_march(start, n, dir, soft) * lights.sky.w, sure);
    }
    return vec4<f32>(probe_cone(start, n, dir, soft, wide) * lights.sky.w, sure);
}

// Reflet d'une surface satinée : le rayon s'élargit en avançant, et chaque pas prend sa part de ce qu'il
// croise. Sans tirage au hasard ni limite nette : le bord d'un objet fond, et rien ne scintille.
fn probe_cone(start: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, mip: f32, wide: f32) -> vec3<f32> {
    var left = 1.0;
    var color = vec3<f32>(0.0);
    var t = 0.1 * max(length(start), 0.3);
    for (var i = 0; i < 10; i++) {
        let p = start + dir * t;
        let far = length(p);
        let shown = probe_distance(p, 1.0);
        // Hauteur, au-dessus de la surface d'où part le rayon, de ce que la sonde voit par là.
        let above = dot(p * (shown / far) - start, n) / max(dot(p - start, n), 1e-3);
        let size = (0.3 + wide) * t;
        let part = left * smoothstep(-size, size, far - shown) * smoothstep(0.2, 0.8, above);
        if part > 0.01 {
            color += part * textureSampleLevel(env_cube, env_sampler, p, mip).rgb;
            left -= part;
        }
        if left < 0.05 {
            return color / (1.0 - left);
        }
        t *= 1.6;
    }
    return color + left * textureSampleLevel(env_cube, env_sampler, dir, mip).rgb;
}

// Couleur, dans la sonde, du premier objet que touche un rayon net.
fn probe_march(start: vec3<f32>, n: vec3<f32>, dir: vec3<f32>, mip: f32) -> vec3<f32> {
    let away = length(start);
    // Le rayon avance depuis la surface, jamais depuis le ciel : par une fenêtre, tout serait loin.
    var before = 0.0;
    var t = 0.1 * max(away, 0.3);
    for (var i = 0; i < 10; i++) {
        if probe_hides(start + dir * t, start, n) {
            // Touché entre les deux derniers pas : on resserre de moitié en moitié.
            for (var k = 0; k < 8; k++) {
                let middle = 0.5 * (before + t);
                if probe_hides(start + dir * middle, start, n) {
                    t = middle;
                } else {
                    before = middle;
                }
            }
            let q = start + dir * t;
            let far = length(q);
            let touched = textureSampleLevel(env_cube, env_sampler, q, mip).rgb;
            // Déjà loin derrière : le rayon est passé par une ouverture, derrière ce bord. Il garde ce
            // qui se voyait juste avant. Plus le reflet est étalé, plus le passage est doux.
            let behind = smoothstep(0.1, 0.25 + 0.15 * mip, (far - probe_distance(q, 0.0)) / far);
            let past = textureSampleLevel(env_cube, env_sampler, start + dir * before * 0.97, mip).rgb;
            return mix(touched, past, behind);
        }
        before = t;
        t *= 1.6;
    }
    return textureSampleLevel(env_cube, env_sampler, dir, mip).rgb;
}

fn indirect_light(world_pos: vec3<f32>, n: vec3<f32>, v: vec3<f32>, m: BrdfView, base: vec3<f32>, metallic: f32, roughness: f32) -> Indirect {
    // Ambiante hémisphérique : un peu plus claire vers le haut.
    let sky = 0.75 + 0.25 * n.y;
    var ambient_diffuse = scene.ambient.rgb * sky * base * (1.0 - metallic);
    // Sans éclairage global, trois dixièmes de l'ambiante comptent comme renvoyés par le décor.
    var open = 0.7 * ambient_diffuse;
    let lueur_on = (lueur.frame.y & 1u) != 0u && scene.camera_pos.w < 0.5;
    // Éclair : l'ambiante le contient déjà. Lueur et les sondes s'étalent sur plusieurs images :
    // il s'ajoute à part, selon la part de ciel que voit la surface.
    var flash = vec3<f32>(0.0);
    if scene.ambient.w > 0.0 && scene.camera_pos.w < 0.5 {
        flash = FLASH_COLOR * scene.ambient.w * open_sky(world_pos, n);
    }
    let baked = baked_on();
    // Lumière reçue ici, soleil et lampes à part, quand un calcul la connaît.
    var around = vec3<f32>(0.0);
    var known = baked;
    if baked {
        // Décor fixe : la lumière a été suivie une fois, avec les chemins de l'image de référence.
        let li = baked_received(world_pos, n).rgb;
        around = li / PI;
        flash *= clamp(dot(li, LUMA) / max(dot(scene.ambient.rgb, LUMA) * PI, 1e-4), 0.0, 1.0);
        ambient_diffuse = (li / PI + flash) * m.diffuse_albedo;
        open = min(open, ambient_diffuse);
    } else if lueur_on {
        // Lueur (phase 70) : irradiance du cache de radiance (reflets diffus), décalée vers
        // la normale et la caméra contre les fuites de lumière.
        let li = lueur_received(world_pos, n, v);
        if li.a > 0.0 {
            let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
            let sky_light = dot(lueur.sky.rgb, luma) * lueur.sky.w * PI;
            flash *= clamp(dot(li.rgb, luma) / max(sky_light, 1e-4), 0.0, 1.0);
            around = li.rgb * lueur.settings.w / PI;
            known = true;
            ambient_diffuse = (around + flash) * m.diffuse_albedo;
            open = (lueur.sky.rgb * lueur.sky.w * (0.5 + 0.5 * n.y) + flash) * m.diffuse_albedo;
        }
    }
    let probes_on = !lueur_on && !baked && lights.ambient.w > 0.5;
    if probes_on {
        // GI par sondes (phase 20) : lumière rebondie.
        let e = gi_irradiance(world_pos, n) * lights.gi_origin.w;
        around = e / PI;
        known = true;
        ambient_diffuse = (around + flash) * m.diffuse_albedo;
    }
    ambient_diffuse = under_water(world_pos, n.y, ambient_diffuse, open);
    // Reflet approximatif de l'environnement (sans carte d'environnement) : sans lui, les
    // métaux, qui n'ont pas de diffus, paraîtraient noirs à l'ombre.
    let reflected = reflect(-v, n);
    var env = scene.ambient.rgb * (2.0 + 4.0 * max(reflected.y, 0.0));
    if probes_on {
        // Dans une capture de sonde : la lumière reçue, sinon une pièce fermée luirait.
        env = gi_irradiance(world_pos, reflected) * lights.gi_origin.w / PI;
    }
    if baked && (lights.sky.w <= 0.0 || scene.camera_pos.w > 0.5) {
        // Sans sonde, le décor reflété a en moyenne la clarté de la lumière reçue, plus forte vers le
        // haut : une pièce sombre garde des reflets sombres.
        env = around * (0.85 + 0.3 * reflected.y);
    }
    if lights.sky.w > 0.0 && scene.camera_pos.w < 0.5 {
        // Sonde de réflexion (phase 20) : mip choisi selon la rugosité.
        let mip = roughness * lights.probe.w;
        env = textureSampleLevel(env_cube, env_sampler, reflected, mip).rgb * lights.sky.w;
        // Un reflet très étalé ne montre aucune place précise.
        let sharp = 1.0 - smoothstep(0.5, 0.75, roughness);
        var seen = vec4<f32>(0.0);
        if sharp > 0.0 {
            seen = probe_seen(world_pos, n, reflected, mip) * vec4<f32>(1.0, 1.0, 1.0, sharp);
        }
        if known {
            // La sonde ne voit pas cet endroit, parfois elle est dehors : ce qu'elle montre est ramené à
            // la clarté d'ici.
            let there = textureSampleLevel(env_cube, env_sampler, n, lights.probe.w).rgb * lights.sky.w;
            let level = dot(there, LUMA);
            if baked {
                // Une surface mate reflète presque tout ce qui l'entoure : la lumière reçue ici le dit
                // mieux qu'une sonde prise au milieu de la pièce.
                let near = around * (0.85 + 0.3 * reflected.y);
                // Là où la sonde ne voit presque rien, la lumière reçue répond seule.
                let sure = smoothstep(0.1, 0.4, level / max(dot(around, LUMA), 1e-5));
                env *= min(around / max(there, vec3<f32>(0.1 * level + 1e-6)), vec3<f32>(4.0));
                env = mix(mix(near, env, sure), seen.rgb, seen.a);
                env = mix(env, near, smoothstep(0.4, 0.8, roughness));
            } else {
                // Lumière calculée en direct, moins sûre : elle ne fait qu'assombrir une sonde prise au
                // soleil, dont une pièce sombre ne doit pas refléter le jardin. Un miroir garde l'image,
                // et un écart du simple au double reste permis : dehors, les deux calculs ne sont pas
                // d'accord au dixième près.
                let less = min(2.0 * dot(around, LUMA) / max(level, 1e-6), 1.0);
                env = mix(env * mix(1.0, less, smoothstep(0.2, 0.6, roughness)), seen.rgb, seen.a);
            }
        } else {
            env = mix(env, seen.rgb, seen.a);
        }
        env += flash * smoothstep(-0.1, 0.2, reflected.y);
    }
    if lueur_on && (lueur.frame.y & 2u) != 0u && roughness < 0.6 && mirror_searched(roughness) {
        // Reflets brillants de Lueur : rayon dans le champ de la scène, lumière du cache
        // monde au point touché (le SSR de l'écran passe par-dessus).
        var part = 1.0 - roughness / 0.6;
        if LIVING && mirror_least > 0.0 {
            part *= smoothstep(mirror_least, 1.4 * mirror_least, part * m.specular_albedo.x);
        }
        if part > 0.0 {
            let hit = lueur_reflection(world_pos, n, reflected);
            env = mix(env, hit.rgb, hit.a * part);
        }
    }
    return Indirect(ambient_diffuse, env);
}

// Masque d'une couche (phase 74) : 0 = absente, 1 = pleine. `p` en coordonnées du modèle,
// `n` normale monde, `curv` courbure à l'écran (arêtes), `extent` bas et haut du modèle, puis
// distance de ses bords à son axe (X, Z),
// `outward` 1 si la face regarde vers le dehors de l'objet.
fn layer_mask(mask: u32, p: vec3<f32>, n: vec3<f32>, curv: f32, scale: f32, soft: f32, extent: vec4<f32>, outward: f32) -> f32 {
    let s = max(soft, 0.02);
    // Hauteur relative dans le modèle : 0 en bas, 1 en haut.
    let h = (p.y - extent.x) / max(extent.y - extent.x, 1e-3);
    // Bord irrégulier : un peu de bruit dans tous les masques à seuil.
    let wobble = (se_fbm(p * 4.0) - 0.5) * s;
    switch mask {
        case 1u: {
            let edge = s * 0.5;
            return 1.0 - smoothstep(scale - edge, scale + edge, h + wobble);
        }
        case 2u: {
            return smoothstep(0.35 - s * 0.3, 0.75, n.y + wobble);
        }
        case 3u: {
            let v = se_fbm(p * scale);
            return smoothstep(0.5 - s * 0.25, 0.5 + s * 0.25, v);
        }
        case 4u: {
            let wear = curv * (0.6 + 0.8 * se_noise(p * scale * 3.0));
            return smoothstep(0.5 - s * 0.4, 0.5 + s * 0.4, wear);
        }
        case 5u: {
            let edge = s * 0.5;
            return smoothstep(scale - edge, scale + edge, h + wobble);
        }
        // Éclaboussures : serrées près du sol, puis des gouttes de plus en plus rares.
        case 6u: {
            let fall = clamp(1.0 - p.y / scale, 0.0, 1.0);
            // Un voile sale en bas, puis des gouttes : les grosses restent près du sol.
            let film = smoothstep(0.52, 1.0 + 0.3 * s, fall + 0.7 * (se_fbm(p * 7.0) - 0.5));
            var mud = 0.96 * film;
            // Tout à fait douce, la couche n'est qu'un voile (poussière) : pas de gouttes.
            if s < 0.95 {
                // Le bord du voile est court et grenu : une boue à demi transparente n'existe pas.
                let grit = 0.5 * (se_noise(p * 47.0) + se_noise(p * 113.0));
                mud = 0.97 * smoothstep(0.22, 0.52, mud + 0.4 * (grit - 0.5));
                // Les projections viennent par gerbes, pas en semis régulier.
                let gust = smoothstep(0.25, 0.7, se_fbm(p * 3.1 + vec3<f32>(2.0))) * 1.3;
                let big = splash_drops(p, 17.0, fall * fall * 0.8 * gust);
                let medium = splash_drops(p + vec3<f32>(3.7), 46.0, fall * 1.4 * gust);
                let small = splash_drops(p + vec3<f32>(8.1), 120.0, sqrt(fall) * 0.8 * gust);
                mud = 1.0 - (1.0 - mud) * (1.0 - big) * (1.0 - medium) * (1.0 - 0.9 * small);
            }
            // Le dedans de l'objet reste propre : seul ce qui approche de ses bords est touché.
            let near = abs(p.xz) / max(extent.zw, vec2<f32>(1e-3));
            let skin = smoothstep(0.62, 0.68, max(near.x, near.y));
            return outward * skin * mud * smoothstep(0.0, 0.05, fall);
        }
        default: {
            return 1.0;
        }
    }
}

// Lumière d'une surface à `kelvin` (phase 154) : même calcul que `heat_glow` dans material.rs.
fn heat_glow(kelvin: f32) -> vec3<f32> {
    if kelvin < 700.0 {
        return vec3<f32>(0.0);
    }
    let u = 1000.0 / min(kelvin, 3600.0);
    let red = min(exp(25.390794 + u * (-22.629852 + u * (-0.658117 + u * 0.356112))) * 0.0085, 400.0);
    let green = max(1.37245 + u * (-3.784332 + u * (3.838051 - u * 1.39537)), 0.0);
    let blue = max(2.279202 + u * (-12.830973 + u * (24.975487 - u * 16.80655)), 0.0) * step(1900.0, kelvin);
    return red * vec3<f32>(1.0, green, blue);
}

// Objet chaud ou brûlé (phase 154) : noircissement par plaques, puis lumière du corps noir.
fn apply_heat(s: ptr<function, Surface>, index: u32, p: vec3<f32>) {
    let info = override_extra(index, 11u);
    let place = clamp((p[u32(info.z + 0.5)] - info.x) * info.y, 0.0, 1.0);
    if info.w > 0.0 {
        let patches = 0.7 * se_noise(p * 9.0) + 0.3 * se_noise(p * 41.0);
        let edge = 1.0 - info.w * 1.2;
        let burnt = smoothstep(edge - 0.1, edge + 0.1, patches);
        (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, vec3<f32>(0.018, 0.016, 0.015), burnt), (*s).base_color.a);
        (*s).roughness = mix((*s).roughness, 0.95, burnt);
    }
    let at = place * 7.0;
    let i = min(u32(at), 6u);
    let a = override_extra(index, 12u + i / 4u)[i % 4u];
    let b = override_extra(index, 12u + (i + 1u) / 4u)[(i + 1u) % 4u];
    (*s).emissive += heat_glow(mix(a, b, at - f32(i)));
}

// Couches empilées (phase 74) : chacune couvre celles d'en dessous selon son masque et sa
// quantité. `below` : vernis du modèle, sous la pile. Renvoie la force du vernis (clear coat)
// qui reste visible en haut : la boue ou la poussière cachent aussi celui du modèle.
fn apply_layers(s: ptr<function, Surface>, index: u32, count: u32, p: vec3<f32>, n: vec3<f32>, curv: f32, outward: f32, below: f32) -> f32 {
    var coat = below;
    let extent = override_extra(index, 8u);
    for (var i = 0u; i < min(count, 4u); i++) {
        let look = override_extra(index, 2u * i);
        let info = override_extra(index, 2u * i + 1u);
        let kind = u32(info.x + 0.5);
        let scale = info.z;
        let soft = info.w;
        var m = layer_mask(u32(info.y + 0.5), p, n, curv, scale, soft, extent, outward);
        let amount = clamp(look.w, 0.0, 1.0);
        let color = look.rgb;
        let fine = se_noise(p * 37.0 + vec3<f32>(f32(i) * 13.1));
        switch kind {
            // Vernis : ne change pas la couleur, ajoute un reflet net par-dessus.
            case 1u: {
                coat = max(coat, m * amount);
                (*s).base_color = vec4<f32>((*s).base_color.rgb * mix(1.0, 0.9, m * amount), (*s).base_color.a);
            }
            // Rouille : seuil de bruit selon la quantité, piqûres sombres.
            case 2u: {
                let q = p * 3.0;
                let nz = se_fbm(q) + 0.25 * (se_noise(q * 7.0) - 0.5);
                let edge = 1.0 - amount;
                m = m * smoothstep(edge - 0.12, edge + 0.12, nz + 0.35 * m);
                let rust = mix(color * 0.6, color * 1.9, fine) * (0.75 + 0.5 * se_noise(q * 23.0));
                (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, rust, m), (*s).base_color.a);
                (*s).metallic = mix((*s).metallic, 0.05, m);
                (*s).roughness = mix((*s).roughness, 0.92, m);
                coat = coat * (1.0 - m);
            }
            // Poussière : voile clair et mat, plus épais sur le dessus.
            case 3u: {
                // Voile : la couleur du dessous reste lisible sur les flancs.
                let up = 0.4 + 0.6 * clamp(n.y, 0.0, 1.0);
                let k = m * amount * up * 0.7 * (0.75 + 0.5 * se_fbm(p * 9.0));
                let dust = color * (0.85 + 0.3 * fine);
                cover_matte(s, dust, 0.95, clamp(k, 0.0, 1.0));
                coat = coat * (1.0 - clamp(k * 1.3, 0.0, 1.0));
            }
            // Neige : blanche, mate, quelques paillettes.
            case 4u: {
                let k = m * amount;
                let sparkle = step(0.985, fine) * 2.0;
                (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color * (1.0 + sparkle), k), (*s).base_color.a);
                (*s).roughness = mix((*s).roughness, 0.8, k);
                (*s).metallic = mix((*s).metallic, 0.0, k);
                coat = coat * (1.0 - k);
            }
            // Peinture écaillée : la peinture couvre tout sauf des éclats nets là où le
            // masque l'use (le masque dit où ça s'écaille).
            case 5u: {
                let chips = step(amount, se_fbm(p * scale * 2.0) * 0.6 + m * 0.7);
                let k = 1.0 - chips;
                (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, k), (*s).base_color.a);
                (*s).roughness = mix((*s).roughness, 0.55, k);
                (*s).metallic = mix((*s).metallic, 0.0, k);
            }
            // Mouillé : couleurs plus sombres, surface lisse et brillante.
            case 6u: {
                let k = m * amount;
                (*s).base_color = vec4<f32>((*s).base_color.rgb * mix(1.0, 0.5, k * (1.0 - (*s).metallic)), (*s).base_color.a);
                (*s).roughness = mix((*s).roughness, 0.08, k);
                coat = max(coat, k * 0.7);
            }
            // Boue : brune, mate, par taches.
            case 7u: {
                // Les éclaboussures ont déjà leur dessin de gouttes.
                let spots = select(smoothstep(0.3, 0.6, se_fbm(p * 5.0) + 0.3 * m), 1.0, u32(info.y + 0.5) == 6u);
                let k = m * amount * spots;
                cover_matte(s, color * (0.55 + 0.45 * fine + 0.45 * se_noise(p * 150.0)), 0.9, k);
                coat = coat * (1.0 - k);
            }
            // Peinture.
            default: {
                let k = m * amount;
                (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, k), (*s).base_color.a);
                (*s).roughness = mix((*s).roughness, 0.45, k);
                (*s).metallic = mix((*s).metallic, 0.0, k);
                coat = coat * (1.0 - k);
            }
        }
    }
    return clamp(coat, 0.0, 1.0);
}

// Ligne `row` des cartes d'usure, rangées après l'entrée 0.
fn wear_row(row: u32) -> vec4<f32> {
    return overrides[7u + row];
}

//#wear

// Phase 76 (Trait) : rendu stylisé par objet, appliqué à la couleur éclairée. `lit` :
// couleur PBR, `base` : couleur de base, `px` : pixel, `n_dot_v` : bords (silhouettes).
// Le résultat reste dans l'échelle HDR de la scène (un objet bien éclairé ≈ base × 1,5).
fn trait_bayer(px: vec2<u32>) -> f32 {
    let x = px.x & 3u;
    let y = px.y & 3u;
    let m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    return (m[y * 4u + x] + 0.5) / 16.0;
}

fn trait_style(lit: vec3<f32>, base: vec3<f32>, index: u32, px: vec2<f32>, p: vec3<f32>, n_dot_v: f32) -> vec3<f32> {
    let npr = override_extra(index, 10u);
    let kind = u32(npr.x + 0.5);
    if kind == 0u {
        return lit;
    }
    let ink_scale = override_extra(index, 9u);
    let scale = max(ink_scale.w, 0.1);
    let ink = ink_scale.rgb;
    let luma = vec3<f32>(0.2126, 0.7152, 0.0722);
    // Éclairement relatif (0 = ombre, 1 = plein soleil).
    let light = clamp(dot(lit, luma) / max(dot(base, luma), 0.02) / 1.5, 0.0, 1.0);
    let paper = vec3<f32>(0.96, 0.94, 0.88);
    var styled = lit;
    switch kind {
        // Hachures : traits diagonaux, puis croisés, puis serrés quand l'ombre s'épaissit.
        case 1u: {
            let period = 7.0 / scale;
            let wobble = se_noise(vec3<f32>(px * 0.05, 0.0)) * 1.5;
            let d1 = fract((px.x + px.y + wobble) / period);
            let d2 = fract((px.x - px.y + wobble) / period);
            let d3 = fract((px.x + wobble) / (period * 0.5));
            var h = 0.0;
            if light < 0.8 {
                h = max(h, 1.0 - smoothstep(0.0, 0.22, abs(d1 - 0.5) - 0.28));
            }
            if light < 0.5 {
                h = max(h, 1.0 - smoothstep(0.0, 0.22, abs(d2 - 0.5) - 0.28));
            }
            if light < 0.25 {
                h = max(h, 1.0 - smoothstep(0.0, 0.22, abs(d3 - 0.5) - 0.3));
            }
            let tinted = mix(paper, base, 0.35);
            styled = mix(tinted, ink, h * 0.9) * 1.5;
        }
        // Aquarelle : lavis clair en quelques valeurs, grain du papier, pigment qui
        // s'accumule sur les bords.
        case 2u: {
            let grain = se_fbm(p * 6.0 * scale) - 0.5;
            let tone = floor((light + grain * 0.15) * 4.0 + 0.5) / 4.0;
            var wash = mix(paper, base, 0.55 + 0.35 * (1.0 - tone));
            wash *= 0.85 + 0.25 * tone + grain * 0.12;
            let edge = pow(1.0 - n_dot_v, 3.0);
            wash = mix(wash, base * 0.55, edge * 0.6);
            styled = wash * 1.5;
        }
        // Encre : noir et blanc tranché, ombres en aplat (silhouettes : contour de l'objet).
        case 3u: {
            let jitter = (se_noise(vec3<f32>(px * 0.15 * scale, 0.0)) - 0.5) * 0.12;
            let dark = 1.0 - step(0.42, light + jitter);
            styled = mix(paper, ink, dark) * 1.5;
        }
        // PS1 : couleurs ramenées à quelques niveaux avec un tramage ordonné.
        case 4u: {
            let levels = 6.0 * scale;
            let c = lit / 1.5;
            let q = floor(c * levels + trait_bayer(vec2<u32>(px))) / levels;
            styled = max(q, vec3<f32>(0.0)) * 1.5;
        }
        // Peinture : touches allongées, couleurs regroupées.
        case 5u: {
            let stroke = se_noise(vec3<f32>(px.x * 0.03 * scale, px.y * 0.12 * scale, p.y));
            let c = lit / 1.5;
            let q = floor(c * 5.0 + stroke * 0.8) / 5.0;
            styled = mix(c, q, 0.7) * (0.85 + 0.3 * stroke) * 1.5;
        }
        default: {}
    }
    return mix(lit, styled, clamp(npr.y, 0.0, 1.0));
}

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> FragmentOut {
    let shaded = shade(in, front, textureSample(base_texture, base_sampler, in.uv), plain_detail());
    return seen_by_rays(shaded, in.unseen);
}

// Objet vu par une sonde : l'alpha dit aussi à quelle distance il est (`probe_distance`). Jamais
// sous 1, pour qui n'y cherche que la présence d'un objet.
@fragment
fn fs_probe(in: VertexOut, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let shaded = shade(in, front, textureSample(base_texture, base_sampler, in.uv), plain_detail());
    return vec4<f32>(shaded.color.rgb, 1.0 + 1.0 / (1.0 + distance(in.world_pos, scene.camera_pos.xyz)));
}

@fragment
fn fs_detail(in: DetailOut, @builtin(front_facing) front: bool) -> FragmentOut {
    if LIVING {
        return seen_by_rays(living_shade(in, front), in.unseen);
    }
    let hollow = relief_hollow(in, front);
    let shaded = shade(plain_vertex(in), front, detail_color(in, hollow), read_detail(in, front, hollow));
    return seen_by_rays(shaded, in.unseen);
}

// Pré-passe de profondeur d'un feuillage : la même découpe que `shade`, sans rien éclairer.
@fragment
fn fs_cut(in: DetailOut) {
    var alpha = material.base_color.a * in.tint.a;
    let read = textureSample(base_texture, base_sampler, place_uv(in, 0u)).a;
    if material.params.z > 0.5 {
        alpha = alpha * read;
    }
    if alpha * in.color.a < material.finish.w * in.tint.a {
        discard;
    }
}
//#living

// Phase 75 (Vitrail) : transparence sans tri. Les objets transparents passent par
// `fs_oit` : profondeur opaque testée à la main (pas d'attache de profondeur), puis le
// fragment est ajouté à la liste de son pixel (mode exact) ou mélangé de façon pondérée
// (mode approché, et ce qui dépasse la mémoire du mode exact).
struct OitParams {
    // x : mode (0 approché, 1 exact), y : largeur, z : hauteur, w : capacité en fragments.
    info: vec4<u32>,
    // x : couches gardées par pixel (composition).
    extra: vec4<u32>,
};
@group(2) @binding(2) var oit_depth: texture_2d<f32>;
// [0] : fragments écrits, [1] : fragments en trop, puis tête de liste de chaque pixel
// (indice du fragment + 1, 0 = vide).
@group(2) @binding(3) var<storage, read_write> oit_heads: array<atomic<u32>>;
// Fragment, 3 × u32 : couleur RGB9E5, alpha (8 bits) + profondeur (24 bits), suivant.
@group(2) @binding(4) var<storage, read_write> oit_nodes: array<u32>;

// Couleur HDR en 32 bits (3 × 9 bits de mantisse, exposant commun de 5 bits).
fn encode_rgb9e5(c: vec3<f32>) -> u32 {
    let rc = clamp(c, vec3<f32>(0.0), vec3<f32>(65000.0));
    let m = max(rc.r, max(rc.g, rc.b));
    var e = max(-16, i32(floor(log2(max(m, 1e-30))))) + 1;
    var denom = exp2(f32(e - 9));
    if floor(m / denom + 0.5) >= 512.0 {
        e += 1;
        denom *= 2.0;
    }
    let q = vec3<u32>(min(floor(rc / denom + 0.5), vec3<f32>(511.0)));
    return q.r | (q.g << 9u) | (q.b << 18u) | (u32(e + 15) << 27u);
}
@group(2) @binding(5) var<uniform> oit: OitParams;

struct OitOut {
    // rgb × a × poids, a × poids (addition).
    @location(0) accum: vec4<f32>,
    // rgb : part de chaque couleur retirée au fond, a : opacité.
    @location(1) reveal: vec4<f32>,
};

// Le verre est caché derrière un objet opaque sur tout le carré de 2 × 2 pixels : inutile de
// l'éclairer. Un carré à moitié caché est gardé entier, ses dérivées servent aux pixels vus.
fn hidden_block(clip: vec4<f32>) -> bool {
    let opaque = textureLoad(oit_depth, vec2<i32>(clip.xy), 0).r;
    let seen = select(1.0, 0.0, clip.z > opaque + 1e-6);
    let row = seen + abs(dpdxFine(seen));
    return row + abs(dpdyFine(row)) == 0.0;
}

@fragment
fn fs_oit(in: VertexOut, @builtin(front_facing) front: bool) -> OitOut {
    if hidden_block(in.clip) {
        discard;
    }
    return add_transparent(in, shade(in, front, textureSample(base_texture, base_sampler, in.uv), plain_detail()));
}

@fragment
fn fs_oit_detail(in: DetailOut, @builtin(front_facing) front: bool) -> OitOut {
    if hidden_block(in.clip) {
        discard;
    }
    let vertex = plain_vertex(in);
    return add_transparent(vertex, shade(vertex, front, detail_color(in, no_hollow()), read_detail(in, front, no_hollow())));
}

/// Voile (phase 183) : couleur unie de l'objet, aucune carte ni lumière à chercher.
@fragment
fn fs_veil(in: VertexOut) -> OitOut {
    // Aucune dérivée ici : le pixel caché s'arrête tout de suite, sans regarder ses voisins.
    if in.clip.z > textureLoad(oit_depth, vec2<i32>(in.clip.xy), 0).r + 1e-6 {
        discard;
    }
    let o = load_override(in.material_index);
    // La face de devant compte aussi pour celle de derrière, qui n'est pas dessinée : deux fois
    // moins de couches à trier, pour la même opacité.
    var base = o.base_color * in.tint;
    let through = 1.0 - clamp(base.a, 0.0, 1.0);
    base.a = 1.0 - through * through;
    return add_transparent(in, veil(in.world_pos, normalize(in.normal), base, o.emissive.rgb, o.params.y));
}

fn add_transparent(in: VertexOut, shaded: FragmentOut) -> OitOut {
    var out: OitOut;
    out.accum = vec4<f32>(0.0);
    out.reveal = vec4<f32>(0.0);
    let px = vec2<u32>(in.clip.xy);
    if px.x >= oit.info.y || px.y >= oit.info.z {
        return out;
    }
    let opaque = textureLoad(oit_depth, vec2<i32>(px), 0).r;
    let a = clamp(shaded.color.a, 0.0, 1.0);
    if in.clip.z > opaque + 1e-6 || a < 0.002 {
        return out;
    }
    let rgb = shaded.color.rgb;
    // Verre teinté (phase 121) : ce qu'il laisse passer de chaque couleur, la plus claire à 1.
    let filtered = shaded.specular.a < 0.0;
    let tint = select(vec3<f32>(1.0), shaded.specular.rgb, filtered);
    if oit.info.x == 1u {
        let index = atomicAdd(&oit_heads[0], 1u);
        if filtered {
            // Opacité 0 : un filtre, juste derrière le reflet de sa propre surface.
            let own = atomicAdd(&oit_heads[0], 1u);
            if own < oit.info.w {
                let slot = 2u + px.y * oit.info.y + px.x;
                let next = atomicExchange(&oit_heads[slot], own + 1u);
                oit_nodes[3u * own] = encode_rgb9e5(tint);
                oit_nodes[3u * own + 1u] = min(u32(clamp(in.clip.z, 0.0, 1.0) * 16777215.0) + 1u, 16777215u);
                oit_nodes[3u * own + 2u] = next;
            }
        }
        if index < oit.info.w {
            let slot = 2u + px.y * oit.info.y + px.x;
            let next = atomicExchange(&oit_heads[slot], index + 1u);
            oit_nodes[3u * index] = encode_rgb9e5(rgb);
            oit_nodes[3u * index + 1u] = (u32(a * 255.0 + 0.5) << 24u)
                | u32(clamp(in.clip.z, 0.0, 1.0) * 16777215.0);
            oit_nodes[3u * index + 2u] = next;
            return out;
        }
        atomicAdd(&oit_heads[1], 1u);
    }
    // Poids de McGuire et Bavoil : les fragments proches comptent davantage.
    let d = distance(in.world_pos, scene.camera_pos.xyz);
    let w = a * clamp(10.0 / (1e-5 + pow(d / 5.0, 2.0) + pow(d / 200.0, 6.0)), 1e-2, 3e3);
    out.accum = vec4<f32>(rgb * w, w);
    out.reveal = vec4<f32>(1.0 - (1.0 - a) * tint, a);
    return out;
}

/// Couches et styles de matériau (phases 74 et 76). À `false`, ce code disparaît du shader :
/// les objets ordinaires ne paient rien (le rendu choisit la variante par objet).
override LAYERS_AND_STYLE: bool = true;

/// Cartes des modèles glTF : relief, surface, émission, couleurs de sommets, vernis, verre.
/// À `false`, ce code disparaît aussi du shader.
override DETAIL: bool = false;

/// Peau, yeux, dents et cheveux (phase 193). À `false`, ce code disparaît aussi du shader.
override LIVING: bool = false;

/// Soleil renvoyé par les vitres plates (`pane_light`). À `false`, ce code disparaît aussi du shader :
/// une scène sans vitre ne le paie pas.
override PANES: bool = false;

// Ce que les cartes disent du pixel.
struct Detail {
    color: vec4<f32>,
    // Normale du maillage, puis normale avec le relief.
    smooth_normal: vec3<f32>,
    normal: vec3<f32>,
    metallic: f32,
    roughness: f32,
    occlusion: f32,
    emissive: vec3<f32>,
    // Part du soleil qui atteint le fond du relief.
    sun: f32,
};

fn plain_detail() -> Detail {
    return Detail(vec4<f32>(1.0), vec3<f32>(0.0), vec3<f32>(0.0), 0.0, 1.0, 1.0, vec3<f32>(0.0), 1.0);
}

fn plain_vertex(in: DetailOut) -> VertexOut {
    return VertexOut(in.clip, in.world_pos, in.normal, in.uv, in.tint, in.local_pos, in.material_index, in.unseen);
}

// Coordonnées de l'image `map` (0 couleur, 1 relief, 2 surface, 3 émission).
fn place_uv(in: DetailOut, map: u32) -> vec2<f32> {
    let u = material.places[2u * map];
    let v = material.places[2u * map + 1u];
    let uv = vec3<f32>(select(in.uv, in.uv1, u.w > 0.5), 1.0);
    return vec2<f32>(dot(u.xyz, uv), dot(v.xyz, uv));
}

//#relief

fn detail_color(in: DetailOut, hollow: Hollow) -> vec4<f32> {
    return read_map(base_texture, in, 0u, hollow);
}

// Appelé en flot de contrôle uniforme (dérivées).
fn read_detail(in: DetailOut, front: bool, hollow: Hollow) -> Detail {
    var d: Detail;
    let relief = read_map(normal_texture, in, 1u, hollow).xy * 2.0 - 1.0;
    // Sans carte de relief, l'image liée est toute blanche.
    let bump = select(vec2<f32>(0.0), relief, material.factors.z != 0.0);
    let surface_tex = read_map(surface_texture, in, 2u, hollow).rgb;
    let glow = read_map(emissive_texture, in, 3u, hollow).rgb;
    d.color = in.color;
    d.metallic = material.factors.x * surface_tex.b;
    d.roughness = material.factors.y * surface_tex.g;
    d.occlusion = 1.0 + material.factors.w * (surface_tex.r - 1.0);
    d.emissive = material.glow.rgb * glow;
    d.sun = hollow.sun;
    // Le z est déduit : les formats compressés de relief ne gardent que x et y.
    let z = sqrt(max(1.0 - dot(bump, bump), 0.0));
    let xy = bump * material.factors.z;
    let n = normalize(in.normal);
    let side = cross(n, in.tangent.xyz) * in.tangent.w;
    var mapped = in.tangent.xyz * xy.x + side * xy.y + n * z;
    // Ce que le relief a de plus fin que le pixel devient de la rugosité, au lieu de scintiller.
    let fine = normalize(mapped) - n;
    let dx = dpdx(fine);
    let dy = dpdy(fine);
    let spread = min(0.5 * (dot(dx, dx) + dot(dy, dy)), 0.18);
    let r2 = d.roughness * d.roughness;
    d.roughness = select(d.roughness, sqrt(sqrt(clamp(r2 * r2 + spread, 0.0, 1.0))), spread > 1e-5);
    // Une feuille garde sa normale : `leaf_normal` la tourne vers l'œil.
    let facing = select(-1.0, 1.0, front || material.emissive.w < 0.0);
    d.smooth_normal = n * facing;
    d.normal = normalize(mapped) * facing;
    return d;
}

fn shade(in: VertexOut, front: bool, base_tex: vec4<f32>, d: Detail) -> FragmentOut {
    // Courbure à l'écran (masque « arêtes » des couches, phase 74) : calculée avant toute
    // branche (les dérivées exigent un flot uniforme). Pareil pour la place du pixel sur la surface.
    let footprint = mat2x3<f32>(dpdx(in.world_pos), dpdy(in.world_pos));
    let own_step = mat2x3<f32>(dpdx(in.local_pos), dpdy(in.local_pos));
    var curv = 0.0;
    var outward = 0.0;
    if LAYERS_AND_STYLE {
        curv = length(fwidth(in.normal)) / max(length(fwidth(in.world_pos)), 1e-4) * 0.25;
        // Normale de la face dans le repère de l'objet, du côté de sa normale monde.
        let face = cross(own_step[0], own_step[1]);
        let side = dot(cross(footprint[0], footprint[1]), in.normal);
        let away = dot(face.xz, in.local_pos.xz) * sign(side);
        outward = smoothstep(0.1, 0.5, away / max(length(face) * length(in.local_pos.xz), 1e-12));
        // Un dessous (bas de porte, bas de caisse) reçoit aussi ce qui vient du sol.
        outward = max(outward, smoothstep(0.15, 0.5, -face.y * sign(side) / max(length(face), 1e-12)));
    }
    // `base_tex` est échantillonné hors de toute branche : WebGPU (Tint) exige un flot de
    // contrôle uniforme pour `textureSample`, et la branche des surcharges dépend de l'instance.
    var base = material.base_color * in.tint;
    if material.params.z > 0.5 {
        base = base * base_tex;
    }
    if DETAIL {
        base = base * d.color;
        if material.finish.w > 0.0 {
            // Découpe : le pixel existe ou non, sans demi-teinte. Un objet qui s'efface garde sa forme.
            if base.a < material.finish.w * in.tint.a {
                discard;
            }
            base.a = in.tint.a;
        } else if material.finish.w == 0.0 {
            base.a = material.base_color.a * in.tint.a;
        }
    } else if scene.camera_pos.w > 0.5 && material.finish.w > 0.0 {
        // Sonde : un feuillage se découpe aussi, sinon le ciel se voit à travers l'arbre reflété.
        // Son image est petite et l'opacité y est moyennée : le seuil baisse.
        if base.a < 0.6 * material.finish.w * in.tint.a {
            discard;
        }
        base.a = in.tint.a;
    }
    var n = normalize(in.normal);
    if !front {
        // Faces arrière (plans à une seule face) : on éclaire le côté visible.
        n = -n;
    }

    var s: Surface;
    s.base_color = base;
    s.emissive = material.emissive.rgb;
    s.metallic = clamp(material.params.x, 0.0, 1.0);
    s.roughness = material.params.y;
    s.opacity = 1.0;
    s.normal = n;
    if DETAIL {
        s.emissive = d.emissive;
        s.metallic = clamp(d.metallic, 0.0, 1.0);
        s.roughness = d.roughness;
        s.normal = d.normal;
    }
    s.world_pos = in.world_pos;
    s.uv = in.uv;
    s.time = scene.shadow.z;
    var shading = 0u;
    var toon = false;
    var sss = vec4<f32>(0.0);
    var ior = 1.5;
    var coat = 0.0;
    var coat_roughness = 0.06;
    var styled = false;
    if DETAIL {
        ior = material.glow.w;
        coat = material.finish.x;
        coat_roughness = max(material.finish.y, 0.04);
        if material.finish.w < -1.5 {
            shading = 5u;
        } else if material.finish.z > 0.0 {
            shading = 4u;
            s.opacity = 1.0 - material.finish.z;
        }
    }
    if in.material_index > 0u {
        let o = load_override(in.material_index);
        let extras = u32(o.outline.w + 0.5);
        styled = LAYERS_AND_STYLE && (extras & 8u) != 0u;
        var color = o.base_color * in.tint;
        if material.params.z > 0.5 {
            color = color * base_tex;
        }
        if DETAIL {
            color = vec4<f32>(color.rgb * d.color.rgb, o.base_color.a * in.tint.a);
        }
        s.base_color = color;
        s.emissive = o.emissive.rgb;
        s.metallic = o.params.x;
        s.roughness = o.params.y;
        let keeps_model = LAYERS_AND_STYLE && styled && override_extra(in.material_index, 10u).z > 0.5;
        if DETAIL && !keeps_model {
            // Le matériau posé sur l'objet remplace celui du modèle, vernis compris.
            coat = 0.0;
            coat_roughness = 0.06;
        }
        if keeps_model {
            // Phase 76 : couleur, métal et rugosité du modèle gardés (style seul).
            s.base_color = color * material.base_color;
            s.emissive = material.emissive.rgb;
            s.metallic = clamp(material.params.x, 0.0, 1.0);
            s.roughness = material.params.y;
            if DETAIL {
                s.emissive = d.emissive;
                s.metallic = clamp(d.metallic, 0.0, 1.0);
                s.roughness = d.roughness;
            }
        }
        s.opacity = o.params.z;
        ior = o.params.w;
        shading = u32(o.emissive.w + 0.5);
        sss = o.sss;
        toon = o.info.z > 0.5;
        if LAYERS_AND_STYLE && styled {
            // Feux d'une voiture : la lumière du modèle, plus ou moins forte.
            let own = override_extra(in.material_index, 10u);
            s.emissive *= select(1.0, own.w, own.z > 0.5);
        }
        apply_pattern(&s, o, in.local_pos);
        if LAYERS_AND_STYLE && extras % 8u > 1u {
            // Boue et poussière bouchent le verre ; ailleurs, l'opacité ne change pas.
            let clear = s.opacity;
            let polish = s.roughness;
            s.opacity = select(1.0, clear, shading == 4u);
            let top = apply_layers(&s, in.material_index, extras % 8u - 1u, in.local_pos, n, curv, outward, coat);
            if !DETAIL || top > coat {
                coat_roughness = 0.06;
            }
            coat = top;
            s.opacity = select(clear, s.opacity, shading == 4u);
            // Entre les gouttes, le verre reste poli.
            s.roughness = select(s.roughness, polish, shading == 4u);
        }
        if LAYERS_AND_STYLE && extras >= 32u {
            let clear = s.opacity;
            let polish = s.roughness;
            s.opacity = select(1.0, clear, shading == 4u);
            let seen = cross(footprint[0], footprint[1]);
            let side = cross(own_step[0], own_step[1]) * select(-1.0, 1.0, dot(seen, in.normal) > 0.0);
            let top = apply_wear(
                &s, (extras >> 5u) - 1u, in.local_pos, side / max(length(side), 1e-20), n.y,
                sqrt(max(length(seen), 1e-12)), curv, coat, abs(material.params.z - 0.5) > 1.0,
            );
            coat = top;
            s.opacity = select(clear, s.opacity, shading == 4u);
            s.roughness = select(s.roughness, polish, shading == 4u);
        }
        if (extras & 16u) != 0u {
            apply_heat(&s, in.material_index, in.local_pos);
        }
    } else if material.params.w > 0.0 {
        grained_ground(&s, in.local_pos, footprint, material.params.w);
    }
    s = surface(s);

    let metallic = clamp(s.metallic, 0.0, 1.0);
    n = normalize(s.normal);
    // Phase 159 : la pluie assombrit et fait briller, puis laisse des flaques qui sèchent.
    // Sous un toit, rien n'arrive.
    let open = open_sky(in.world_pos, n);
    brdf_polish = polish_at(in.world_pos, metallic);
    let soaked = wet_surface(in.world_pos, n, s.base_color.rgb, clamp(s.roughness, 0.04, 1.0), metallic, open);
    let roughness = soaked.roughness;
    n = normalize(mix(n, vec3<f32>(-soaked.slope.x, 1.0, -soaked.slope.y), soaked.puddle));
    base = vec4<f32>(soaked.base, s.base_color.a);
    // Phase 194 : gouttes et buée sur une vitre qui voit le ciel d'un côté.
    if shading == 4u && cloud_data.toward.w > 0.5 && (cloud_data.glass.x > 0.0 || ground_wet(in.world_pos) > 0.01)
        && abs(n.y) < 0.985 && max(open_sky(in.world_pos + 0.4 * n, n), open_sky(in.world_pos - 0.4 * n, -n)) > 0.5 {
        // Mètres par unité du modèle, arrondis : la dérivée tremble d'un pixel à l'autre.
        let ratio = length(footprint[0]) / max(length(own_step[0]), 1e-7);
        let metres = exp2(round(4.0 * log2(max(ratio, 1e-4))) * 0.25);
        let face = abs(cross(own_step[0], own_step[1]));
        let side = select(in.local_pos.x, in.local_pos.z, face.x > face.z);
        let water = glass_rain(in.world_pos, vec2<f32>(side, in.local_pos.y) * metres, length(footprint[0]));
        let right = normalize(vec3<f32>(n.z, 0.0, -n.x));
        n = normalize(n + right * water.x + cross(n, right) * water.y);
        let fog = 0.6 * cloud_data.glass.y;
        // Une goutte montre le dehors à l'envers : le ciel en bas, le sol en haut.
        let upside = mix(0.1, 1.0, smoothstep(0.45, -0.55, water.y));
        let veil = max(0.42 * water.z, fog);
        s.opacity = max(s.opacity, veil);
        let shown = mix(0.9, upside, clamp(water.z / max(fog + water.z, 0.01), 0.0, 1.0));
        base = vec4<f32>(mix(base.rgb, vec3<f32>(shown), clamp(veil * 3.0, 0.0, 1.0)), base.a);
    }
    // Phase 71 : Myriade, calculé avant tout retour anticipé (les dérivées fines qui
    // partagent les rayons entre pixels voisins demandent un flot de contrôle uniforme).
    let myriade_on = myriade_active();
    // Une matière posée sur l'objet remplace celle du modèle : ce n'est plus une feuille.
    let leaf = select(0.0, max(-material.emissive.w, 0.0), DETAIL && in.material_index == 0u);
    let leaf_n = n;
    if leaf > 0.0 {
        n = leaf_normal(n, normalize(scene.camera_pos.xyz - in.world_pos));
    }
    var myriade_light = vec3<f32>(0.0);
    if myriade_on {
        let mv = normalize(scene.camera_pos.xyz - in.world_pos);
        let mm = brdf_view(base.rgb, metallic, roughness, dot(n, mv));
        myriade_light = myriade_shade(in.clip.xy, in.world_pos, n, mv, mm);
    }
    if myriade_on && (myriade.grid.w & 16u) != 0u {
        return scene_out(myriade_light, 1.0, n, roughness);
    }
    if shading == 5u {
        var flat_color = base.rgb + s.emissive;
        if styled {
            flat_color = trait_style(flat_color * 1.5, base.rgb, in.material_index, in.clip.xy, in.local_pos, 1.0) / 1.5;
        }
        return scene_out(flat_color * scene.light_color.w, base.a, n, roughness);
    }
    // Neige accumulée (phase 22) : les surfaces tournées vers le ciel blanchissent.
    let snow = scene.shadow.y * open * smoothstep(0.55, 0.9, n.y);
    base = vec4<f32>(mix(base.rgb, vec3<f32>(0.92, 0.94, 0.97), snow), base.a);
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let l = normalize(-scene.light_dir.xyz);
    let h = normalize(v + l);
    let n_dot_l_raw = dot(n, l);
    var n_dot_l = max(n_dot_l_raw, 0.0);
    let n_dot_v = max(dot(n, v), 1e-4);
    let m = brdf_view(base.rgb, metallic, roughness, n_dot_v);
    var sun_parts = brdf_eval(m, n, v, l);
    if leaf > 0.0 {
        sun_parts.diffuse = leaf_sun(base.rgb * m.diffuse_scale * PI, leaf_n, v, l, leaf);
    }
    if toon {
        // Aplats : trois niveaux de lumière aux bords nets.
        n_dot_l = smoothstep(0.0, 0.04, n_dot_l) * 0.55 + smoothstep(0.45, 0.5, n_dot_l) * 0.45;
    }

    // Reflet et diffus du soleil par unité d'éclairement (cosinus compris dans `sun_parts`).
    let kd = vec3<f32>(m.diffuse_scale * BRDF_PI) * (1.0 - metallic);
    var specular = sun_parts.specular;
    if toon {
        specular = vec3<f32>(step(0.5, max(specular.r, max(specular.g, specular.b)) / max(n_dot_l_raw, 1e-4))) * 0.6 * n_dot_l;
    }
    shell = select(normalize(in.normal), n, leaf > 0.0);
    // Dos au soleil, l'ombre ne change rien et n'est pas cherchée. Le tissu prend la lumière un peu
    // au-delà, le vernis suit une autre normale.
    var shadow = vec3<f32>(0.0);
    let sunny = cloud_shadow(in.world_pos);
    if sunny > SUNLESS
        && (n_dot_l_raw > 0.0 || (shading == 2u && n_dot_l_raw > -0.3) || (DETAIL && coat > 0.0) || leaf > 0.0) {
        // Une feuille éclairée par derrière cherche son ombre du côté du soleil.
        let lit_n = select(n, leaf_n * sign(dot(leaf_n, l) + 1e-6), leaf > 0.0);
        let lit = select(max(n_dot_l_raw, 0.0), abs(dot(leaf_n, l)), leaf > 0.0);
        shadow = sun_shadow_over(in.world_pos, lit_n, lit, in.clip.xy, footprint) * sunny;
        if RELIEF {
            shadow *= d.sun;
        }
    }
    var diffuse = sun_parts.diffuse * shadow;
    if toon {
        diffuse = kd * base.rgb / PI * n_dot_l * shadow;
    }
    var extra = vec3<f32>(0.0);
    switch shading {
        // Diffusion sous la surface : lumière enroulée autour du terminateur, teintée, et
        // transmise quand la lumière est derrière l'objet.
        case 1u: {
            let w = 0.5 * sss.w;
            let wrap = max((n_dot_l_raw + w) / (1.0 + w), 0.0);
            let scatter = max(wrap - n_dot_l, 0.0);
            let back = pow(clamp(dot(v, -l), 0.0, 1.0), 4.0) * (1.0 - n_dot_v * 0.5);
            diffuse = kd * base.rgb / PI * (n_dot_l * shadow + scatter * 0.6)
                + sss.rgb * sss.w * (scatter * 0.35 + back * 0.6) / PI;
        }
        // Tissu : diffus enroulé + reflet velouté sur les bords (sheen).
        case 2u: {
            let wrap = max((n_dot_l_raw + 0.3) / 1.3, 0.0);
            diffuse = kd * base.rgb / PI * wrap * shadow;
            let sheen = pow(1.0 - n_dot_v, 4.0) * sss.w;
            extra = sss.rgb * sheen * (0.4 + wrap) * scene.light_color.rgb * 0.25;
            specular = specular * 0.2;
        }
        // Cheveux : reflet de Kajiya-Kay le long des mèches (tangente = haut projeté).
        case 3u: {
            var t = vec3<f32>(0.0, 1.0, 0.0) - n * n.y;
            if dot(t, t) < 1e-4 {
                t = vec3<f32>(1.0, 0.0, 0.0);
            }
            t = normalize(t);
            let th = dot(t, h);
            let sin_th = sqrt(max(1.0 - th * th, 0.0));
            let spec1 = pow(sin_th, 80.0) * 0.6;
            let spec2 = pow(sqrt(max(1.0 - pow(dot(t, normalize(h + n * 0.15)), 2.0), 0.0)), 20.0) * 0.4;
            specular = (vec3<f32>(spec1) + sss.rgb * spec2) * sss.w * n_dot_l * n_dot_l * 2.0;
        }
        default: {}
    }
    var direct = (diffuse + specular * shadow) * scene.light_color.rgb;
    var sent = PaneLight(vec3<f32>(0.0), vec3<f32>(0.0));
    if sunny > SUNLESS {
        sent = pane_light(in.world_pos, smooth_normal(n), in.clip.xy, footprint);
    }
    if any(sent.kept > vec3<f32>(0.0)) {
        let mirrored = brdf_eval(m, n, v, sent.dir);
        direct += (mirrored.diffuse + mirrored.specular) * sent.kept * scene.light_color.rgb * sunny;
    }
    direct += mapped_point_lights(in.world_pos, n, v, m, myriade_on, direct);
    if myriade_on {
        direct += myriade_light;
    }

    if (lueur.frame.y & 48u) != 0u && (lueur.frame.y & 1u) != 0u && scene.camera_pos.w < 0.5 {
        if (lueur.frame.y & 32u) != 0u {
            // Vue de diagnostic (SE_LUEUR_DEBUG=2) : cache monde au point affiché.
            return scene_out(lueur_cache_radiance(in.world_pos + n * 0.05, -n), 1.0, n, roughness);
        }
        // Vue de diagnostic (SE_LUEUR_DEBUG=1) : irradiance indirecte seule.
        return scene_out(lueur_received(in.world_pos, n, v).rgb / PI, 1.0, n, roughness);
    }
    mirror_shown = shading == 4u || styled || coat > 0.0;
    var indirect = indirect_light(in.world_pos, n, v, m, base.rgb, metallic, roughness);
    if DETAIL {
        // Creux que la lumière indirecte atteint mal. Les lampes et le soleil ont leurs ombres.
        indirect.diffuse *= d.occlusion;
        indirect.env *= clamp(pow(n_dot_v + d.occlusion, exp2(-16.0 * roughness - 1.0)) - 1.0 + d.occlusion, 0.0, 1.0);
    }
    if leaf > 0.0 {
        indirect.diffuse *= leaf_ambient(base.rgb, leaf);
    }
    let ambient_diffuse = indirect.diffuse;
    let env = indirect.env;
    let ambient_specular = env * m.specular_albedo;
    if shading == 4u {
        // Verre : reflet de Fresnel (selon l'ior) ; le reste traverse et prend la teinte, sauf la
        // part opaque, éclairée comme une surface mate.
        let r0 = pow((ior - 1.0) / (ior + 1.0), 2.0);
        let fr = r0 + (1.0 - r0) * pow(1.0 - n_dot_v, 5.0);
        var g = m;
        g.f0 = vec3<f32>(r0);
        g.multi = vec3<f32>(0.0);
        g.diffuse = vec3<f32>(0.0);
        let shine = brdf_eval(g, n, v, l).specular * shadow * scene.light_color.rgb
            + mapped_point_lights(in.world_pos, n, v, g, false, vec3<f32>(0.0));
        let body = (direct + ambient_diffuse) * (1.0 - fr) * s.opacity;
        let light = shine + glass_mirror(in, env, roughness) * fr + body + s.emissive;
        let filter_color = sqrt(clamp(base.rgb, vec3<f32>(1e-4), vec3<f32>(1.0)));
        let clearest = max(filter_color.r, max(filter_color.g, filter_color.b));
        let kept = (1.0 - fr) * (1.0 - s.opacity) * clearest;
        // L'opacité est gardée sur 8 bits : la couleur compense l'arrondi.
        let alpha = clamp(floor((1.0 - kept) * 255.0 + 0.5), 1.0, 255.0) / 255.0;
        var out = scene_out(light / alpha, alpha, n, roughness);
        if glass_is_traced() {
            out.color.a = 0.0;
        }
        // Teinte lue par `fs_oit`, signalée par l'alpha négatif.
        let ratio = filter_color / clearest;
        if min(ratio.r, min(ratio.g, ratio.b)) < 0.99 {
            out.specular = vec4<f32>(ratio, -1.0);
        }
        return out;
    }
    var color = direct + extra + s.emissive;
    var under = 1.0;
    if styled {
        color += ambient_diffuse + ambient_specular;
    }
    if DETAIL && coat > 0.0 && !styled {
        return varnished(in, d.smooth_normal, v, l, base.a, coat, coat_roughness, shadow, color,
            (diffuse + specular * shadow) * scene.light_color.rgb, n, m, indirect);
    }
    if LAYERS_AND_STYLE && coat > 0.0 {
        // Vernis (phase 74) : second reflet très net par-dessus, de Fresnel diélectrique ;
        // il retire à la couche du dessous la lumière qu'il réfléchit.
        let varnish = brdf_view(vec3<f32>(0.0), 0.0, 0.06, n_dot_v);
        let fc = varnish.specular_albedo.x * coat;
        var coat_env = scene.ambient.rgb * (2.0 + 4.0 * max(reflect(-v, n).y, 0.0));
        if lights.sky.w > 0.0 && scene.camera_pos.w < 0.5 {
            let seen = probe_seen(in.world_pos, n, reflect(-v, n), 0.0);
            coat_env = textureSampleLevel(env_cube, env_sampler, reflect(-v, n), 0.0).rgb * lights.sky.w;
            coat_env = mix(coat_env, seen.rgb, seen.a);
        }
        under = 1.0 - fc;
        color = color * under + coat_env * fc
            + brdf_eval(varnish, n, v, l).specular * coat * shadow * scene.light_color.rgb;
    }
    if LAYERS_AND_STYLE && styled {
        // Le trait se règle sur un blanc de 1.
        color = trait_style(color / scene.light_color.w, base.rgb, in.material_index, in.clip.xy, in.local_pos, n_dot_v)
            * scene.light_color.w;
        return scene_out(color, base.a, n, roughness);
    }
    let sunlight = (diffuse + specular * shadow) * scene.light_color.rgb * under;
    var out = scene_out_lit(color, sunlight, base.a, n, m, indirect, under);
    // Un métal le dit par un alpha juste au-dessus de 1 : il garde son reflet sous l'eau, un fond
    // de lac vu de biais le perd, même s'il brille autant (`liquid_copy.wgsl`).
    out.color.a += select(0.0, 0.0098 * metallic, base.a == 1.0);
    return out;
}

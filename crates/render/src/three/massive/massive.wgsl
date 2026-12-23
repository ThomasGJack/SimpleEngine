// Géométrie massive (phase 21) : culling GPU + LOD + imposteurs.
//
// 1. `cull_main` (compute) : une invocation par occurrence résidente. Test de la sphère
//    englobante contre les 6 plans du cône de vue, puis choix du niveau selon la distance ;
//    l'indice de l'occurrence est ajouté à la liste du niveau et le nombre d'instances des
//    arguments de dessin indirect est incrémenté atomiquement.
// 2. `vs_mesh` / `fs_mesh` : niveaux 0 et 1 (maillages à couleurs par sommet).
// 3. `vs_impostor` / `fs_impostor` : niveau 2, panneau orienté vers la caméra qui affiche
//    l'angle pré-rendu le plus proche (couleur + normales).

const TAU: f32 = 6.28318530718;
const PI: f32 = 3.14159265;
const PAGE_SIZE: u32 = 1024u;

struct Instance {
    // Pas de vec3 : 20 octets par occurrence au lieu de 32.
    x: f32,
    y: f32,
    z: f32,
    // 16 bits de poids fort : échelle × 4096 ; 16 bits de poids faible : rotation (0..TAU).
    packed: u32,
    // 20 bits de poids fort : aspect ; 12 bits de poids faible : fragilité (phase 162).
    look: u32,
};

// Aspect commun à un groupe d'occurrences (phase 162) : plantes de même âge.
struct Look {
    // x : part présente, y : échelle, z : part de feuilles, w : 1 = plante vivante, 0 = décor.
    life: vec4<f32>,
    // rgb : couleur des feuilles qui jaunissent ; w : jaunissement.
    turn: vec4<f32>,
    // x : fleurs, y : fruits, z : part encore tendre (vert clair), w : bois noirci par le feu.
    yield_: vec4<f32>,
};

fn inst_position(i: Instance) -> vec3<f32> {
    return vec3<f32>(i.x, i.y, i.z);
}

fn inst_rank(i: Instance) -> f32 {
    return f32(i.look & 0xfffu) / 4095.0;
}

// Échelle d'une occurrence dans son groupe : celle qui meurt rapetisse avant de disparaître.
fn inst_scale(i: Instance, look: Look) -> f32 {
    let own = f32(i.packed >> 16u) / 4096.0 * look.life.y;
    if look.life.x >= 1.0 {
        return own;
    }
    return own * smoothstep(0.0, 0.03, look.life.x - inst_rank(i));
}

fn inst_yaw(i: Instance) -> f32 {
    return f32(i.packed & 0xffffu) / 65535.0 * TAU;
}

// Rotation autour de Y (même sens que glam `Quat::from_rotation_y`).
fn rotate_y(v: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(c * v.x + s * v.z, v.y, -s * v.x + c * v.z);
}

// Hachage entier (PCG) : même valeur dans le culling et dans le dessin.
fn hash_u32(v: u32) -> f32 {
    var x = v * 747796405u + 2891336453u;
    x = ((x >> ((x >> 28u) + 4u)) ^ x) * 277803737u;
    x = (x >> 22u) ^ x;
    return f32(x) / 4294967295.0;
}

// Éclaircissement lointain des imposteurs : au-delà de `start`, seule une fraction des
// occurrences est gardée (∝ 1/d², au moins 10 %), et les survivantes grossissent pour couvrir
// la même surface. Le nombre d'imposteurs ne croît plus avec la surface de la forêt.
fn thin_keep(d: f32, start: f32) -> f32 {
    if start <= 0.0 || d <= start {
        return 1.0;
    }
    let r = start / d;
    return max(r * r, 0.1);
}

// ---------------------------------------------------------------- culling

struct Cull {
    planes: array<vec4<f32>, 6>,
    camera: vec4<f32>,
    // x : début du LOD 1, y : début des imposteurs, z : distance max, w : rayon du modèle.
    lod: vec4<f32>,
    // xyz : centre de la sphère englobante (repère du modèle) ; w : début de l'éclaircissement.
    center: vec4<f32>,
    // x : capacité d'une liste de niveau, y : nombre de pages, z : distance (bits f32) en deçà
    // de laquelle Maille Sylve dessine l'occurrence (phase 73, 0 = aucune).
    info: vec4<u32>,
};

struct DrawArgs {
    index_count: u32,
    instance_count: atomic<u32>,
    first_index: u32,
    base_vertex: i32,
    first_instance: u32,
};

@group(0) @binding(0) var<uniform> cull: Cull;
@group(0) @binding(1) var<storage, read> cull_instances: array<Instance>;
@group(0) @binding(2) var<storage, read> pages: array<u32>;
@group(0) @binding(3) var<storage, read_write> visible_out: array<u32>;
@group(0) @binding(4) var<storage, read_write> args: array<DrawArgs, 3>;
@group(0) @binding(5) var<storage, read> cull_looks: array<Look>;

@compute @workgroup_size(256)
fn cull_main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
) {
    let i = gid.x + gid.y * groups.x * 256u;
    let page = i / PAGE_SIZE;
    if page >= cull.info.y {
        return;
    }
    if (i % PAGE_SIZE) >= pages[page] {
        return;
    }
    let inst = cull_instances[i];
    let near_cutoff = bitcast<f32>(cull.info.z);
    let foot = inst_position(inst);
    if near_cutoff > 0.0 && distance(foot, cull.camera.xyz) < near_cutoff {
        return;
    }
    let scale = inst_scale(inst, cull_looks[inst.look >> 12u]);
    if scale < 0.002 {
        return;
    }
    let center = foot + rotate_y(cull.center.xyz, inst_yaw(inst)) * scale;
    let radius = cull.lod.w * scale;
    for (var p = 0; p < 6; p++) {
        let plane = cull.planes[p];
        if dot(plane.xyz, center) + plane.w < -radius {
            return;
        }
    }
    let d = distance(center, cull.camera.xyz);
    if d - radius > cull.lod.z {
        return;
    }
    var level = 0u;
    if d > cull.lod.y {
        level = 2u;
        if hash_u32(i) > thin_keep(d, cull.center.w) {
            return;
        }
    } else if d > cull.lod.x {
        level = 1u;
    }
    let slot = atomicAdd(&args[level].instance_count, 1u);
    visible_out[level * cull.info.x + slot] = i;
}

// ---------------------------------------------------------------- dessin

struct Scene {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    // Phase 22 — xy : vent (X, Z) en m/s ; z : temps ; w : neige accumulée.
    nature: vec4<f32>,
    // rgb : teinte saisonnière du feuillage.
    tint: vec4<f32>,
};

struct Field {
    // x : début de la liste du niveau, y : nombre d'angles de l'imposteur.
    info: vec4<u32>,
    // x : demi-largeur de l'imposteur, y : bas, z : haut (repère du modèle) ;
    // w : début de l'éclaircissement lointain.
    extent: vec4<f32>,
    // xz : axe vertical du modèle (centre de la boîte).
    axis: vec4<f32>,
};

@group(0) @binding(0) var<uniform> scene: Scene;
@group(1) @binding(0) var<storage, read> instances: array<Instance>;
@group(1) @binding(1) var<storage, read> visible: array<u32>;
@group(1) @binding(2) var<uniform> field: Field;
@group(1) @binding(3) var<storage, read> looks: array<Look>;
@group(2) @binding(0) var atlas_color: texture_2d<f32>;
@group(2) @binding(1) var atlas_normal: texture_2d<f32>;
@group(2) @binding(2) var atlas_sampler: sampler;

// Saison (feuillage seulement : couleurs où le vert domine) et neige sur le dessus.
fn nature_albedo(albedo: vec3<f32>, n: vec3<f32>, plant: bool) -> vec3<f32> {
    var c = albedo;
    if !plant && c.g > c.r && c.g > c.b {
        c = clamp(c * scene.tint.rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    }
    let snow = scene.nature.w * smoothstep(0.25, 0.8, n.y);
    return mix(c, vec3<f32>(0.92, 0.94, 0.97), snow);
}

// Pied de l'occurrence dans le repère de l'image (phase 113).
fn field_position(inst: Instance) -> vec3<f32> {
    return inst_position(inst) + vec3<f32>(bitcast<f32>(field.info.z), 0.0, bitcast<f32>(field.info.w));
}

// Partie d'une plante, écrite dans l'opacité de sa couleur : bois, feuilles, fleurs, fruits.
const LEAF: f32 = 0.8;
const BLOOM: f32 = 0.7;
const FRUIT: f32 = 0.6;

struct Life {
    // Nombre au hasard propre à cette feuille ou à cette fleur.
    grain: f32,
    // Fragilité de la plante : décale un peu son calendrier.
    rank: f32,
    // Numéro de l'aspect.
    look: u32,
};

// Hachage d'un point du modèle, par petites cases : une feuille tombe d'un bloc.
fn grain_at(p: vec3<f32>, rank: f32) -> f32 {
    let c = vec3<i32>(floor(p * 9.0));
    let h = (u32(c.x) * 73856093u) ^ (u32(c.y) * 19349663u) ^ (u32(c.z) * 83492791u);
    return fract(hash_u32(h) + rank * 7.31);
}

// Part de 0 à 1 vue par cette plante : les unes sont en avance, les autres en retard, et tout
// le monde est à 0 ou à 1 aux deux bouts.
fn staggered(share: f32, rank: f32) -> f32 {
    return clamp(share * 1.3 - rank * 0.3, 0.0, 1.0);
}

// Couleur (rgb) et présence (w > 0) d'une partie de plante.
fn plant_part(color: vec4<f32>, life: Life) -> vec4<f32> {
    let look = looks[life.look];
    let part = color.a;
    if look.life.w < 0.5 {
        return vec4<f32>(color.rgb, 1.0);
    }
    if part > 0.9 {
        return vec4<f32>(charred(color.rgb, life.look), 1.0);
    }
    if part > 0.75 {
        if life.grain >= look.life.z {
            return vec4<f32>(0.0);
        }
        // Les feuilles tendres sont plus claires, les vieilles jaunissent une à une.
        var c = mix(color.rgb, color.rgb * vec3<f32>(1.45, 1.3, 0.75), look.yield_.z);
        let turn = clamp(staggered(look.turn.w, life.rank) * 1.7 - life.grain * 0.7, 0.0, 1.0);
        let warm = look.turn.rgb * (0.65 + 0.7 * fract(life.grain * 13.7));
        c = mix(c, warm, turn);
        return vec4<f32>(c, 1.0);
    }
    if part > 0.65 {
        return vec4<f32>(color.rgb, select(0.0, 1.0, life.grain < look.yield_.x));
    }
    // Vert d'abord, puis à sa couleur en mûrissant.
    let ripe = smoothstep(0.55, 1.0, look.yield_.y);
    let c = mix(vec3<f32>(0.16, 0.30, 0.06), color.rgb, ripe);
    return vec4<f32>(c, select(0.0, 1.0, life.grain < look.yield_.y * 2.5));
}

// Écorce noircie d'un arbre brûlé.
fn charred(wood: vec3<f32>, look: u32) -> vec3<f32> {
    return wood * mix(1.0, 0.12, looks[look].yield_.w);
}

// Balancement dû au vent, croissant avec la hauteur (le pied ne bouge pas). `tall` : hauteur de
// la plante. Au-delà de 2 m, un tronc épaissit plus vite qu'il ne monte : la cime d'un pin de
// 20 m s'écarte de 2 % de sa hauteur par bonne brise, une fougère bien davantage.
fn wind_offset(base: vec3<f32>, height: f32, tall: f32) -> vec3<f32> {
    let wind = wind_yield(wind_above(base.xz, scene.nature.xy));
    // Le vent local porte déjà les rafales ; l'arbre y ajoute son propre balancement.
    let phase = dot(base.xz, vec2<f32>(0.11, 0.07)) - scene.nature.z * 1.6;
    let stiff = pow(min(1.0, 2.0 / max(tall, 0.01)), 1.5);
    let sway = (0.8 + 0.15 * sin(phase)) * height * height * 0.004 * stiff;
    return vec3<f32>(wind.x, 0.0, wind.y) * sway;
}

struct SurfaceOut {
    @location(0) color: vec4<f32>,
    // xyz : normale monde, w : rugosité.
    @location(1) normal: vec4<f32>,
    // Lumière indirecte comprise dans la couleur ; pas de reflet.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

// `at` : point éclairé, `frag` : son pixel.
// `plant` : 0 pour un décor (teinte de saison par la couleur), 1 pour le bois d'une plante
// vivante, 2 pour ses feuilles.
fn shade(albedo_in: vec3<f32>, n: vec3<f32>, at: vec3<f32>, frag: vec2<f32>, plant: u32) -> SurfaceOut {
    let albedo = nature_albedo(wet_surface(at, n, albedo_in, 0.9, 0.0, 1.0).base, n, plant > 0u);
    let l = normalize(-scene.light_dir.xyz);
    let n_dot_l = dot(n, l);
    // Feuillage : un peu de lumière traverse les feuilles (même règle que Maille Sylve, pour
    // que la frontière vraie géométrie / imposteurs ne se voie pas).
    let green = albedo.g > albedo.r && albedo.g > albedo.b;
    let foliage = select(0.0, 0.35, plant == 2u || (plant == 0u && green));
    let wrap = max(n_dot_l, 0.0) + foliage * max(-n_dot_l, 0.0);
    let sunlight = scene.light_color.rgb * wrap * cloud_shadow(at);
    let direct = albedo / PI * (sunlight + lamps_received(frag, at, n, foliage));
    let ambient = scene.ambient.rgb * (0.75 + 0.25 * n.y) * albedo;
    // Couleur linéaire HDR : le tone mapping est fait par le post-traitement (phase 19).
    return SurfaceOut(vec4<f32>(direct + ambient, 1.0), vec4<f32>(n, 1.0), vec4<f32>(ambient, 0.0), vec4<f32>(0.0));
}

struct MeshIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
};

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec3<f32>,
    @location(3) local: vec3<f32>,
    @location(4) @interpolate(flat) rank: f32,
    @location(5) @interpolate(flat) look: u32,
};

@vertex
fn vs_mesh(in: MeshIn, @builtin(instance_index) ii: u32) -> MeshOut {
    let inst = instances[visible[field.info.x + ii]];
    let yaw = inst_yaw(inst);
    let scale = inst_scale(inst, looks[inst.look >> 12u]);
    let local = rotate_y(in.position, yaw) * scale;
    let foot = field_position(inst);
    let world = foot + local + wind_offset(foot, max(local.y, 0.0), field.extent.z * scale);
    var out: MeshOut;
    out.clip = scene.view_proj * vec4<f32>(world, 1.0);
    out.normal = rotate_y(in.normal, yaw);
    out.color = in.color;
    out.world = world;
    out.local = in.position;
    out.rank = inst_rank(inst);
    out.look = inst.look >> 12u;
    return out;
}

@fragment
fn fs_mesh(in: MeshOut, @builtin(front_facing) front: bool) -> SurfaceOut {
    var n = normalize(in.normal);
    if !front {
        n = -n;
    }
    let part = plant_part(in.color, Life(grain_at(in.local, in.rank), in.rank, in.look));
    if part.w <= 0.0 {
        discard;
    }
    let kind = select(0u, select(1u, 2u, in.color.a < 0.9), looks[in.look].life.w > 0.5);
    return shade(part.rgb, n, in.world, in.clip.xy, kind);
}

struct ImpostorOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) right: vec3<f32>,
    @location(2) @interpolate(flat) to_cam: vec3<f32>,
    @location(3) world: vec3<f32>,
    @location(4) @interpolate(flat) rank: f32,
    @location(5) @interpolate(flat) look: u32,
};

@vertex
fn vs_impostor(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> ImpostorOut {
    let inst = instances[visible[field.info.x + ii]];
    let yaw = inst_yaw(inst);
    let foot = field_position(inst);
    let own = inst_scale(inst, looks[inst.look >> 12u]);
    let base_axis = foot + rotate_y(vec3<f32>(field.axis.x, 0.0, field.axis.z), yaw) * own;
    // Compense l'éclaircissement : moins d'imposteurs, mais plus larges.
    let keep = thin_keep(distance(base_axis, scene.camera_pos.xyz), field.extent.w);
    let scale = own * min(inverseSqrt(keep), 2.2);
    let axis = foot + rotate_y(vec3<f32>(field.axis.x, 0.0, field.axis.z), yaw) * scale;
    var to_cam = scene.camera_pos.xyz - axis;
    to_cam.y = 0.0;
    if dot(to_cam, to_cam) < 1e-6 {
        to_cam = vec3<f32>(0.0, 0.0, 1.0);
    }
    to_cam = normalize(to_cam);
    let right = normalize(cross(-to_cam, vec3<f32>(0.0, 1.0, 0.0)));
    let u = f32(vi & 1u);
    let v = f32((vi >> 1u) & 1u);
    let height = mix(field.extent.y, field.extent.z, v);
    var world = axis + right * (u * 2.0 - 1.0) * field.extent.x * scale
        + vec3<f32>(0.0, height * scale, 0.0);
    world += wind_offset(foot, max(height * scale, 0.0), field.extent.z * scale);

    // Angle pré-rendu le plus proche de la direction de vue, dans le repère du modèle.
    let local = rotate_y(to_cam, -yaw);
    let tiles = f32(field.info.y);
    let angle = atan2(local.x, local.z);
    let tile = (i32(round(angle / (TAU / tiles))) + i32(field.info.y)) % i32(field.info.y);

    var out: ImpostorOut;
    out.clip = scene.view_proj * vec4<f32>(world, 1.0);
    // Moitié haute de l'atlas : la plante entière ; moitié basse : son bois seul.
    out.uv = vec2<f32>((f32(tile) + u) / tiles, (1.0 - v) * 0.5);
    out.right = right;
    out.to_cam = to_cam;
    out.world = world;
    out.rank = inst_rank(inst);
    out.look = inst.look >> 12u;
    return out;
}

@fragment
fn fs_impostor(in: ImpostorOut) -> SurfaceOut {
    var albedo = textureSample(atlas_color, atlas_sampler, in.uv);
    let below = in.uv + vec2<f32>(0.0, 0.5);
    let bare = textureSample(atlas_color, atlas_sampler, below);
    var t = textureSample(atlas_normal, atlas_sampler, in.uv).xyz * 2.0 - 1.0;
    let t_bare = textureSample(atlas_normal, atlas_sampler, below).xyz * 2.0 - 1.0;
    if albedo.a < 0.4 {
        discard;
    }
    let living = looks[in.look].life.w > 0.5;
    let grain = grain_at(vec3<f32>(in.uv * vec2<f32>(28.0, 7.0), 0.0), in.rank);
    let part = plant_part(albedo, Life(grain, in.rank, in.look));
    var kind = select(0u, select(1u, 2u, albedo.a < 0.9), living);
    var color = part.rgb;
    if part.w <= 0.0 {
        // Feuille tombée ou fleur fanée : on voit la branche derrière.
        if bare.a < 0.4 {
            discard;
        }
        color = charred(bare.rgb, in.look);
        t = t_bare;
        kind = 1u;
    }
    let n = normalize(in.right * t.x + vec3<f32>(0.0, 1.0, 0.0) * t.y + in.to_cam * t.z);
    return shade(color, n, in.world, in.clip.xy, kind);
}

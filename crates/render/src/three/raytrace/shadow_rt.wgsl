// Phase 24 : ombre du soleil par requête de rayon (TLAS de la scène, groupe 0 :
// liaison 12 pour le décor immobile, 31 pour ce qui bouge).
// Phase 104 : ombres douces — rayons tirés dans le cône du disque solaire (liaison 30 :
// x = tangente du demi-angle, y = rayons par pixel, z = numéro d'image, w = 1 : des objets animés manquent aux rayons), le TAA et le
// temps lissent la pénombre. Deuxième ligne, x : écart d'un modèle simplifié à l'écran, en tangente ;
// y : 1 si `tlas_moving` n'est pas vide. Les deux suivantes : boîte de ce qui bouge ; les neuf dernières :
// eau dont la lumière est lancée en photons (`caustics/shade.wgsl`).
@group(0) @binding(12) var tlas: acceleration_structure;
@group(0) @binding(31) var tlas_moving: acceleration_structure;
struct HitMaterial {
    color: vec3<f32>,
    metallic: f32,
    emission: vec3<f32>,
    roughness: f32,
    // Part de lumière laissée par chaque face (transparents).
    through: vec3<f32>,
    // Phase 212 : lumière lancée en photons à travers lui (1 soleil, 2 lampes).
    casts: u32,
};
@group(0) @binding(32) var<storage, read> materials: array<HitMaterial>;
// Reflets des vitres (rgb) et distance de la vitre (a, 0 : aucun).
@group(0) @binding(36) var glass_seen: texture_2d<f32>;
@group(0) @binding(30) var<uniform> rt_shadow_rows: array<vec4<f32>, 13>;

// Les rayons voient le modèle complet, l'écran un modèle simplifié (Tamis) dont la surface passe
// parfois dessous : sans cet écart, un terrain lointain se couvre de points d'ombre. Il reste sous la
// tolérance des niveaux de détail, donc de l'ordre du pixel.
fn lod_gap(p: vec3<f32>) -> f32 {
    return rt_shadow_rows[1].x * distance(p, scene.camera_pos.xyz);
}

// Un rayon d'ombre : couleur de la lumière qui passe (fonction à part : la requête de rayon reste
// hors de la boucle, ce que certains pilotes exigent).
fn mask_blocked(origin: vec3<f32>, d: vec3<f32>, t_max: f32, mask: u32) -> bool {
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, tlas, RayDesc(4u, mask, 0.001, t_max, origin, d));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return true;
    }
    if !meets_moving(origin, d, t_max) {
        return false;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(4u, mask, 0.001, t_max, origin, d));
    rayQueryProceed(&moving);
    return rayQueryGetCommittedIntersection(&moving).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn anything_moves() -> bool {
    return rt_shadow_rows[1].y > 0.5;
}

// Faux si le rayon passe à côté de tout ce qui bouge : `tlas_moving` n'est alors pas fouillée.
fn meets_moving(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> bool {
    if !anything_moves() {
        return false;
    }
    // Une direction nulle sur un axe donnerait 0 / 0.
    let slope = 1.0 / select(dir, vec3<f32>(1e-9), abs(dir) < vec3<f32>(1e-9));
    let a = (rt_shadow_rows[2].xyz - origin) * slope;
    let b = (rt_shadow_rows[3].xyz - origin) * slope;
    let near = min(a, b);
    let far = max(a, b);
    return max(max(near.x, near.y), max(near.z, 0.0)) <= min(min(far.x, far.y), min(far.z, t_max));
}

// Phase 212 : lumière cherchée par le rayon en cours (1 soleil, 2 lampes). Des photons l'apportent
// derrière ce qui la dévie : le rayon s'y arrête.
var<private> photon_bit: u32;

fn let_by(i: u32) -> vec3<f32> {
    if (materials[i].casts & photon_bit) != 0u {
        return vec3<f32>(0.0);
    }
    return materials[i].through;
}

fn water_row(i: u32) -> vec4<f32> {
    return rt_shadow_rows[4u + i];
}

//#shade

//#transmission

fn rt_shadow_ray(origin: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    photon_bit = 1u;
    let left = water_lets(origin, d, 2000.0);
    if left <= 0.0 {
        return vec3<f32>(0.0);
    }
    return left * light_past(origin, d, 2000.0);
}

// `footprint` : dérivées de `p` à l'écran.
fn rt_shadow(p: vec3<f32>, n: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>, footprint: mat2x3<f32>) -> vec3<f32> {
    let dir = -normalize(scene.light_dir.xyz);
    // Départ décollé de la surface (plus sur les faces rasantes) : pas d'auto-ombrage.
    let origin = p + dir * ((0.02 + 0.08 * (1.0 - clamp(n_dot_l, 0.0, 1.0))) * ray_start) + n * lod_gap(p);
    let cone = rt_shadow_rows[0].x;
    let count = max(u32(rt_shadow_rows[0].y), 1u);
    let t = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(dir.x) > 0.9);
    let b1 = normalize(cross(dir, t));
    let b2 = cross(dir, b1);
    // Bruit entrelacé par pixel, tourné à chaque image (golden ratio).
    let noise = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let spin = fract(noise + rt_shadow_rows[0].z * 0.618034);
    // Départs répartis dans la surface vue par le pixel : d'un seul point par pixel, l'ombre d'un
    // objet plus fin que lui (poteau, câble) sortait en tirets. Bornés pour les vues rasantes.
    let dx = footprint[0];
    let dy = footprint[1];
    let across = dx * min(1.0, 0.5 / max(length(dx), 1e-6));
    let along = dy * min(1.0, 0.5 / max(length(dy), 1e-6));
    var lit = vec3<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        // Suite R2 : bien répartie quel que soit le nombre de rayons, décalée à chaque image.
        let s = fract(vec2<f32>(noise, fract(noise * 7.13)) + (f32(i) + rt_shadow_rows[0].z * f32(count)) * vec2<f32>(0.7548777, 0.5698403)) - 0.5;
        let start = origin + across * s.x + along * s.y;
        var d = dir;
        if cone > 0.0 {
            // Disque de Vogel : échantillons bien répartis dans le cône.
            let k = (f32(i) + 0.5) / f32(count);
            let r = sqrt(fract(k + noise * 0.37)) * cone;
            let a = 6.2831853 * fract(f32(i) * 0.618034 + spin);
            d = normalize(dir + (b1 * cos(a) + b2 * sin(a)) * r);
        }
        lit += rt_shadow_ray(start, d);
    }
    return lit / f32(count);
}

// Phase 121 : ombre d'une lampe, vers des points tirés sur sa surface : nette au contact, douce
// au loin, selon la vraie taille de la lampe.
fn rt_lamp_shadow(shape: u32, center: vec3<f32>, p: vec3<f32>, n: vec3<f32>, salt: u32) -> vec3<f32> {
    let lamp = lamp_shape(shape);
    let gap = max(0.0015 * distance(p, scene.camera_pos.xyz), lod_gap(p));
    // Sur un visage, le départ s'écarte vers la lampe et non le long de la normale : il saute les
    // sourcils sans déplacer le bord de l'ombre du nez.
    let near = ray_start < 1.0;
    let toward = normalize(center - p) * select(0.0, 0.001 + gap, near);
    let origin = p + n * select(0.004 + gap, 0.0004 + 0.05 * gap, near) + toward;
    let count = max(u32(rt_shadow_rows[0].y), 1u);
    let q = bitcast<vec3<u32>>(p);
    var h = (q.x * 747796405u) ^ (q.y * 2891336453u) ^ (q.z * 277803737u) ^ (salt * 9277u);
    h = (h ^ (h >> 16u)) * 73244475u;
    h = (h ^ (h >> 16u)) * 73244475u;
    h = h ^ (h >> 16u);
    let turn = vec2<f32>(f32(h & 0xffffu), f32(h >> 16u)) / 65536.0;
    let step = rt_shadow_rows[0].z * f32(count);
    var lit = vec3<f32>(0.0);
    for (var i = 0u; i < count; i++) {
        // Suite R2 : points bien répartis d'un rayon et d'une image à l'autre.
        let u = fract(turn + (step + f32(i)) * vec2<f32>(0.7548777, 0.5698403));
        let to = lamp_surface_point(lamp, center, p - center, u) - origin;
        let dist = length(to);
        lit += rt_lamp_ray(origin, to / dist, max(dist - 0.02, 0.002));
    }
    return lit / f32(count);
}

fn rt_lamp_ray(origin: vec3<f32>, d: vec3<f32>, t_max: f32) -> vec3<f32> {
    photon_bit = 2u;
    let left = water_lets(origin, d, t_max);
    if left <= 0.0 {
        return vec3<f32>(0.0);
    }
    return left * lamp_past(origin, d, t_max);
}

fn traced_glass(p: vec2<i32>) -> vec4<f32> {
    return textureLoad(glass_seen, p, 0);
}

fn rt_misses_animated() -> bool {
    return rt_shadow_rows[0].w > 0.5;
}

// Vrai : le soleil est ombré par rayons, et ses premières cartes d'ombre ne sont pas dessinées.
fn rays_shade_sun() -> bool {
    return true;
}

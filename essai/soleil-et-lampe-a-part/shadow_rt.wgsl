// Phase 24 : ombre du soleil par requête de rayon (TLAS de la scène, groupe 0 :
// liaison 12 pour le décor immobile, 31 pour ce qui bouge).
// Phase 104 : ombres douces — rayons tirés dans le cône du disque solaire (liaison 30 :
// x = tangente du demi-angle, y = rayons par pixel, z = numéro d'image, w = 1 : des objets animés manquent aux rayons), le TAA et le
// temps lissent la pénombre. Deuxième ligne, x : écart d'un modèle simplifié à l'écran, en tangente ;
// y : 1 si `tlas_moving` n'est pas vide, z : nombre de vitres. Les deux suivantes : boîte de ce qui bouge ; treize
// lignes : eau dont la lumière est lancée en photons (`caustics/shade.wgsl`) ; puis quatre par vitre (`panes.wgsl`).
@group(0) @binding(12) var tlas: acceleration_structure;
@group(0) @binding(31) var tlas_moving: acceleration_structure;
struct HitMaterial {
    color: vec3<f32>,
    metallic: f32,
    emission: vec3<f32>,
    roughness: f32,
    // Part de lumière laissée par chaque face (transparents).
    through: vec3<f32>,
    // Phase 212 : lumière lancée en photons à travers lui (1 soleil, 2 lampes) ; puis le sens de ses
    // faces (`face_lets`).
    flags: u32,
};
@group(0) @binding(32) var<storage, read> materials: array<HitMaterial>;
// Reflets des vitres (rgb) et distance de la vitre (a, 0 : aucun).
@group(0) @binding(36) var glass_seen: texture_2d<f32>;
@group(0) @binding(30) var<uniform> rt_shadow_rows: array<vec4<f32>, 81>;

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
    if (materials[i].flags & photon_bit) != 0u {
        return vec3<f32>(0.0);
    }
    return materials[i].through;
}

fn water_row(i: u32) -> vec4<f32> {
    return rt_shadow_rows[4u + i];
}

//#shade

fn pane_row(i: u32) -> vec4<f32> {
    return rt_shadow_rows[17u + i];
}

//#panes


// Rang du matériau touché : les maillages opaques d'un modèle partagent une instance.
fn material_of(hit: RayIntersection) -> u32 {
    return hit.instance_custom_data + hit.geometry_index;
}

// Phase 121 : part de chaque couleur laissée par les objets transparents entre un point et une
// lampe : le verre teinte la lumière. Demande `mask_blocked(origin, dir, t_max, mask) -> bool`,
// `meets_moving(origin, dir, t_max) -> bool` (le rayon peut toucher `tlas_moving`), `tlas`, `tlas_moving` et `materials`.
// Demande aussi `let_by(i) -> vec3<f32>`, part laissée par chaque face du matériau `i` vue droit devant.
//
// Part de chaque couleur laissée par la face touchée. `through` compte le reflet d'une face vue droit
// devant ; en biais, le verre plat renvoie plus et laisse moins (Fresnel). Lot 33 : `flags`, écrit par
// `MeshData::flat_glass`, dit comment ses faces sont tournées.
fn face_lets(hit: RayIntersection, origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let i = material_of(hit);
    let through = let_by(i);
    let flags = materials[i].flags;
    if (flags & 12u) == 0u {
        return through;
    }
    let to_object = hit.world_to_object;
    // Normale dans l'objet : écrite dans `flags`, ou celle du cube au point touché.
    var n = unpack_flat(flags >> 12u);
    if (flags & 8u) != 0u {
        let at = abs(to_object * vec4<f32>(origin + dir * hit.t, 1.0));
        n = select(vec3<f32>(0.0), vec3<f32>(1.0), at >= vec3<f32>(max(at.x, max(at.y, at.z))));
    }
    let turned = n * mat3x3<f32>(to_object[0], to_object[1], to_object[2]);
    let c = min(abs(dot(turned, dir)) / max(length(turned), 1e-20), 1.0);
    let ior = 1.0 + f32((flags >> 4u) & 255u) / 128.0;
    let inside = sqrt(max(1.0 - (1.0 - c * c) / (ior * ior), 0.0));
    let s = (c - ior * inside) / (c + ior * inside);
    let p = (ior * c - inside) / (ior * c + inside);
    let r = (ior - 1.0) / (ior + 1.0);
    return through * (1.0 - 0.5 * (s * s + p * p)) / (1.0 - r * r);
}

// Direction rangée en deux fois 10 bits (octaèdre).
fn unpack_flat(bits: u32) -> vec3<f32> {
    let e = vec2<f32>(f32(bits & 1023u), f32((bits >> 10u) & 1023u)) / 511.0 - 1.0;
    let n = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    let back = max(-n.z, 0.0);
    return vec3<f32>(n.xy - select(vec2<f32>(-back), vec2<f32>(back), n.xy >= vec2<f32>(0.0)), n.z);
}

// Ici, un objet transparent est déjà connu sur le chemin. Le parcours s'arrête quand il ne reste
// plus un millième de la lumière.
fn light_filtered(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    var through = vec3<f32>(1.0);
    // 2 = toutes les faces sont proposées une à une, sans en retenir aucune.
    var rq: ray_query;
    rayQueryInitialize(&rq, tlas, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&rq); i++) {
        through *= face_lets(rayQueryGetCandidateIntersection(&rq), origin, dir);
    }
    if !meets_moving(origin, dir, t_max) {
        return through;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&moving); i++) {
        through *= face_lets(rayQueryGetCandidateIntersection(&moving), origin, dir);
    }
    return through;
}

// Comme `mask_blocked` pour les objets opaques puis `light_filtered`, en un seul parcours quand
// rien ne gêne, le cas de presque toute surface au soleil : opaques et transparents sont cherchés
// ensemble, et le premier obstacle trouvé dit s'il arrête tout.
fn light_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    var any: ray_query;
    // 1 opaque | 4 arrêt au premier obstacle.
    rayQueryInitialize(&any, tlas, RayDesc(5u, 0x03u, 0.001, t_max, origin, dir));
    rayQueryProceed(&any);
    let hit = rayQueryGetCommittedIntersection(&any);
    var found = hit.kind != RAY_QUERY_INTERSECTION_NONE;
    if found && all(let_by(material_of(hit)) <= vec3<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    if !found && meets_moving(origin, dir, t_max) {
        var moving: ray_query;
        rayQueryInitialize(&moving, tlas_moving, RayDesc(5u, 0x03u, 0.001, t_max, origin, dir));
        rayQueryProceed(&moving);
        let other = rayQueryGetCommittedIntersection(&moving);
        found = other.kind != RAY_QUERY_INTERSECTION_NONE;
        if found && all(let_by(material_of(other)) <= vec3<f32>(0.0)) {
            return vec3<f32>(0.0);
        }
    }
    if !found {
        return vec3<f32>(1.0);
    }
    if mask_blocked(origin, dir, t_max, 0x01u) {
        return vec3<f32>(0.0);
    }
    return light_filtered(origin, dir, t_max);
}

// Une lampe posée dans son ampoule, un globe ou un phare fermé : sa lumière en sort. Au-delà de cette
// distance (m), l'objet qui l'entoure est une pièce ou un meuble, et il l'arrête.
const LAMP_CASE: f32 = 0.3;

// Comme `light_past` jusqu'à une lampe, sans l'objet fermé qui la contient : vu d'elle, il montre
// d'abord l'envers d'une face. Même règle que les cartes d'ombre, qui ne dessinent pas l'envers.
// Il est cherché en premier, sur un trajet très court : presque toute lampe a son globe, et le long
// trajet n'est alors parcouru qu'une fois.
fn lamp_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    let lamp = origin + dir * t_max;
    let reach = min(LAMP_CASE, t_max);
    // 1 opaque.
    var still: ray_query;
    rayQueryInitialize(&still, tlas, RayDesc(1u, 0x01u, 0.0, reach, lamp, -dir));
    rayQueryProceed(&still);
    var hit = rayQueryGetCommittedIntersection(&still);
    if meets_moving(lamp, -dir, reach) {
        var moving: ray_query;
        rayQueryInitialize(&moving, tlas_moving, RayDesc(1u, 0x01u, 0.0, reach, lamp, -dir));
        rayQueryProceed(&moving);
        let other = rayQueryGetCommittedIntersection(&moving);
        let none = hit.kind == RAY_QUERY_INTERSECTION_NONE;
        if other.kind != RAY_QUERY_INTERSECTION_NONE && (none || other.t < hit.t) {
            hit = other;
        }
    }
    var left = t_max;
    if hit.kind != RAY_QUERY_INTERSECTION_NONE && !hit.front_face {
        left = max(t_max - hit.t * 1.001 - 1e-3, 0.002);
    }
    // Un seul appel : le compilateur recopie le parcours à chaque endroit qui le demande.
    return light_past(origin, dir, left);
}


fn rt_shadow_ray(origin: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    photon_bit = 1u;
    let left = water_lets(origin, d, 2000.0);
    if left <= 0.0 {
        return vec3<f32>(0.0);
    }
    return left * light_past(origin, d, 2000.0);
}

// Longueur (m) sautée au départ d'un rayon d'ombre, pour qu'une surface ne s'ombre pas elle-même.
// Seule une surface courbe faite de facettes en demande beaucoup : sa normale lissée est encore au
// soleil quand la facette ne l'est plus. Une face plane part d'un ou deux pixels : au-delà, ce qui
// est posé dessus et plus petit que le saut (paroi, câble, pièce) ne ferait aucune ombre.
fn shadow_start(p: vec3<f32>, n: vec3<f32>, n_dot_l: f32, footprint: mat2x3<f32>) -> f32 {
    let long = (0.02 + 0.08 * (1.0 - clamp(n_dot_l, 0.0, 1.0))) * ray_start;
    let short = min(0.001 + 0.002 * distance(p, scene.camera_pos.xyz), long);
    let face = cross(footprint[0], footprint[1]);
    let bent = 1.0 - abs(dot(face, smooth_normal(n))) / max(length(face), 1e-20);
    return mix(short, long, smoothstep(0.0, 0.0005, bent));
}

// `footprint` : dérivées de `p` à l'écran.
fn rt_shadow(p: vec3<f32>, n: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>, footprint: mat2x3<f32>) -> vec3<f32> {
    let dir = -normalize(scene.light_dir.xyz);
    let origin = p + dir * shadow_start(p, n, n_dot_l, footprint) + n * lod_gap(p);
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

// Lot 33 : soleil renvoyé en `p` par la vitre la plus claire, avec les deux ombres du trajet : jusqu'à
// la vitre, puis d'elle au soleil. Un seul tirage dans le disque du soleil : son bord est flou comme le
// vrai. Un autre verre entre le point et la vitre est ignoré : il ôterait un dixième d'un reflet qui en
// vaut lui-même un, et le chercher par un rayon court plante le rendu logiciel (lavapipe), comme lancer
// ces rayons dans la boucle.
fn pane_light(p: vec3<f32>, n: vec3<f32>, pixel: vec2<f32>, footprint: mat2x3<f32>) -> PaneLight {
    let dark = PaneLight(vec3<f32>(0.0), vec3<f32>(0.0));
    let count = min(u32(rt_shadow_rows[1].z), 16u);
    if count == 0u {
        return dark;
    }
    let axis = -normalize(scene.light_dir.xyz);
    let side = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(axis.x) > 0.9);
    let b1 = normalize(cross(axis, side));
    let noise = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let u = fract(vec2<f32>(noise, noise * 7.13) + rt_shadow_rows[0].z * vec2<f32>(0.7548777, 0.5698403));
    let turn = 6.2831853 * u.x;
    let l = normalize(axis + (b1 * cos(turn) + cross(axis, b1) * sin(turn)) * (sqrt(u.y) * rt_shadow_rows[0].x));
    var pane: PaneSun;
    var most = 0.0;
    for (var i = 0u; i < count; i++) {
        let one = pane_sun(i, p, l);
        let sent = one.kept.g * dot(n, one.dir);
        if one.dist > 0.0 && sent > most {
            most = sent;
            pane = one;
        }
    }
    if most <= 0.0 {
        return dark;
    }
    photon_bit = 1u;
    let away = shadow_start(p, n, dot(n, pane.dir), footprint);
    let start = p + pane.dir * min(away, 0.5 * pane.dist) + n * lod_gap(p);
    if mask_blocked(start, pane.dir, max(0.999 * (pane.dist - distance(start, p)), 0.002), 0x01u) {
        return dark;
    }
    let mirror = p + pane.dir * pane.dist + pane.side * 0.001;
    return PaneLight(pane.dir, pane.kept * light_past(mirror, l, 2000.0));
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

// Phase 24 : ombre du soleil par requête de rayon (TLAS de la scène, groupe 0 :
// liaison 12 pour le décor immobile, 31 pour ce qui bouge).
// Phase 104 : ombres douces — rayons tirés dans le cône du disque solaire (liaison 30 :
// x = tangente du demi-angle, y = rayons par pixel, z = numéro d'image, w = 1 : des objets animés manquent aux rayons), le TAA et le
// temps lissent la pénombre. Deuxième ligne, x : écart d'un modèle simplifié à l'écran, en tangente ;
// y : 1 si `tlas_moving` n'est pas vide, z : nombre de vitres. Les deux suivantes : boîte de ce qui bouge ; treize
// lignes : eau dont la lumière est lancée en photons (`caustics/shade.wgsl`) ; puis quatre par vitre (`panes.wgsl`), et
// quatre pour son faisceau (`pane_reaches`) ; vingt-deux : `shadow_memory.wgsl` ; les cinquante
// dernières : `surface_memory.wgsl`.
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
@group(0) @binding(30) var<uniform> rt_shadow_rows: array<vec4<f32>, 217>;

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
    return anything_moves() && meets_box(2u, origin, dir, t_max);
}

// Le rayon traverse-t-il la boîte rangée dans les lignes `row` et `row + 1` ?
fn meets_box(row: u32, origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> bool {
    // Une direction nulle sur un axe donnerait 0 / 0.
    let slope = 1.0 / select(dir, vec3<f32>(1e-9), abs(dir) < vec3<f32>(1e-9));
    let a = (rt_shadow_rows[row].xyz - origin) * slope;
    let b = (rt_shadow_rows[row + 1u].xyz - origin) * slope;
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

// La vitre `i` peut-elle renvoyer le soleil au point `p`, mesuré depuis la caméra ? Sans erreur quand
// elle répond non ; le calcul exact (`pane_sun`) suit un oui.
fn pane_reaches(i: u32, p: vec3<f32>) -> bool {
    let first = 81u + 4u * i;
    let gap = dot(rt_shadow_rows[first + 2u], vec4<f32>(p, 1.0));
    if gap <= -0.001 {
        return false;
    }
    let reach = 1.01 + rt_shadow_rows[first + 3u].x * gap;
    return abs(dot(rt_shadow_rows[first], vec4<f32>(p, 1.0))) <= reach
        && abs(dot(rt_shadow_rows[first + 1u], vec4<f32>(p, 1.0))) <= reach;
}

//#panes

//#memory

//#surfaces

//#transmission

fn rt_shadow_ray(origin: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    photon_bit = 1u;
    let left = water_lets(origin, d, 2000.0);
    if left <= 0.0 {
        forget_rays();
        return vec3<f32>(0.0);
    }
    let part = light_past(origin, d, 2000.0);
    if REMEMBER {
        ray_answered(part);
    }
    return left * part;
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
    if REMEMBER && scenery_changed(p, dir) {
        old_note &= ~31u;
    }
    if begin_rays(NO_LAMP) == NOTE_DARK {
        note_sun();
        return vec3<f32>(0.0);
    }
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
    note_sun();
    known = 0u;
    return lit / f32(count);
}

// Lot 33, seulement avec `PANES` : soleil renvoyé en `p` par la vitre la plus claire, avec les deux ombres du trajet : jusqu'à
// la vitre, puis d'elle au soleil. Un seul tirage dans le disque du soleil : son bord est flou comme le
// vrai. Un autre verre entre le point et la vitre est ignoré : il ôterait un dixième d'un reflet qui en
// vaut lui-même un, et le chercher par un rayon court plante le rendu logiciel (lavapipe), comme lancer
// ces rayons dans la boucle.
fn pane_light(p: vec3<f32>, n: vec3<f32>, pixel: vec2<f32>, footprint: mat2x3<f32>) -> PaneLight {
    let dark = PaneLight(vec3<f32>(0.0), vec3<f32>(0.0));
    if !PANES {
        return dark;
    }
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
    let seen = p - scene.camera_pos.xyz;
    for (var i = 0u; i < count; i++) {
        if !pane_reaches(i, seen) {
            continue;
        }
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
    let name = lamp_name(salt);
    if name == NO_LAMP {
        known = 0u;
    } else if begin_rays(name) == NOTE_DARK {
        note_lamp(name);
        return vec3<f32>(0.0);
    }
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
    note_lamp(name);
    known = 0u;
    return lit / f32(count);
}

fn rt_lamp_ray(origin: vec3<f32>, d: vec3<f32>, t_max: f32) -> vec3<f32> {
    photon_bit = 2u;
    let left = water_lets(origin, d, t_max);
    if left <= 0.0 {
        forget_rays();
        return vec3<f32>(0.0);
    }
    // Le décor laisse passer la lampe : il ne reste à chercher que ce qui bouge.
    if REMEMBER && known == NOTE_LIT && !meets_moving(origin, d, t_max) {
        return vec3<f32>(left);
    }
    let part = lamp_past(origin, d, t_max);
    if REMEMBER {
        ray_answered(part);
    }
    return left * part;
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

// Phase 104 — Rayons : reflets et occlusion ambiante ray tracés depuis le G-buffer
// (profondeur + normales/rugosité de la scène tramée).
// Requêtes de rayons wgpu : marche sur tout GPU qui annonce le ray tracing matériel.
enable wgpu_ray_query;
//#vertex_return_enable

struct Params {
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    // xyz : direction de propagation de la lumière du soleil ; w : part du soleil qui traverse les nuages.
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // rgb : fond uniforme ; w : 1 si le ciel vient de la table.
    sky: vec4<f32>,
    // Lumière ambiante sans Lueur.
    ambient: vec4<f32>,
    // Taille de la sortie (l, h), numéro d'image, drapeaux (1 reflets, 2 AO, 4 mi-résolution,
    // 8 reflets des seules surfaces lisses, 16 reflets des autres, 32 lumière des rebonds, 64 des objets bougent,
    // 128 rebonds de l'image déjà connus).
    opts: vec4<u32>,
    // x : portée AO (m), y : rugosité max des reflets, z : rayons AO,
    // w : écart d'un modèle simplifié affiché, en part de la distance.
    tune: vec4<f32>,
    // Taille du G-buffer (l, h), lampes, rayons par pixel multipliés (captures : image unique, sans historique).
    full: vec4<u32>,
    // Boîte de ce qui bouge.
    moving_lo: vec4<f32>,
    moving_hi: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;

// Phase 186 : plafonds des rayons relevés quand le jour garde sa vraie force à côté des lampes.
fn bright_day() -> f32 {
    let light = max(params.sun_color.rgb, params.sky.rgb);
    return max(max(light.r, max(light.g, light.b)) / 10.0, 1.0);
}
//#tlas_binding
struct HitMaterial {
    color: vec3<f32>,
    metallic: f32,
    emission: vec3<f32>,
    roughness: f32,
    // Part de lumière laissée par chaque face (transparents).
    through: vec3<f32>,
    // Sens de ses faces (`face_lets`).
    flags: u32,
};
@group(0) @binding(2) var<storage, read> materials: array<HitMaterial>;
@group(0) @binding(3) var depth_tex: texture_2d<f32>;
@group(0) @binding(4) var normal_tex: texture_2d<f32>;
@group(0) @binding(5) var hdr_tex: texture_2d<f32>;
@group(0) @binding(6) var refl_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var ao_out: texture_storage_2d<rgba16float, write>;
// Lampes : (position, portée), (couleur × intensité, forme), puis formes et profils (`lamp.wgsl`)
// à partir de la ligne 2 × nombre de lampes.
@group(0) @binding(8) var<storage, read> lamps: array<vec4<f32>>;
@group(0) @binding(9) var<storage, read> sky_table: array<vec4<f32>>;
@group(0) @binding(10) var specular_tex: texture_2d<f32>;
// Lumière indirecte comprise dans l'image.
@group(0) @binding(20) var indirect_tex: texture_2d<f32>;
// Lumière des rebonds reçue par le pixel (éclairement / π) ; a : 1 si elle est connue.
@group(0) @binding(12) var bounce_out: texture_storage_2d<rgba16float, write>;
// La même, telle que le shader de la surface l'a lue dans les sondes de Lueur.
@group(0) @binding(21) var probes_out: texture_storage_2d<rgba16float, write>;
// Les deux mêmes, déjà lissées, quand cette image les a calculées à mi-résolution.
@group(0) @binding(22) var bounce_tex: texture_2d<f32>;
@group(0) @binding(23) var probes_tex: texture_2d<f32>;

const PI: f32 = 3.14159265;
// Portée d'un reflet (m).
const FAR: f32 = 1000.0;
//#smooth
// Lampes candidates par point touché : une seule est gardée et ombrée.
const LAMP_CANDIDATES: u32 = 8u;

//#falloff

fn lamp_word(i: u32) -> f32 {
    return lamps[2u * params.full.z + i / 4u][i % 4u];
}

//#lamp

//#sky_lookup

//#lueur

var<private> seed: u32;

fn rand() -> f32 {
    // PCG.
    seed = seed * 747796405u + 2891336453u;
    var w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    w = (w >> 22u) ^ w;
    return f32(w) / 4294967295.0;
}

fn init_seed(p: vec2<u32>, salt: u32) {
    seed = (p.x * 1973u + p.y * 9277u + params.opts.z * 26699u + salt) | 1u;
    // Deux tours pour décorréler les pixels voisins.
    rand();
    rand();
}

struct Hit {
    found: bool,
    t: f32,
    normal: vec3<f32>,
    material: HitMaterial,
};

// Tout ce qui se voit dans un reflet : objets opaques et surfaces des lampes.
const MASK_SEEN: u32 = 0x21u;

fn trace_static(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    var out: Hit;
    out.found = false;
    var rq: RAY_QUERY_TYPE;
    rayQueryInitialize(&rq, tlas, RayDesc(1u, MASK_SEEN, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    out.found = true;
    out.t = h.t;
    // Normale géométrique du triangle touché (sommets lus si le GPU le permet).
    //#hit_normal
    out.material = materials[h.instance_custom_data + h.geometry_index];
    return out;
}

fn trace_moving(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    var out: Hit;
    out.found = false;
    var rq: RAY_QUERY_TYPE;
    rayQueryInitialize(&rq, tlas_moving, RayDesc(1u, MASK_SEEN, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    out.found = true;
    out.t = h.t;
    // Normale géométrique du triangle touché (sommets lus si le GPU le permet).
    //#hit_normal
    out.material = materials[h.instance_custom_data + h.geometry_index];
    return out;
}

// Point touché le plus proche, décor immobile et objets qui bougent confondus.
fn trace(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    let still = trace_static(origin, dir, t_max);
    let reach = max(select(t_max, still.t, still.found), 0.002);
    if !meets_moving(origin, dir, reach) {
        return still;
    }
    let moving = trace_moving(origin, dir, reach);
    if moving.found && (!still.found || moving.t < still.t) {
        return moving;
    }
    return still;
}

fn mask_blocked(origin: vec3<f32>, dir: vec3<f32>, t_max: f32, mask: u32) -> bool {
    var rq: RAY_QUERY_TYPE;
    // 1 opaque | 4 arrêt au premier obstacle.
    rayQueryInitialize(&rq, tlas, RayDesc(5u, mask, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return true;
    }
    if !meets_moving(origin, dir, t_max) {
        return false;
    }
    var moving: RAY_QUERY_TYPE;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(5u, mask, 0.001, t_max, origin, dir));
    rayQueryProceed(&moving);
    return rayQueryGetCommittedIntersection(&moving).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn occluded(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> bool {
    return mask_blocked(origin, dir, t_max, 0x01u);
}

fn anything_moves() -> bool {
    return (params.opts.w & 64u) != 0u;
}

// Faux si le rayon passe à côté de tout ce qui bouge : `tlas_moving` n'est alors pas fouillée.
fn meets_moving(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> bool {
    if !anything_moves() {
        return false;
    }
    // Une direction nulle sur un axe donnerait 0 / 0.
    let slope = 1.0 / select(dir, vec3<f32>(1e-9), abs(dir) < vec3<f32>(1e-9));
    let a = (params.moving_lo.xyz - origin) * slope;
    let b = (params.moving_hi.xyz - origin) * slope;
    let near = min(a, b);
    let far = max(a, b);
    return max(max(near.x, near.y), max(near.z, 0.0)) <= min(min(far.x, far.y), min(far.z, t_max));
}

fn let_by(i: u32) -> vec3<f32> {
    return materials[i].through;
}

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

// Distance à fouiller vers une lampe, sans l'objet fermé qui la contient : vu d'elle, il montre
// d'abord l'envers d'une face. Même règle que les cartes d'ombre, qui ne dessinent pas l'envers.
// Il est cherché en premier, sur un trajet très court : presque toute lampe a son globe, et le long
// trajet n'est alors parcouru qu'une fois.
fn lamp_reach(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> f32 {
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
    if hit.kind == RAY_QUERY_INTERSECTION_NONE || hit.front_face {
        return t_max;
    }
    return max(t_max - hit.t * 1.001 - 1e-3, 0.002);
}

// Comme `light_past` jusqu'à une lampe, sans l'objet fermé qui la contient.
fn lamp_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    return light_past(origin, dir, lamp_reach(origin, dir, t_max));
}


fn sky(dir: vec3<f32>) -> vec3<f32> {
    if params.sky.w < 0.5 {
        return params.sky.rgb;
    }
    return sky_lookup(dir);
}

fn basis(n: vec3<f32>) -> mat3x3<f32> {
    let t = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let b1 = normalize(cross(n, t));
    let b2 = cross(n, b1);
    return mat3x3<f32>(b1, b2, n);
}

fn cosine_dir(n: vec3<f32>) -> vec3<f32> {
    return cosine_at(n, rand(), rand());
}

fn cosine_at(n: vec3<f32>, r1: f32, r2: f32) -> vec3<f32> {
    let phi = 6.2831853 * r1;
    let r = sqrt(r2);
    let local = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(1.0 - r2));
    return normalize(basis(n) * local);
}

// Direction de reflet : miroir autour d'une microfacette visible depuis `v` (Heitz 2018).
fn glossy_dir(v: vec3<f32>, n: vec3<f32>, roughness: f32) -> vec3<f32> {
    return glossy_at(v, n, roughness, vec2<f32>(rand(), rand()));
}

// Même direction, au point `xi` du carré unité.
fn glossy_at(v: vec3<f32>, n: vec3<f32>, roughness: f32, xi: vec2<f32>) -> vec3<f32> {
    let alpha = roughness * roughness;
    let m = basis(n);
    let vh = normalize(vec3<f32>(alpha * dot(v, m[0]), alpha * dot(v, m[1]), max(dot(v, n), 1e-3)));
    let len2 = vh.x * vh.x + vh.y * vh.y;
    var t1 = vec3<f32>(1.0, 0.0, 0.0);
    if len2 > 1e-12 {
        t1 = vec3<f32>(-vh.y, vh.x, 0.0) / sqrt(len2);
    }
    let t2 = cross(vh, t1);
    let r = sqrt(xi.x);
    let phi = 2.0 * PI * xi.y;
    let p1 = r * cos(phi);
    let s = 0.5 * (1.0 + vh.z);
    let p2 = (1.0 - s) * sqrt(max(1.0 - p1 * p1, 0.0)) + s * r * sin(phi);
    let nh = p1 * t1 + p2 * t2 + sqrt(max(1.0 - p1 * p1 - p2 * p2, 0.0)) * vh;
    let h = normalize(m * vec3<f32>(alpha * nh.x, alpha * nh.y, max(nh.z, 1e-6)));
    let l = reflect(-v, h);
    // Sous la surface (lobe très étalé) : direction miroir.
    if dot(l, n) <= 0.0 {
        return reflect(-v, n);
    }
    return l;
}

fn world_at(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = params.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Lumière indirecte reçue au point `p` (éclairement / π).
fn gathered(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (lueur.frame.y & 1u) != 0u {
        let e = lueur_irradiance(p, n, n, -1.0);
        if e.a > 0.0 {
            return e.rgb * lueur.settings.w / PI;
        }
    }
    return params.ambient.rgb * (0.75 + 0.25 * n.y);
}

// Comme `gathered`, sans fuite à travers les murs mais plus grossier : bon pour un rebond, qui fait
// la moyenne de toute la pièce, pas pour un reflet où l'on verrait les cases du cache.
fn gathered_coarse(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    if (lueur.frame.y & 1u) != 0u {
        let e = lueur_known(p, n, n);
        if e.a > 0.0 {
            return e.rgb * lueur.settings.w / PI;
        }
    }
    return params.ambient.rgb * (0.75 + 0.25 * n.y);
}

// Éclairement de la lampe `i` au point `p`, sans ombre.
fn lamp_light(i: u32, p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let lamp = lamps[2u * i];
    let color = lamps[2u * i + 1u];
    return color.rgb * lamp_irradiance(u32(color.w + 0.5), lamp, p, n);
}

// Part de la lumière déjà reçue sous laquelle l'ombre d'une lampe ne se voit pas : en plein jour,
// un lampadaire ne coûte aucun rayon.
const LAMP_FAINT: f32 = 0.002;

// Lumière à ombrer : direction, distance et éclairement sans obstacle.
struct Lit {
    dir: vec3<f32>,
    reach: f32,
    light: vec3<f32>,
};

// Une lampe tirée au hasard, en proportion de ce qu'elle apporte ; `light` compte pour toutes.
fn lamp_drawn(p: vec3<f32>, n: vec3<f32>) -> Lit {
    var out: Lit;
    let count = params.full.z;
    if true {
        return out;
    }
    let tries = min(count, LAMP_CANDIDATES);
    var kept = 0u;
    var kept_light = vec3<f32>(0.0);
    var kept_weight = 0.0;
    var total = 0.0;
    for (var k = 0u; k < tries; k++) {
        // Peu de lampes : toutes sont candidates.
        var i = k;
        if count > LAMP_CANDIDATES {
            i = min(u32(rand() * f32(count)), count - 1u);
        }
        let light = lamp_light(i, p, n);
        let weight = max(light.r, max(light.g, light.b));
        total += weight;
        if weight > 0.0 && rand() * total < weight {
            kept = i;
            kept_light = light;
            kept_weight = weight;
        }
    }
    if kept_weight <= 0.0 {
        return out;
    }
    let center = lamps[2u * kept].xyz;
    let shape = lamp_shape(u32(lamps[2u * kept + 1u].w + 0.5));
    let d = lamp_surface_point(shape, center, p - center, vec2<f32>(rand(), rand())) - p;
    let dist = length(d);
    out.dir = d / dist;
    out.reach = max(dist - 0.02, 0.001);
    out.light = kept_light * (total / kept_weight) * (f32(count) / f32(tries));
    return out;
}

// Lumière émise et diffusée par une surface touchée ; `around` : lumière indirecte qu'elle reçoit.
// Le soleil puis une lampe, dans une boucle : la recherche des obstacles, longue, n'est écrite qu'une
// fois dans le programme.
fn matte(p: vec3<f32>, n: vec3<f32>, m: HitMaterial, around: vec3<f32>) -> vec3<f32> {
    let origin = p + n * 0.01;
    var e = vec3<f32>(0.0);
    for (var k = 0u; k < 2u; k++) {
        var lit: Lit;
        if k == 0u {
            lit.dir = -normalize(params.sun_dir.xyz);
            lit.reach = 2000.0;
            lit.light = params.sun_color.rgb * (params.sun_dir.w * max(dot(n, lit.dir), 0.0));
        } else {
            lit = lamp_drawn(origin, n);
            if all(lit.light < LAMP_FAINT * (e + around) * PI) {
                e += lit.light / PI;
                continue;
            }
            if all(lit.light <= vec3<f32>(0.0)) {
                continue;
            }
            lit.reach = lamp_reach(origin, lit.dir, lit.reach);
        }
        if all(lit.light <= vec3<f32>(0.0)) {
            continue;
        }
        e += lit.light / PI * light_past(origin, lit.dir, lit.reach);
    }
    let light = e + around;
    // Reflet d'une surface vue dans un reflet : lumière moyenne autour d'elle.
    let f0 = mix(vec3<f32>(0.04), m.color, m.metallic);
    return abs(m.emission) + light * (m.color * (1.0 - m.metallic) + f0 * m.roughness);
}

// Lumière d'une surface touchée vers `-dir`. Un métal montre ce qu'il reflète : un rayon de plus, et
// le chemin s'arrête là. Une boucle et non deux calculs à la suite : le compilateur recopie tout
// l'éclairage à chaque endroit qui le demande, et la taille du programme ralentit chaque rayon, même
// quand aucun métal n'est touché.
fn shade(first: vec3<f32>, first_dir: vec3<f32>, first_hit: Hit) -> vec3<f32> {
    var p = first;
    var dir = first_dir;
    var hit = first_hit;
    var c = vec3<f32>(0.0);
    var share = vec3<f32>(1.0);
    for (var k = 0u; k < 2u; k++) {
        let origin = p + hit.normal * 0.01;
        let around = gathered(origin, hit.normal);
        var seen = matte(p, hit.normal, hit.material, around);
        if k == 1u {
            // Second métal : la lumière autour de lui.
            seen += around * hit.material.color * (hit.material.metallic * (1.0 - hit.material.roughness));
        }
        c += share * seen;
        let f0 = mix(vec3<f32>(0.04), hit.material.color, hit.material.metallic);
        if k == 1u || max(f0.r, max(f0.g, f0.b)) <= 0.2 {
            break;
        }
        share = f0;
        dir = glossy_dir(-dir, hit.normal, hit.material.roughness);
        hit = trace(origin, dir, 1000.0);
        if !hit.found {
            c += share * sky(dir);
            break;
        }
        p = origin + dir * hit.t;
    }
    return c;
}

//#bounce_max

struct Bounce {
    light: vec3<f32>,
    probes: vec3<f32>,
    // Part des rayons sans obstacle proche (occlusion ambiante).
    open: f32,
    // Reflet d'une surface très rugueuse, tiré des mêmes rayons, et distance moyenne qu'il montre.
    glossy: vec3<f32>,
    seen_at: f32,
};

// Rugosité et force à partir desquelles un reflet se contente des rayons des rebonds.
const DULL: f32 = 0.8;
const DULL_STRENGTH: f32 = 0.1;

// Part d'un rayon tiré en cosinus vers `d` dans le reflet vu depuis `v` : la loi de réflexion (GGX,
// ombres des microfacettes de Smith) divisée par la densité du tirage, au facteur près qui ne dépend
// pas de `d`.
fn dull_weight(v: vec3<f32>, n: vec3<f32>, d: vec3<f32>, roughness: f32) -> f32 {
    let a2 = roughness * roughness * roughness * roughness;
    let nh = clamp(dot(n, normalize(v + d)), 0.0, 1.0);
    let k = nh * nh * (a2 - 1.0) + 1.0;
    let nl = max(dot(n, d), 0.0);
    return 1.0 / (k * k * (nl + sqrt(a2 + (1.0 - a2) * nl * nl)));
}

// Lumière qui arrive au pixel après un rebond ou plus. Les sondes de Lueur sont à un mètre l'une de
// l'autre : lues sur place, elles laissent des taches et ignorent les petits objets. Ici, chaque
// pixel regarde lui-même la scène, et les sondes ne servent qu'aux rebonds suivants.
fn bounced(p: vec3<f32>, origin: vec3<f32>, n: vec3<f32>, v: vec3<f32>, roughness: f32, rays: u32, offset: vec2<f32>) -> Bounce {
    var out: Bounce;
    var sum = vec3<f32>(0.0);
    var shares = 0.0;
    // Suite de Roberts, décalée au hasard d'un pixel à l'autre : les tirages d'un pixel se
    // répartissent au lieu de se regrouper.
    let first = (params.opts.z * rays) & 0xffffu;
    for (var i = 0u; i < rays; i++) {
        let k = f32(first + i);
        let d = cosine_at(n, fract(offset.x + k * 0.754877666), fract(offset.y + k * 0.569840291));
        let hit = trace(origin, d, FAR);
        let share = dull_weight(v, n, d, roughness);
        shares += share;
        out.seen_at += share * select(FAR, hit.t, hit.found);
        if !hit.found {
            let light = sky(d);
            sum += light;
            out.glossy += share * light;
            out.open += 1.0 / f32(rays);
            continue;
        }
        if hit.t > params.tune.x * (0.35 + 0.65 * rand()) {
            out.open += 1.0 / f32(rays);
        }
        // Émission négative : surface d'une lampe, dont la lumière est déjà calculée à part.
        let e = hit.material.emission;
        if min(e.r, min(e.g, e.b)) >= 0.0 {
            let q = origin + d * hit.t;
            let light = matte(q, hit.normal, hit.material, gathered_coarse(q + hit.normal * 0.01, hit.normal));
            sum += light;
            out.glossy += share * light;
        }
    }
    out.glossy /= max(shares, 1e-6);
    out.seen_at /= max(shares, 1e-6);
    // Même lecture que le shader de la surface (`indirect_light`), qui a mis cette lumière dans
    // l'image.
    let read = lueur_received(p, n, v);
    out.probes = params.ambient.rgb * (0.75 + 0.25 * n.y);
    if read.a > 0.0 {
        out.probes = read.rgb * lueur.settings.w / PI;
    }
    out.light = min(sum / f32(rays), vec3<f32>(1000.0 * bright_day()));
    return out;
}

// Pipeline des seuls reflets nets, à pleine résolution : sans les rebonds ni l'occlusion, le
// compilateur garde bien moins de choses à la fois.
override SHARP_ONLY: bool = false;

// Pixel du G-buffer lu pour un pixel de sortie (coin du bloc 2×2 à mi-résolution).
fn source_pixel(id: vec2<u32>) -> vec2<u32> {
    let scale = select(1u, 2u, (params.opts.w & 4u) != 0u);
    return min(id * scale, params.full.xy - vec2<u32>(1u));
}

@compute @workgroup_size(8, 8)
fn cs_hybrid(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.opts.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let src = source_pixel(id.xy);
    let depth = textureLoad(depth_tex, vec2<i32>(src), 0).r;
    if depth >= 1.0 {
        textureStore(refl_out, vec2<i32>(id.xy), vec4<f32>(0.0));
        textureStore(ao_out, vec2<i32>(id.xy), vec4<f32>(1.0));
        textureStore(bounce_out, vec2<i32>(id.xy), vec4<f32>(0.0));
        textureStore(probes_out, vec2<i32>(id.xy), vec4<f32>(0.0));
        return;
    }
    init_seed(id.xy, 17u);
    let full = vec2<f32>(params.full.xy);
    let uv = (vec2<f32>(src) + 0.5) / full;
    let p = world_at(uv, depth);
    let nr = textureLoad(normal_tex, vec2<i32>(src), 0);
    let n = normalize(nr.xyz);
    let roughness = nr.w;
    let to_cam = params.camera.xyz - p;
    let dist = length(to_cam);
    let v = to_cam / max(dist, 1e-4);
    // Départ décollé selon la distance (précision de la profondeur).
    let origin = p + n * (0.01 + dist * max(0.0015, params.tune.w));

    // Décalage fixe des suites de tirages de ce pixel.
    seed = (id.x * 1973u + id.y * 9277u) | 1u;
    rand();
    let start = vec2<f32>(rand(), rand());
    init_seed(id.xy, 17u);

    // Occlusion (r) et distance du point vu dans le reflet (g, 0 : aucun reflet).
    var ao = vec2<f32>(1.0, 0.0);
    let count = max(u32(params.tune.z), 1u) * max(params.full.w, 1u);
    // Seuls les objets dessinés par le shader commun disent quelle part de leur couleur vient des
    // sondes ; l'herbe et les décors en masse gardent l'occlusion.
    let known = (lueur.frame.y & 1u) != 0u && textureLoad(specular_tex, vec2<i32>(src), 0).a > 0.0;
    var bounce = vec4<f32>(0.0);
    var probes = vec4<f32>(0.0);
    // Pierre, terre, crépi : leur reflet s'étale sur tout le demi-espace que les rebonds regardent
    // déjà, et compte pour quelques centièmes. Un rayon de plus n'y apprendrait rien.
    let specular = textureLoad(specular_tex, vec2<i32>(src), 0);
    let dull = !SHARP_ONLY && known && (params.opts.w & 32u) != 0u && roughness >= DULL
        && max(specular.r, max(specular.g, specular.b)) < DULL_STRENGTH;
    var dull_seen = vec4<f32>(0.0);
    if !SHARP_ONLY && (params.opts.w & 32u) != 0u && known {
        let b = bounced(p, origin, n, v, roughness, count, start.yx);
        dull_seen = vec4<f32>(b.glossy, b.seen_at);
        ao.x = b.open;
        bounce = vec4<f32>(b.light, 1.0);
        probes = vec4<f32>(b.probes, 1.0);
    } else if !SHARP_ONLY && (params.opts.w & 2u) != 0u {
        // Occlusion ambiante : rayons cosinus courts, arrêt au premier obstacle.
        var open = 0.0;
        for (var i = 0u; i < count; i++) {
            let d = cosine_dir(n);
            // Rayon de longueur variable : obstacle proche = plus sombre.
            let reach = params.tune.x * (0.35 + 0.65 * rand());
            if !occluded(origin, d, reach) {
                open += 1.0;
            }
        }
        ao.x = open / f32(count);
    }

    // Reflets : un rayon dans le lobe GGX ; couleur relue à l'écran si le point y est visible,
    // sinon calculée sur place ; ciel si le rayon se perd. `fade` (alpha) : part du reflet que
    // le shader de la surface a laissée aux rayons.
    if (params.opts.w & 1u) != 0u {
        var out = vec4<f32>(0.0);
        let max_rough = params.tune.y;
        let asked = select((params.opts.w & 8u) == 0u, (params.opts.w & 16u) == 0u, shows_detail(n, roughness));
        let reflective = asked && specular.a > 0.0;
        if reflective && roughness <= max_rough {
            let rays = max(params.full.w, 1u);
            let fade = select(1.0 - smoothstep(max_rough * 0.75, max_rough, roughness), 1.0, max_rough >= 1.0);
            if dull {
                out = vec4<f32>(min(dull_seen.rgb, vec3<f32>(64.0 * bright_day())) * fade, fade);
                ao.y = dull_seen.w;
            }
            // Suite de Roberts décalée d'un pixel à l'autre, comme pour les rebonds : les images qui
            // se suivent se partagent la tache au lieu de retomber au hasard au même endroit.
            let first = (params.opts.z * rays) & 0xffffu;
            for (var k = 0u; k < rays && !dull; k++) {
                let i = f32(first + k);
                let d = glossy_at(v, n, roughness, fract(start + i * vec2<f32>(0.754877666, 0.569840291)));
                let hit = trace(origin, d, FAR);
                var radiance = vec3<f32>(0.0);
                ao.y += select(FAR, hit.t, hit.found) / f32(rays);
                if hit.found {
                    radiance = seen_or_shaded(origin + d * hit.t, d, hit, full, vec2<f32>(0.15, 0.15));
                    // Émission négative : surface d'une lampe, dont le reflet est
                    // calculé sur les surfaces mates (`lamp_seen_share`).
                    if min(hit.material.emission.r, min(hit.material.emission.g, hit.material.emission.b)) < 0.0 {
                        radiance = -hit.material.emission * lamp_seen_share(roughness);
                    }
                } else {
                    radiance = sky(d);
                }
                out += vec4<f32>(min(radiance, vec3<f32>(64.0 * bright_day())) * fade, fade);
            }
            out /= select(f32(rays), 1.0, dull);
        }
        textureStore(refl_out, vec2<i32>(id.xy), out);
    }
    textureStore(ao_out, vec2<i32>(id.xy), vec4<f32>(ao, 0.0, 0.0));
    textureStore(bounce_out, vec2<i32>(id.xy), bounce);
    textureStore(probes_out, vec2<i32>(id.xy), probes);
}

// Vitre la plus proche : profondeur, puis normale tournée vers la caméra et rugosité.
@group(1) @binding(0) var glass_depth: texture_2d<f32>;
@group(1) @binding(1) var glass_normal: texture_2d<f32>;

// Une vitre montre des façades mouillées, dont chaque coulure brille un peu plus que sa voisine :
// passer d'un coup de l'image au calcul y dessinait une mosaïque.
const GLASS_SHINE: vec2<f32> = vec2<f32>(0.3, 0.8);

// Reflet des vitres : un rayon dans la direction du miroir. Alpha : distance de la vitre.
@compute @workgroup_size(8, 8)
fn cs_glass(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= params.full.x || id.y >= params.full.y {
        return;
    }
    let at = vec2<i32>(id.xy);
    let depth = textureLoad(glass_depth, at, 0).r;
    // Rien à voir : pas de vitre, ou une surface opaque devant elle.
    if depth >= 1.0 || depth > textureLoad(depth_tex, at, 0).r {
        textureStore(refl_out, at, vec4<f32>(0.0));
        return;
    }
    init_seed(id.xy, 91u);
    let full = vec2<f32>(params.full.xy);
    let p = world_at((vec2<f32>(at) + 0.5) / full, depth);
    let nr = textureLoad(glass_normal, at, 0);
    let n = normalize(nr.xyz);
    let away = p - params.camera.xyz;
    let dist = length(away);
    let d = reflect(away / max(dist, 1e-4), n);
    let origin = p + n * (0.002 + dist * 0.0005);
    let rays = clamp(params.full.w, 1u, 8u);
    let hit = trace(origin, d, FAR);
    var radiance = vec3<f32>(0.0);
    if !hit.found {
        radiance = sky(d);
    } else if min(hit.material.emission.r, min(hit.material.emission.g, hit.material.emission.b)) < 0.0 {
        // Le verre calcule déjà le reflet des lampes ; derrière leur surface, rien.
        radiance = -hit.material.emission * lamp_seen_share(nr.w);
    } else {
        // Le point touché est le même à chaque tour : seuls les tirages de lampes changent.
        for (var k = 0u; k < rays; k++) {
            radiance += seen_or_shaded(origin + d * hit.t, d, hit, full, GLASS_SHINE) / f32(rays);
        }
    }
    textureStore(refl_out, at, vec4<f32>(min(radiance, vec3<f32>(64.0 * bright_day())), dist));
}

// L'image contient des rebonds approchés (`lueur_ambient`) : ce qu'il faut leur ajouter pour un
// point vu dans un reflet.
fn corrected(p: vec3<f32>, n: vec3<f32>, pixel: vec2<i32>) -> vec3<f32> {
    if (lueur.frame.y & 129u) != 129u || textureLoad(specular_tex, pixel, 0).a <= 0.0 {
        return vec3<f32>(0.0);
    }
    if (params.opts.w & 128u) != 0u {
        // La correction que l'image va recevoir (`fs_lighting`) : le reflet montre la même lumière.
        let bounce = textureLoad(bounce_tex, pixel / 2, 0);
        if bounce.a > 0.5 {
            let known = max(textureLoad(probes_tex, pixel / 2, 0).rgb, vec3<f32>(1e-5));
            return textureLoad(indirect_tex, pixel, 0).rgb * (min(bounce.rgb / known, vec3<f32>(BOUNCE_MAX)) - 1.0);
        }
    }
    let rough = lueur_ambient(p, n);
    let better = lueur_irradiance(p, n, n, -1.0);
    if rough.a <= 0.0 || better.a <= 0.0 {
        return vec3<f32>(0.0);
    }
    return textureLoad(indirect_tex, pixel, 0).rgb * (min(better.rgb / rough.rgb, vec3<f32>(BOUNCE_MAX)) - 1.0);
}

// Couleur du point touché `hp`. `shine` : brillance jusqu'où l'image suffit, puis à partir d'où
// tout est calculé.
fn seen_or_shaded(hp: vec3<f32>, d: vec3<f32>, hit: Hit, full: vec2<f32>, shine: vec2<f32>) -> vec3<f32> {
    var seen = vec3<f32>(0.0);
    var share = 1.0;
    let clip = params.view_proj * vec4<f32>(hp, 1.0);
    if clip.w > 0.0 {
        let ndc = clip.xyz / clip.w;
        let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if all(suv > vec2<f32>(0.0)) && all(suv < vec2<f32>(1.0)) {
            let sp = vec2<i32>(suv * full);
            let sd = textureLoad(depth_tex, sp, 0).r;
            let s = textureLoad(specular_tex, sp, 0).rgb;
            // Le point touché est bien celui que la caméra voit (pas caché), et sa couleur ne
            // dépend pas de l'endroit d'où on le regarde (ni métal ni reflet rasant).
            let shines = max(s.r, max(s.g, s.b));
            if sd < 1.0 && shines < shine.y && distance(world_at(suv, sd), hp) < 0.05 + 0.02 * hit.t {
                seen = textureLoad(hdr_tex, sp, 0).rgb + corrected(hp, normalize(textureLoad(normal_tex, sp, 0).xyz), sp);
                if shines <= shine.x {
                    return seen;
                }
                share = (shines - shine.x) / (shine.y - shine.x);
            }
        }
    }
    // Un seul appel : le compilateur recopie tout l'éclairage à chaque endroit qui le demande,
    // et le calcul entier ralentit, même là où il ne sert pas.
    return mix(seen, shade(hp, d, hit), share);
}

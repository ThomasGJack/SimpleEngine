// Phase 121 — éclairage « ultra » : débruitage de la lumière calculée par `cs_light`
// (`reference/trace.wgsl`) et écriture dans l'image de la scène.
//
// 0. `cs_plan` (phase 151) : pixels dont la lumière est à calculer ; les autres, déjà bien connus,
//    gardent la leur.
// 1. `cs_temporal` : moyenne avec les images précédentes, retrouvées en suivant la caméra et
//    la vitesse des objets (un reflet net suit le point reflété, pas la surface).
// 2. `cs_variance`, puis `cs_atrous` à pas croissant : moyenne des voisins de même surface,
//    d'autant plus large que le grain mesuré est fort (Schied 2017, SVGF).
// 3. `fs_compose` : lumière × matériau, moins le soleil arrêté par les objets animés, à la place des
//    surfaces tramées connues des rayons.

struct Params {
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    // Vues sans le décalage de l'anticrénelage, maintenant et à l'image précédente.
    steady_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    // xyz : caméra ; w : 1 = historique à oublier.
    camera: vec4<f32>,
    // xyz : caméra précédente ; w : tirages gardés au plus.
    prev_camera: vec4<f32>,
    // Taille (l, h), pas du filtre (px), tirages par image × 2 + 1 si la vitesse des objets est
    // connue.
    size: vec4<u32>,
    // x : numéro de l'image ; y : 1 si ni la vue ni la scène ne changent ;
    // z : 1 si les pixels bien connus attendent leur tour, plus 2 si seuls le soleil et le ciel changent.
    pace: vec4<u32>,
    // xyz : vers le soleil ; w : 1 s'il éclaire.
    sun_dir: vec4<f32>,
    // rgb : lumière du soleil, dans l'unité des tirages ; w : cette unité (`daylight_scale`).
    sun_light: vec4<f32>,
    // Direction vue en `uv`, à normaliser : `eye[0] + uv.x * eye[1] + uv.y * eye[2]`. Chaque voisin
    // lu par les filtres en demande une : trois multiplications au lieu d'une matrice.
    eye: array<vec4<f32>, 3>,
};

@group(0) @binding(0) var<uniform> params: Params;
// Repère du pixel : x normale (24 bits) et rugosité, y distance à la caméra, z teinte diffuse et
// 1 si la surface est connue (3 : matériau approché), w teinte du reflet et 1 pour du verre.
@group(0) @binding(1) var guide_tex: texture_2d<u32>;
@group(0) @binding(2) var diffuse_tex: texture_2d<f32>;
@group(0) @binding(3) var specular_tex: texture_2d<f32>;
@group(0) @binding(4) var state_tex: texture_2d<f32>;
@group(0) @binding(5) var past_guide: texture_2d<u32>;
@group(0) @binding(6) var past_diffuse: texture_2d<f32>;
@group(0) @binding(7) var past_specular: texture_2d<f32>;
@group(0) @binding(8) var past_state: texture_2d<f32>;
// Place du point dans l'image précédente si l'objet n'avait pas bougé, moins sa vraie place : à
// retrancher.
@group(0) @binding(9) var velocity_tex: texture_2d<f32>;
@group(0) @binding(10) var depth_tex: texture_2d<f32>;
@group(0) @binding(11) var direct_tex: texture_2d<f32>;
@group(0) @binding(12) var diffuse_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(13) var specular_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(14) var state_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(15) var between: sampler;
// Lumières de la scène tramée et cartes d'ombre du soleil, dont celles des seuls objets animés
// (`fs_compose`).
@group(0) @binding(16) var<uniform> lights: Lights;
@group(0) @binding(17) var shadow_map: texture_depth_2d_array;
@group(0) @binding(18) var shadow_sampler: sampler_comparison;
// Scène tramée, alpha : dernier bit à 1 si les rayons connaissent la surface (`seen_by_rays`,
// pbr.wgsl).
@group(0) @binding(19) var drawn_tex: texture_2d<f32>;

fn brdf_table(i: u32) -> u32 {
    return lights.brdf_table[i / 4u][i % 4u];
}

struct Guide {
    known: bool,
    // Matériau propre à la scène tramée, que les rayons ne savent pas rendre.
    approximate: bool,
    glass: bool,
    normal: vec3<f32>,
    roughness: f32,
    t: f32,
};

fn unpack_color(v: u32) -> vec3<f32> {
    let c = vec3<f32>(f32(v & 1023u), f32((v >> 10u) & 1023u), f32((v >> 20u) & 1023u)) / 1023.0;
    return c * c;
}

fn read_guide(raw: vec4<u32>) -> Guide {
    var g: Guide;
    g.known = (raw.z >> 30u) != 0u;
    g.approximate = (raw.z >> 31u) != 0u;
    g.glass = (raw.w >> 30u) != 0u;
    let p = vec2<f32>(f32(raw.x & 4095u), f32((raw.x >> 12u) & 4095u)) / 4095.0 * 2.0 - 1.0;
    var n = vec3<f32>(p, 1.0 - abs(p.x) - abs(p.y));
    if n.z < 0.0 {
        n = vec3<f32>((1.0 - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0)), n.z);
    }
    g.normal = normalize(n);
    g.roughness = f32(raw.x >> 24u) / 255.0;
    g.t = bitcast<f32>(raw.y);
    return g;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

fn view_dir(uv: vec2<f32>) -> vec3<f32> {
    return normalize(params.eye[0].xyz + uv.x * params.eye[1].xyz + uv.y * params.eye[2].xyz);
}

fn pixel_uv(p: vec2<i32>) -> vec2<f32> {
    return (vec2<f32>(p) + 0.5) / vec2<f32>(params.size.xy);
}

// Déplacement à l'écran du point `world` depuis l'image précédente. Nul quand la caméra ne bouge
// pas : relire l'historique entre deux pixels, image après image, le rendrait flou.
fn shift(world: vec3<f32>) -> vec2<f32> {
    let a = params.steady_view_proj * vec4<f32>(world, 1.0);
    let b = params.prev_view_proj * vec4<f32>(world, 1.0);
    let moved = b.xy / max(b.w, 1e-4) - a.xy / max(a.w, 1e-4);
    return vec2<f32>(moved.x, -moved.y) * 0.5;
}

// Poids de Catmull-Rom : relire l'historique entre deux pixels sans le flouter un peu plus à chaque
// image.
fn catmull(f: f32) -> vec4<f32> {
    let a = f * (f * (1.0 - 0.5 * f) - 0.5);
    let b = 1.0 + f * f * (1.5 * f - 2.5);
    let c = f * (0.5 + f * (2.0 - 1.5 * f));
    return vec4<f32>(a, b, c, f * f * (0.5 * f - 0.5));
}

fn sharp(tex: texture_2d<f32>, base: vec2<i32>, f: vec2<f32>) -> vec4<f32> {
    let wx = catmull(f.x);
    let wy = catmull(f.y);
    let last = vec2<i32>(params.size.xy) - 1;
    var sum = vec4<f32>(0.0);
    var low = vec4<f32>(1e30);
    var high = vec4<f32>(-1e30);
    for (var y = 0; y < 4; y++) {
        for (var x = 0; x < 4; x++) {
            let c = textureLoad(tex, clamp(base + vec2<i32>(x - 1, y - 1), vec2<i32>(0), last), 0);
            sum += wx[x] * wy[y] * c;
            if x > 0 && x < 3 && y > 0 && y < 3 {
                low = min(low, c);
                high = max(high, c);
            }
        }
    }
    return clamp(sum, low, high);
}

struct Past {
    // Part des quatre voisins encore valables (0 : rien à garder), pour le diffus et le reflet.
    weight: f32,
    specular_weight: f32,
    diffuse: vec4<f32>,
    specular: vec4<f32>,
    state: vec4<f32>,
};

// Le pixel d'avant `old` montrait-il la même surface : normale proche, distance `t` à la caméra ?
fn same_surface(old: Guide, g: Guide, t: f32) -> bool {
    return old.known && dot(old.normal, g.normal) >= 0.85 && abs(old.t - t) <= 0.03 * t + 0.02
        && abs(old.roughness - g.roughness) <= 0.1 && old.glass == g.glass;
}

// Tirages gardés d'une moyenne lue chez un pixel voisin.
const NEAR_PAST: f32 = 32.0;

// Surface plus fine qu'un pixel ou deux (dessus d'un frigo vu presque à plat, haut d'une
// plinthe) : le pixel la montre une image sur deux ou trois, selon le décalage de
// l'anticrénelage, et repartait de zéro à chaque fois. Son grain, jamais moyenné, dessinait de
// petits traits noirs. Le pixel d'à côté, lui, l'a vue.
fn recall_near(at: vec2<i32>, g: Guide, t: f32) -> Past {
    var out: Past;
    for (var i = 0; i < 9; i++) {
        let q = at + vec2<i32>(i % 3, i / 3) - 1;
        if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy))
            || !same_surface(read_guide(textureLoad(past_guide, q, 0)), g, t) {
            continue;
        }
        let state = kept_state(q);
        // Une longue moyenne compte plus qu'un pixel tout juste découvert.
        let w = min(state.xy, vec2<f32>(NEAR_PAST));
        if w.x < 0.5 {
            continue;
        }
        out.weight += w.x;
        out.specular_weight += w.y;
        out.diffuse += w.x * textureLoad(past_diffuse, q, 0);
        out.specular += w.y * textureLoad(past_specular, q, 0);
        out.state += w.x * vec4<f32>(w, state.zw);
    }
    if out.weight > 0.0 {
        out.diffuse /= out.weight;
        out.specular /= max(out.specular_weight, 1e-6);
        out.state /= out.weight;
    }
    return out;
}

// Historique vu en `uv`, sur la même surface. `mirror` : pour le reflet seul, le diffus n'est pas lu.
fn recall(uv: vec2<f32>, g: Guide, t: f32, mirror: bool) -> Past {
    var out: Past;
    let size = vec2<i32>(params.size.xy);
    let at = uv * vec2<f32>(params.size.xy) - 0.5;
    let base = vec2<i32>(floor(at));
    let f = at - floor(at);
    // Part de la surface qui était dans l'image d'avant.
    var inside = 1.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1u);
        let q = base + o;
        let w = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        if any(q < vec2<i32>(0)) || any(q >= size) {
            inside -= w;
            continue;
        }
        let old = read_guide(textureLoad(past_guide, q, 0));
        if !same_surface(old, g, t) {
            continue;
        }
        let state = kept_state(q);
        if state.x < 0.5 {
            continue;
        }
        let ws = select(0.0, w, state.y > 0.5);
        out.weight += w;
        out.specular_weight += ws;
        out.diffuse += w * textureLoad(past_diffuse, q, 0);
        out.specular += ws * textureLoad(past_specular, q, 0);
        out.state += w * state;
    }
    if out.weight < 0.01 {
        if inside < 0.5 {
            return Past();
        }
        return recall_near(vec2<i32>(floor(at + 0.5)), g, t);
    }
    out.diffuse /= out.weight;
    out.specular /= max(out.specular_weight, 1e-6);
    out.state /= out.weight;
    // Ce qui entre dans l'image n'a pas de passé : le bord de l'image d'avant, recopié à chaque pas,
    // s'étirait en longues traînées vers l'intérieur.
    out.state = vec4<f32>(out.state.xy * inside, out.state.zw);
    // Loin des bords et entre deux pixels.
    if out.weight > 0.999 && any(abs(f - 0.5) < vec2<f32>(0.45)) {
        if !mirror {
            out.diffuse = sharp(past_diffuse, base, f);
        }
        if out.specular_weight > 0.999 {
            out.specular = sharp(past_specular, base, f);
        }
    }
    return out;
}

// Pixels à calculer (x : 1, 2 ou 4 si leur tour revient toutes les 1, 2 ou 4 images ; 0 : pas à
// cette image) : ceux que l'image précédente ne connaît pas ou mal, et une part des
// autres, à tour de rôle : la moitié, le quart quand rien ne bouge et que la moyenne est longue.
// y : 1 si le pixel vient d'apparaître, 2 si la scène n'y a rien dessiné (ciel).
@compute @workgroup_size(8, 8)
fn cs_plan(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= params.size.xy) {
        return;
    }
    let p = vec2<i32>(id.xy);
    textureStore(state_out, p, vec4<f32>(turn_of(p), 0.0, 0.0));
}

// Rugosité sous laquelle un reflet montre des objets aux bords nets.
const CRISP: f32 = 0.15;
// Rugosité d'un miroir, dont l'image d'avant s'oublie d'un coup ; un sol mouillé en garde
// quelques tirages, sinon il serait granuleux.
const POLISHED: f32 = 0.06;
const WET_KEPT: f32 = 4.0;

// Déplacement à l'écran (part de l'image) de plus d'un quart de pixel.
fn slides(by: vec2<f32>) -> bool {
    return length(by * vec2<f32>(params.size.xy)) > 0.25;
}

// Deux distances assez proches pour être celles du même objet reflété.
fn same_image(a: f32, b: f32) -> bool {
    let x = 1.0 / a;
    let y = 1.0 / b;
    return abs(x - y) < 0.1 * max(x, y) + 0.002;
}

// Grain relatif sous lequel un pixel n'est plus calculé qu'à son tour.
const CALM_GRAIN: f32 = 0.6;
const STILL_GRAIN: f32 = 0.15;
// En mouvement, un pixel au grain très faible n'est éclairé qu'une image sur huit.
const QUIET_GRAIN: f32 = 0.15;
const QUIET_DRAWS: f32 = 16.0;
const STILL_DRAWS: f32 = 48.0;
// Tirages en dessous desquels un pixel vient d'apparaître.
const FRESH: f32 = 4.0;
const NEW: vec2<f32> = vec2<f32>(1.0, 1.0);
const SKY: vec2<f32> = vec2<f32>(1.0, 2.0);
const ALWAYS: vec2<f32> = vec2<f32>(1.0, 0.0);

fn turn_of(p: vec2<i32>) -> vec2<f32> {
    let depth = textureLoad(depth_tex, p, 0).r;
    if params.camera.w > 0.5 {
        return NEW;
    }
    if depth >= 1.0 {
        // Image isolée : le bord d'un objet y est calculé aussi.
        return select(NEW, SKY, (params.size.w >> 1u) == 1u);
    }
    let uv = pixel_uv(p);
    let w = params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let world = w.xyz / w.w;
    if (params.prev_view_proj * vec4<f32>(world, 1.0)).w <= 0.0 {
        return NEW;
    }
    var from_uv = uv + shift(world);
    if (params.size.w & 1u) != 0u {
        from_uv -= textureLoad(velocity_tex, p, 0).xy;
    }
    let q = vec2<i32>(floor(from_uv * vec2<f32>(params.size.xy)));
    if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
        return NEW;
    }
    let old = read_guide(textureLoad(past_guide, q, 0));
    let t = distance(world, params.prev_camera.xyz);
    if !old.known || abs(old.t - t) > 0.03 * t + 0.02 {
        return NEW;
    }
    let state = textureLoad(past_state, q, 0);
    let count = min(state.x, state.y);
    if count < FRESH {
        return NEW;
    }
    // Vue immobile : l'image finale est la moyenne de toutes, ses premiers tirages comptent le plus.
    let still = params.pace.y == 1u;
    if count < select(8.0, 24.0, still) || (params.pace.z & 1u) == 0u {
        return ALWAYS;
    }
    // Reflet net qui glisse sur sa surface : sans tirage de cette image, on ne sait pas quel objet
    // le pixel montre maintenant.
    if old.roughness < POLISHED && state.z > 0.0 {
        let image = world + normalize(world - params.camera.xyz) * state.z;
        if slides(shift(image) - shift(world)) {
            return ALWAYS;
        }
    }
    // Grain qui reste dans la moyenne, rapporté à la lumière du pixel : trop fort, le pixel a
    // encore besoin de tous ses tirages.
    let d = textureLoad(past_diffuse, q, 0);
    let s = textureLoad(past_specular, q, 0);
    let l = vec2<f32>(luminance(d.rgb), luminance(s.rgb));
    let spread = sqrt(max(vec2<f32>(d.a, s.a) - l * l, vec2<f32>(0.0)) / state.xy);
    if spread.x + spread.y > CALM_GRAIN * (l.x + l.y) + 1e-4 {
        return ALWAYS;
    }
    let turn = params.pace.x;
    let at = vec2<u32>(p);
    // Un tirage sur deux plus longtemps à l'arrêt, ou tant qu'il reste du grain, sinon les pièces peu
    // éclairées gardent des taches larges et pâles.
    let grainy = still && spread.x + spread.y > STILL_GRAIN * (l.x + l.y);
    if count < select(12.0, STILL_DRAWS, still) || grainy {
        return vec2<f32>(select(0.0, 2.0, ((at.x + at.y + turn) & 1u) == 0u), 0.0);
    }
    let place = ((at.x + at.y) & 1u) + 2u * (at.y & 1u);
    if !still && count >= QUIET_DRAWS && spread.x + spread.y < QUIET_GRAIN * (l.x + l.y) {
        // Par carrés de 8 × 8, quatre images de suite sur huit : un carré éclairé garde assez de
        // tirages voisins pour voir la lumière changer (`recent`).
        let resting = ((at.x >> 3u) + (at.y >> 3u) + (turn >> 2u)) & 1u;
        return vec2<f32>(select(0.0, 8.0, resting == 0u && place == (turn & 3u)), 0.0);
    }
    return vec2<f32>(select(0.0, 4.0, place == (turn & 3u)), 0.0);
}

// Tirages gardés d'une moyenne que la lumière d'aujourd'hui contredit.
const DOUBT: f32 = 6.0;
const SHOCK: f32 = 2.0;

// Lumière d'une image à l'autre quand la scène bouge : l'ombre d'une voiture passe sur un sol qui,
// lui, ne bouge pas. La moyenne gardée est ramenée dans ce que permettent les tirages de cette
// image, chez les voisins de même surface.
struct Recent {
    count: f32,
    // Luminance moyenne (diffus, reflet) et écart type de cette moyenne.
    mean: vec2<f32>,
    error: vec2<f32>,
};

fn recent(p: vec2<i32>, g: Guide, world: vec3<f32>) -> Recent {
    var out: Recent;
    var m1 = vec2<f32>(0.0);
    var m2 = vec2<f32>(0.0);
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            // Pixel laissé de côté par `cs_plan`, le plus souvent : écarté avant tout calcul.
            let d = textureLoad(diffuse_tex, p + vec2<i32>(x, y), 0);
            if d.a < 0.0 {
                continue;
            }
            let q = neighbour(p, vec2<i32>(x, y), g, world);
            if q.same <= 0.5 {
                continue;
            }
            let l = vec2<f32>(luminance(d.rgb), luminance(textureLoad(specular_tex, q.p, 0).rgb));
            m1 += l;
            m2 += l * l;
            out.count += 1.0;
        }
    }
    let n = max(out.count, 1.0);
    out.mean = m1 / n;
    out.error = sqrt(max(m2 / n - out.mean * out.mean, vec2<f32>(0.0)) / n);
    return out;
}

// Moyenne gardée `past` (alpha : moyenne des carrés), `count` tirages, ramenée près de `mean`.
// Rend la part de luminance à garder.
fn believed(past: vec4<f32>, count: f32, mean: f32, error: f32) -> f32 {
    let l = luminance(past.rgb);
    let own = sqrt(max(past.a - l * l, 0.0) / max(count, 1.0));
    let slack = 3.0 * max(error, own) + 0.1 * mean + 1e-4;
    return clamp(l, mean - slack, mean + slack) / max(l, 1e-6);
}

// Arrondi au hasard, juste en moyenne, vers une valeur que la texture à 16 bits sait ranger. Une
// moyenne de centaines d'images change moins que le pas de ces nombres : l'arrondi du GPU,
// toujours dans le même sens, l'assombrissait peu à peu ou la figeait.
fn round_fairly(v: vec4<f32>, p: vec2<i32>, salt: u32) -> vec4<f32> {
    let step = exp2(max(floor(log2(max(v, vec4<f32>(1e-9)))), vec4<f32>(-14.0)) - 10.0);
    var h = vec4<u32>(vec2<u32>(p), params.pace.x, salt) * 1664525u + 1013904223u;
    // Mélange pcg4d.
    h += h.yzxy * h.wxyz;
    h ^= h >> vec4<u32>(16u);
    h += h.yzxy * h.wxyz;
    let dice = vec4<f32>(h >> vec4<u32>(8u)) / 16777216.0;
    return floor(v / step + dice) * step;
}

// Rugosité à partir de laquelle un reflet suit la surface, et non ce qu'elle reflète.
const ROUGH_IMAGE: f32 = 0.8;

// Force du miroir (1/m) au pixel `p`, dans la direction `slide` de l'écran : 0 pour un plan, positive
// pour une boule, qui rapproche l'image de sa surface, négative pour un creux. Mesurée sur les
// normales de deux pixels voisins : ce qu'elles changent à un même regard, par mètre de travers.
fn bending(p: vec2<i32>, g: Guide, dir: vec3<f32>, world: vec3<f32>, slide: vec2<f32>) -> f32 {
    let along = slide * vec2<f32>(params.size.xy);
    let length_px = length(along);
    if length_px < 1e-4 {
        return 0.0;
    }
    let o = vec2<i32>(round(along / length_px * 2.0));
    var normals = array<vec3<f32>, 2>(g.normal, g.normal);
    var places = array<vec3<f32>, 2>(world, world);
    for (var i = 0; i < 2; i++) {
        let q = p + o * (i * 2 - 1);
        if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
            continue;
        }
        let h = read_guide(textureLoad(guide_tex, q, 0));
        if h.known && h.glass == g.glass && dot(h.normal, g.normal) > 0.7 && abs(h.t - g.t) < 0.05 * g.t {
            normals[i] = h.normal;
            places[i] = params.camera.xyz + view_dir(pixel_uv(q)) * h.t;
        }
    }
    let step = places[1] - places[0];
    let across = length(step - dir * dot(step, dir));
    if across < 1e-6 {
        return 0.0;
    }
    let turned = length(reflect(dir, normals[1]) - reflect(dir, normals[0]));
    return sign(dot(normals[1] - normals[0], step)) * turned / across;
}

// Distance de ce qui éclaire le reflet (0 : inconnue). Un tirage compte selon sa lumière `light` :
// au milieu de l'éclat d'une lampe, la distance est celle de la lampe, pas celle du mur derrière.
fn reach_of(past: Past, reflected: f32, light: f32, drawn: f32) -> f32 {
    if reflected <= 0.0 || drawn <= 0.0 {
        return past.state.z;
    }
    if past.state.z <= 0.0 {
        return reflected;
    }
    let known = luminance(past.specular.rgb) * min(past.state.y, 16.0);
    let part = clamp(light * drawn / max(light * drawn + known, 1e-6), 0.01, 1.0);
    return 1.0 / mix(1.0 / past.state.z, 1.0 / reflected, part);
}

// Distance médiane de ce que cette image trouve dans le reflet autour du pixel : un rayon isolé,
// parti loin du reflet ou passé de l'autre côté d'un bord, ne dit pas ce que le pixel montre.
fn image_distance(p: vec2<i32>, g: Guide, own: f32) -> f32 {
    var found: array<f32, 9>;
    var count = 0u;
    for (var i = 0; i < 9; i += 1) {
        let q = p + vec2<i32>(i % 3 - 1, i / 3 - 1);
        if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
            continue;
        }
        let far = floor(abs(textureLoad(direct_tex, q, 0).a)) / 64.0;
        let h = read_guide(textureLoad(guide_tex, q, 0));
        if far <= 0.0 || !h.known || h.glass != g.glass || h.roughness >= CRISP || dot(h.normal, g.normal) < 0.9 {
            continue;
        }
        // Rangé à sa place parmi les distances déjà lues.
        var at = count;
        while at > 0u && found[at - 1u] > far {
            found[at] = found[at - 1u];
            at -= 1u;
        }
        found[at] = far;
        count += 1u;
    }
    if count < 3u {
        return own;
    }
    return found[count / 2u];
}

// L'image d'avant montre l'objet trouvé à cette distance dans le reflet.
fn shows(past: Past, reflected: f32) -> bool {
    return past.specular_weight > 0.0 && past.state.z > 0.0 && same_image(past.state.z, reflected);
}

// Distance de ce que la scène tramée montre dans le pixel.
const NOTHING: f32 = 1e9;

fn drawn_distance(p: vec2<i32>) -> f32 {
    let depth = textureLoad(depth_tex, p, 0).r;
    if depth >= 1.0 {
        return NOTHING;
    }
    let uv = pixel_uv(p);
    let w = params.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    return distance(w.xyz / w.w, params.camera.xyz);
}

// Bord entre deux surfaces que les rayons et la scène tramée connaissent toutes les deux : à un
// cheveu près, l'un voit l'objet et l'autre ce qui est derrière. Le rayon a raison aussi : garder la
// scène tramée laissait des points clairs le long des arêtes.
// `t` : distance vue par le rayon ; `drawn` : distance de la scène tramée.
fn shared_edge(p: vec2<i32>, t: f32, drawn: f32) -> bool {
    if drawn >= NOTHING {
        return false;
    }
    var both = vec2<bool>(false);
    for (var i = 0; i < 9; i++) {
        let q = p + vec2<i32>(i % 3, i / 3) - 1;
        if i == 4 || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
            continue;
        }
        let h = read_guide(textureLoad(guide_tex, q, 0));
        both.x = both.x || (h.known && !h.approximate && abs(h.t - drawn) < 0.02 * drawn + 0.02);
        both.y = both.y || abs(drawn_distance(q) - t) < 0.02 * t + 0.02;
    }
    return all(both);
}

// Reflet net : un nouveau tirage compte double. Rien n'y lisse le grain, et les tirages des toutes
// premières images, faits avant que le cache de lumière soit rempli, y restaient en points clairs.
const SHARP_GROWTH: f32 = 0.5;

// État : x tirages accumulés (diffus), y (reflet), z distance du point reflété (0 : inconnue),
// w : 1 plus la part des tirages où le soleil arrive, négatif si la scène tramée reste, 0 sans lumière.
// Au contour d'un corps animé, la gigue montre le sol une image sur deux : oublier sa part de soleil
// dans l'autre rendait l'ombre du corps trop claire d'un pixel tout autour de lui.
// Ce que le plein soleil apporte à une surface de normale `n` ; 0 si elle lui tourne le dos.
fn sunlight(n: vec3<f32>) -> f32 {
    let facing = max(dot(n, params.sun_dir.xyz), 0.0);
    return select(0.0, luminance(params.sun_light.rgb) * facing / 3.14159265, params.sun_dir.w > 0.5);
}

// Part de soleil rangée dans l'état d'un pixel (`cs_temporal`).
fn sun_part(state: vec4<f32>) -> f32 {
    return clamp(abs(state.w) - 1.0, 0.0, 1.0);
}

// État d'un pixel à l'image précédente. Le signe de `w` ne dit que qui le dessinait alors.
fn kept_state(p: vec2<i32>) -> vec4<f32> {
    let state = textureLoad(past_state, p, 0);
    return vec4<f32>(state.xyz, abs(state.w));
}

// Lumière diffuse gardée `past`, remise au point de vue de cette image : une surface mate renvoie
// plus de soleil vers lui qu'à l'opposé (`relief.wgsl`). Sans cela, le sol gardait l'éclat vu d'où la
// caméra était une demi-seconde plus tôt : trop clair en marchant dans un sens, trop sombre dans l'autre.
fn seen_from_here(past: vec4<f32>, sun: f32, g: Guide, world: vec3<f32>, dir: vec3<f32>) -> vec4<f32> {
    let to_sun = params.sun_dir.xyz;
    let n_dot_l = dot(g.normal, to_sun);
    if params.sun_dir.w < 0.5 || g.glass || n_dot_l <= 0.0 {
        return past;
    }
    let before = normalize(params.prev_camera.xyz - world);
    let now_facing = max(dot(g.normal, -dir), 1e-4);
    let past_facing = max(dot(g.normal, before), 1e-4);
    let now = brdf_relief_shape(brdf_relief(now_facing, g.roughness), now_facing, n_dot_l, -dot(dir, to_sun));
    let old = brdf_relief_shape(brdf_relief(past_facing, g.roughness), past_facing, n_dot_l, dot(before, to_sun));
    // Part du soleil dans cette lumière ; le reste, venu du ciel et des murs, arrive de partout.
    let share = min(sun * sunlight(g.normal) * old / max(luminance(past.rgb), 1e-6), 1.0);
    let gain = mix(1.0, now / max(old, 1e-3), share);
    return past * vec4<f32>(vec3<f32>(gain), gain * gain);
}

@compute @workgroup_size(8, 8)
fn cs_temporal(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= params.size.xy) {
        return;
    }
    let p = vec2<i32>(id.xy);
    let g = read_guide(textureLoad(guide_tex, p, 0));
    if !g.known {
        textureStore(diffuse_out, p, vec4<f32>(0.0));
        textureStore(specular_out, p, vec4<f32>(0.0));
        textureStore(state_out, p, vec4<f32>(0.0));
        return;
    }
    let uv = pixel_uv(p);
    let dir = view_dir(uv);
    // Objet absent des rayons (personnage animé, herbe…) ou niveau de détail différent : la
    // scène tramée reste.
    let drawn = drawn_distance(p);
    let slack = 0.02 * g.t + 0.02;
    // Image isolée : un pixel dont seul le bord touche un objet est calculé aussi.
    let edge = drawn >= NOTHING && (params.size.w >> 1u) > 1u;
    let agreed = g.t < drawn + slack && (g.glass || edge || g.t > drawn - slack);
    // Un corps animé ou un brin d'herbe près du sol : à cette distance, il passerait pour lui.
    let stranger = !g.glass && drawn < NOTHING && (u32(textureLoad(drawn_tex, p, 0).a * 255.0 + 0.5) & 1u) == 0u;
    let used = !g.approximate && !stranger && (agreed || shared_edge(p, g.t, drawn));

    // Alpha : moyenne des carrés de la luminance.
    var diffuse = textureLoad(diffuse_tex, p, 0);
    var specular = textureLoad(specular_tex, p, 0);
    let struck = textureLoad(direct_tex, p, 0).a;
    let reflected = floor(abs(struck)) / 64.0;
    // Alpha négatif : pixel laissé de côté par `cs_plan`, sa lumière est celle d'avant.
    let drawn_now = select(0.0, f32(params.size.w >> 1u), diffuse.a >= 0.0);
    diffuse = max(diffuse, vec4<f32>(0.0));
    var state = vec4<f32>(drawn_now, drawn_now, reflected, select(-1.0, 1.0, used));
    // Part des tirages gardés où le soleil atteint la surface.
    var sun = f32(struck < 0.0);
    if params.camera.w < 0.5 {
        var moved = vec2<f32>(0.0);
        if (params.size.w & 1u) != 0u {
            moved = -textureLoad(velocity_tex, p, 0).xy;
        }
        let world = params.camera.xyz + dir * g.t;
        let before = params.prev_view_proj * vec4<f32>(world, 1.0);
        if before.w > 0.0 {
            let past_uv = uv + shift(world) + moved;
            let t = distance(world, params.prev_camera.xyz);
            var past = recall(past_uv, g, t, false);
            if past.weight > 0.0 {
                let past_sun = sun_part(past.state);
                past.diffuse = seen_from_here(past.diffuse, past_sun, g, world, dir);
                var now: Recent;
                if (params.size.w & 1u) != 0u {
                    now = recent(p, g, world);
                }
                if now.count >= 6.0 {
                    let keep = believed(past.diffuse, past.state.x, now.mean.x, now.error.x);
                    past.diffuse *= vec4<f32>(vec3<f32>(keep), keep * keep);
                    // Le soleil vient d'arriver ou de partir : presque tout est à oublier. Jugé sur ce
                    // qu'il apporte, et non sur la lumière du pixel, que le grain d'une pièce sombre
                    // suffit à faire varier.
                    let change = abs(keep - 1.0) * luminance(past.diffuse.rgb) / max(keep, 1e-3);
                    let trust = select(DOUBT, SHOCK, change > 0.25 * sunlight(g.normal) && max(past_sun, sun) > 0.3);
                    past.state.x = select(past.state.x, min(past.state.x, trust), abs(keep - 1.0) > 0.02);
                }
                state.x = max(min(past.state.x + drawn_now, params.prev_camera.w), drawn_now);
                sun = mix(past_sun, sun, drawn_now / max(state.x, 1.0));
                diffuse = mix(past.diffuse, diffuse, drawn_now / max(state.x, 1.0));
                state.z = reach_of(past, reflected, luminance(specular.rgb), drawn_now);
                // Reflet net : l'image reflétée est derrière la surface, à la distance du point vu.
                var seen = past;
                // Net, il se suit à la distance de l'objet que cette image y trouve, pas à la moyenne :
                // au bord d'un cube, elle hésitait entre lui et le ciel et laissait une traînée.
                let crisp = g.roughness < CRISP && reflected > 0.0 && drawn_now > 0.0;
                var depth = state.z;
                if crisp {
                    depth = image_distance(p, g, reflected);
                }
                if depth > 0.0 && g.roughness < select(ROUGH_IMAGE, CRISP, g.glass) {
                    // Le reflet glisse sur la surface dans la direction où l'image s'en écarte.
                    let slide = shift(params.camera.xyz + dir * (g.t + depth)) - shift(world);
                    let bend = bending(p, g, dir, world, slide);
                    var depth_behind = depth / max(1.0 + depth * bend, 0.1);
                    let ball = g.glass && abs(bend) >= 0.05;
                    if g.glass {
                        // Une vitre plane montre l'objet où il est ; une boule de verre le renverse,
                        // et son image reste alors sur la surface.
                        depth_behind = select(depth, 0.0, ball);
                    }
                    let image = params.camera.xyz + dir * (g.t + depth_behind);
                    let back = uv + shift(image) + moved;
                    seen = recall(back, g, t, true);
                    if ball && slides(slide) {
                        // Ce qu'elle montre se déplace à sa façon : une longue moyenne en gardait
                        // plusieurs copies, et l'objet vu dedans paraissait coupé en marches.
                        seen.state.y = min(seen.state.y, WET_KEPT);
                    }
                    if crisp && slides(slide) && !shows(seen, depth) {
                        // L'image d'avant montrait autre chose à cet endroit du reflet.
                        if g.roughness < POLISHED {
                            seen.specular_weight = 0.0;
                        } else {
                            seen.state.y = min(seen.state.y, WET_KEPT);
                        }
                    }
                    if crisp && slides(slide) {
                        state.z = depth;
                    } else if seen.specular_weight > 0.0 && seen.state.z > 0.0 {
                        state.z = reach_of(seen, reflected, luminance(specular.rgb), drawn_now);
                    }
                }
                if drawn_now <= 0.0 && seen.specular_weight <= 0.0 {
                    // Faute de mieux, et oublié dès le prochain tirage.
                    seen = past;
                    seen.state.y = min(past.state.y, 1.0);
                }
                if seen.specular_weight > 0.0 {
                    if now.count >= 6.0 && g.roughness >= 0.35 {
                        let keep = believed(seen.specular, seen.state.y, now.mean.y, now.error.y);
                        seen.specular *= vec4<f32>(vec3<f32>(keep), keep * keep);
                        seen.state.y = select(seen.state.y, min(seen.state.y, DOUBT), abs(keep - 1.0) > 0.02);
                    }
                    let grown = drawn_now * select(1.0, SHARP_GROWTH, g.roughness < 0.15 && seen.state.y >= 4.0);
                    state.y = max(min(seen.state.y + grown, params.prev_camera.w), drawn_now);
                    specular = mix(seen.specular, specular, drawn_now / max(state.y, 1.0));
                }
            }
        }
    }
    if state.x <= 0.0 {
        // Laissé de côté, et recouvert depuis par une surface sans passé (bord d'une vitre) : la
        // scène tramée reste pour cette image, sinon le pixel serait noir.
        state.w = 0.0;
    }
    state.w *= 1.0 + sun;
    textureStore(diffuse_out, p, round_fairly(diffuse, p, 0u));
    textureStore(specular_out, p, round_fairly(specular, p, 1u));
    textureStore(state_out, p, state);
}

struct Neighbour {
    p: vec2<i32>,
    // Ressemblance des surfaces (0 à 1) et distance au centre (m).
    same: f32,
    away: f32,
    turn: f32,
};

// Cosinus sous lequel deux surfaces ne se mélangent pas : à la puissance 64, moins de 0,001, le plus
// petit poids que lisent les filtres.
const LEAST_ALIKE: f32 = 0.897;

fn neighbour(p: vec2<i32>, o: vec2<i32>, g: Guide, world: vec3<f32>) -> Neighbour {
    var out: Neighbour;
    out.p = p + o;
    if any(out.p < vec2<i32>(0)) || any(out.p >= vec2<i32>(params.size.xy)) {
        return out;
    }
    let h = read_guide(textureLoad(guide_tex, out.p, 0));
    if !h.known || h.glass != g.glass || abs(h.roughness - g.roughness) > 0.1 {
        return out;
    }
    let alike = max(dot(g.normal, h.normal), 0.0);
    if alike < LEAST_ALIKE {
        return out;
    }
    let to = params.camera.xyz + view_dir(pixel_uv(out.p)) * h.t - world;
    // Écart au plan de la surface.
    let off = abs(dot(to, g.normal));
    out.away = length(to);
    out.turn = max(1.0 - alike, 0.0);
    // Cosinus à la puissance 64.
    var a = alike * alike;
    a *= a;
    a *= a;
    a *= a;
    a *= a;
    a *= a;
    out.same = exp(-off / (0.004 * g.t + 0.002)) * a;
    return out;
}

// Élargissement du lobe pour un reflet qui n'est que du grain (`doubt` = 1). Il se referme à mesure
// que les tirages s'accumulent : un miroir est flou un instant au lieu d'être granuleux.
// Presque rien pour un miroir (un petit éclat s'étalerait), bien plus pour une surface satinée.
const LOBE_DOUBT: vec2<f32> = vec2<f32>(0.05, 2.0);

// Ressemblance des reflets de deux points : leurs directions doivent rester dans le lobe du
// matériau. `away` : distance entre eux (m) ; `turn` : 1 − cosinus entre leurs normales ;
// `doubt` : grain du plus bruité des deux, en part de sa lumière.
fn lobe_weight(g: Guide, reflected: f32, away: f32, turn: f32, doubt: f32) -> f32 {
    let own = g.roughness * g.roughness;
    let alpha = own + (LOBE_DOUBT.x + LOBE_DOUBT.y * own) * min(doubt, 1.0);
    // Le regard et le point reflété tournent tous deux quand on se déplace sur la surface.
    let angle = away * (1.0 / max(g.t, 0.05) + 1.0 / max(reflected, 0.05));
    return exp(-(2.0 * angle * angle + 4.0 * turn) / max(alpha * alpha, 1e-7));
}

// Grain de chaque pixel : mesuré dans le temps, ou parmi les voisins tant que l'historique est
// court.
@compute @workgroup_size(8, 8)
fn cs_variance(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= params.size.xy) {
        return;
    }
    let p = vec2<i32>(id.xy);
    var diffuse = textureLoad(diffuse_tex, p, 0);
    var specular = textureLoad(specular_tex, p, 0);
    let g = read_guide(textureLoad(guide_tex, p, 0));
    if !g.known {
        textureStore(diffuse_out, p, vec4<f32>(0.0));
        textureStore(specular_out, p, vec4<f32>(0.0));
        return;
    }
    let state = textureLoad(state_tex, p, 0);
    let count = state.xy;
    let l = vec2<f32>(luminance(diffuse.rgb), luminance(specular.rgb));
    // Variance de la moyenne des tirages gardés.
    var variance = max(vec2<f32>(diffuse.a, specular.a) - l * l, vec2<f32>(0.0)) / max(count - 1.0, vec2<f32>(1.0));
    if min(count.x, count.y) < 6.0 {
        let world = params.camera.xyz + view_dir(pixel_uv(p)) * g.t;
        var m1 = l;
        var m2 = l * l;
        // Un pixel sans aucun tirage prend la lumière de ses voisins.
        let known = select(vec2<f32>(0.0), vec2<f32>(1.0), count > vec2<f32>(0.5));
        var total = known;
        var fill_d = vec3<f32>(0.0);
        var fill_s = vec3<f32>(0.0);
        for (var y = -2; y <= 2; y++) {
            for (var x = -2; x <= 2; x++) {
                if x == 0 && y == 0 {
                    continue;
                }
                let q = neighbour(p, vec2<i32>(x, y), g, world);
                if q.same <= 0.01 {
                    continue;
                }
                let dq = textureLoad(diffuse_tex, q.p, 0).rgb;
                let sq = textureLoad(specular_tex, q.p, 0).rgb;
                let lq = vec2<f32>(luminance(dq), luminance(sq));
                let drawn = select(vec2<f32>(0.0), vec2<f32>(1.0), textureLoad(state_tex, q.p, 0).xy > vec2<f32>(0.5));
                let w = drawn * vec2<f32>(q.same, q.same * lobe_weight(g, state.z, q.away, q.turn, 0.0));
                fill_d += w.x * dq;
                fill_s += w.y * sq;
                m1 += w * lq;
                m2 += w * lq * lq;
                total += w;
            }
        }
        total = max(total, vec2<f32>(1e-6));
        if known.x == 0.0 {
            diffuse = vec4<f32>(fill_d / total.x, 0.0);
        }
        if known.y == 0.0 {
            specular = vec4<f32>(fill_s / total.y, 0.0);
        }
        m1 /= total;
        let spatial = max(m2 / total - m1 * m1, vec2<f32>(0.0));
        variance = select(variance, max(variance, spatial), count < vec2<f32>(6.0));
    }
    textureStore(diffuse_out, p, vec4<f32>(diffuse.rgb, variance.x));
    textureStore(specular_out, p, vec4<f32>(specular.rgb, variance.y));
}

// Grain relatif sous lequel un pixel n'est plus filtré.
const FINE_GRAIN: f32 = 0.02;
// Part de la variance gardée à chaque passage pour la lumière diffuse. Les voisins partagent une
// partie de leur grain (mêmes chemins relus d'une image à l'autre) : compter leurs tirages comme
// indépendants le croyait éteint trop tôt et laissait des taches larges sur les murs.
const KEPT_GRAIN: f32 = 0.25;

// Écart de soleil reçu au-delà duquel deux voisins ne se mélangent plus : l'un est au soleil, l'autre
// à l'ombre. Jugé sur le seul grain, le lissage prenait le bord d'une ombre pour du bruit et
// l'éclaircissait. Un éclat isolé, lui, se lisse comme le reste.
const SHADOW_EDGE: f32 = 0.15;

@compute @workgroup_size(8, 8)
fn cs_atrous(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= params.size.xy) {
        return;
    }
    let p = vec2<i32>(id.xy);
    let diffuse = textureLoad(diffuse_tex, p, 0);
    let specular = textureLoad(specular_tex, p, 0);
    let g = read_guide(textureLoad(guide_tex, p, 0));
    if !g.known {
        textureStore(diffuse_out, p, diffuse);
        textureStore(specular_out, p, specular);
        return;
    }
    // Variance lissée sur 3×3 : la mesure est elle-même bruitée. Quatre lectures aux coins du pixel,
    // chacune moyenne de quatre voisins, donnent les poids 4, 2 et 1.
    var v = vec2<f32>(0.0);
    let pixel = 1.0 / vec2<f32>(params.size.xy);
    for (var i = 0u; i < 4u; i++) {
        let corner = vec2<f32>(id.xy + vec2<u32>(i & 1u, i >> 1u)) * pixel;
        v += vec2<f32>(textureSampleLevel(diffuse_tex, between, corner, 0.0).a, textureSampleLevel(specular_tex, between, corner, 0.0).a);
    }
    let grain = sqrt(v * 0.25);
    let l = vec2<f32>(luminance(diffuse.rgb), luminance(specular.rgb));
    // Grain invisible : la moyenne des voisins n'enlèverait que du détail.
    let step = i32(params.size.z);
    if all(grain <= FINE_GRAIN * l + vec2<f32>(1e-4)) {
        var kept = specular;
        if step == 1 {
            kept = soften_reflected_edge(p, g, textureLoad(state_tex, p, 0).z, specular, specular);
        }
        textureStore(diffuse_out, p, diffuse);
        textureStore(specular_out, p, kept);
        return;
    }
    let state = textureLoad(state_tex, p, 0);
    let world = params.camera.xyz + view_dir(pixel_uv(p)) * g.t;
    // Poids selon le nombre de pas jusqu'au voisin. Aux deux premiers passages, un losange de 13
    // pixels presque égaux : même grain retiré et même largeur que le carré de 25 en cloche, pour
    // moitié moins de lectures. Puis 9 : le dernier ne lisse que le grain large.
    let wide = step <= 3;
    let reach = select(1, 2, wide);
    var kernel = array<f32, 3>(0.25, 0.125, 0.0625);
    if wide {
        kernel = array<f32, 3>(0.16, 0.07, 0.07);
    }
    // Vue immobile : l'image finale est la moyenne de toutes, où le grain fin s'efface seul. Le
    // lissage s'y resserre donc peu à peu et rend les ombres de contact. Pas sur un pixel encore
    // très bruité : son grain large, lui, resterait en taches.
    let calm = 1.0 - smoothstep(vec2<f32>(0.02), vec2<f32>(0.08), grain / max(l, vec2<f32>(1e-4)));
    let tolerance = 4.0 - 3.0 * calm * min(f32(params.pace.w) / 32.0, 1.0);
    let full_sun = sunlight(g.normal);
    let own_sun = sun_part(state);
    let own = kernel[0];
    var sum_d = diffuse * vec4<f32>(vec3<f32>(own), own * own);
    var sum_s = specular * vec4<f32>(vec3<f32>(own), own * own);
    var total = vec2<f32>(own);
    var plain = diffuse.a * own;
    for (var y = -reach; y <= reach; y++) {
        for (var x = -reach; x <= reach; x++) {
            let far = abs(x) + abs(y);
            if far == 0 || far > 2 {
                continue;
            }
            let q = neighbour(p, vec2<i32>(x, y) * step, g, world);
            if q.same <= 0.001 {
                continue;
            }
            let dq = textureLoad(diffuse_tex, q.p, 0);
            let sq = textureLoad(specular_tex, q.p, 0);
            let lq = vec2<f32>(luminance(dq.rgb), luminance(sq.rgb));
            let k = kernel[far] * q.same;
            // Le plus bruité des deux décide, dans les deux sens : un point clair rare donne à ses
            // voisins autant qu'il en reçoit, et la lumière totale est gardée.
            // Quatre fois le grain : à deux fois, le lissage s'arrêtait dès le deuxième passage et
            // laissait des taches larges sur les murs peu éclairés.
            var spread = tolerance * max(grain, sqrt(vec2<f32>(dq.a, sq.a))) + vec2<f32>(1e-4);
            // Écart qu'une ombre expliquerait : le soleil atteint-il l'un et pas l'autre ?
            if abs(lq.x - l.x) > SHADOW_EDGE * full_sun && full_sun > 0.0 {
                let apart = abs(sun_part(textureLoad(state_tex, q.p, 0)) - own_sun);
                if apart > SHADOW_EDGE {
                    spread.x = min(spread.x, SHADOW_EDGE * full_sun);
                }
            }
            // Aux deux premiers passages seulement : les suivants sautent des pixels, et un éclat y
            // laisserait une grille de points.
            let doubt = f32(wide) * max(grain.y, sqrt(sq.a)) / max(max(l.y, lq.y), 1e-4);
            let w = k * exp(-abs(lq - l) / spread) * vec2<f32>(1.0, lobe_weight(g, state.z, q.away, q.turn, doubt));
            sum_d += dq * vec4<f32>(vec3<f32>(w.x), w.x * w.x);
            sum_s += sq * vec4<f32>(vec3<f32>(w.y), w.y * w.y);
            total += w;
            plain += dq.a * w.x;
        }
    }
    sum_d /= vec4<f32>(vec3<f32>(total.x), total.x * total.x);
    sum_s /= vec4<f32>(vec3<f32>(total.y), total.y * total.y);
    sum_d.a = max(sum_d.a, KEPT_GRAIN * plain / total.x);
    // Bord d'objet plus fin qu'un pixel : aucun voisin ne lui ressemble, donc rien ne lisse son
    // grain. Un tirage très clair y restait en point blanc : il ne dépasse plus ses voisins.
    if step == 1 && min(total.x, total.y) < 1.5 * own {
        var most = vec2<f32>(0.0);
        for (var i = 0; i < 9; i++) {
            let o = vec2<i32>(i % 3, i / 3) - 1;
            let q = p + o;
            if all(o == vec2<i32>(0)) || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
                continue;
            }
            most = max(most, vec2<f32>(
                luminance(textureLoad(diffuse_tex, q, 0).rgb),
                luminance(textureLoad(specular_tex, q, 0).rgb),
            ));
        }
        let keep = min(most / max(l, vec2<f32>(1e-6)), vec2<f32>(1.0));
        if total.x < 1.5 * own && grain.x > 0.1 * l.x {
            sum_d *= vec4<f32>(vec3<f32>(keep.x), keep.x * keep.x);
        }
        if total.y < 1.5 * own && grain.y > 0.1 * l.y {
            sum_s *= vec4<f32>(vec3<f32>(keep.y), keep.y * keep.y);
        }
    }
    if step == 1 {
        sum_s = soften_reflected_edge(p, g, state.z, specular, sum_s);
    }
    textureStore(diffuse_out, p, sum_d);
    textureStore(specular_out, p, sum_s);
}

// Bord d'un objet vu dans un miroir ou une vitre, caméra en mouvement : il glisse sur la surface,
// donc aucune image d'avant ne l'adoucit et ses pixels restaient en marches d'escalier. Moyenne des
// neuf pixels, là seulement où le reflet passe d'un objet à un autre.
fn soften_reflected_edge(p: vec2<i32>, g: Guide, own_z: f32, own: vec4<f32>, filtered: vec4<f32>) -> vec4<f32> {
    if params.pace.y == 1u || (params.pace.z & 2u) != 0u || g.roughness >= POLISHED || own_z <= 0.0 {
        return filtered;
    }
    var total = 4.0;
    var sum = total * own;
    var edge = false;
    var range = vec2<f32>(luminance(own.rgb));
    for (var i = 0; i < 9; i++) {
        let o = vec2<i32>(i % 3, i / 3) - 1;
        let q = p + o;
        if i == 4 || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
            continue;
        }
        let h = read_guide(textureLoad(guide_tex, q, 0));
        if !h.known || h.glass != g.glass || h.roughness >= POLISHED || dot(h.normal, g.normal) < 0.95 {
            continue;
        }
        let z = textureLoad(state_tex, q, 0).z;
        edge = edge || (z > 0.0 && !same_image(z, own_z));
        let light = textureLoad(specular_tex, q, 0);
        let bright = luminance(light.rgb);
        range = vec2<f32>(min(range.x, bright), max(range.y, bright));
        let k = f32(4 >> u32(abs(o.x) + abs(o.y)));
        sum += k * light;
        total += k;
    }
    // Pas autour d'une lampe reflétée : son éclat déborderait en carré blanc.
    return select(filtered, sum / total, edge && range.y < 10.0 * range.x);
}

// --- Écriture dans la scène -----------------------------------------------------------------

@vertex
fn vs_compose(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
}

struct Composed {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
    // Alpha négatif : pixel terminé, ni occlusion, ni ombre de contact, ni reflet ajoutés.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

// Diffus et reflet que le plein soleil apporte à la surface, dans l'unité des textures de lumière :
// sans la couleur du matériau. `tint` : part réfléchie quand l'éclairage est uniforme.
struct Sunlit {
    diffuse: vec3<f32>,
    specular: vec3<f32>,
};

fn full_sunlight(g: Guide, dir: vec3<f32>, tint: vec3<f32>) -> Sunlit {
    var out: Sunlit;
    let to_sun = params.sun_dir.xyz;
    let n_dot_l = min(dot(g.normal, to_sun), 1.0);
    if n_dot_l <= 0.0 {
        return out;
    }
    var m = brdf_view(vec3<f32>(1.0), 0.0, g.roughness, dot(g.normal, -dir));
    out.diffuse = params.sun_light.rgb * brdf_eval(m, g.normal, -dir, to_sun).diffuse / max(m.diffuse_albedo, vec3<f32>(1e-3));
    // Reflet de face retrouvé à partir de la part réfléchie, puis le matériau qu'il décrit.
    let e = brdf_energy(m.n_dot_v, m.roughness);
    let f0 = clamp((tint - e.y) / max(e.x - e.y, 1e-3), vec3<f32>(0.0), vec3<f32>(1.0));
    m = brdf_view(f0, 1.0, g.roughness, m.n_dot_v);
    out.specular = params.sun_light.rgb * brdf_eval(m, g.normal, -dir, to_sun).specular / max(m.specular_albedo, vec3<f32>(1e-3));
    return out;
}

// Les rayons ne voient pas les objets animés (personnages, animaux, foules) : le soleil que ces
// objets arrêtent est retiré ici, d'après leurs cartes d'ombre. Après le débruitage, l'ombre suit
// un animal qui court sans retard ni traînée.
fn behind_animated(light: Sunlit, state: vec4<f32>, g: Guide, world: vec3<f32>, dir: vec3<f32>, tint: vec3<f32>, pixel: vec2<f32>) -> Sunlit {
    let n_dot_l = dot(g.normal, params.sun_dir.xyz);
    let sun = sun_part(state);
    if lights.sun_dir.w < 1.5 || params.sun_dir.w < 0.5 || g.glass || n_dot_l <= 0.0 || sun <= 0.0 {
        return light;
    }
    let open = cascade_shadow(world, g.normal, n_dot_l, pixel, i32(lights.main_cam_pos.w));
    if open >= 1.0 {
        return light;
    }
    let full = full_sunlight(g, dir, tint);
    let taken = sun * (1.0 - open);
    var out: Sunlit;
    out.diffuse = max(light.diffuse - taken * full.diffuse, vec3<f32>(0.0));
    out.specular = max(light.specular - taken * full.specular, vec3<f32>(0.0));
    return out;
}

@fragment
fn fs_compose(@builtin(position) pos: vec4<f32>) -> Composed {
    let p = vec2<i32>(pos.xy);
    let state = textureLoad(state_tex, p, 0);
    if state.w < 0.5 {
        discard;
    }
    let raw = textureLoad(guide_tex, p, 0);
    let g = read_guide(raw);
    let direct = textureLoad(direct_tex, p, 0);
    let dir = view_dir(pixel_uv(p));
    let world = params.camera.xyz + dir * g.t;
    let tint = unpack_color(raw.w);
    var light = Sunlit(textureLoad(diffuse_tex, p, 0).rgb, textureLoad(specular_tex, p, 0).rgb);
    light = behind_animated(light, state, g, world, dir, tint, pos.xy);
    let lit = light.diffuse * unpack_color(raw.z) + light.specular * tint;
    let clip = params.view_proj * vec4<f32>(world, 1.0);
    var out: Composed;
    out.color = vec4<f32>(direct.rgb + lit * params.sun_light.w * (fract(abs(direct.a)) / 0.99), 1.0);
    out.normal = vec4<f32>(g.normal, g.roughness);
    out.indirect = vec4<f32>(0.0, 0.0, 0.0, -1.0);
    out.specular = vec4<f32>(0.0);
    out.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    return out;
}

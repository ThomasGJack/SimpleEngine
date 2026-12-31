// Phase 104 — débruitage des effets ray tracés : accumulation temporelle reprojetée, puis
// filtre spatial « à trous » (3×3 à pas croissant) guidé par la profondeur et les normales.
// Canaux : reflets (rgba, prémultipliés par la part touchée), occlusion (r) et distance du point vu
// dans le reflet (g), lumière des rebonds (rgb, a : connue). L'historique suit les objets qui bougent, et un reflet net suit l'image
// reflétée plutôt que la surface.

struct Params {
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    // Sans la gigue de l'anticrénelage, comme la suivante.
    steady_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    inv_prev_view_proj: mat4x4<f32>,
    // Position (xyz) ; w : largeur d'un texel à 1 m de la caméra (m).
    camera: vec4<f32>,
    // Position (xyz) à l'image précédente ; w : 1 = perspective.
    prev_camera: vec4<f32>,
    // Taille des textures RT (l, h), facteur vers le G-buffer (1 ou 2), drapeaux (1 = reset, 2 = image
    // unique : taches isolées des reflets retirées, 4 = lumière des rebonds).
    size: vec4<u32>,
    // x : pas du filtre (px), y : images max accumulées (reflets), z : idem (AO),
    // w : 1 = image path tracée (pas de canal AO, pas de garde de rugosité).
    tune: vec4<f32>,
    // Taille du G-buffer (l, h), 1 = vitesse des objets connue, 1 = surfaces lisses seulement.
    full: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var depth_tex: texture_2d<f32>;
@group(0) @binding(2) var normal_tex: texture_2d<f32>;
@group(0) @binding(3) var refl_in: texture_2d<f32>;
@group(0) @binding(4) var ao_in: texture_2d<f32>;
@group(0) @binding(5) var refl_hist: texture_2d<f32>;
@group(0) @binding(6) var ao_hist: texture_2d<f32>;
@group(0) @binding(7) var meta_hist: texture_2d<f32>;
@group(0) @binding(8) var refl_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(9) var ao_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(10) var meta_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(11) var velocity_tex: texture_2d<f32>;
@group(0) @binding(12) var bounce_in: texture_2d<f32>;
@group(0) @binding(13) var bounce_hist: texture_2d<f32>;
@group(0) @binding(14) var bounce_out: texture_storage_2d<rgba16float, write>;

fn source_pixel(p: vec2<i32>) -> vec2<i32> {
    return min(p * i32(params.size.z), vec2<i32>(params.full.xy) - vec2<i32>(1));
}

fn world_at(src: vec2<i32>, depth: f32) -> vec3<f32> {
    let uv = (vec2<f32>(src) + 0.5) / vec2<f32>(params.full.xy);
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = params.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Part de la lumière des rebonds du pixel `q` qui vaut pour la surface `n` passant par `world` :
// seuls comptent l'écart à son plan et la distance. La profondeur, elle, sépare les pixels d'un
// plafond ou d'un sol vu en biais, qui se couvrait de traînées.
fn same_plane(world: vec3<f32>, n: vec3<f32>, z: f32, q: vec2<i32>) -> f32 {
    let src = source_pixel(q);
    let away = world_at(src, textureLoad(depth_tex, src, 0).r) - world;
    return exp(-abs(dot(away, n)) / (0.004 * z + 0.01) - length(away) / (0.12 * z + 0.05));
}

// Profondeur de vue (distance le long de l'axe de la caméra) d'un pixel RT ; < 0 = ciel.
fn view_depth(p: vec2<i32>) -> f32 {
    let src = source_pixel(p);
    let d = textureLoad(depth_tex, src, 0).r;
    if d >= 1.0 {
        return -1.0;
    }
    return (params.view_proj * vec4<f32>(world_at(src, d), 1.0)).w;
}

fn luminance(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// Reflet sans ses points isolés : un rayon tombé par chance sur une lampe fait une tache que la
// moyenne met longtemps à effacer. Ce que ce point a de trop est partagé entre les neuf pixels
// autour de lui, sans rien perdre ; dans une image unique, que rien ne vient moyenner, il est
// coupé. Un reflet net garde ses points, qui sont vrais.
fn without_specks(refl: vec4<f32>, near: Nine) -> vec4<f32> {
    // Deux points voisins peuvent aussi être dus au hasard : la troisième luminance fait la limite.
    let top = near.top;
    let kept = refl.rgb * min(1.0, top.z / max(luminance(refl.rgb), 1e-6));
    if (params.size.w & 2u) != 0u {
        return vec4<f32>(kept, refl.a);
    }
    let excess = near.brightest * (1.0 - top.y / max(top.x, 1e-6)) / 9.0;
    let own = refl.rgb * min(1.0, top.y / max(luminance(refl.rgb), 1e-6));
    return vec4<f32>(own + excess, refl.a);
}

// Ce que montrent les neuf pixels autour d'un reflet, lus une seule fois.
struct Nine {
    // Le plus fort, sa luminance et celles des deux suivants.
    brightest: vec3<f32>,
    top: vec3<f32>,
    // Somme, somme des carrés et nombre de ceux qui ont un reflet.
    sum: vec4<f32>,
    squares: vec4<f32>,
    total: f32,
};

fn nine_around(p: vec2<i32>) -> Nine {
    var out: Nine;
    for (var k = 0; k < 9; k++) {
        let o = p + vec2<i32>(k % 3 - 1, k / 3 - 1);
        let q = clamp(o, vec2<i32>(0), vec2<i32>(params.size.xy) - 1);
        let c = textureLoad(refl_in, q, 0);
        let l = luminance(c.rgb);
        if l > out.top.x {
            out.top = vec3<f32>(l, out.top.xy);
            out.brightest = c.rgb;
        } else if l > out.top.y {
            out.top = vec3<f32>(out.top.x, l, out.top.y);
        } else {
            out.top.z = max(out.top.z, l);
        }
        if all(q == o) && c.a > 0.0 {
            out.sum += c;
            out.squares += c * c;
            out.total += 1.0;
        }
    }
    return out;
}

// Pas de la passe réservée aux pixels tout juste découverts.
const WIDEST_STEP: u32 = 16u;

//#smooth
// Rugosité au-delà de laquelle un reflet suit la surface.
const MIRROR_END: f32 = 0.4;

// Déplacement à l'écran d'un point, de `past` à l'image précédente à `now`. Nul quand rien ne
// bouge : relire l'historique entre deux pixels, image après image, le rendrait flou.
fn shift(now: vec3<f32>, past: vec3<f32>) -> vec2<f32> {
    let a = params.steady_view_proj * vec4<f32>(now, 1.0);
    let b = params.prev_view_proj * vec4<f32>(past, 1.0);
    let moved = b.xy / max(b.w, 1e-4) - a.xy / max(a.w, 1e-4);
    return vec2<f32>(moved.x, -moved.y) * 0.5;
}

// Chemin parcouru par le point `world` d'un objet depuis l'image précédente (m).
// `moved` : sa vitesse à l'écran (uv) et en profondeur (m).
fn travel(world: vec3<f32>, moved: vec3<f32>) -> vec3<f32> {
    if all(moved == vec3<f32>(0.0)) || params.prev_camera.w < 0.5 {
        return vec3<f32>(0.0);
    }
    let still = params.prev_view_proj * vec4<f32>(world, 1.0);
    let ndc = still.xy / max(still.w, 1e-4) - vec2<f32>(moved.x, -moved.y) * 2.0;
    let far = params.inv_prev_view_proj * vec4<f32>(ndc, 0.5, 1.0);
    let ray = far.xyz / far.w - params.prev_camera.xyz;
    let depth = (params.prev_view_proj * vec4<f32>(far.xyz / far.w, 1.0)).w;
    return world - params.prev_camera.xyz - ray * (still.w - moved.z) / max(depth, 1e-4);
}

// Normale sur deux nombres (projection octaédrique).
fn fold(n: vec3<f32>) -> vec2<f32> {
    let p = n.xy / (abs(n.x) + abs(n.y) + abs(n.z));
    let turned = (1.0 - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    return select(p, turned, n.z < 0.0);
}

fn unfold(p: vec2<f32>) -> vec3<f32> {
    var n = vec3<f32>(p, 1.0 - abs(p.x) - abs(p.y));
    let t = max(-n.z, 0.0);
    n.x -= select(-t, t, n.x >= 0.0);
    n.y -= select(-t, t, n.y >= 0.0);
    return normalize(n);
}

// Vrai pour un pixel que cette passe laisse à l'autre résolution.
fn left_out(src: vec2<i32>) -> bool {
    let surface = textureLoad(normal_tex, src, 0);
    return params.full.w != 0u && !shows_detail(surface.xyz, surface.w);
}

// Reflets nets seuls : ni rebonds ni occlusion à suivre, donc rien à en lire ni à en écrire.
override SHARP_ONLY: bool = false;

fn with_bounce() -> bool {
    return !SHARP_ONLY && (params.size.w & 4u) != 0u;
}

struct Past {
    // Part des quatre voisins encore valables (0 : rien à garder).
    weight: f32,
    // Part de l'endroit qui était dans l'image d'avant.
    inside: f32,
    count: f32,
    z: f32,
    refl: vec4<f32>,
    // Part des voisins qui ont un reflet.
    refl_weight: f32,
    ao: vec2<f32>,
    bounce: vec4<f32>,
};

// Historique vu en `uv`, sur la même surface : normale proche, profondeur `z`.
fn recall(uv: vec2<f32>, n: vec3<f32>, z: f32) -> Past {
    var out: Past;
    out.z = z;
    out.inside = 1.0;
    let size = vec2<i32>(params.size.xy);
    // Le texel q a été tracé au pixel q × facteur du G-buffer.
    let at = (uv * vec2<f32>(params.full.xy) - 0.5) / f32(params.size.z);
    let base = vec2<i32>(floor(at));
    let f = at - floor(at);
    for (var k = 0; k < 4; k++) {
        let o = vec2<i32>(k & 1, k >> 1u);
        let q = base + o;
        let w = select(1.0 - f.x, f.x, o.x == 1) * select(1.0 - f.y, f.y, o.y == 1);
        if any(q < vec2<i32>(0)) || any(q >= size) {
            out.inside -= w;
            continue;
        }
        let m = textureLoad(meta_hist, q, 0);
        if m.y <= 0.0 || abs(m.x - z) > 0.03 * z + 0.02 || dot(unfold(m.zw), n) < 0.85 {
            continue;
        }
        out.weight += w;
        out.count += w * m.y;
        let refl = textureLoad(refl_hist, q, 0);
        out.refl_weight += select(0.0, w, refl.a > 0.0);
        out.refl += w * refl;
        out.ao += w * textureLoad(ao_hist, q, 0).rg;
        if with_bounce() {
            out.bounce += w * textureLoad(bounce_hist, q, 0);
        }
    }
    if out.weight < 0.01 {
        out.weight = 0.0;
        return out;
    }
    out.count /= out.weight;
    out.refl /= max(out.refl_weight, 1e-6);
    out.ao /= out.weight;
    out.bounce /= max(out.bounce.a, 1e-6);
    return out;
}

// Point de la surface vu par un pixel du G-buffer, et sa normale.
struct Spot {
    world: vec3<f32>,
    n: vec3<f32>,
    valid: bool,
};

fn spot(src: vec2<i32>, z: f32) -> Spot {
    var out: Spot;
    if any(src < vec2<i32>(0)) || any(src >= vec2<i32>(params.full.xy)) {
        return out;
    }
    let d = textureLoad(depth_tex, src, 0).r;
    if d >= 1.0 {
        return out;
    }
    out.world = world_at(src, d);
    out.n = normalize(textureLoad(normal_tex, src, 0).xyz);
    out.valid = abs((params.view_proj * vec4<f32>(out.world, 1.0)).w - z) < 0.03 * z + 0.02;
    return out;
}

// Écart entre la direction que `s` reflétait à l'image précédente et celle du point `seen`.
fn miss(s: Spot, step: vec3<f32>, seen: vec3<f32>) -> vec3<f32> {
    let past = s.world - step;
    let r = reflect(normalize(past - params.prev_camera.xyz), s.n);
    return r - normalize(seen - past);
}

// Pas (px du G-buffer) des différences qui mesurent la courbure.
const BEND_STEP: i32 = 3;
// Glissement maximal du reflet sur sa surface en une image (px).
const SLIDE_MAX: f32 = 64.0;

// Essais de Newton : un objet rapide fait glisser son reflet de plusieurs pixels par image.
const SLIDE_TRIES: i32 = 3;

// Images gardées quand un reflet glisse d'un pixel ou plus par image.
const SLIDING_FRAMES: f32 = 6.0;

struct Slide {
    // Déplacement (px du G-buffer) et point de la surface à cet endroit.
    by: vec2<f32>,
    there: vec3<f32>,
    valid: bool,
};

// Le même endroit sur un miroir plat et immobile, sans rien chercher : le point vu y a une image,
// de l'autre côté du plan, que l'image précédente montrait là où son regard perçait le miroir.
fn slide_flat(src: vec2<i32>, here: Spot, seen: vec3<f32>) -> Slide {
    var out: Slide;
    let eye = params.prev_camera.xyz;
    let high = dot(eye - here.world, here.n);
    let deep = dot(seen - here.world, here.n);
    if high <= 1e-4 || deep <= 1e-4 {
        return out;
    }
    out.there = mix(eye, seen - 2.0 * deep * here.n, high / (high + deep));
    let clip = params.view_proj * vec4<f32>(out.there, 1.0);
    let uv = vec2<f32>(0.5, -0.5) * clip.xy / max(clip.w, 1e-4) + 0.5;
    out.by = uv * vec2<f32>(params.full.xy) - 0.5 - vec2<f32>(src);
    out.valid = clip.w > 0.0 && length(out.by) <= SLIDE_MAX;
    return out;
}

// Vrai si la surface est plate autour du pixel, à `BEND_STEP` pixels de chaque côté.
fn is_flat(src: vec2<i32>, n: vec3<f32>) -> bool {
    var least = 1.0;
    for (var k = 0; k < 4; k++) {
        let o = select(vec2<i32>(0, BEND_STEP), vec2<i32>(BEND_STEP, 0), k < 2) * (1 - 2 * (k & 1));
        let q = clamp(src + o, vec2<i32>(0), vec2<i32>(params.full.xy) - 1);
        least = min(least, dot(textureLoad(normal_tex, q, 0).xyz, n));
    }
    return least > 0.99999;
}

// Glissement d'un reflet sur sa surface : l'endroit qui montrait le point `seen` à l'image
// précédente, vu du pixel actuel. Des pas de Newton sur les positions et les normales voisines
// tiennent compte de la courbure, du mouvement de l'objet et de celui de la caméra.
fn slide(src: vec2<i32>, here: Spot, z: f32, step: vec3<f32>, seen: vec3<f32>) -> Slide {
    var out: Slide;
    out.there = here.world;
    var at = src;
    var spot_here = here;
    for (var i = 0; i < SLIDE_TRIES; i++) {
        let e = miss(spot_here, step, seen);
        var turn: mat2x3<f32>;
        var slope: mat2x3<f32>;
        for (var axis = 0; axis < 2; axis++) {
            let o = select(vec2<i32>(0, BEND_STEP), vec2<i32>(BEND_STEP, 0), axis == 0);
            let a = spot(at + o, z);
            let b = spot(at - o, z);
            if !a.valid && !b.valid {
                return out;
            }
            var hi = spot_here;
            var lo = spot_here;
            var span = 0.0;
            if a.valid {
                hi = a;
                span += f32(BEND_STEP);
            }
            if b.valid {
                lo = b;
                span += f32(BEND_STEP);
            }
            let grade = (miss(hi, step, seen) - miss(lo, step, seen)) / span;
            let rise = (hi.world - lo.world) / span;
            if axis == 0 {
                turn[0] = grade;
                slope[0] = rise;
            } else {
                turn[1] = grade;
                slope[1] = rise;
            }
        }
        let xx = dot(turn[0], turn[0]);
        let xy = dot(turn[0], turn[1]);
        let yy = dot(turn[1], turn[1]);
        let det = xx * yy - xy * xy;
        if det <= 1e-4 * xx * yy || det <= 0.0 {
            return out;
        }
        let rhs = -vec2<f32>(dot(turn[0], e), dot(turn[1], e));
        let go = vec2<f32>(yy * rhs.x - xy * rhs.y, xx * rhs.y - xy * rhs.x) / det;
        let by = vec2<f32>(at - src) + go;
        if length(by) > SLIDE_MAX {
            return out;
        }
        out.by = by;
        out.there = spot_here.world + slope * go;
        out.valid = true;
        // Assez près pour que la surface soit droite jusque-là.
        if length(go) < 1.0 {
            break;
        }
        let next = src + vec2<i32>(round(by));
        let landed = spot(next, z);
        if !landed.valid {
            break;
        }
        at = next;
        spot_here = landed;
    }
    return out;
}

// Écarts types gardés autour de la moyenne des reflets voisins.
const CLIP_SPREAD: f32 = 1.25;

// Historique ramené parmi les reflets que l'image actuelle montre autour du pixel : un reflet peut
// changer sans que rien ne glisse, par exemple l'ombre de l'objet lui-même.
fn clip(near: Nine, past: vec4<f32>) -> vec4<f32> {
    let total = max(near.total, 1.0);
    let mean = near.sum / total;
    let spread = CLIP_SPREAD * sqrt(max(near.squares / total - mean * mean, vec4<f32>(0.0)));
    return clamp(past, mean - spread, mean + spread);
}

fn store_bounce(p: vec2<i32>, bounce: vec4<f32>) {
    if !SHARP_ONLY {
        textureStore(bounce_out, p, bounce);
    }
}

@compute @workgroup_size(8, 8)
fn cs_temporal(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.size.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let p = vec2<i32>(id.xy);
    let ao = textureLoad(ao_in, p, 0).rg;
    var bounce = vec4<f32>(0.0);
    if !SHARP_ONLY {
        bounce = textureLoad(bounce_in, p, 0);
    }
    let src = source_pixel(p);
    let d = textureLoad(depth_tex, src, 0).r;
    if d >= 1.0 || left_out(src) {
        textureStore(refl_out, p, textureLoad(refl_in, p, 0));
        textureStore(ao_out, p, vec4<f32>(ao, 0.0, 0.0));
        textureStore(meta_out, p, vec4<f32>(-1.0, 0.0, 0.0, 0.0));
        store_bounce(p, bounce);
        return;
    }
    let world = world_at(src, d);
    let z = (params.view_proj * vec4<f32>(world, 1.0)).w;
    let nr = textureLoad(normal_tex, src, 0);
    let n = normalize(nr.xyz);
    var refl = textureLoad(refl_in, p, 0);
    let rough = nr.w >= 0.05;
    var near: Nine;
    if rough {
        near = nine_around(p);
        refl = without_specks(refl, near);
    }
    var count = 1.0;
    var out_refl = refl;
    var out_ao = ao;
    if (params.size.w & 1u) == 0u {
        var moved = vec3<f32>(0.0);
        if params.full.z != 0u {
            moved = textureLoad(velocity_tex, src, 0).xyz;
        }
        let uv = (vec2<f32>(src) + 0.5) / vec2<f32>(params.full.xy);
        let step = travel(world, moved);
        let past_uv = uv + shift(world, world) - moved.xy;
        // Même surface qu'à l'image précédente (profondeur et normale cohérentes) : on accumule.
        let past = recall(past_uv, n, (params.prev_view_proj * vec4<f32>(world, 1.0)).w - moved.z);
        if past.weight > 0.0 {
            // Ce qui entre dans l'image n'a pas de passé : le bord de l'image d'avant, recopié à
            // chaque pas, s'étirait vers l'intérieur.
            count = past.count * past.inside + 1.0;
            out_ao.r = mix(past.ao.r, ao.r, 1.0 / min(count, params.tune.z));
            if bounce.a > 0.0 && past.bounce.a > 0.0 {
                bounce = mix(past.bounce, bounce, 1.0 / min(count, params.tune.z));
            }
            out_ao.g = select(past.ao.g, select(mix(past.ao.g, ao.g, 0.2), ao.g, past.ao.g <= 0.0), ao.g > 0.0);
            // Reflet net : l'historique est là où la surface montrait le même point.
            var seen = past;
            var most = params.tune.y;
            if nr.w < MIRROR_END && out_ao.g > 0.0 && params.prev_camera.w > 0.5 {
                let far = select(out_ao.g, ao.g, ao.g > 0.0);
                let point = world + reflect(normalize(world - params.camera.xyz), n) * far;
                let here = Spot(world, n, true);
                var slid: Slide;
                if all(step == vec3<f32>(0.0)) && is_flat(src, n) {
                    slid = slide_flat(src, here, point);
                } else {
                    slid = slide(src, here, z, step, point);
                }
                if slid.valid {
                    let keep = 1.0 - smoothstep(0.3, MIRROR_END, nr.w);
                    let there = mix(world, slid.there, keep);
                    let from_uv = uv + slid.by * keep / vec2<f32>(params.full.xy) + shift(there, there - step);
                    seen = recall(from_uv, n, (params.prev_view_proj * vec4<f32>(there - step, 1.0)).w);
                    let slipped = length((from_uv - uv) * vec2<f32>(params.full.xy)) + length(step);
                    if slipped > 0.05 && refl.a > 0.0 {
                        if !rough {
                            near = nine_around(p);
                        }
                        seen.refl = clip(near, seen.refl);
                        // Relire entre deux pixels à chaque image étale un peu le détail.
                        most = mix(most, min(most, SLIDING_FRAMES), min(slipped, 1.0));
                    }
                }
            }
            if seen.refl_weight > 0.01 && refl.a > 0.0 {
                out_refl = mix(seen.refl, refl, 1.0 / min(past.count * seen.inside + 1.0, most));
            }
        }
    }
    textureStore(refl_out, p, out_refl);
    textureStore(ao_out, p, vec4<f32>(out_ao, 0.0, 0.0));
    textureStore(meta_out, p, vec4<f32>(z, min(count, 255.0), fold(n)));
    store_bounce(p, bounce);
}

@compute @workgroup_size(8, 8)
fn cs_atrous(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<i32>(params.size.xy);
    let p = vec2<i32>(id.xy);
    if p.x >= size.x || p.y >= size.y {
        return;
    }
    let center_refl = textureLoad(refl_in, p, 0);
    let center_ao = textureLoad(ao_in, p, 0).rg;
    var center_bounce = vec4<f32>(0.0);
    if !SHARP_ONLY {
        center_bounce = textureLoad(bounce_in, p, 0);
    }
    // La reprise a déjà rangé la profondeur, négative sans reflet à suivre.
    var z: f32;
    var skip: bool;
    if SHARP_ONLY {
        z = textureLoad(meta_hist, p, 0).x;
        skip = z < 0.0;
    } else {
        z = view_depth(p);
        skip = z < 0.0 || left_out(source_pixel(p));
    }
    if skip {
        textureStore(refl_out, p, center_refl);
        textureStore(ao_out, p, vec4<f32>(center_ao, 0.0, 0.0));
        store_bounce(p, center_bounce);
        return;
    }
    // Dernière passe, très large : elle ne sert qu'aux rebonds des pixels tout juste découverts (bord
    // de l'image, objet qui s'écarte), qui n'ont encore que quelques rayons.
    var fresh = 1.0;
    let widest = u32(params.tune.x) >= WIDEST_STEP;
    if widest {
        fresh = 1.0 - smoothstep(4.0, 16.0, textureLoad(meta_hist, p, 0).y);
        if fresh <= 0.0 {
            textureStore(refl_out, p, center_refl);
            textureStore(ao_out, p, vec4<f32>(center_ao, 0.0, 0.0));
            store_bounce(p, center_bounce);
            return;
        }
    }
    let nr = textureLoad(normal_tex, source_pixel(p), 0);
    let n = normalize(nr.xyz);
    let world = world_at(source_pixel(p), textureLoad(depth_tex, source_pixel(p), 0).r);
    let path = params.tune.w > 0.5;
    let step = i32(params.tune.x);
    // Un reflet se lisse sur la tache que la rugosité étale à l'écran, d'autant plus petite que le
    // point reflété est près de la surface ; un miroir reste net.
    let alpha = nr.w * nr.w;
    let away = distance(world, params.camera.xyz);
    let lobe = alpha * center_ao.g / max(center_ao.g + away, 1e-3) / params.camera.w;
    let refl_spread = select(clamp(0.5 * lobe / params.tune.x, 0.0, 1.0), 1.0, path);
    // Reflets seuls, et tache plus petite que le pas : les voisins ne diraient rien.
    if params.full.w != 0u && !path && refl_spread < 0.02 {
        textureStore(refl_out, p, center_refl);
        textureStore(ao_out, p, vec4<f32>(center_ao, 0.0, 0.0));
        store_bounce(p, center_bounce);
        return;
    }
    // Surface courbe : un voisin tourné de plus que cette tache voit autre chose.
    let turn = 1.25 * alpha + 0.02;
    let kernel = array<f32, 3>(0.25, 0.5, 0.25);
    var sum_refl = vec4<f32>(0.0);
    var sum_ao = vec2<f32>(0.0);
    var w_refl = 0.0;
    var w_ao = 0.0;
    var sum_bounce = vec4<f32>(0.0);
    for (var j = -1; j <= 1; j++) {
        for (var i = -1; i <= 1; i++) {
            let q = clamp(p + vec2<i32>(i, j) * step, vec2<i32>(0), size - vec2<i32>(1));
            // La passe précédente a rangé la profondeur et la normale de chaque pixel suivi.
            var zq: f32;
            var nq: vec3<f32>;
            if path {
                zq = view_depth(q);
                nq = normalize(textureLoad(normal_tex, source_pixel(q), 0).xyz);
            } else {
                let kept = textureLoad(meta_hist, q, 0);
                zq = kept.x;
                nq = unfold(kept.zw);
            }
            if zq < 0.0 {
                continue;
            }
            let k = kernel[i + 1] * kernel[j + 1];
            let wd = exp(-abs(zq - z) / (0.02 * z + 0.02));
            let wn = pow(max(dot(n, nq), 0.0), 32.0);
            let w = k * wd * wn;
            let center = i == 0 && j == 0;
            let bent = select(exp(-2.0 * max(1.0 - dot(n, nq), 0.0) / (turn * turn)), 1.0, path);
            let refl = textureLoad(refl_in, q, 0);
            // Un voisin sans reflet n'a rien à dire.
            let wr = select(w * refl_spread * bent * select(0.0, 1.0, path || refl.a > 0.0), k, center);
            sum_refl += refl * wr;
            w_refl += wr;
            sum_ao += textureLoad(ao_in, q, 0).rg * select(w, k, center);
            w_ao += select(w, k, center);
            if with_bounce() {
                sum_bounce += textureLoad(bounce_in, q, 0) * k * wn * same_plane(world, n, z, q);
            }
        }
    }
    textureStore(refl_out, p, select(sum_refl / max(w_refl, 1e-5), center_refl, widest));
    textureStore(ao_out, p, vec4<f32>(select(sum_ao / max(w_ao, 1e-5), center_ao, widest), 0.0, 0.0));
    // Un voisin sans rebond connu n'a rien à dire (couleur et poids nuls).
    let known = select(0.0, 1.0, center_bounce.a > 0.0);
    store_bounce(p, mix(center_bounce, known * sum_bounce / max(sum_bounce.a, 1e-5), fresh));
}

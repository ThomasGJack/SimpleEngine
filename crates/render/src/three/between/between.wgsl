// Image créée entre deux vraies : chaque surface est placée à mi-chemin entre ses deux positions.
//
// 1. `cs_field` garde de chaque image la distance et la vitesse propre de chaque pixel.
// 2. `cs_splat_now` et `cs_splat_past` envoient chaque pixel d'une vraie image là où sa surface se
//    trouve au milieu ; quand deux surfaces arrivent au même endroit, la plus proche gagne.
// 3. `fs_between` relit cette carte et prend la couleur dans les deux vraies images, aux endroits
//    exacts ; une surface que l'une des deux cache n'est prise que dans l'autre.

struct Params {
    // Point de l'écran (NDC) de la dernière image → le même point du décor dans celle d'avant.
    now_to_past: mat4x4<f32>,
    past_to_now: mat4x4<f32>,
    // P[2][2] et P[3][2] de la dernière image, puis de celle d'avant.
    proj: vec4<f32>,
    // Taille des cartes : l, h, 1/l, 1/h.
    size: vec4<f32>,
    // x : des objets bougent dans la dernière image ; yz : taille de sortie.
    options: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;

// Carte d'une image : xy vitesse propre (UV), z écart de distance propre (m), w distance (m).
@group(0) @binding(1) var depth_tex: texture_2d<f32>;
@group(0) @binding(2) var velocity_tex: texture_2d<f32>;
@group(0) @binding(3) var field_out: texture_storage_2d<rgba16float, write>;

// Le plus loin que gardent des demi-nombres.
const FAR: f32 = 60000.0;
// Plus grand déplacement d'un pixel jusqu'au milieu, en points de la carte.
const REACH: i32 = 255;
const KEYS: f32 = 16382.0;

@compute @workgroup_size(8, 8)
fn cs_field(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = vec2<u32>(params.size.xy);
    if any(id.xy >= size) {
        return;
    }
    let depth = textureLoad(depth_tex, vec2<i32>(id.xy), 0).r;
    let distance = params.proj.y / (depth + params.proj.x);
    var own = vec3<f32>(0.0);
    if params.options.x > 0.5 {
        own = textureLoad(velocity_tex, vec2<i32>(id.xy), 0).xyz;
    }
    let reached = select(FAR, clamp(distance, 0.0, FAR), distance > 0.0);
    textureStore(field_out, vec2<i32>(id.xy), vec4<f32>(own, reached));
}

@group(0) @binding(4) var field_tex: texture_2d<f32>;
@group(0) @binding(5) var<storage, read_write> landed: array<atomic<u32>>;

struct Place {
    uv: vec2<f32>,
    distance: f32,
};

fn through(m: mat4x4<f32>, proj: vec2<f32>, uv: vec2<f32>, distance: f32) -> Place {
    let depth = proj.y / max(distance, 1e-4) - proj.x;
    let c = m * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = max(c.w, 1e-6);
    return Place(vec2<f32>(c.x / w * 0.5 + 0.5, 0.5 - c.y / w * 0.5), c.w * distance);
}

// Où était, dans l'image d'avant, la surface vue en `uv` dans la dernière.
fn before(uv: vec2<f32>, field: vec4<f32>) -> Place {
    let p = through(params.now_to_past, params.proj.xy, uv, field.w);
    return Place(p.uv - field.xy, p.distance - field.z);
}

// Où est, dans la dernière image, la surface vue en `uv` dans celle d'avant, si elle a gardé sa
// vitesse.
fn after(uv: vec2<f32>, field: vec4<f32>) -> Place {
    let p = through(params.past_to_now, params.proj.zw, uv, field.w);
    return Place(p.uv + field.xy, p.distance + field.z);
}

fn nearness(distance: f32) -> u32 {
    // De 1 cm à 60 km ; 1 au plus loin, jamais 0 (place vide).
    let t = clamp((log2(FAR) - log2(max(distance, 0.01))) / (log2(FAR) - log2(0.01)), 0.0, 1.0);
    return u32(t * KEYS) + 1u;
}

fn splat(texel: vec2<i32>, middle: vec2<f32>, distance: f32) {
    let size = vec2<i32>(params.size.xy);
    let at = middle * params.size.xy - 0.5;
    // Jusqu'à quatre places : une surface qui s'approche s'étale sans laisser de fentes.
    let low = vec2<i32>(floor(at + 0.05));
    let high = vec2<i32>(ceil(at - 0.05));
    let key = nearness(distance) << 18u;
    for (var y = low.y; y <= high.y; y++) {
        for (var x = low.x; x <= high.x; x++) {
            let to = vec2<i32>(x, y);
            let back = texel - to;
            if any(to < vec2<i32>(0)) || any(to >= size) || any(abs(back) > vec2<i32>(REACH)) {
                continue;
            }
            let code = key | (u32(back.x + 256) << 9u) | u32(back.y + 256);
            atomicMax(&landed[to.y * size.x + to.x], code);
        }
    }
}

@compute @workgroup_size(8, 8)
fn cs_splat_now(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= vec2<u32>(params.size.xy)) {
        return;
    }
    let texel = vec2<i32>(id.xy);
    let uv = (vec2<f32>(id.xy) + 0.5) * params.size.zw;
    let field = textureLoad(field_tex, texel, 0);
    let past = before(uv, field);
    if past.distance > 0.0 {
        splat(texel, 0.5 * (uv + past.uv), 0.5 * (field.w + past.distance));
    }
}

@compute @workgroup_size(8, 8)
fn cs_splat_past(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= vec2<u32>(params.size.xy)) {
        return;
    }
    let texel = vec2<i32>(id.xy);
    let uv = (vec2<f32>(id.xy) + 0.5) * params.size.zw;
    let field = textureLoad(field_tex, texel, 0);
    let now = after(uv, field);
    if now.distance > 0.0 {
        splat(texel, 0.5 * (uv + now.uv), 0.5 * (field.w + now.distance));
    }
}

@group(1) @binding(0) var color_sampler: sampler;
@group(1) @binding(1) var past_color: texture_2d<f32>;
@group(1) @binding(2) var now_color: texture_2d<f32>;
@group(1) @binding(3) var past_field: texture_2d<f32>;
@group(1) @binding(4) var now_field: texture_2d<f32>;
@group(1) @binding(5) var<storage, read> from_now: array<u32>;
@group(1) @binding(6) var<storage, read> from_past: array<u32>;

struct FsIn {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_full(@builtin(vertex_index) i: u32) -> FsIn {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return FsIn(vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0), vec2<f32>(p.x, 1.0 - p.y));
}

// Une surface au milieu : où la lire dans chaque vraie image, et si on l'y voit.
struct Found {
    past: vec2<f32>,
    now: vec2<f32>,
    distance: f32,
    in_past: f32,
    in_now: f32,
    valid: bool,
};

fn inside(uv: vec2<f32>) -> bool {
    return all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0));
}

// Confiance dans la couleur lue en `uv` pour une surface à `distance` : 0 si elle n'y est pas
// visible, faible au ras d'un objet plus proche, dont le bord lissé a déjà teinté ce pixel.
fn trust(field: texture_2d<f32>, uv: vec2<f32>, distance: f32) -> f32 {
    if !inside(uv) {
        return 0.0;
    }
    let size = vec2<i32>(params.size.xy);
    let here = vec2<i32>(floor(uv * params.size.xy));
    let margin = 0.05 + 0.03 * distance;
    var best = 1e9;
    var nearest = FAR;
    for (var i = 0; i < 9; i++) {
        let t = clamp(here + vec2<i32>(i % 3, i / 3) - 1, vec2<i32>(0), size - vec2<i32>(1));
        let d = textureLoad(field, t, 0).w;
        best = min(best, abs(d - distance));
        nearest = min(nearest, d);
    }
    if best > margin {
        return 0.0;
    }
    return select(1.0, 0.02, nearest < distance - margin);
}

fn read_now(place: vec2<i32>, uv: vec2<f32>) -> Found {
    let size = vec2<i32>(params.size.xy);
    let code = from_now[place.y * size.x + place.x];
    if code == 0u {
        return Found(uv, uv, FAR, 0.0, 0.0, false);
    }
    let texel = place + vec2<i32>(i32((code >> 9u) & 511u), i32(code & 511u)) - 256;
    let field = textureLoad(now_field, texel, 0);
    let there = (vec2<f32>(texel) + 0.5) * params.size.zw;
    let past = before(there, field);
    let half = 0.5 * (there - past.uv);
    return Found(
        uv - half, uv + half, 0.5 * (field.w + past.distance),
        trust(past_field, uv - half, past.distance),
        trust(now_field, uv + half, field.w),
        true,
    );
}

fn read_past(place: vec2<i32>, uv: vec2<f32>) -> Found {
    let size = vec2<i32>(params.size.xy);
    let code = from_past[place.y * size.x + place.x];
    if code == 0u {
        return Found(uv, uv, FAR, 0.0, 0.0, false);
    }
    let texel = place + vec2<i32>(i32((code >> 9u) & 511u), i32(code & 511u)) - 256;
    let field = textureLoad(past_field, texel, 0);
    let there = (vec2<f32>(texel) + 0.5) * params.size.zw;
    let now = after(there, field);
    let half = 0.5 * (now.uv - there);
    return Found(
        uv - half, uv + half, 0.5 * (field.w + now.distance),
        trust(past_field, uv - half, field.w),
        trust(now_field, uv + half, now.distance),
        true,
    );
}

// Lecture bicubique (Catmull-Rom en neuf lectures filtrées) : une lecture entre deux pixels ne
// floute pas l'image.
fn sharp(tex: texture_2d<f32>, uv: vec2<f32>) -> vec3<f32> {
    let size = params.options.yz;
    let at = uv * size;
    let center = floor(at - 0.5) + 0.5;
    let f = at - center;
    if all(abs(f) < vec2<f32>(0.01)) {
        return textureSampleLevel(tex, color_sampler, center / size, 0.0).rgb;
    }
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let a = (center - 1.0) / size;
    let b = (center + w2 / w12) / size;
    let c = (center + 2.0) / size;
    var sum = textureSampleLevel(tex, color_sampler, b, 0.0).rgb * (w12.x * w12.y);
    sum += textureSampleLevel(tex, color_sampler, vec2<f32>(b.x, a.y), 0.0).rgb * (w12.x * w0.y);
    sum += textureSampleLevel(tex, color_sampler, vec2<f32>(b.x, c.y), 0.0).rgb * (w12.x * w3.y);
    sum += textureSampleLevel(tex, color_sampler, vec2<f32>(a.x, b.y), 0.0).rgb * (w0.x * w12.y);
    sum += textureSampleLevel(tex, color_sampler, vec2<f32>(c.x, b.y), 0.0).rgb * (w3.x * w12.y);
    let corners = w12.x * w12.y + w12.x * (w0.y + w3.y) + w12.y * (w0.x + w3.x);
    return max(sum / corners, vec3<f32>(0.0));
}

@fragment
fn fs_between(in: FsIn) -> @location(0) vec4<f32> {
    let size = vec2<i32>(params.size.xy);
    let place = clamp(vec2<i32>(in.uv * params.size.xy), vec2<i32>(0), size - vec2<i32>(1));
    let a = read_now(place, in.uv);
    let b = read_past(place, in.uv);
    var best = a;
    var known = a.valid && a.in_now + a.in_past > 0.0;
    // Surface vue seulement avant, ou placée devant par l'image d'avant et bien présente dans les
    // deux.
    let closer = b.valid && b.in_past * b.in_now > 0.0 && b.distance < a.distance * 0.97 - 0.05;
    if b.valid && b.in_past > 0.0 && (!known || closer) {
        best = b;
        known = true;
    }
    if !known {
        // Rien n'arrive ici : le décor d'à côté, le plus loin, continue dans le trou.
        var farthest = -1.0;
        for (var ring = 1; ring <= 4 && !known; ring++) {
            for (var i = 0; i < 8; i++) {
                let side = vec2<i32>(vec2<f32>(
                    round(cos(f32(i) * 0.785398)), round(sin(f32(i) * 0.785398)))) * ring;
                let near = clamp(place + side, vec2<i32>(0), size - vec2<i32>(1));
                let c = read_now(near, in.uv);
                if c.valid && c.in_now + c.in_past > 0.0 && c.distance > farthest {
                    farthest = c.distance;
                    best = c;
                    known = true;
                }
            }
        }
    }
    if !known {
        best = Found(in.uv, in.uv, FAR, 1.0, 1.0, true);
    }
    let weight = best.in_now / (best.in_now + best.in_past);
    if weight > 0.97 {
        return vec4<f32>(sharp(now_color, best.now), 1.0);
    }
    if weight < 0.03 {
        return vec4<f32>(sharp(past_color, best.past), 1.0);
    }
    let color = mix(sharp(past_color, best.past), sharp(now_color, best.now), weight);
    return vec4<f32>(color, 1.0);
}

// Copie de la vraie image vers l'écran.
@fragment
fn fs_copy(in: FsIn) -> @location(0) vec4<f32> {
    return textureLoad(now_color, vec2<i32>(in.pos.xy), 0);
}

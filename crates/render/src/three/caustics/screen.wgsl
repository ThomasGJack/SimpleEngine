// Phase 212 — caustiques à l'écran : photons rangés par pixel, moyenne avec les images précédentes,
// lissage le long de la surface, puis ajout à l'image.

struct Screen {
    inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    // xyz : caméra ; w : part de l'image courante dans la moyenne.
    camera: vec4<f32>,
    // xyz : caméra précédente ; w : 1 si elle est connue.
    prev_camera: vec4<f32>,
    // Largeur, hauteur, unités par unité de lumière (nombre à virgule).
    size: vec4<u32>,
    // Étendues d'eau, deux lignes chacune : centre de la surface et rayon du lissage sous elle (m, 0 :
    // aucune) ; taille, et côté d'un pixel à un mètre.
    pools: array<vec4<f32>, 8>,
};

@group(0) @binding(0) var<uniform> screen: Screen;
@group(0) @binding(1) var<storage, read> photons: array<i32>;
@group(0) @binding(2) var depth_tex: texture_2d<f32>;
@group(0) @binding(3) var light_in: texture_2d<f32>;
@group(0) @binding(4) var light_out: texture_storage_2d<rgba16float, write>;

fn place_of(p: vec2<i32>) -> vec4<f32> {
    let depth = textureLoad(depth_tex, p, 0).r;
    let uv = (vec2<f32>(p) + 0.5) / vec2<f32>(screen.size.xy);
    let q = screen.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, min(depth, 0.9999999), 1.0);
    return vec4<f32>(q.xyz / q.w, select(1.0, 0.0, depth >= 1.0));
}

// Alpha : distance de la surface à la caméra ; 0 : ciel.
@compute @workgroup_size(8, 8)
fn cs_gather(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= screen.size.xy) {
        return;
    }
    let p = vec2<i32>(id.xy);
    let here = place_of(p);
    if here.w == 0.0 {
        textureStore(light_out, p, vec4<f32>(0.0));
        return;
    }
    let at = (id.y * screen.size.x + id.x) * 3u;
    var light = vec3<f32>(vec3<i32>(photons[at], photons[at + 1u], photons[at + 2u])) / bitcast<f32>(screen.size.z);
    let t = distance(here.xyz, screen.camera.xyz);
    if screen.prev_camera.w > 0.5 {
        let clip = screen.prev_view_proj * vec4<f32>(here.xyz, 1.0);
        let old_t = distance(here.xyz, screen.prev_camera.xyz);
        if clip.w > 0.0 {
            let old = (clip.xy / clip.w * vec2<f32>(0.5, -0.5) + 0.5) * vec2<f32>(screen.size.xy) - 0.5;
            let base = vec2<i32>(floor(old));
            let f = old - floor(old);
            var sum = vec3<f32>(0.0);
            var weight = 0.0;
            for (var i = 0; i < 4; i++) {
                let o = vec2<i32>(i & 1, i >> 1u);
                let q = base + o;
                if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(screen.size.xy)) {
                    continue;
                }
                let past = textureLoad(light_in, q, 0);
                if past.a > 0.0 && abs(past.a - old_t) < 0.03 * old_t + 0.01 {
                    let g = mix(1.0 - f, f, vec2<f32>(o));
                    sum += past.rgb * g.x * g.y;
                    weight += g.x * g.y;
                }
            }
            if weight > 0.05 {
                light = mix(sum / weight, light, screen.camera.w);
            }
        }
    }
    textureStore(light_out, p, vec4<f32>(light, t));
}

// Pas du lissage ; 0 : le pas qui manque pour couvrir l'écart entre deux photons de l'eau.
override STEP: i32 = 1;

// Un photon par pixel loin de l'œil, un pour cent de près et en grande image : le lissage y est réglé en
// mètres, à peu près la largeur dont le disque du soleil étale déjà la lumière au fond.
fn missing_step(p: vec3<f32>, t: f32) -> i32 {
    for (var i = 0u; i < 8u; i += 2u) {
        let center = screen.pools[i];
        let size = screen.pools[i + 1u];
        let away = abs(p - center.xyz + vec3<f32>(0.0, size.y * 0.5, 0.0));
        if center.w > 0.0 && all(away <= size.xyz * 0.5 + 0.05) {
            let wide = center.w / max(size.w * t, 1e-6);
            // Les deux premiers passages étalent déjà de √5 pixels.
            return i32(clamp(round(sqrt(max(wide * wide - 5.0, 0.0))), 0.0, 8.0));
        }
    }
    return 0;
}

// Filtre à trous 5 × 5 qui ne traverse pas un bord : seuls comptent les pixels du même plan.
@compute @workgroup_size(8, 8)
fn cs_blur(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= screen.size.xy) {
        return;
    }
    let p = vec2<i32>(id.xy);
    let own = textureLoad(light_in, p, 0);
    if own.a <= 0.0 {
        textureStore(light_out, p, own);
        return;
    }
    let last = vec2<i32>(screen.size.xy) - 1;
    let here = place_of(p).xyz;
    var step = STEP;
    if STEP == 0 {
        step = missing_step(here, own.a);
        if step == 0 {
            textureStore(light_out, p, own);
            return;
        }
    }
    // Rien à étaler autour : inutile de chercher la surface.
    var around: array<vec4<f32>, 25>;
    var any_light = false;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = p + vec2<i32>(x, y) * step;
            if any(q < vec2<i32>(0)) || any(q > last) {
                continue;
            }
            let light = textureLoad(light_in, q, 0);
            around[(y + 2) * 5 + x + 2] = light;
            any_light = any_light || any(light.rgb != vec3<f32>(0.0));
        }
    }
    if !any_light {
        textureStore(light_out, p, own);
        return;
    }
    // Pente de la surface, du côté où elle varie le moins.
    let a = place_of(min(p + vec2<i32>(1, 0), last)).xyz - here;
    let b = here - place_of(max(p - vec2<i32>(1, 0), vec2<i32>(0))).xyz;
    let c = place_of(min(p + vec2<i32>(0, 1), last)).xyz - here;
    let d = here - place_of(max(p - vec2<i32>(0, 1), vec2<i32>(0))).xyz;
    let across = select(b, a, dot(a, a) < dot(b, b) && p.x < last.x || p.x == 0);
    let down = select(d, c, dot(c, c) < dot(d, d) && p.y < last.y || p.y == 0);
    let n = normalize(cross(across, down) + vec3<f32>(0.0, 1e-12, 0.0));
    let kernel = array<f32, 3>(0.375, 0.25, 0.0625);
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = p + vec2<i32>(x, y) * step;
            // Hors de l'image, l'alpha est resté nul.
            let light = around[(y + 2) * 5 + x + 2];
            if light.a <= 0.0 {
                continue;
            }
            let off = abs(dot(place_of(q).xyz - here, n));
            let w = kernel[abs(x)] * kernel[abs(y)] * exp(-off / (0.002 * own.a + 1e-4));
            sum += light.rgb * w;
            weight += w;
        }
    }
    textureStore(light_out, p, vec4<f32>(sum / max(weight, 1e-6), own.a));
}

@group(0) @binding(0) var shown: texture_2d<f32>;

@vertex
fn vs_add(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_add(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(max(textureLoad(shown, vec2<i32>(at.xy), 0).rgb, vec3<f32>(0.0)), 0.0);
}

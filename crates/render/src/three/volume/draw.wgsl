// Phase 123 — affichage d'un volume : marche le long du rayon, absorption de Beer-Lambert,
// émission de corps noir, lumière diffusée. Suit common.wgsl.

// Largeur d'une langue de flamme, en cellules fines.
const TONGUE_WIDTH: f32 = 2.2;
// Pas le plus court de la marche, en cellules fines.
const FINEST_STEP: f32 = 0.6;

struct ViewParams {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // xyz : œil, w : nombre de pas.
    eye: vec4<f32>,
    // xyz : direction de propagation du soleil.
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // Taille de la cible en pixels, zw : graine du tramage.
    target_size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> P: VolumeParams;
@group(0) @binding(1) var<uniform> V: ViewParams;
@group(0) @binding(2) var<uniform> planck: array<vec4<f32>, 64>;
@group(0) @binding(3) var linear_clamp: sampler;
@group(0) @binding(4) var vel_tex: texture_3d<f32>;
@group(0) @binding(5) var scal_tex: texture_3d<f32>;
@group(0) @binding(6) var light_tex: texture_3d<f32>;
@group(0) @binding(7) var<storage, read> layers: array<u32, 96>;
@group(1) @binding(0) var scene_depth: texture_2d<f32>;
// Volumes de l'image, déjà parcourus en demi-résolution.
@group(1) @binding(1) var half_tex: texture_2d<f32>;

struct VolumeOut {
    @builtin(position) clip: vec4<f32>,
    // Taille de la grille (m).
    @location(0) @interpolate(flat) size: vec3<f32>,
};

struct Bounds {
    lo: vec3<f32>,
    hi: vec3<f32>,
};

// Boîte de la tranche `k`, en parts de la grille ; vide si `hi` n'est pas au-dessus de `lo`.
fn layer(k: u32) -> Bounds {
    let i = 6u * k;
    let low = vec3<f32>(vec3<u32>(layers[i], layers[i + 1u], layers[i + 2u]));
    let high = vec3<f32>(vec3<u32>(layers[i + 3u], layers[i + 4u], layers[i + 5u]));
    return Bounds(1.0 - low / LAYER_UNITS, high / LAYER_UNITS);
}

// Boîte de tout ce qu'il y a à voir.
fn occupied() -> Bounds {
    var b = Bounds(vec3<f32>(1.0), vec3<f32>(0.0));
    for (var k = 0u; k < LAYERS; k++) {
        let l = layer(k);
        b.lo = min(b.lo, l.lo);
        b.hi = max(b.hi, l.hi);
    }
    return b;
}

@vertex
fn vs_volume(@builtin(vertex_index) vi: u32) -> VolumeOut {
    let faces = array<vec3<u32>, 6>(
        vec3<u32>(0u, 1u, 2u), vec3<u32>(1u, 0u, 2u), vec3<u32>(1u, 2u, 0u),
        vec3<u32>(2u, 1u, 0u), vec3<u32>(2u, 0u, 1u), vec3<u32>(0u, 2u, 1u),
    );
    let quad = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let face = vi / 6u;
    let q = quad[vi % 6u];
    let axes = faces[face];
    var p = vec3<f32>(0.0);
    p[axes.x] = q.x;
    p[axes.y] = q.y;
    p[axes.z] = select(0.0, 1.0, face % 2u == 0u);
    let box = occupied();
    var out: VolumeOut;
    out.size = grid_size();
    let world = P.mesh.origin_h.xyz + mix(box.lo, box.hi, p) * out.size;
    if any(box.hi <= box.lo) {
        out.clip = vec4<f32>(0.0, 0.0, -2.0, 1.0);
        return out;
    }
    out.clip = V.view_proj * vec4<f32>(world, 1.0);
    // Faces arrière au-delà du plan lointain : gardées.
    out.clip.z = min(out.clip.z, out.clip.w * 0.999999);
    return out;
}

// Fonction de phase de Henyey-Greenstein (g = 0,5 : la fumée diffuse plutôt vers l'avant).
fn phase(cos_angle: f32) -> f32 {
    let g = 0.5;
    let d = 1.0 + g * g - 2.0 * g * cos_angle;
    return (1.0 - g * g) / (TAU4 * d * sqrt(d));
}

struct Span {
    near: f32,
    far: f32,
    dir: vec3<f32>,
};

// `size` : taille de la grille (m).
fn ray_span(pixel: vec2<f32>, size: vec3<f32>, opaque: f32) -> Span {
    let ndc = vec2<f32>(
        pixel.x / V.target_size.x * 2.0 - 1.0,
        1.0 - pixel.y / V.target_size.y * 2.0,
    );
    let far = V.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let hit = V.inv_view_proj * vec4<f32>(ndc, min(opaque, 1.0), 1.0);
    var s: Span;
    s.dir = normalize(far.xyz / far.w - V.eye.xyz);
    let inv = 1.0 / select(s.dir, vec3<f32>(1e-6), abs(s.dir) < vec3<f32>(1e-6));
    // Du premier au dernier point du rayon dans une tranche occupée.
    let from_eye = P.mesh.origin_h.xyz - V.eye.xyz;
    s.near = 1e9;
    s.far = 0.0;
    for (var k = 0u; k < LAYERS; k++) {
        let l = layer(k);
        let a = (from_eye + l.lo * size) * inv;
        let b = (from_eye + l.hi * size) * inv;
        let n = min(a, b);
        let f = max(a, b);
        let enter = max(max(n.x, max(n.y, n.z)), 0.0);
        let leave = min(f.x, min(f.y, f.z));
        if l.hi.x > l.lo.x && leave > enter {
            s.near = min(s.near, enter);
            s.far = max(s.far, leave);
        }
    }
    if opaque < 1.0 {
        s.far = min(s.far, distance(hit.xyz / hit.w, V.eye.xyz));
    }
    return s;
}

struct Sample {
    extinction: f32,
    source: vec3<f32>,
    // Lumière des flammes, indépendante de ce qui l'absorbe.
    flame: vec3<f32>,
};

// Une flamme est faite de nappes plus minces qu'une cellule : la puissance calculée s'y répartit
// en langues que le gaz emporte et étire. Deux jeux de langues se relaient, chacun remis à neuf
// quand l'autre est seul visible. La moyenne reste 1 : ni la puissance ni la hauteur ne changent.
fn tongues(p: vec3<f32>, v: vec3<f32>) -> f32 {
    let h = P.mesh.origin_h.w;
    let period = 6.0 * sqrt(h / 9.81);
    let turn = (P.time.y + P.light.w) / period;
    let scale = vec3<f32>(1.0, 0.4, 1.0) / (TONGUE_WIDTH * h);
    var n = 0.0;
    for (var k = 0; k < 2; k++) {
        let clock = turn + 0.5 * f32(k);
        let age = fract(clock) - 0.5;
        let q = (p - v * age * period) * scale + (floor(clock) * 7.3 + f32(k) * 31.7);
        n += (1.0 - 2.0 * abs(age)) * (0.67 * noise(q) + 0.33 * noise(q * 2.3 + 11.1));
    }
    return 2.0 * smoothstep(0.3, 0.7, n);
}

fn volume_sample(world: vec3<f32>, cos_sun: f32) -> Sample {
    let cells = vec3<f32>(P.dims.xyz);
    let q = index_of(world - P.mesh.origin_h.xyz);
    var uvw = q / cells;
    // Côté de la cellule traversée : une vitesse déplace d'autant moins de cellules qu'elles
    // sont larges.
    let size = cells * P.mesh.origin_h.w
        * exp(P.mesh.growth.xyz * max(max(q - P.mesh.hi.xyz, P.mesh.lo.xyz - q), vec3<f32>(0.0)));
    // Entre deux pas de simulation, le gaz continue sur sa lancée.
    let v = textureSampleLevel(vel_tex, linear_clamp, uvw, 0.0).xyz;
    uvw -= v * P.light.w / size;
    var out: Sample;
    // Lumière nulle : air vide (voir `cs_light`), rien à lire de plus.
    let l = textureSampleLevel(light_tex, linear_clamp, uvw, 0.0);
    if l.r <= 0.0 {
        return out;
    }
    // La puissance des flammes est rangée avec la vitesse, un pas avant les scalaires.
    var flame = textureSampleLevel(vel_tex, linear_clamp, uvw - v * P.time.x / size, 0.0).w;
    // De loin, les langues sont plus petites qu'un pixel.
    let near = 1.0 - smoothstep(300.0, 500.0, distance(world, V.eye.xyz) / P.mesh.origin_h.w);
    if flame > 1.0 && near > 0.0 {
        flame *= mix(1.0, tongues(world - P.mesh.origin_h.xyz, v), near);
    }
    let m = medium(textureSampleLevel(scal_tex, linear_clamp, uvw, 0.0), P.look.rgb);
    // Fondu au bord de la grille (la fumée ne s'arrête pas net) ; pas au sol.
    let full = grid_size();
    let inside_p = (world - P.mesh.origin_h.xyz) / full;
    let edge = min(inside_p, 1.0 - inside_p);
    var e = min(min(edge.x, edge.z), 1.0 - inside_p.y);
    if P.misc.w < 0.5 {
        e = min(e, inside_p.y);
    }
    let fade = smoothstep(0.0, 0.1, e);
    out.extinction = m.extinction * fade;
    out.flame = flame_emission(flame) * fade;
    let tau = -log(max(l.a, 1e-6));
    let a = m.albedo * 0.5;
    // Soleil : diffusion simple dirigée, puis diffusions suivantes de plus en plus isotropes.
    let sun = V.sun_color.rgb * (l.a * phase(cos_sun)
        + (a * exp(-0.5 * tau) + a * a * exp(-0.25 * tau)) / TAU4 * step(1e-5, l.a));
    out.source = m.albedo * (l.rgb / TAU4 + sun)
        + (vec3<f32>(1.0) - m.albedo) * black_body(m.temperature) * P.look.w;
    return out;
}

fn dither(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(floor(pixel) + V.target_size.zw, vec2<f32>(0.06711056, 0.00583715))));
}

// Nombre de pas sur `length` mètres : un pas plus court que FINEST_STEP cellule n'apprend rien.
fn steps_over(length: f32, most: u32) -> u32 {
    return clamp(u32(ceil(length / (FINEST_STEP * P.mesh.origin_h.w))), 1u, most);
}

// rgb prémultiplié, a : opacité.
fn march(pixel: vec2<f32>, span: Span, from_t: f32, to_t: f32, steps: u32) -> vec4<f32> {
    let cos_sun = dot(V.sun_dir.xyz, -span.dir);
    let ds = (to_t - from_t) / f32(steps);
    let shift = dither(pixel);
    var color = vec3<f32>(0.0);
    var transmit = 1.0;
    for (var i = 0u; i < steps; i++) {
        let t = from_t + (f32(i) + shift) * ds;
        let s = volume_sample(V.eye.xyz + span.dir * t, cos_sun);
        let pass_through = exp(-s.extinction * ds);
        // Intégrale exacte d'une source constante sur le pas.
        color += transmit * (s.source * (1.0 - pass_through)
            + s.flame * select((1.0 - pass_through) / max(s.extinction, 1e-6), ds, s.extinction * ds < 1e-4));
        transmit *= pass_through;
        if transmit < 0.003 {
            transmit = 0.0;
            break;
        }
    }
    return vec4<f32>(color, 1.0 - transmit);
}

struct SceneOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
};

fn volume_color(pixel: vec2<f32>, seed: vec2<f32>, size: vec3<f32>, opaque: f32) -> vec4<f32> {
    let span = ray_span(pixel, size, opaque);
    if span.far <= span.near {
        return vec4<f32>(0.0);
    }
    return march(seed, span, span.near, span.far, steps_over(span.far - span.near, u32(V.eye.w)));
}

// Pixel de l'image dont la profondeur arrête le rayon du demi-pixel `h`.
fn stop_of(h: vec2<i32>) -> vec2<i32> {
    let last = vec2<i32>(textureDimensions(scene_depth)) - 1;
    return clamp(2 * h, vec2<i32>(0), last);
}

// Éloignement de ce que montre un pixel, le long de l'axe de la caméra.
fn depth_at(p: vec2<i32>) -> f32 {
    let ndc = (vec2<f32>(p) + 0.5) / V.target_size.xy * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0);
    return 1.0 / (V.inv_view_proj * vec4<f32>(ndc, textureLoad(scene_depth, p, 0).r, 1.0)).w;
}

// Le pixel est au bord d'un objet : les demi-pixels voisins s'arrêtent sur autre chose que lui, et
// les mélanger ferait baver la flamme sur l'objet.
fn at_edge(clip: vec2<f32>) -> bool {
    let p = vec2<i32>(clip);
    let h = (p + 1) / 2 - 1;
    let own = depth_at(p);
    var gap = 0.0;
    for (var k = 0; k < 4; k++) {
        let q = max(h + vec2<i32>(k & 1, k >> 1u), vec2<i32>(0));
        gap = max(gap, abs(depth_at(stop_of(q)) - own));
    }
    return gap > 0.03 + 0.02 * own;
}

// Un point pour quatre pixels : une flamme n'a pas de détail plus fin que ses cellules.
@fragment
fn fs_volume_half(in: VolumeOut) -> @location(0) vec4<f32> {
    let opaque = textureLoad(scene_depth, stop_of(vec2<i32>(in.clip.xy)), 0).r;
    let c = volume_color(in.clip.xy * 2.0, in.clip.xy, in.size, opaque);
    if c.a < 0.0005 {
        discard;
    }
    return c;
}

@vertex
fn vs_join(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(vi & 1u) * 4.0 - 1.0, f32(vi >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_join(@builtin(position) clip: vec4<f32>) -> SceneOut {
    var out: SceneOut;
    let uv = clip.xy * 0.5 / vec2<f32>(textureDimensions(half_tex));
    out.color = textureSampleLevel(half_tex, linear_clamp, uv, 0.0);
    if out.color.a <= 0.0 || at_edge(clip.xy) {
        discard;
    }
    return out;
}

// Au bord des objets, chaque pixel a son propre rayon.
@fragment
fn fs_volume_edge(in: VolumeOut) -> SceneOut {
    if !at_edge(in.clip.xy) {
        discard;
    }
    var out: SceneOut;
    let opaque = textureLoad(scene_depth, vec2<i32>(in.clip.xy), 0).r;
    out.color = volume_color(in.clip.xy, in.clip.xy, in.size, opaque);
    if out.color.a < 0.0005 {
        discard;
    }
    return out;
}

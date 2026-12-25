// Panneaux d'interface placés dans la scène (phase 144) : posés sur l'image finale, cachés par
// ce qui passe devant grâce à la profondeur de la scène.

struct Panel {
    // Carré unité centré → écran.
    mvp: mat4x4<f32>,
    // x, y : P22 et P32 de la projection (distance d'après la profondeur) ; z : opacité ;
    // w : projection orthographique (0/1).
    params: vec4<f32>,
    // x : une caméra est affichée derrière le contenu (0/1) ; y : image retournée (0/1).
    feed: vec4<f32>,
};

@group(0) @binding(0) var<uniform> panel: Panel;
@group(0) @binding(1) var panel_tex: texture_2d<f32>;
@group(0) @binding(2) var panel_sampler: sampler;
@group(0) @binding(3) var feed_tex: texture_2d<f32>;
@group(1) @binding(0) var depth_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) clip: vec4<f32>,
};

@vertex
fn vs_panel(@builtin(vertex_index) index: u32) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let c = corners[index];
    var out: VsOut;
    out.clip = panel.mvp * vec4<f32>(c - 0.5, 0.0, 1.0);
    out.pos = out.clip;
    out.uv = vec2<f32>(c.x, 1.0 - c.y);
    return out;
}

// Distance à la caméra d'une profondeur (perspective), ou la profondeur elle-même.
fn distance_of(depth: f32) -> f32 {
    if panel.params.w > 0.5 {
        return depth;
    }
    return abs(panel.params.y / (depth + panel.params.x));
}

@fragment
fn fs_panel(in: VsOut) -> @location(0) vec4<f32> {
    // Échantillonné avant tout rejet : les dérivées choisissent le niveau de réduction.
    var c = textureSample(panel_tex, panel_sampler, in.uv);
    let feed_uv = vec2<f32>(mix(in.uv.x, 1.0 - in.uv.x, panel.feed.y), in.uv.y);
    let feed = textureSample(feed_tex, panel_sampler, feed_uv).rgb;
    if panel.feed.x > 0.5 {
        c = vec4<f32>(c.rgb + feed * (1.0 - c.a), 1.0);
    }
    let ndc = in.clip.xyz / in.clip.w;
    let dims = vec2<i32>(textureDimensions(depth_tex));
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let texel = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let scene = distance_of(textureLoad(depth_tex, texel, 0).r);
    let here = distance_of(ndc.z);
    // Marge : un panneau collé à un mur reste devant lui.
    let margin = select(0.02 + here * 0.002, 0.0005, panel.params.w > 0.5);
    if scene < here - margin {
        discard;
    }
    // Couleurs déjà multipliées par l'opacité.
    return c * panel.params.z;
}

// Réduction de moitié pour les niveaux suivants (lecture de loin sans scintillement).
@group(0) @binding(0) var half_tex: texture_2d<f32>;
@group(0) @binding(1) var half_sampler: sampler;

struct HalfOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_half(@builtin(vertex_index) index: u32) -> HalfOut {
    let uv = vec2<f32>(f32((index << 1u) & 2u), f32(index & 2u));
    var out: HalfOut;
    out.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

@fragment
fn fs_half(in: HalfOut) -> @location(0) vec4<f32> {
    return textureSampleLevel(half_tex, half_sampler, in.uv, 0.0);
}

// Sprites 2D instanciés. Repère monde : Y vers le haut, 1 unité = 1 mètre.

struct Camera {
    view_proj: mat4x4<f32>,
    // Filtre de couleur d'accessibilité (daltonisme…), identité par défaut.
    color_matrix: mat3x3<f32>,
};

@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var sprite_texture: texture_2d<f32>;
@group(1) @binding(1) var sprite_sampler: sampler;

struct VertexInput {
    // Coin du quad unité, dans [0, 1]² ((0, 0) = bas gauche).
    @location(0) corner: vec2<f32>,
    // Données d'instance (une par sprite).
    @location(1) position: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) color: vec4<f32>,
    // (cos, sin) de la rotation autour du centre.
    @location(4) rotation: vec2<f32>,
    // Rectangle UV affiché (u0, v0, u1, v1), v = 0 en haut.
    @location(5) uv_rect: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    // Pivot au centre du sprite, rotation anti-horaire.
    let local = (in.corner - vec2<f32>(0.5, 0.5)) * in.size;
    let c = in.rotation.x;
    let s = in.rotation.y;
    let world = in.position + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    var out: VertexOutput;
    out.clip = camera.view_proj * vec4<f32>(world, 0.0, 1.0);
    // Les images sont stockées ligne du haut en premier : v = 0 en haut.
    let t = vec2<f32>(in.corner.x, 1.0 - in.corner.y);
    out.uv = mix(in.uv_rect.xy, in.uv_rect.zw, t);
    out.color = in.color;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let c = textureSample(sprite_texture, sprite_sampler, in.uv) * in.color;
    return vec4<f32>(camera.color_matrix * c.rgb, c.a);
}

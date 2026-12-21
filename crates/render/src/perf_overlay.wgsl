// Compteur de performances en surimpression : un rectangle en pixels qui recopie une
// texture RGBA (texte déjà rastérisé côté CPU), sans filtrage, par-dessus l'image.

struct Overlay {
    // Coin haut gauche et taille du rectangle, en pixels de la cible.
    rect: vec4<f32>,
    // Taille de la cible en pixels (xy), zw inutilisés.
    target_size: vec4<f32>,
};

@group(0) @binding(0) var<uniform> overlay: Overlay;
@group(0) @binding(1) var overlay_texture: texture_2d<f32>;

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    // Deux triangles couvrant le rectangle (0..1 en x et y, y vers le bas).
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let corner = corners[index];
    let pixel = overlay.rect.xy + corner * overlay.rect.zw;
    let ndc = vec2<f32>(
        pixel.x / overlay.target_size.x * 2.0 - 1.0,
        1.0 - pixel.y / overlay.target_size.y * 2.0,
    );
    var out: VertexOutput;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let local = vec2<i32>(floor(in.clip.xy - overlay.rect.xy));
    let size = vec2<i32>(textureDimensions(overlay_texture));
    let texel = clamp(local, vec2<i32>(0, 0), size - vec2<i32>(1, 1));
    return textureLoad(overlay_texture, texel, 0);
}

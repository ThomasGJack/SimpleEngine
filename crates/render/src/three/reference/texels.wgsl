// Recopie une texture de couleur dans le tampon de texels de la référence (sRGB 8 bits).
// Passe par une lecture : marche aussi pour les textures compressées.

struct Copy {
    // Premier texel, largeur, hauteur.
    place: vec4<u32>,
};

@group(0) @binding(0) var<uniform> info: Copy;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> texels: array<u32>;

fn linear_to_srgb3(c: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(c, vec3<f32>(1.0 / 2.4)) - 0.055, c * 12.92, c <= vec3<f32>(0.0031308));
}

@compute @workgroup_size(8, 8)
fn cs_texels(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= info.place.y || id.y >= info.place.z {
        return;
    }
    let c = textureLoad(source, vec2<i32>(id.xy), 0);
    let packed = pack4x8unorm(vec4<f32>(linear_to_srgb3(clamp(c.rgb, vec3<f32>(0.0), vec3<f32>(1.0))), c.a));
    texels[info.place.x + id.y * info.place.y + id.x] = packed;
}

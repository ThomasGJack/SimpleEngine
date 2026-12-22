// Phase 105 : niveau 0 de la pyramide Hi-Z quand la scène est en MSAA. La pré-passe a les
// mêmes échantillons que la scène ; on garde le plus lointain. Avec un seul échantillon au
// centre, un bord d'occulteur cachait tout le pixel, et l'objet visible dans les autres
// échantillons disparaissait.

@group(0) @binding(0) var src_depth: texture_depth_multisampled_2d;
@group(0) @binding(1) var dst_init: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn hiz_init(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst_init);
    if (id.x >= size.x || id.y >= size.y) {
        return;
    }
    var d = 0.0;
    for (var s = 0; s < i32(textureNumSamples(src_depth)); s = s + 1) {
        d = max(d, textureLoad(src_depth, vec2<i32>(id.xy), s));
    }
    textureStore(dst_init, vec2<i32>(id.xy), vec4<f32>(d, 0.0, 0.0, 1.0));
}

// Maille : pyramide de profondeur (HZB) pour l'élimination des objets cachés. Chaque texel
// garde la profondeur la plus lointaine des texels qu'il couvre (profondeur 0 = près, 1 = loin).
// `LOAD(x, y)` est remplacé à la compilation (texture de profondeur ou R32Float).

@group(0) @binding(0) var src: SRC_TYPE;
@group(0) @binding(1) var dst: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn reduce_main(@builtin(global_invocation_id) id: vec3<u32>) {
    let ds = textureDimensions(dst);
    if id.x >= ds.x || id.y >= ds.y {
        return;
    }
    let ss = textureDimensions(src);
    // Texels source couverts (bornes arrondies vers l'extérieur : jamais trop optimiste).
    let x0 = id.x * ss.x / ds.x;
    let x1 = min(max(((id.x + 1u) * ss.x + ds.x - 1u) / ds.x, x0 + 1u), ss.x);
    let y0 = id.y * ss.y / ds.y;
    let y1 = min(max(((id.y + 1u) * ss.y + ds.y - 1u) / ds.y, y0 + 1u), ss.y);
    var far = 0.0;
    for (var y = y0; y < y1; y++) {
        for (var x = x0; x < x1; x++) {
            far = max(far, LOAD);
        }
    }
    textureStore(dst, vec2<i32>(id.xy), vec4<f32>(far, 0.0, 0.0, 0.0));
}

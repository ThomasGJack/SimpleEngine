// Phase 93 — Tamis 3 : pyramide de profondeur (Hi-Z) de la pré-passe des occulteurs.
// Chaque niveau garde la profondeur la plus lointaine (max) des texels qu'il couvre :
// un objet dont le point le plus proche est derrière ce max est caché.

@group(0) @binding(0) var src_depth: texture_depth_2d;
@group(0) @binding(1) var dst_init: texture_storage_2d<r32float, write>;

@compute @workgroup_size(8, 8)
fn hiz_init(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst_init);
    if (id.x >= size.x || id.y >= size.y) {
        return;
    }
    let d = textureLoad(src_depth, vec2<i32>(id.xy), 0);
    textureStore(dst_init, vec2<i32>(id.xy), vec4<f32>(d, 0.0, 0.0, 1.0));
}

@group(0) @binding(2) var src_mip: texture_2d<f32>;
@group(0) @binding(3) var dst_mip: texture_storage_2d<r32float, write>;

// Le dernier texel d'une ligne (ou colonne) couvre aussi le texel en trop d'une taille
// impaire : un texel du niveau l contient toujours les pixels p tels que
// min(p >> l, taille_l - 1) = texel.
@compute @workgroup_size(8, 8)
fn hiz_down(@builtin(global_invocation_id) id: vec3<u32>) {
    let ds = textureDimensions(dst_mip);
    let ss = textureDimensions(src_mip);
    if (id.x >= ds.x || id.y >= ds.y) {
        return;
    }
    let lo = id.xy * 2u;
    var hi = lo + vec2<u32>(1u, 1u);
    if (id.x == ds.x - 1u) {
        hi.x = ss.x - 1u;
    }
    if (id.y == ds.y - 1u) {
        hi.y = ss.y - 1u;
    }
    hi = min(hi, ss - vec2<u32>(1u, 1u));
    var m = 0.0;
    for (var y = lo.y; y <= hi.y; y = y + 1u) {
        for (var x = lo.x; x <= hi.x; x = x + 1u) {
            m = max(m, textureLoad(src_mip, vec2<i32>(i32(x), i32(y)), 0).r);
        }
    }
    textureStore(dst_mip, vec2<i32>(id.xy), vec4<f32>(m, 0.0, 0.0, 1.0));
}

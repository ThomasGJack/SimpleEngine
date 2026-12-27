// Phase 106 — Voûte : ce que ses shaders partagent avec les liquides, qui reflètent le ciel.
// `air_r`, `air_m` (table de l'air) et `smooth_edge` sont déclarés par chaque shader.

struct Vault {
    // Matrice de l'image précédente, et position qu'y avait la caméra (w : inutilisé).
    before_view_proj: mat4x4<f32>,
    before_eye: vec4<f32>,
    // xyz : chemin de la caméra depuis l'image précédente, vu d'un nuage que le vent pousse.
    // w : rangées d'une autre couche rangées au-dessus de ses rayons.
    travel: vec4<f32>,
    // xy : taille de la couche ; zw : taille de l'image des rayons (pixels).
    sizes: vec4<f32>,
    // xy : pixel recalculé dans chaque bloc ; z : côté d'un bloc ; w : part du nouveau calcul.
    block: vec4<f32>,
    // Vue de la couche : celle de la caméra, ou son image dans l'eau.
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // xyz : œil de cette vue ; w : 1 pour un reflet, 2 pour celui d'une mer agitée, 0 sinon.
    eye: vec4<f32>,
    // xyz : ancre des rebonds, vue de cet œil ; w : 1 s'ils sont mesurés.
    anchor: vec4<f32>,
};

fn toward_sun() -> vec2<f32> {
    let flat_sun = nature.sun.xz;
    let size = length(flat_sun);
    return select(vec2<f32>(1.0, 0.0), flat_sun / max(size, 1e-6), size > 1e-4);
}

// Air sans nuage dans la direction `dir`, lu dans la table.
fn table_air(dir: vec3<f32>) -> vec3<f32> {
    let rd = air_direction(dir);
    let size = vec2<f32>(textureDimensions(air_r));
    let away = acos(clamp(dot(normalize(rd.xz + vec2<f32>(1e-7, 0.0)), toward_sun()), -1.0, 1.0)) / PI;
    let uv = (vec2<f32>(away, sqrt(rd.y)) * (size - 1.0) + 0.5) / size;
    let r = textureSampleLevel(air_r, smooth_edge, uv, 0.0).rgb;
    let m = textureSampleLevel(air_m, smooth_edge, uv, 0.0).rgb;
    return air_color(AirLight(r, m), dot(rd, nature.sun.xyz));
}

// Phase 106 — Voûte : ce que ses shaders partagent avec les liquides, qui reflètent le ciel.
// Chaque shader déclare `smooth_edge` et lit la table de l'air à sa façon : `air_size`, `air_part`.

struct Vault {
    // Matrice de l'image précédente, et position qu'y avait la caméra. w : 0 si tout le ciel est
    // calculé ; sinon le décor en cache, et ses rayons se relaient en huit images (1 à 8).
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
    // xyz : œil de cette vue ; w : 1 pour un reflet, 2 pour celui d'une mer agitée, 3 pour les
    // nuages rangés par direction, 0 sinon.
    eye: vec4<f32>,
    // xyz : ancre des rebonds, vue de cet œil ; w : 1 s'ils sont mesurés.
    anchor: vec4<f32>,
    // x : hauteur sous laquelle on voit peut-être de l'eau ; y : champ de la couche, en champs de
    // l'écran.
    water: vec4<f32>,
};

// Toutes les directions dans un carré : un octaèdre déplié, le zénith au milieu.
fn sphere_to_square(d: vec3<f32>) -> vec2<f32> {
    let p = d.xz / (abs(d.x) + abs(d.y) + abs(d.z));
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    return select((1.0 - abs(p.yx)) * side, p, d.y >= 0.0) * 0.5 + 0.5;
}

fn square_to_sphere(uv: vec2<f32>) -> vec3<f32> {
    let p = uv * 2.0 - 1.0;
    let y = 1.0 - abs(p.x) - abs(p.y);
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    let xz = select((1.0 - abs(p.yx)) * side, p, y >= 0.0);
    return normalize(vec3<f32>(xz.x, y, xz.y));
}

fn toward_sun() -> vec2<f32> {
    let flat_sun = nature.sun.xz;
    let size = length(flat_sun);
    return select(vec2<f32>(1.0, 0.0), flat_sun / max(size, 1e-6), size > 1e-4);
}

// Air sans nuage dans la direction `dir`, lu dans la table.
fn table_air(dir: vec3<f32>) -> vec3<f32> {
    let rd = air_direction(dir);
    let size = air_size();
    let away = acos(clamp(dot(normalize(rd.xz + vec2<f32>(1e-7, 0.0)), toward_sun()), -1.0, 1.0)) / PI;
    let uv = (vec2<f32>(away, sqrt(rd.y)) * (size - 1.0) + 0.5) / size;
    let r = air_part(uv, 0);
    let m = air_part(uv, 1);
    return air_color(AirLight(r, m), dot(rd, nature.sun.xyz));
}

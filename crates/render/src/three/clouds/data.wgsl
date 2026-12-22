// Phase 159 — état des nuages et leur ombre, partagés par tout ce qu'éclaire le soleil.
// `CLOUDS` et les numéros de liaison sont remplacés à l'assemblage (`clouds::data_source`).

struct Clouds {
    // xy : centre de la carte proche (X, Z), z : son demi-côté, w : base des nuages (m).
    near_map: vec4<f32>,
    // xy : centre de la carte lointaine, z : son demi-côté, w : altitude du gel (m).
    far_map: vec4<f32>,
    // x : couverture de stratus, y : sa base, z : son sommet (m), w : sa pluie (mm/h).
    stratus: vec4<f32>,
    // x : couverture de cirrus, y : altitude (m), z : base des enclumes, w : leur sommet (m).
    cirrus: vec4<f32>,
    // Dérive de l'air (X, Z), modulo le bruit : xy basse altitude, zw haute altitude.
    drift: vec4<f32>,
    // rgb : soleil au-dessus de l'atmosphère, w : pas de marche.
    sun: vec4<f32>,
    // xyz : vers l'astre qui éclaire (soleil, ou lune la nuit), w : 1 si le ciel vit.
    toward: vec4<f32>,
    // rgb : lumière du ciel (luminance moyenne), w : numéro d'image pour le bruit, 0 sinon.
    sky: vec4<f32>,
    // rgb : lumière renvoyée par le sol (luminance), w : 1 s'il pleut quelque part.
    ground: vec4<f32>,
    // Éclairs : xyz position, w intensité.
    flashes: array<vec4<f32>, 4>,
    // xy : pied de l'éclair (X, Z), z : graine de sa forme, w : 1 s'il touche le sol.
    bolts: array<vec4<f32>, 4>,
};

@group(CLOUDS) @binding(B_DATA) var<uniform> cloud_data: Clouds;
@group(CLOUDS) @binding(B_SHADOW) var cloud_shadow_tex: texture_2d<f32>;
@group(CLOUDS) @binding(B_EDGE) var cloud_edge: sampler;

// Part du soleil que les nuages laissent passer jusqu'à `p`.
fn cloud_shadow(p: vec3<f32>) -> f32 {
    if cloud_data.toward.w < 0.5 {
        return 1.0;
    }
    let sun = cloud_data.toward.xyz;
    let base = cloud_data.near_map.w;
    let at = p.xz + sun.xz / max(sun.y, 0.05) * (base - p.y);
    let uv = (at - cloud_data.near_map.xy) / (2.0 * cloud_data.near_map.z) + 0.5;
    let edge = max(abs(uv.x - 0.5), abs(uv.y - 0.5));
    let passed = textureSampleLevel(cloud_shadow_tex, cloud_edge, uv, 0.0).r;
    // Au bord de la carte et au-dessus des nuages, plus d'ombre.
    let faded = mix(passed, 1.0, smoothstep(0.44, 0.5, edge));
    return mix(faded, 1.0, smoothstep(base, max(cloud_data.cirrus.w, base + 1.0), p.y));
}

// Phase 159 — état des nuages et leur ombre, partagés par tout ce qu'éclaire le soleil.
// `CLOUDS` et les numéros de liaison sont remplacés à l'assemblage (`clouds::data_source`).

struct Clouds {
    // xy : centre de la carte proche (X, Z), z : son demi-côté, w : base des nuages (m).
    near_map: vec4<f32>,
    // xy : centre de la carte lointaine, z : son demi-côté, w : altitude du gel (m).
    far_map: vec4<f32>,
    // xy : centre de la carte du sol mouillé, z : son demi-côté, w : première ligne de la carte
    // d'ombre refaite dans cette image.
    wet_map: vec4<f32>,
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

// Part (0 à 1) du film d'eau que la pluie a laissé au sol en `p`.
fn ground_wet(p: vec3<f32>) -> f32 {
    if cloud_data.toward.w < 0.5 {
        return 0.0;
    }
    let uv = (p.xz - cloud_data.near_map.xy) / (2.0 * cloud_data.near_map.z) + 0.5;
    return textureSampleLevel(cloud_shadow_tex, cloud_edge, uv, 0.0).b;
}

struct WetSurface {
    base: vec3<f32>,
    roughness: f32,
    // Part de flaque (0 à 1) : la surface y est un miroir d'eau à plat.
    puddle: f32,
};

fn wet_corner(i: vec2<f32>) -> f32 {
    return fract(sin(dot(i, vec2<f32>(12.9898, 78.233))) * 43758.547);
}

// Couleur d'une matière poreuse mouillée. L'eau entre les grains renvoie la lumière vers l'avant
// (asymétrie 0,5 au lieu de 0) : elle s'enfonce, rebondit plus et ressort moins (Twomey, Bohren
// et Mergenthaler, 1986). Un gris à 30 % tombe à 20 %, un bitume à 10 % tombe à 5,5 %.
fn soaked_color(dry: vec3<f32>) -> vec3<f32> {
    let depth = (1.0 - dry) / (1.0 + dry);
    let absorbed = depth * depth;
    let wet = sqrt(absorbed / (0.5 + 0.5 * absorbed));
    return (1.0 - wet) / (1.0 + wet);
}

// Aspect d'une surface sous la pluie. `open` : part de la pluie qui l'atteint (0 sous un toit).
fn wet_surface(p: vec3<f32>, n: vec3<f32>, base: vec3<f32>, roughness: f32, metallic: f32, open: f32) -> WetSurface {
    let wet = ground_wet(p) * open * smoothstep(-0.2, 0.6, n.y);
    if wet < 0.002 {
        return WetSurface(base, roughness, 0.0);
    }
    let porous = clamp((roughness - 0.35) / 0.4, 0.0, 1.0) * (1.0 - metallic);
    let soaked = soaked_color(clamp(base, vec3<f32>(0.0), vec3<f32>(1.0)));
    let film = smoothstep(0.0, 0.5, wet);
    var out = WetSurface(mix(base, soaked, film * porous), mix(roughness, min(roughness, 0.25), film * 0.75), 0.0);
    // Flaques dans les creux, quand le sol ne boit plus.
    let q = p.xz * 0.45;
    let i = floor(q);
    let f = smoothstep(vec2<f32>(0.0), vec2<f32>(1.0), q - i);
    let hollow = mix(
        mix(wet_corner(i), wet_corner(i + vec2<f32>(1.0, 0.0)), f.x),
        mix(wet_corner(i + vec2<f32>(0.0, 1.0)), wet_corner(i + 1.0), f.x),
        f.y,
    );
    out.puddle = smoothstep(0.62, 0.7, hollow) * smoothstep(0.97, 0.995, n.y) * smoothstep(0.55, 0.95, wet);
    out.roughness = mix(out.roughness, 0.05, out.puddle);
    return out;
}

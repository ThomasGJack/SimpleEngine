// Abri : ce que la pluie et la neige rencontrent en tombant, vu de dessus autour de la caméra.
// `COVER` et les numéros de liaison sont remplacés à l'assemblage (`cover::source`).

struct Cover {
    // xy : centre de la carte (X, Z), z : son demi-côté (m), w : 1 si la carte sert.
    area: vec4<f32>,
    // x : altitude du haut de la carte, y : sa hauteur (m).
    span: vec4<f32>,
};

@group(COVER) @binding(B_COVER_MAP) var cover_map: texture_depth_2d;
@group(COVER) @binding(B_COVER_DATA) var<uniform> cover: Cover;

// Altitude de ce qui arrête la pluie au point `at` de la carte.
fn cover_top(at: vec2<i32>) -> f32 {
    let side = i32(textureDimensions(cover_map).x);
    if any(at < vec2<i32>(0)) || any(at >= vec2<i32>(side)) {
        return -1e9;
    }
    return cover.span.x - textureLoad(cover_map, at, 0) * cover.span.y;
}

// 1 si le point de la carte `at` ne couvre pas l'altitude `y`, 0 s'il est nettement au-dessus.
fn cover_open(at: vec2<i32>, y: f32) -> f32 {
    return 1.0 - smoothstep(0.3, 0.6, cover_top(at) - y);
}

fn cover_at(p: vec3<f32>) -> vec2<f32> {
    let uv = (p.xz - cover.area.xy) / (2.0 * cover.area.z) + 0.5;
    return uv * f32(textureDimensions(cover_map).x);
}

// Part (0 à 1) de la pluie ou de la neige qui atteint la surface en `p`, de normale `n`.
fn open_sky(p: vec3<f32>, n: vec3<f32>) -> f32 {
    if cover.area.w < 0.5 {
        return 1.0;
    }
    // Un mur reçoit ce qui tombe devant lui, pas ce qui tombe sur son propre sommet.
    let q = p + n * 0.3;
    let at = cover_at(q) - 0.5;
    let i = vec2<i32>(floor(at));
    let f = at - floor(at);
    return mix(
        mix(cover_open(i, q.y), cover_open(i + vec2<i32>(1, 0), q.y), f.x),
        mix(cover_open(i + vec2<i32>(0, 1), q.y), cover_open(i + vec2<i32>(1, 1), q.y), f.x),
        f.y,
    );
}

// Une goutte ou un flocon peut-il se trouver en `p` ?
fn drop_falls(p: vec3<f32>) -> bool {
    return cover.area.w < 0.5 || p.y > cover_top(vec2<i32>(floor(cover_at(p)))) - 0.02;
}

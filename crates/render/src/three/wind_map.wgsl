// Vent local (phase 158), partagé par l'herbe, les arbres et la pluie. Le shader qui inclut ce
// fichier déclare `wind_map: WindMap`.

struct WindMap {
    // xy : centre de la couche basse (X, Z) ; zw : centre de la couche haute.
    centers: vec4<f32>,
    // x : cellule basse (m) ; y : cellule haute ; z : vent bas / vent haut loin de la caméra ;
    // w : 1 si la grille est remplie.
    info: vec4<f32>,
    // Deux vents par vec4, compressés (snorm16, ±128 m/s) : 64 × 64 puis 32 × 32 cellules.
    low: array<vec4<u32>, 1024>,
    high: array<vec4<u32>, 256>,
};

fn wind_low_cell(c: vec2<i32>) -> vec2<f32> {
    let q = clamp(c, vec2<i32>(0), vec2<i32>(63));
    let i = u32(q.y * 64 + q.x);
    return unpack2x16snorm(wind_map.low[i / 4u][i % 4u]) * 128.0;
}

fn wind_high_cell(c: vec2<i32>) -> vec2<f32> {
    let q = clamp(c, vec2<i32>(0), vec2<i32>(31));
    let i = u32(q.y * 32 + q.x);
    return unpack2x16snorm(wind_map.high[i / 4u][i % 4u]) * 128.0;
}

fn wind_high(xz: vec2<f32>) -> vec2<f32> {
    let q = (xz - wind_map.centers.zw) / wind_map.info.y + 16.0;
    let c = vec2<i32>(floor(q));
    let f = fract(q);
    return mix(
        mix(wind_high_cell(c), wind_high_cell(c + vec2<i32>(1, 0)), f.x),
        mix(wind_high_cell(c + vec2<i32>(0, 1)), wind_high_cell(c + vec2<i32>(1, 1)), f.x),
        f.y,
    );
}

// Vent (X, Z) en m/s à hauteur d'arbre ; `general` sert quand la scène n'a pas de grille.
fn wind_above(xz: vec2<f32>, general: vec2<f32>) -> vec2<f32> {
    if wind_map.info.w < 0.5 {
        return general;
    }
    return wind_high(xz);
}

// Vent (X, Z) en m/s près du sol.
fn wind_near_ground(xz: vec2<f32>, general: vec2<f32>) -> vec2<f32> {
    if wind_map.info.w < 0.5 {
        return general * 0.6;
    }
    let far = wind_high(xz) * wind_map.info.z;
    let q = (xz - wind_map.centers.xy) / wind_map.info.x + 32.0;
    let edge = max(abs(q.x - 32.0), abs(q.y - 32.0));
    if edge >= 31.0 {
        return far;
    }
    let c = vec2<i32>(floor(q));
    let f = fract(q);
    let near = mix(
        mix(wind_low_cell(c), wind_low_cell(c + vec2<i32>(1, 0)), f.x),
        mix(wind_low_cell(c + vec2<i32>(0, 1)), wind_low_cell(c + vec2<i32>(1, 1)), f.x),
        f.y,
    );
    return mix(near, far, smoothstep(24.0, 31.0, edge));
}

// Une plante plie de moins en moins vite quand le vent forcit : ses feuilles s'effacent.
fn wind_yield(wind: vec2<f32>) -> vec2<f32> {
    return wind / (1.0 + length(wind) / 12.0);
}

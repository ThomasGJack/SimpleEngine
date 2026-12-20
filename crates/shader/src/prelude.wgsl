// Prélude des shaders de matériaux SimpleEngine (phase 23).

// Surface avant éclairage : `surface(s)` la reçoit et la renvoie modifiée.
struct Surface {
    // Couleur de base RGBA linéaire.
    base_color: vec4<f32>,
    // Émission RGB linéaire (peut dépasser 1).
    emissive: vec3<f32>,
    metallic: f32,
    roughness: f32,
    // Opacité (matériaux « glass »).
    opacity: f32,
    // Normale dans le monde (unitaire).
    normal: vec3<f32>,
    // Position dans le monde (mètres).
    world_pos: vec3<f32>,
    uv: vec2<f32>,
    // Temps en secondes (animations).
    time: f32,
};

fn se_hash(p: vec3<f32>) -> f32 {
    let q = fract(p * 0.3183099 + vec3<f32>(0.1, 0.2, 0.3)) * 17.0;
    return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}

// Bruit de valeur 3D (0 à 1).
fn se_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(se_hash(i), se_hash(i + vec3<f32>(1.0, 0.0, 0.0)), u.x);
    let b = mix(se_hash(i + vec3<f32>(0.0, 1.0, 0.0)), se_hash(i + vec3<f32>(1.0, 1.0, 0.0)), u.x);
    let c = mix(se_hash(i + vec3<f32>(0.0, 0.0, 1.0)), se_hash(i + vec3<f32>(1.0, 0.0, 1.0)), u.x);
    let d = mix(se_hash(i + vec3<f32>(0.0, 1.0, 1.0)), se_hash(i + vec3<f32>(1.0, 1.0, 1.0)), u.x);
    return mix(mix(a, b, u.y), mix(c, d, u.y), u.z);
}

// Bruit fractal (4 octaves, 0 à 1).
fn se_fbm(p: vec3<f32>) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    for (var i = 0; i < 4; i++) {
        sum += amp * se_noise(q);
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1);
        amp *= 0.5;
    }
    return sum / 0.9375;
}

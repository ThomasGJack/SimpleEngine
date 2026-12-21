// Lecture d'un sommet (5 × u32 : position, normale 10:10:10, couleur RGBA8) dans `vertices`,
// déclaré par le shader qui inclut ce fichier.

fn vertex_position(v: u32) -> vec3<f32> {
    let b = v * 5u;
    return vec3<f32>(bitcast<f32>(vertices[b]), bitcast<f32>(vertices[b + 1u]), bitcast<f32>(vertices[b + 2u]));
}

fn vertex_normal(v: u32) -> vec3<f32> {
    let p = vertices[v * 5u + 3u];
    let n = vec3<f32>(f32(p & 1023u), f32((p >> 10u) & 1023u), f32((p >> 20u) & 1023u));
    return normalize(n / 1023.0 * 2.0 - 1.0);
}

fn vertex_color(v: u32) -> vec4<f32> {
    return unpack4x8unorm(vertices[v * 5u + 4u]);
}


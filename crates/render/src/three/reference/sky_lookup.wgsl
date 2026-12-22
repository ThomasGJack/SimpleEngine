// Lecture de la table du ciel (`sky.wgsl`), sans le disque du soleil. Le shader qui l'inclut
// déclare `sky_table: array<vec4<f32>>`.

const SKY_TABLE: vec2<f32> = vec2<f32>(1024.0, 512.0);

fn sky_texel(x: u32, y: u32) -> vec3<f32> {
    let w = u32(SKY_TABLE.x);
    return sky_table[y * w + (x % w)].rgb;
}

// Même disposition que `sky.wgsl` : lignes resserrées vers l'horizon.
fn sky_lookup(dir: vec3<f32>) -> vec3<f32> {
    let elevation = asin(clamp(dir.y, -1.0, 1.0)) / (0.5 * 3.14159265);
    let v = 0.5 + 0.5 * sign(elevation) * sqrt(abs(elevation));
    let u = atan2(dir.z, dir.x) / (2.0 * 3.14159265) + 0.5;
    let x = u * SKY_TABLE.x - 0.5 + SKY_TABLE.x;
    let y = clamp(v * SKY_TABLE.y - 0.5, 0.0, SKY_TABLE.y - 1.001);
    let i = u32(x);
    let j = u32(y);
    let f = vec2<f32>(fract(x), fract(y));
    return mix(
        mix(sky_texel(i, j), sky_texel(i + 1u, j), f.x),
        mix(sky_texel(i, j + 1u), sky_texel(i + 1u, j + 1u), f.x),
        f.y,
    );
}

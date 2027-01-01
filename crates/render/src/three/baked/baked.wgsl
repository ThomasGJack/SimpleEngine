// Lumière précalculée des décors fixes : même lecture que `BakedLight::light_at`. Tout est dans une
// seule texture, à la place de celle des sondes de GI : grille de briques, tuiles des surfaces, points
// dans l'air. Trois lectures pour une surface droite.

fn baked_on() -> bool {
    return lights.ambient.w > 1.5;
}

fn baked_texel(i: u32) -> vec3<f32> {
    return textureLoad(gi_tex, vec2<u32>(i % 2048u, i / 2048u), 0).rgb;
}

// Entier rangé dans les mantisses d'un texel ; 0 : rien.
fn baked_whole(i: u32) -> u32 {
    let c = vec3<u32>(baked_texel(i));
    return c.x | (c.y << 9u) | (c.z << 18u);
}

// Lumière d'une face au point `p` de la grille (a : 1 si elle est connue).
// `q` : place dans le plan, en briques ; `deep` : hauteur de la surface le long de `axis` (m).
fn baked_face(q: vec2<f32>, deep: f32, axis: u32, back: bool) -> vec4<f32> {
    let counts = vec3<i32>(lights.gi_counts.xyz);
    let layer = i32(floor(deep / lights.gi_spacing.x + 0.5));
    let plane = vec2<i32>(floor(q));
    let d = layer >> 2u;
    var brick = vec3<i32>(d, plane.y, plane.x);
    if axis == 1u {
        brick = vec3<i32>(plane.x, d, plane.y);
    } else if axis == 2u {
        brick = vec3<i32>(plane.x, plane.y, d);
    }
    if any(brick < vec3<i32>(0)) || any(brick >= counts) {
        return vec4<f32>(0.0);
    }
    let block = baked_whole(u32(brick.x + (brick.z + brick.y * counts.z) * counts.x));
    if block == 0u {
        return vec4<f32>(0.0);
    }
    let tile = baked_whole(block + axis * 8u + select(0u, 4u, back) + u32(layer & 3));
    if tile == 0u {
        return vec4<f32>(0.0);
    }
    let corner = vec2<f32>(vec2<u32>(tile & 2047u, (tile >> 11u) & 8191u));
    let t = corner + 0.5 + fract(q) * f32(1u << (tile >> 24u));
    let size = vec2<f32>(textureDimensions(gi_tex));
    return vec4<f32>(textureSampleLevel(gi_tex, env_sampler, t / size, 0.0).rgb, 1.0);
}

// Lumière des points dans l'air, pour ce que le calcul n'a pas vu. Un point caché par un mur ne
// compte pas.
fn baked_air(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let header = lights.gi_spacing.xyz;
    let first = u32(header.z);
    let start = lights.baked_air.xyz;
    let counts = vec3<i32>(bitcast<vec3<u32>>(lights.baked_counts.xyz));
    let g = clamp((p + n * 0.3 - start) / header.y, vec3<f32>(0.0), vec3<f32>(counts - 1));
    let base = min(vec3<i32>(floor(g)), counts - 2);
    let f = g - vec3<f32>(base);
    let face = select(vec3<u32>(0u, 2u, 4u), vec3<u32>(1u, 3u, 5u), n < vec3<f32>(0.0));
    let part = n * n;
    var sum = vec3<f32>(0.0);
    var weight = 0.0;
    var every = 0.0;
    for (var i = 0; i < 8; i++) {
        let o = vec3<i32>(i & 1, (i >> 1u) & 1, (i >> 2u) & 1);
        let c = base + o;
        let tri = mix(1.0 - f, f, vec3<f32>(o));
        var w = tri.x * tri.y * tri.z;
        every += w;
        let at = first + u32(c.x + (c.z + c.y * counts.z) * counts.x) * 8u;
        let away = p + n * 0.05 - start - vec3<f32>(c) * header.y;
        let reach = select(baked_texel(at + 7u), baked_texel(at + 6u), away >= vec3<f32>(0.0));
        let beyond = max(abs(away) - reach, vec3<f32>(0.0)) / 0.2;
        let seen = max(1.0 - max(beyond.x, max(beyond.y, beyond.z)), 0.0);
        w *= seen * seen;
        if w <= 0.0 {
            continue;
        }
        sum += w * (baked_texel(at + face.x) * part.x + baked_texel(at + face.y) * part.y + baked_texel(at + face.z) * part.z);
        weight += w;
    }
    return sum / max(max(weight, every * 0.02), 1e-4);
}

// Éclairement indirect précalculé (rgb) d'une surface en `world_pos` tournée vers `n` ; a : confiance.
fn baked_received(world_pos: vec3<f32>, n: vec3<f32>) -> vec4<f32> {
    let p = world_pos - lights.gi_origin.xyz;
    let q = p / (lights.gi_spacing.x * 4.0);
    let part = n * n;
    var sum = vec4<f32>(0.0);
    if part.x >= 0.02 {
        sum += part.x * baked_face(q.zy, p.x, 0u, n.x < 0.0);
    }
    if part.y >= 0.02 {
        sum += part.y * baked_face(q.xz, p.y, 1u, n.y < 0.0);
    }
    if part.z >= 0.02 {
        sum += part.z * baked_face(q.xy, p.z, 2u, n.z < 0.0);
    }
    let known = smoothstep(0.3, 0.7, sum.a);
    var light = sum.rgb / max(sum.a, 1e-4);
    if known < 1.0 {
        light = mix(baked_air(p, n), light, known);
    }
    return vec4<f32>(light * lights.gi_origin.w, 1.0);
}

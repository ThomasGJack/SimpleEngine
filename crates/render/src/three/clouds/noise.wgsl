// Phase 159 — bruit 3D des nuages, répété sans couture. r : bosses de chou-fleur, g : bruit
// lisse, b : petites bosses.

@group(0) @binding(0) var noise_out: texture_storage_3d<rgba8unorm, write>;

fn hash3(c: vec3<i32>, period: i32, salt: u32) -> vec3<f32> {
    let w = vec3<u32>((c % period + period) % period);
<<<<<<< HEAD
    var h = (w.x * 1597334673u) ^ (w.y * 3812015801u) ^ (w.z * 2798796415u)
        ^ (salt * 2654435769u);
=======
    var h = (w.x * 1597334673u) ^ (w.y * 3812015801u) ^ (w.z * 2798796415u) ^ (salt * 2654435769u);
>>>>>>> origin/chore/integration-lot-8
    h = (h ^ (h >> 15u)) * 2246822519u;
    h = (h ^ (h >> 13u)) * 3266489917u;
    h ^= h >> 16u;
    let k = h * 1664525u + 1013904223u;
    return vec3<f32>(f32(h & 0xffffu), f32(h >> 16u), f32((k >> 8u) & 0xffffu)) / 65535.0;
}

fn worley(p: vec3<f32>, period: i32, salt: u32) -> f32 {
    let q = p * f32(period);
    let cell = vec3<i32>(floor(q));
    var best = 1.0;
    for (var i = 0; i < 27; i++) {
        let o = vec3<i32>(i % 3, (i / 3) % 3, i / 9) - 1;
        let d = vec3<f32>(cell + o) + hash3(cell + o, period, salt) - q;
        best = min(best, dot(d, d));
    }
    return 1.0 - sqrt(best);
}

fn gradient(p: vec3<f32>, period: i32, salt: u32) -> f32 {
    let q = p * f32(period);
    let cell = vec3<i32>(floor(q));
    let f = fract(q);
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    var sum = 0.0;
    for (var i = 0; i < 8; i++) {
        let o = vec3<i32>(i & 1, (i >> 1u) & 1, i >> 2u);
        let g = normalize(hash3(cell + o, period, salt) * 2.0 - 1.0001);
        let w = mix(1.0 - u, u, vec3<f32>(o));
        sum += dot(g, f - vec3<f32>(o)) * w.x * w.y * w.z;
    }
    return sum;
}

@compute @workgroup_size(4, 4, 4)
fn cs_noise(@builtin(global_invocation_id) id: vec3<u32>) {
    let p = (vec3<f32>(id) + 0.5) / vec3<f32>(textureDimensions(noise_out));
    var smooth_sum = 0.0;
    var amp = 0.5;
    for (var k = 0; k < 4; k++) {
        smooth_sum += gradient(p, 4 << u32(k), 7u + u32(k)) * amp;
        amp *= 0.5;
    }
    let soft = clamp(smooth_sum * 1.1 + 0.5, 0.0, 1.0);
    let big = worley(p, 5, 1u) * 0.55 + worley(p, 10, 2u) * 0.28 + worley(p, 20, 3u) * 0.17;
    let small = worley(p, 7, 4u) * 0.55 + worley(p, 14, 5u) * 0.3 + worley(p, 28, 6u) * 0.15;
    // Bosses rondes creusées par le bruit lisse.
    let billow = clamp((soft - (1.0 - big) * 0.75) / (1.0 - (1.0 - big) * 0.75), 0.0, 1.0);
    let shape = clamp(big * 0.7 + billow * 0.55, 0.0, 1.0);
    textureStore(noise_out, id, vec4<f32>(shape, soft, small, 1.0));
}

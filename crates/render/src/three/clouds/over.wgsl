// Phase 159 — nuages et rideaux de pluie devant le décor (une averse devant une montagne, un
// nuage sous un avion). Couleur prémultipliée. Concaténé derrière `living.wgsl`.

@group(2) @binding(0) var over_depth: texture_2d<f32>;

struct OverOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_over(@builtin(vertex_index) vi: u32) -> OverOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    return OverOut(vec4<f32>(ndc, 0.0, 1.0), ndc);
}

@fragment
fn fs_over(in: OverOut) -> @location(0) vec4<f32> {
    let depth = textureLoad(over_depth, vec2<i32>(in.clip.xy), 0).r;
    if depth >= 1.0 {
        // Le ciel a déjà ses nuages.
        discard;
    }
    let ro = nature.camera.xyz;
    let hit = nature.inv_view_proj * vec4<f32>(in.ndc, depth, 1.0);
    let ray = hit.xyz / hit.w - ro;
    let reach = length(ray);
    let lowest = select(
        cloud_data.near_map.w,
        min(cloud_data.near_map.w, cloud_data.stratus.y),
        cloud_data.stratus.x > 0.003,
    ) - 60.0;
    // Sous les nuages, seule la pluie peut cacher le décor.
    let below = max(ro.y, ro.y + ray.y) < lowest;
    if reach < 200.0 || (below && cloud_data.ground.w < 0.5) {
        discard;
    }
    let rd = ray / reach;
    let pixel = in.clip.xy + 5.588238 * cloud_data.sky.w;
    let jitter = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    // La pluie proche est dessinée goutte par goutte : le voile commence plus loin.
    let c = march_clouds(ro, rd, reach, jitter, cloud_data.sun.w);
    if c.transmit >= 1.0 {
        discard;
    }
    let clear = haze(c.distance, rd);
    let air = atmosphere(rd, nature.sun.xyz) * AIR_SCALE;
    let covered = 1.0 - c.transmit;
    return vec4<f32>(c.color * clear + air * (1.0 - clear) * covered, covered);
}

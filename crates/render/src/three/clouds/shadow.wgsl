// Phase 159 — ombre des nuages : part du soleil qui passe, projetée sur le plan de leur base.
// Concaténé derrière `living.wgsl`.

@group(2) @binding(0) var shadow_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_shadow(@builtin(global_invocation_id) call: vec3<u32>) {
    // Une bande de la carte par image (phase 106).
    let id = call.xy + vec2<u32>(0u, u32(cloud_data.wet_map.w));
    // L'eau au sol occupe le bas de la texture.
    let side = vec2<f32>(SHADOW_CELLS);
    let at = cloud_data.near_map.xy + ((vec2<f32>(id) + 0.5) / side - 0.5) * 2.0 * cloud_data.near_map.z;
    let sun = cloud_data.toward.xyz;
    let low = select(cloud_data.near_map.w, min(cloud_data.near_map.w, cloud_data.stratus.y), cloud_data.stratus.x > 0.003);
    let start = vec3<f32>(at.x, cloud_data.near_map.w, at.y);
    let climb = 1.0 / max(sun.y, 0.05);
    let begin = (low - cloud_data.near_map.w) * climb;
    let end = min((max(cloud_data.cirrus.w, cloud_data.stratus.z) - cloud_data.near_map.w) * climb, 30000.0);
    var tau = 0.0;
    let steps = 32;
    let dt = (end - begin) / f32(steps);
    for (var i = 0; i < steps; i++) {
        let p = start + sun * (begin + dt * (f32(i) + 0.5));
        let m = matter(p, cloud_map(p.xz), false);
        tau += (m.water + m.ice) * dt;
    }
    // Les cirrus, très minces, ne font que voiler.
    let passed = exp(-tau) * (1.0 - 0.25 * cloud_data.cirrus.x);
    // Ici, la place de la carte d'ombre est prise par le sol mouillé (`clouds::bind`).
    let wet_uv = (at - cloud_data.wet_map.xy) / (2.0 * cloud_data.wet_map.z) + 0.5;
    let wet = textureSampleLevel(cloud_shadow_tex, cloud_edge, wet_uv, 0.0).r;
    textureStore(shadow_out, id, vec4<f32>(passed, tau, wet, 1.0));
}

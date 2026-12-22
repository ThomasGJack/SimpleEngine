// Phase 159 — ombre des nuages : part du soleil qui passe, projetée sur le plan de leur base.
// Concaténé derrière `living.wgsl`.

@group(2) @binding(0) var shadow_out: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn cs_shadow(@builtin(global_invocation_id) id: vec3<u32>) {
    let side = vec2<f32>(textureDimensions(shadow_out));
    let at = C.near_map.xy + ((vec2<f32>(id.xy) + 0.5) / side - 0.5) * 2.0 * C.near_map.z;
    let sun = C.toward.xyz;
    let low = select(C.near_map.w, min(C.near_map.w, C.stratus.y), C.stratus.x > 0.003);
    let start = vec3<f32>(at.x, C.near_map.w, at.y);
    let climb = 1.0 / max(sun.y, 0.05);
    let begin = (low - C.near_map.w) * climb;
    let end = min((max(C.cirrus.w, C.stratus.z) - C.near_map.w) * climb, 30000.0);
    var tau = 0.0;
    let steps = 32;
    let dt = (end - begin) / f32(steps);
    for (var i = 0; i < steps; i++) {
        let p = start + sun * (begin + dt * (f32(i) + 0.5));
        let m = matter(p, cloud_map(p.xz), false);
        tau += (m.water + m.ice) * dt;
    }
    // Les cirrus, très minces, ne font que voiler.
    let passed = exp(-tau) * (1.0 - 0.25 * C.cirrus.x);
    textureStore(shadow_out, id.xy, vec4<f32>(passed, tau, 0.0, 1.0));
}

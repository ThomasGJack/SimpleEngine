// Phase 159 — image de référence des nuages : chaque rayon rebondit de goutte en goutte jusqu'à
// sortir du nuage (Woodcock, 1965), sans aucune simplification de la lumière. Lent : sert à
// régler et à vérifier `march_clouds`. Concaténé derrière `paths.wgsl`.

struct RefOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_reference(@builtin(vertex_index) vi: u32) -> RefOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    return RefOut(vec4<f32>(ndc, 1.0, 1.0), ndc);
}

@fragment
fn fs_reference(in: RefOut) -> @location(0) vec4<f32> {
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let eye = normalize(far.xyz / far.w - near.xyz / near.w);
    let sun = cloud_data.toward.xyz;
    dice = u32(in.clip.x) * 1973u + u32(in.clip.y) * 9277u + 26699u
        + u32(cloud_data.sky.w) * 7919u;
    var sum = vec3<f32>(0.0);
    var hits = 0.0;
    var reach = 0.0;
    let samples = i32(cloud_data.sun.w);
    for (var s = 0; s < samples; s++) {
        var ro = in_world(nature.camera.xyz);
        var rd = eye;
        var weight = vec3<f32>(1.0);
        for (var bounce = 0; bounce < 400; bounce++) {
            let hit = meet(ro, rd, bounce == 0);
            if !hit.found {
                if bounce > 0 {
                    sum += weight * select(cloud_data.ground.rgb, cloud_data.sky.rgb, rd.y > 0.0);
                }
                break;
            }
            if bounce == 0 {
                hits += 1.0;
                reach += hit.distance;
            }
            let pick = roll() * (hit.m.water + hit.m.ice + hit.m.rain);
            let row = select(select(2u, 1u, pick < hit.m.water + hit.m.ice), 0u, pick < hit.m.water);
            // Après un rebond, les directions sont déjà étalées : le pic très étroit des gouttes,
            // adouci, donne la même image sans points brillants isolés.
            let soft = select(3u, 4u, bounce > 3);
            let shown = select(row, soft, row == 0u && bounce > 0);
            sum += weight * cloud_data.sun.rgb * phase(shown, dot(rd, sun)) * sunlit(hit.at, sun);
            rd = scatter(rd, row);
            ro = hit.at;
        }
    }
    let covered = hits / f32(samples);
    let clear = haze(reach / max(hits, 1.0), eye);
    let air = clear_air(eye, nature.sun.xyz);
    var sky = air;
    let veil = cirrus_veil(in_world(nature.camera.xyz), eye);
    sky = sky * veil.a + veil.rgb;
    if eye.y < 0.0 {
        sky = mix(sky, cloud_data.ground.rgb, clamp(-eye.y * 8.0, 0.0, 1.0));
    }
    return vec4<f32>(
        sky * (1.0 - covered) + sum / f32(samples) * clear + air * (1.0 - clear) * covered,
        1.0,
    );
}

// Phase 159 — ciel vivant plein écran, au plan lointain. Concaténé derrière `living.wgsl`.

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_living(@builtin(vertex_index) vi: u32) -> SkyOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    return SkyOut(vec4<f32>(ndc, 1.0, 1.0), ndc);
}

@fragment
fn fs_living(in: SkyOut) -> @location(0) vec4<f32> {
    return living_shown(in, true);
}

// Pour les mesures : la référence n'a pas le disque du soleil.
@fragment
fn fs_no_disk(in: SkyOut) -> @location(0) vec4<f32> {
    return living_shown(in, false);
}

fn living_shown(in: SkyOut, disk: bool) -> vec4<f32> {
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let rd = normalize(far.xyz / far.w - near.xyz / near.w);
    // Bruit d'écran à répartition régulière (Jimenez, 2014).
    let pixel = in.clip.xy + 5.588238 * cloud_data.sky.w;
    let jitter = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let stars = heavens_light(rd, SUN_DISK * nature.tint.w);
    var color = living_sky(nature.camera.xyz, rd, jitter, select(vec3<f32>(0.0), stars, disk), cloud_data.sun.w);
    // Phase 170 : un vaisseau qui monte laisse les nuages sous lui et voit la planète.
    if nature.origin.w > 0.3 {
        color = mix(color, sky_with(rd, stars), smoothstep(0.3, 0.85, nature.origin.w));
    }
    let fog = 1.0 - exp(-nature.params.y * 400.0);
    color = mix(color, nature.fog_color.rgb, clamp(fog, 0.0, 1.0));
    return vec4<f32>(tonemap(color), 1.0);
}

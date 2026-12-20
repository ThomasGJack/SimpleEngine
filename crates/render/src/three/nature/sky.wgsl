// Ciel (phase 22) : triangle plein écran dessiné en premier, au plan lointain.

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) vi: u32) -> SkyOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: SkyOut;
    out.clip = vec4<f32>(ndc, 1.0, 1.0);
    out.ndc = ndc;
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let rd = normalize(far.xyz / far.w - near.xyz / near.w);
    var color = sky_radiance(rd);
    // Brouillard épais : le ciel disparaît aussi.
    let fog = 1.0 - exp(-nature.params.y * 400.0);
    color = mix(color, nature.fog_color.rgb, clamp(fog, 0.0, 1.0));
    return vec4<f32>(tonemap(color), 1.0);
}

// Bloom : chaîne de réductions (filtre 13 échantillons) puis remontée additive (filtre tente).

fn down13(uv: vec2<f32>) -> vec3<f32> {
    let t = 1.0 / vec2<f32>(textureDimensions(src_tex));
    let a = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(-2.0, -2.0), 0.0).rgb;
    let b = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(0.0, -2.0), 0.0).rgb;
    let c = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(2.0, -2.0), 0.0).rgb;
    let d = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(-2.0, 0.0), 0.0).rgb;
    let e = textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb;
    let f = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(2.0, 0.0), 0.0).rgb;
    let g = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(-2.0, 2.0), 0.0).rgb;
    let h = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(0.0, 2.0), 0.0).rgb;
    let i = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(2.0, 2.0), 0.0).rgb;
    let j = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(-1.0, -1.0), 0.0).rgb;
    let k = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(1.0, -1.0), 0.0).rgb;
    let l = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(-1.0, 1.0), 0.0).rgb;
    let m = textureSampleLevel(src_tex, lin_sampler, uv + t * vec2<f32>(1.0, 1.0), 0.0).rgb;
    return e * 0.125 + (a + c + g + i) * 0.03125 + (b + d + f + h) * 0.0625 + (j + k + l + m) * 0.125;
}

// Première réduction : ne garde que ce qui dépasse le seuil (genou doux), sans « lucioles ».
@fragment
fn fs_prefilter(in: FsIn) -> @location(0) vec4<f32> {
    let white = post.grading_highlights.w;
    let c = min(down13(in.uv) / white, vec3<f32>(64.0));
    let l = max(max(c.r, c.g), c.b);
    let threshold = post.bloom.y;
    let knee = threshold * 0.5;
    let soft = clamp(l - threshold + knee, 0.0, 2.0 * knee);
    let contrib = max(soft * soft / (4.0 * knee + 1e-4), l - threshold) / max(l, 1e-4);
    let weighted = c * max(contrib, 0.0);
    return vec4<f32>(weighted * white / (1.0 + luma(weighted) * 0.1), 1.0);
}

@fragment
fn fs_down(in: FsIn) -> @location(0) vec4<f32> {
    return vec4<f32>(down13(in.uv), 1.0);
}

@fragment
fn fs_up(in: FsIn) -> @location(0) vec4<f32> {
    let t = post.bloom.z / vec2<f32>(textureDimensions(src_tex));
    var c = textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).rgb * 4.0;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(-1.0, 0.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(1.0, 0.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(0.0, -1.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(0.0, 1.0), 0.0).rgb * 2.0;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(-1.0, -1.0), 0.0).rgb;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(1.0, -1.0), 0.0).rgb;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(-1.0, 1.0), 0.0).rgb;
    c += textureSampleLevel(src_tex, lin_sampler, in.uv + t * vec2<f32>(1.0, 1.0), 0.0).rgb;
    return vec4<f32>(c / 16.0, 1.0);
}

// Phase 210 : reflets internes et traînée d'un objectif, ajoutés à la lueur. `src_tex` : un niveau
// grossier de la lueur, donc des taches douces.
@fragment
fn fs_flares(in: FsIn) -> @location(0) vec4<f32> {
    var sum = vec3<f32>(0.0);
    if post.camera6.x > 0.0 {
        let back = 0.5 - in.uv;
        let far = clamp(1.0 - length(back) * 1.1, 0.0, 1.0);
        sum += textureSampleLevel(src_tex, lin_sampler, 0.5 + back * 0.45, 0.0).rgb * vec3<f32>(0.5, 0.9, 1.0);
        sum += textureSampleLevel(src_tex, lin_sampler, 0.5 + back * 0.9, 0.0).rgb * vec3<f32>(1.0, 0.7, 0.4) * far;
        sum += textureSampleLevel(src_tex, lin_sampler, 0.5 - back * 1.7, 0.0).rgb * vec3<f32>(0.6, 1.0, 0.6) * far;
        sum *= 0.08 * post.camera6.x;
    }
    if post.camera6.y > 0.0 {
        var streak = vec3<f32>(0.0);
        for (var i = -18; i <= 18; i++) {
            let x = f32(i) / 18.0;
            let at = vec2<f32>(in.uv.x + x * 0.3, in.uv.y);
            let seen = step(0.0, at.x) * step(at.x, 1.0);
            streak += textureSampleLevel(src_tex, lin_sampler, at, 0.0).rgb * exp(-4.0 * abs(x)) * seen;
        }
        sum += streak * vec3<f32>(0.25, 0.5, 1.0) * 0.07 * post.camera6.y;
    }
    return vec4<f32>(sum / max(post.bloom.x, 1e-3), 0.0);
}

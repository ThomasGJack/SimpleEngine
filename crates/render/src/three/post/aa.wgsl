// Anticrénelage sur l'image LDR (encodée gamma) : FXAA et SMAA simplifié (3 passes).

// FXAA (version compacte inspirée de FXAA 3.11 « console »).
fn fxaa(in: FsIn) -> vec4<f32> {
    let t = post.size.zw;
    let rgb_m = textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).rgb;
    let l_nw = luma(textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(-1.0, -1.0) * t, 0.0).rgb);
    let l_ne = luma(textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(1.0, -1.0) * t, 0.0).rgb);
    let l_sw = luma(textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(-1.0, 1.0) * t, 0.0).rgb);
    let l_se = luma(textureSampleLevel(src_tex, lin_sampler, in.uv + vec2<f32>(1.0, 1.0) * t, 0.0).rgb);
    let l_m = luma(rgb_m);
    let l_min = min(l_m, min(min(l_nw, l_ne), min(l_sw, l_se)));
    let l_max = max(l_m, max(max(l_nw, l_ne), max(l_sw, l_se)));
    if l_max - l_min < max(0.0312, l_max * 0.125) {
        return vec4<f32>(rgb_m, 1.0);
    }
    var dir = vec2<f32>(-((l_nw + l_ne) - (l_sw + l_se)), (l_nw + l_sw) - (l_ne + l_se));
    let reduce = max((l_nw + l_ne + l_sw + l_se) * 0.25 * 0.125, 1.0 / 128.0);
    let rcp = 1.0 / (min(abs(dir.x), abs(dir.y)) + reduce);
    dir = clamp(dir * rcp, vec2<f32>(-8.0), vec2<f32>(8.0)) * t;
    let a = 0.5 * (textureSampleLevel(src_tex, lin_sampler, in.uv + dir * (1.0 / 3.0 - 0.5), 0.0).rgb
        + textureSampleLevel(src_tex, lin_sampler, in.uv + dir * (2.0 / 3.0 - 0.5), 0.0).rgb);
    let b = a * 0.5 + 0.25 * (textureSampleLevel(src_tex, lin_sampler, in.uv - dir * 0.5, 0.0).rgb
        + textureSampleLevel(src_tex, lin_sampler, in.uv + dir * 0.5, 0.0).rgb);
    let l_b = luma(b);
    if l_b < l_min || l_b > l_max {
        return vec4<f32>(a, 1.0);
    }
    return vec4<f32>(b, 1.0);
}

fn ldr_luma(uv: vec2<f32>) -> f32 {
    return luma(textureSampleLevel(src_tex, point_sampler, uv, 0.0).rgb);
}

// SMAA 1 : contours par contraste de luminance (r = bord gauche, g = bord haut), avec
// adaptation au contraste local.
@fragment
fn fs_smaa_edges(in: FsIn) -> @location(0) vec4<f32> {
    let t = post.size.zw;
    let l = ldr_luma(in.uv);
    let l_left = ldr_luma(in.uv + vec2<f32>(-1.0, 0.0) * t);
    let l_top = ldr_luma(in.uv + vec2<f32>(0.0, -1.0) * t);
    let threshold = 0.08;
    var e = step(vec2<f32>(threshold), abs(vec2<f32>(l - l_left, l - l_top)));
    if e.x + e.y == 0.0 {
        return vec4<f32>(0.0);
    }
    let l_right = ldr_luma(in.uv + vec2<f32>(1.0, 0.0) * t);
    let l_bottom = ldr_luma(in.uv + vec2<f32>(0.0, 1.0) * t);
    let l_left2 = ldr_luma(in.uv + vec2<f32>(-2.0, 0.0) * t);
    let l_top2 = ldr_luma(in.uv + vec2<f32>(0.0, -2.0) * t);
    let d = abs(vec2<f32>(l - l_left, l - l_top));
    let m = max(
        max(abs(l - l_right), abs(l - l_bottom)),
        max(abs(l_left - l_left2), abs(l_top - l_top2)),
    );
    let max_delta = max(max(d.x, d.y), m);
    e *= step(vec2<f32>(0.5 * max_delta), d);
    return vec4<f32>(e, 0.0, 1.0);
}

fn edge_at(uv: vec2<f32>) -> vec2<f32> {
    return textureSampleLevel(src_tex, point_sampler, uv, 0.0).rg;
}

// SMAA 2 : longueur de chaque ligne de bord (recherche jusqu'à 16 px de chaque côté) →
// poids de mélange (zone couverte approchée par un triangle, maximale aux extrémités).
@fragment
fn fs_smaa_weights(in: FsIn) -> @location(0) vec4<f32> {
    let t = post.size.zw;
    let e = edge_at(in.uv);
    var w = vec2<f32>(0.0);
    if e.y > 0.5 {
        var left = 0.0;
        var right = 0.0;
        for (var i = 1; i <= 16; i++) {
            if edge_at(in.uv + vec2<f32>(-f32(i), 0.0) * t).y < 0.5 { break; }
            left += 1.0;
        }
        for (var i = 1; i <= 16; i++) {
            if edge_at(in.uv + vec2<f32>(f32(i), 0.0) * t).y < 0.5 { break; }
            right += 1.0;
        }
        let len = left + right + 1.0;
        w.x = max(0.0, 0.5 - (min(left, right) + 0.5) / len);
        if len < 2.0 { w.x = 0.25; }
    }
    if e.x > 0.5 {
        var up = 0.0;
        var down = 0.0;
        for (var i = 1; i <= 16; i++) {
            if edge_at(in.uv + vec2<f32>(0.0, -f32(i)) * t).x < 0.5 { break; }
            up += 1.0;
        }
        for (var i = 1; i <= 16; i++) {
            if edge_at(in.uv + vec2<f32>(0.0, f32(i)) * t).x < 0.5 { break; }
            down += 1.0;
        }
        let len = up + down + 1.0;
        w.y = max(0.0, 0.5 - (min(up, down) + 0.5) / len);
        if len < 2.0 { w.y = 0.25; }
    }
    return vec4<f32>(w, 0.0, 1.0);
}

// SMAA 3 : mélange avec les voisins selon les poids (le pixel et ses voisins bas / droite).
fn smaa_blend(in: FsIn) -> vec4<f32> {
    let t = post.size.zw;
    let own = textureSampleLevel(aux1_tex, point_sampler, in.uv, 0.0).rg;
    let w_top = own.x;
    let w_left = own.y;
    let w_bottom = textureSampleLevel(aux1_tex, point_sampler, in.uv + vec2<f32>(0.0, t.y), 0.0).x;
    let w_right = textureSampleLevel(aux1_tex, point_sampler, in.uv + vec2<f32>(t.x, 0.0), 0.0).y;
    let c = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0).rgb;
    let total = w_top + w_left + w_bottom + w_right;
    if total <= 0.0 {
        return vec4<f32>(c, 1.0);
    }
    let top = textureSampleLevel(src_tex, point_sampler, in.uv - vec2<f32>(0.0, t.y), 0.0).rgb;
    let bottom = textureSampleLevel(src_tex, point_sampler, in.uv + vec2<f32>(0.0, t.y), 0.0).rgb;
    let left = textureSampleLevel(src_tex, point_sampler, in.uv - vec2<f32>(t.x, 0.0), 0.0).rgb;
    let right = textureSampleLevel(src_tex, point_sampler, in.uv + vec2<f32>(t.x, 0.0), 0.0).rgb;
    let mixed = c * max(1.0 - total, 0.0) + top * w_top + bottom * w_bottom + left * w_left + right * w_right;
    return vec4<f32>(mixed / max(max(1.0 - total, 0.0) + total, 1e-4), 1.0);
}

@fragment
fn fs_fxaa(in: FsIn) -> @location(0) vec4<f32> {
    return fxaa(in);
}

// Phase 96 : même passe, écrite directement dans la cible (passe finale fusionnée).
@fragment
fn fs_fxaa_out(in: FsIn) -> @location(0) vec4<f32> {
    return encode_out(fxaa(in));
}

@fragment
fn fs_smaa_blend(in: FsIn) -> @location(0) vec4<f32> {
    return smaa_blend(in);
}

// Phase 96 : même passe, écrite directement dans la cible (passe finale fusionnée).
@fragment
fn fs_smaa_blend_out(in: FsIn) -> @location(0) vec4<f32> {
    return encode_out(smaa_blend(in));
}

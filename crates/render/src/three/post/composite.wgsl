// Composition finale HDR → LDR : aberration chromatique, bloom (aux1), exposition (aux2),
// tone mapping, étalonnage, LUT (aux3), vignette, grain. Sortie encodée sRGB (gamma).

// Une lumière vive et très colorée déborde sur les trois couches d'un film ou d'un capteur : elle
// pâlit au lieu de saturer (sans cela, une flamme orange devient jaune citron). Les gris et tout
// ce qui n'éblouit pas restent inchangés.
fn overflow(c: vec3<f32>) -> vec3<f32> {
    let peak = max(c.r, max(c.g, c.b));
    let spill = 0.2 * smoothstep(0.0, 4.0, log2(max(peak, 1.0)));
    return mix(c, vec3<f32>(luma(c)), spill);
}

fn tonemap_aces(c: vec3<f32>) -> vec3<f32> {
    let x = overflow(c);
    return clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
}

// AgX (approximation polynomiale de Benjamin Wrensch), sortie linéaire.
fn tonemap_agx(c: vec3<f32>) -> vec3<f32> {
    let m_in = mat3x3<f32>(
        vec3<f32>(0.842479062253094, 0.0423282422610123, 0.0423756549057051),
        vec3<f32>(0.0784335999999992, 0.878468636469772, 0.0784336),
        vec3<f32>(0.0792237451477643, 0.0791661274605434, 0.879142973793104),
    );
    let m_out = mat3x3<f32>(
        vec3<f32>(1.19687900512017, -0.0528968517574562, -0.0529716355144438),
        vec3<f32>(-0.0980208811401368, 1.15190312990417, -0.0980434501171241),
        vec3<f32>(-0.0990297440797205, -0.0989611768448433, 1.15107367264116),
    );
    let min_ev = -12.47393;
    let max_ev = 4.026069;
    var v = m_in * max(c, vec3<f32>(1e-10));
    v = clamp(log2(v), vec3<f32>(min_ev), vec3<f32>(max_ev));
    v = (v - min_ev) / (max_ev - min_ev);
    let v2 = v * v;
    let v4 = v2 * v2;
    v = 15.5 * v4 * v2 - 40.14 * v4 * v + 31.96 * v4 - 6.868 * v2 * v + 0.4298 * v2 + 0.1191 * v - 0.00232;
    v = m_out * v;
    return srgb_to_linear(clamp(v, vec3<f32>(0.0), vec3<f32>(1.0)));
}

fn tonemap(c: vec3<f32>) -> vec3<f32> {
    let mode = i32(post.grading2.w + 0.5);
    if mode == 1 {
        let l = luma(c);
        let white2 = 16.0;
        let nl = l * (1.0 + l / white2) / (1.0 + l);
        return clamp(c * (nl / max(l, 1e-5)), vec3<f32>(0.0), vec3<f32>(1.0));
    }
    if mode == 2 {
        return tonemap_aces(c);
    }
    if mode == 3 {
        return tonemap_agx(c);
    }
    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

// Phase 124 : sur un écran HDR, les tons sombres et moyens restent ceux de l'image ordinaire ;
// au-dessus, la même courbe étirée jusqu'à la marge de l'écran prend le relais.
fn tonemap_display(c: vec3<f32>) -> vec3<f32> {
    let sdr = tonemap(c);
    let headroom = post.jitter.z;
    if headroom <= 1.001 {
        return sdr;
    }
    let wide = max(sdr, headroom * tonemap(c / headroom));
    let level = max(sdr.r, max(sdr.g, sdr.b));
    return mix(sdr, wide, smoothstep(0.35, 0.95, level));
}

// Phase 124 : étalonnage par zone de luminosité, teinte et vibrance.
fn grade_tones(c: vec3<f32>) -> vec3<f32> {
    let l = luma(c);
    let dark = 1.0 - smoothstep(0.0, 0.5, l);
    let bright = smoothstep(0.5, 1.0, l);
    var g = c + 0.25 * (post.grading_shadows.rgb * dark
        + post.grading_midtones.rgb * (1.0 - dark - bright)
        + post.grading_highlights.rgb * bright);
    let hue = post.grading_midtones.w;
    if hue != 0.0 {
        // Rotation autour de l'axe des gris.
        let axis = vec3<f32>(0.57735027);
        g = g * cos(hue) + cross(axis, g) * sin(hue) + axis * dot(axis, g) * (1.0 - cos(hue));
    }
    // Vibrance : sature surtout les couleurs ternes, épargne celles qui sont déjà vives.
    let spread = max(g.r, max(g.g, g.b)) - min(g.r, min(g.g, g.b));
    let boost = 1.0 + post.grading_shadows.w * (1.0 - clamp(spread, 0.0, 1.0));
    return mix(vec3<f32>(luma(g)), g, boost);
}

// LUT en bande : N tuiles N×N côte à côte (bleu = tuile, rouge = x, vert = y).
fn apply_lut(c: vec3<f32>) -> vec3<f32> {
    let n = post.misc.w;
    let dims = vec2<f32>(textureDimensions(aux3_tex));
    let b = clamp(c.b, 0.0, 1.0) * (n - 1.0);
    let b0 = floor(b);
    let b1 = min(b0 + 1.0, n - 1.0);
    let xy = clamp(c.rg, vec2<f32>(0.0), vec2<f32>(1.0)) * (n - 1.0) + 0.5;
    let uv0 = vec2<f32>((b0 * n + xy.x) / dims.x, xy.y / dims.y);
    let uv1 = vec2<f32>((b1 * n + xy.x) / dims.x, xy.y / dims.y);
    let c0 = textureSampleLevel(aux3_tex, lin_sampler, uv0, 0.0).rgb;
    let c1 = textureSampleLevel(aux3_tex, lin_sampler, uv1, 0.0).rgb;
    return mix(c0, c1, b - b0);
}

fn composite(in: FsIn) -> vec4<f32> {
    var color: vec3<f32>;
    let ca = post.fx.w;
    if ca > 0.0 {
        let dir = (in.uv - 0.5) * ca * 0.012;
        color = vec3<f32>(
            textureSampleLevel(src_tex, lin_sampler, in.uv - dir, 0.0).r,
            textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).g,
            textureSampleLevel(src_tex, lin_sampler, in.uv + dir, 0.0).b,
        );
    } else {
        color = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0).rgb;
    }
    if post.bloom.w > 0.5 {
        color += textureSampleLevel(aux1_tex, lin_sampler, in.uv, 0.0).rgb * post.bloom.x;
    }
    // Exposition : EXPOSURE_KEY / luminance moyenne, corrigée par la compensation.
    var ev = post.exposure.y;
    if post.exposure.x > 0.5 {
        let avg = textureLoad(aux2_tex, vec2<i32>(0, 0), 0).r;
        ev += log2(EXPOSURE_KEY) - avg;
    }
    color *= exp2(ev);
    color = tonemap_display(color);
    let top = vec3<f32>(post.jitter.w);
    var g = linear_to_srgb(color);
    if post.grading2.x > 0.5 {
        // Balance des blancs simple (température / teinte).
        let wb = vec3<f32>(1.0 + post.grading.z * 0.1 + post.grading.w * 0.05, 1.0 - post.grading.w * 0.1, 1.0 - post.grading.z * 0.1 + post.grading.w * 0.05);
        g = g * wb;
        g = (g - 0.5) * post.grading.x + 0.5;
        let l = luma(g);
        g = mix(vec3<f32>(l), g, post.grading.y);
        g = clamp(grade_tones(g), vec3<f32>(0.0), top);
        if post.grading2.y > 0.5 {
            // Au-delà du blanc (HDR), la LUT s'applique à la couleur ramenée à 1.
            let over = max(1.0, max(g.r, max(g.g, g.b)));
            g = mix(g, apply_lut(g / over) * over, post.grading2.z);
        }
    }
    if post.fx.x > 0.0 {
        let d = length((in.uv - 0.5) * vec2<f32>(post.size.x * post.size.w, 1.0));
        let inner = 0.75 - 0.45 * post.fx.y;
        let v = smoothstep(inner, inner + 0.25 + 0.5 * post.fx.y, d);
        g *= 1.0 - v * post.fx.x;
    }
    if post.fx.z > 0.0 {
        let n = hash12(in.pos.xy + fract(post.frame.x * 13.37) * 1000.0) - 0.5;
        g += n * post.fx.z * 0.15;
    }
    // Alpha de la scène conservé seulement si un fond transparent est demandé (imposteurs).
    var alpha = 1.0;
    if post.misc.z > 0.5 {
        alpha = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0).a;
    }
    return vec4<f32>(clamp(g, vec3<f32>(0.0), top), alpha);
}

@fragment
fn fs_composite(in: FsIn) -> @location(0) vec4<f32> {
    return composite(in);
}

// Phase 96 : même passe, écrite directement dans la cible (passe finale fusionnée).
@fragment
fn fs_composite_out(in: FsIn) -> @location(0) vec4<f32> {
    return encode_out(composite(in));
}

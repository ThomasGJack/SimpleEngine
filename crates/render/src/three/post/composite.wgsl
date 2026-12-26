// Composition finale HDR → LDR : aberration chromatique, bloom (aux1), exposition (aux2),
// tone mapping, étalonnage, LUT (aux3), vignette, grain. Sortie encodée sRGB (gamma).

fn tonemap_aces(x: vec3<f32>) -> vec3<f32> {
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

// Phase 210 : lumière d'ensemble de chaque zone (log2), voir `fs_zones`.
@group(0) @binding(12) var zones_tex: texture_2d<f32>;

// Point de l'image formée par un objectif sans défaut qui arrive en `uv` : distorsion et
// respiration. L'image reste pleine, sans bord noir.
fn through_lens(uv: vec2<f32>) -> vec2<f32> {
    let aspect = post.size.x * post.size.w;
    let half_diagonal = 0.5 * length(vec2<f32>(aspect, 1.0));
    let p = (uv - 0.5) * vec2<f32>(aspect, 1.0) / half_diagonal;
    let k = post.camera5.x;
    let edge = min(aspect, 1.0) * 0.5 / half_diagonal;
    let fit = select(1.0 + k * edge * edge, 1.0 + k, k > 0.0);
    var scale = (1.0 + k * dot(p, p)) / fit;
    if post.camera5.y > 0.0 {
        scale /= mix(1.0, camera_extension(), post.camera5.y);
    }
    return (uv - 0.5) * scale + 0.5;
}

// Lumière perdue vers les coins : loi en cosinus puissance quatre de l'angle, à travers
// l'objectif. Un objectif réel la corrige en partie, d'où le dosage.
fn corner_light(uv: vec2<f32>) -> f32 {
    let p = (uv - 0.5) * vec2<f32>(1.0, post.size.y * post.size.z) * post.camera0.y;
    let t = length(p) / (post.camera0.z * camera_extension());
    let c = 1.0 / (1.0 + t * t);
    return mix(1.0, c * c, post.camera5.z);
}

// Reflets internes : images retournées des lumières vives, teintées par les traitements des
// lentilles ; traînée bleue d'un objectif anamorphique.
fn flares(uv: vec2<f32>, pixel: vec2<f32>) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    if post.camera6.x > 0.0 {
        let back = 0.5 - uv;
        let far = clamp(1.0 - length(back) * 1.1, 0.0, 1.0);
        sum += textureSampleLevel(aux1_tex, lin_sampler, 0.5 + back * 0.45, 0.0).rgb * vec3<f32>(0.5, 0.9, 1.0);
        sum += textureSampleLevel(aux1_tex, lin_sampler, 0.5 + back * 0.9, 0.0).rgb * vec3<f32>(1.0, 0.7, 0.4) * far;
        sum += textureSampleLevel(aux1_tex, lin_sampler, 0.5 - back * 1.7, 0.0).rgb * vec3<f32>(0.6, 1.0, 0.6) * far;
        sum *= 0.03 * post.camera6.x;
    }
    if post.camera6.y > 0.0 {
        let shift = ign(pixel) - 0.5;
        var streak = vec3<f32>(0.0);
        for (var i = -8; i <= 8; i++) {
            let x = (f32(i) + shift) / 8.0;
            let at = vec2<f32>(uv.x + x * 0.3, uv.y);
            let seen = step(0.0, at.x) * step(at.x, 1.0);
            streak += textureSampleLevel(aux1_tex, lin_sampler, at, 0.0).rgb * exp(-4.0 * abs(x)) * seen;
        }
        sum += streak * vec3<f32>(0.25, 0.5, 1.0) * 0.04 * post.camera6.y;
    }
    return sum;
}

// Gain (log2) d'une zone sombre : moitié de son écart avec le reste de l'image. Les voisins de
// lumière très différente ne comptent pas, donc pas de halo autour d'une fenêtre.
fn zone_gain(uv: vec2<f32>, color: vec3<f32>, middle: f32) -> f32 {
    let own = log2(max(luma(color), 1e-6));
    var sum = own * 0.5;
    var weight = 0.5;
    for (var i = 0; i < 16; i++) {
        let r = sqrt((f32(i) + 0.5) / 16.0) * 0.07;
        let a = f32(i) * 2.39996323;
        let at = uv + vec2<f32>(cos(a), sin(a) * post.size.x * post.size.w) * r;
        let l = textureSampleLevel(zones_tex, lin_sampler, at, 0.0).r;
        let d = (l - own) / 2.5;
        let w = exp(-d * d);
        sum += l * w;
        weight += w;
    }
    return clamp(0.6 * (middle - 1.0 - sum / weight), 0.0, 3.0) * post.camera6.z;
}

fn normal3(p: vec2<f32>) -> vec3<f32> {
    let seed = p + fract(post.frame.z * 0.618034) * 917.0;
    let u = vec3<f32>(hash12(seed), hash12(seed + 31.7), hash12(seed + 67.3));
    let v = vec3<f32>(hash12(seed + 113.1), hash12(seed + 151.9), hash12(seed + 199.3));
    return sqrt(-2.0 * log(max(u, vec3<f32>(1e-6)))) * cos(6.2831853 * v);
}

// Bruit du capteur, avant la courbe : arrivée des photons (racine du nombre d'électrons) et
// lecture. 1400 électrons par µm² à saturation et 100 ISO, 3 électrons de lecture par photosite de
// 36 µm² : ordre de grandeur des capteurs actuels.
fn sensor_noise(color: vec3<f32>, pixel: vec2<f32>) -> vec3<f32> {
    let side = post.camera0.y * 1e6 * post.size.z;
    let area = side * side;
    let full = 1400.0 * area * exp2(-camera_settings().z);
    let electrons = max(color, vec3<f32>(0.0)) * full;
    let sigma = sqrt(electrons + 9.0 * area / 36.0) / full;
    return max(color + normal3(pixel) * sigma * post.camera3.w, vec3<f32>(0.0));
}

fn composite(at: FsIn) -> vec4<f32> {
    var in = at;
    let camera = camera_on();
    let bent = camera && (post.camera5.x != 0.0 || post.camera5.y > 0.0);
    if bent {
        in.uv = through_lens(at.uv);
    }
    var color: vec3<f32>;
    let ca = post.fx.w;
    if ca > 0.0 {
        let dir = (in.uv - 0.5) * ca * 0.012;
        color = vec3<f32>(
            textureSampleLevel(src_tex, lin_sampler, in.uv - dir, 0.0).r,
            textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).g,
            textureSampleLevel(src_tex, lin_sampler, in.uv + dir, 0.0).b,
        );
    } else if camera && post.camera5.w > 0.0 {
        // Franges latérales : les couleurs ne grossissent pas pareil.
        let dir = (in.uv - 0.5) * dot(in.uv - 0.5, in.uv - 0.5) * post.camera5.w * 0.012;
        color = vec3<f32>(
            textureSampleLevel(src_tex, lin_sampler, in.uv - dir, 0.0).r,
            textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).g,
            textureSampleLevel(src_tex, lin_sampler, in.uv + dir, 0.0).b,
        );
    } else if bent {
        color = textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).rgb;
    } else {
        color = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0).rgb;
    }
    let scene_color = color;
    if post.bloom.w > 0.5 {
        color += textureSampleLevel(aux1_tex, lin_sampler, in.uv, 0.0).rgb * post.bloom.x;
        if camera && (post.camera6.x > 0.0 || post.camera6.y > 0.0) {
            color += flares(in.uv, in.pos.xy);
        }
    }
    // Exposition : EXPOSURE_KEY / luminance moyenne, corrigée par la compensation.
    var ev = post.exposure.y;
    if post.exposure.x > 0.5 {
        let avg = textureLoad(aux2_tex, vec2<i32>(0, 0), 0).r;
        ev += log2(EXPOSURE_KEY) - avg;
    }
    if camera {
        if post.camera0.x > 1.5 {
            // Exposition des réglages : la lumière que la cellule attend pour cet EV donne le gris
            // moyen. À l'œil, c'est la clé du moteur qui sert de gris.
            let s = camera_settings();
            let gray = select(EXPOSURE_KEY, post.camera6.w, post.camera0.w > 0.5 || camera_manual());
            ev = log2(gray * 8.0 * post.camera2.w) - (2.0 * s.x + s.y - s.z + s.w);
        }
        if post.camera5.z > 0.0 {
            color *= corner_light(at.uv);
        }
        if post.camera6.z > 0.0 {
            let state = textureLoad(camera_tex, vec2<i32>(0, 0), 0);
            let middle = state.x + state.y - select(0.0, 1.0, state.y > 0.5) - log2(post.camera2.w * 8.0);
            ev += zone_gain(in.uv, scene_color, middle);
        }
    }
    color *= exp2(ev);
    if camera && post.camera3.w > 0.0 {
        color = sensor_noise(color, at.pos.xy);
    }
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
        let d = length((at.uv - 0.5) * vec2<f32>(post.size.x * post.size.w, 1.0));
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

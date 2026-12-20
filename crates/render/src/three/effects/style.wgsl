// Style de l'image (phase 23) : toon, PS1, peint, contours sur la profondeur.

struct Style {
    // mode (0 réaliste, 1 toon, 2 ps1, 3 peint), contour (px), taille de pixel, niveaux.
    params: vec4<f32>,
    // rgb : couleur du contour ; w : rayon du pinceau.
    outline: vec4<f32>,
    // largeur, hauteur, near, far.
    viewport: vec4<f32>,
};

@group(0) @binding(0) var<uniform> style: Style;
@group(0) @binding(1) var color_tex: texture_2d<f32>;
@group(0) @binding(2) var depth_tex: texture_2d<f32>;

@vertex
fn vs_style(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn texel(p: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(style.viewport.xy);
    return textureLoad(color_tex, clamp(p, vec2<i32>(0), size - 1), 0).rgb;
}

fn linear_depth(p: vec2<i32>) -> f32 {
    // La profondeur peut être à la résolution interne (render_scale) : on la remet à l'échelle.
    let dsize = vec2<i32>(textureDimensions(depth_tex));
    let q = vec2<i32>(vec2<f32>(p) * vec2<f32>(dsize) / style.viewport.xy);
    let d = textureLoad(depth_tex, clamp(q, vec2<i32>(0), dsize - 1), 0).r;
    let near = style.viewport.z;
    let far = style.viewport.w;
    return near * far / (far - d * (far - near));
}

fn edge(p: vec2<i32>, width: f32) -> f32 {
    if width <= 0.0 {
        return 0.0;
    }
    let o = i32(max(width, 1.0));
    let c = linear_depth(p);
    let a = linear_depth(p + vec2<i32>(o, 0));
    let b = linear_depth(p - vec2<i32>(o, 0));
    let d = linear_depth(p + vec2<i32>(0, o));
    let e = linear_depth(p - vec2<i32>(0, o));
    let diff = max(max(abs(a - c), abs(b - c)), max(abs(d - c), abs(e - c)));
    return smoothstep(0.04, 0.08, diff / max(c, 1e-3));
}

fn bayer(p: vec2<i32>) -> f32 {
    let m = array<f32, 16>(0.0, 8.0, 2.0, 10.0, 12.0, 4.0, 14.0, 6.0, 3.0, 11.0, 1.0, 9.0, 15.0, 7.0, 13.0, 5.0);
    let i = (p.x & 3) + (p.y & 3) * 4;
    return m[i] / 16.0 - 0.5;
}

fn kuwahara(p: vec2<i32>, r: i32) -> vec3<f32> {
    var best = vec3<f32>(0.0);
    var best_var = 1e9;
    for (var q = 0; q < 4; q++) {
        let sx = select(-1, 1, (q & 1) == 1);
        let sy = select(-1, 1, (q & 2) == 2);
        var sum = vec3<f32>(0.0);
        var sum2 = vec3<f32>(0.0);
        var n = 0.0;
        for (var y = 0; y <= r; y++) {
            for (var x = 0; x <= r; x++) {
                let c = texel(p + vec2<i32>(x * sx, y * sy));
                sum += c;
                sum2 += c * c;
                n += 1.0;
            }
        }
        let mean = sum / n;
        let v = sum2 / n - mean * mean;
        let total = v.r + v.g + v.b;
        if total < best_var {
            best_var = total;
            best = mean;
        }
    }
    return best;
}

@fragment
fn fs_style(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let mode = u32(style.params.x + 0.5);
    var p = vec2<i32>(frag.xy);
    var color = texel(p);
    var outline = style.params.y;
    let levels = max(style.params.w, 2.0) - 1.0;
    switch mode {
        case 1u: {
            // Toon : luminance en aplats, teinte conservée.
            let l = dot(color, vec3<f32>(0.299, 0.587, 0.114));
            let q = floor(l * levels + 0.5) / levels;
            color = color * (q / max(l, 1e-3));
            outline = max(outline, 1.5);
        }
        case 2u: {
            // PS1 : gros pixels, couleurs réduites avec tramage ordonné.
            let s = i32(max(style.params.z, 1.0));
            p = (p / s) * s + vec2<i32>(s / 2);
            color = texel(p);
            color = floor(color * levels + 0.5 + bayer(p / s) * 0.9) / levels;
        }
        case 3u: {
            color = kuwahara(p, i32(max(style.outline.w, 1.0)));
        }
        default: {}
    }
    let e = edge(p, outline);
    color = mix(color, style.outline.rgb, e);
    return vec4<f32>(clamp(color, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}

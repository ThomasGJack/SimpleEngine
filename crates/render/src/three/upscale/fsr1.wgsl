// Phase 24 : AMD FidelityFX Super Resolution 1 (EASU + RCAS), portage WGSL.
// D'après ffx_fsr1.h (version 32 bits) — Copyright (c) 2021 Advanced Micro Devices, Inc.
// Licence MIT : voir LICENSE-FSR1.txt à côté de ce fichier.
// Les échantillons sont lus avec textureLoad (pas de gather) ; mode 0 = bilinéaire simple.

struct Params {
    // Taille de l'image source (rendue) puis de la sortie.
    sizes: vec4<f32>,
    // x : netteté RCAS (linéaire, 1 = maximum), y : mode (0 bilinéaire, 1 FSR).
    options: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

@vertex
fn vs_full(@builtin(vertex_index) vi: u32) -> @builtin(position) vec4<f32> {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn tap(p: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(params.sizes.xy);
    return textureLoad(source, clamp(p, vec2<i32>(0), size - 1), 0).rgb;
}

fn luma2(c: vec3<f32>) -> f32 {
    return c.b * 0.5 + (c.r * 0.5 + c.g);
}

fn easu_set(
    dir: ptr<function, vec2<f32>>,
    len: ptr<function, f32>,
    w: f32,
    la: f32, lb: f32, lc: f32, ld: f32, le: f32,
) {
    let dc = ld - lc;
    let cb = lc - lb;
    var len_x = max(abs(dc), abs(cb));
    len_x = 1.0 / max(len_x, 1e-8);
    let dir_x = ld - lb;
    (*dir).x += dir_x * w;
    len_x = clamp(abs(dir_x) * len_x, 0.0, 1.0);
    len_x *= len_x;
    *len += len_x * w;
    let ec = le - lc;
    let ca = lc - la;
    var len_y = max(abs(ec), abs(ca));
    len_y = 1.0 / max(len_y, 1e-8);
    let dir_y = le - la;
    (*dir).y += dir_y * w;
    len_y = clamp(abs(dir_y) * len_y, 0.0, 1.0);
    len_y *= len_y;
    *len += len_y * w;
}

fn easu_tap(
    ac: ptr<function, vec3<f32>>,
    aw: ptr<function, f32>,
    off: vec2<f32>,
    dir: vec2<f32>,
    len: vec2<f32>,
    lob: f32,
    clp: f32,
    c: vec3<f32>,
) {
    var v = vec2<f32>(off.x * dir.x + off.y * dir.y, off.x * (-dir.y) + off.y * dir.x);
    v *= len;
    let d2 = min(v.x * v.x + v.y * v.y, clp);
    var wb = 2.0 / 5.0 * d2 - 1.0;
    var wa = lob * d2 - 1.0;
    wb *= wb;
    wa *= wa;
    wb = 25.0 / 16.0 * wb - (25.0 / 16.0 - 1.0);
    let w = wb * wa;
    *ac += c * w;
    *aw += w;
}

fn easu(ip: vec2<f32>) -> vec3<f32> {
    let src = params.sizes.xy;
    let dst = params.sizes.zw;
    // Position du texel 'f' dans la source.
    var pp = ip * (src / dst) + (0.5 * src / dst - 0.5);
    let fp = floor(pp);
    pp -= fp;
    let f = vec2<i32>(fp);
    //    b c
    //  e f g h
    //  i j k l
    //    n o
    let b = tap(f + vec2<i32>(0, -1));
    let c = tap(f + vec2<i32>(1, -1));
    let e = tap(f + vec2<i32>(-1, 0));
    let ff = tap(f);
    let g = tap(f + vec2<i32>(1, 0));
    let h = tap(f + vec2<i32>(2, 0));
    let i = tap(f + vec2<i32>(-1, 1));
    let j = tap(f + vec2<i32>(0, 1));
    let k = tap(f + vec2<i32>(1, 1));
    let l = tap(f + vec2<i32>(2, 1));
    let n = tap(f + vec2<i32>(0, 2));
    let o = tap(f + vec2<i32>(1, 2));
    let bl = luma2(b);
    let cl = luma2(c);
    let el = luma2(e);
    let fl = luma2(ff);
    let gl = luma2(g);
    let hl = luma2(h);
    let il = luma2(i);
    let jl = luma2(j);
    let kl = luma2(k);
    let ll = luma2(l);
    let nl = luma2(n);
    let ol = luma2(o);
    var dir = vec2<f32>(0.0);
    var len = 0.0;
    easu_set(&dir, &len, (1.0 - pp.x) * (1.0 - pp.y), bl, el, fl, gl, jl);
    easu_set(&dir, &len, pp.x * (1.0 - pp.y), cl, fl, gl, hl, kl);
    easu_set(&dir, &len, (1.0 - pp.x) * pp.y, fl, il, jl, kl, nl);
    easu_set(&dir, &len, pp.x * pp.y, gl, jl, kl, ll, ol);
    let dir2 = dir * dir;
    var dir_r = dir2.x + dir2.y;
    let zero = dir_r < 1.0 / 32768.0;
    dir_r = select(inverseSqrt(max(dir_r, 1e-12)), 1.0, zero);
    dir.x = select(dir.x, 1.0, zero);
    dir *= dir_r;
    len = len * 0.5;
    len *= len;
    let stretch = (dir.x * dir.x + dir.y * dir.y) / max(max(abs(dir.x), abs(dir.y)), 1e-8);
    let len2 = vec2<f32>(1.0 + (stretch - 1.0) * len, 1.0 - 0.5 * len);
    let lob = 0.5 + ((1.0 / 4.0 - 0.04) - 0.5) * len;
    let clp = 1.0 / lob;
    let min4 = min(min(ff, g), min(j, k));
    let max4 = max(max(ff, g), max(j, k));
    var ac = vec3<f32>(0.0);
    var aw = 0.0;
    easu_tap(&ac, &aw, vec2<f32>(0.0, -1.0) - pp, dir, len2, lob, clp, b);
    easu_tap(&ac, &aw, vec2<f32>(1.0, -1.0) - pp, dir, len2, lob, clp, c);
    easu_tap(&ac, &aw, vec2<f32>(-1.0, 1.0) - pp, dir, len2, lob, clp, i);
    easu_tap(&ac, &aw, vec2<f32>(0.0, 1.0) - pp, dir, len2, lob, clp, j);
    easu_tap(&ac, &aw, vec2<f32>(0.0, 0.0) - pp, dir, len2, lob, clp, ff);
    easu_tap(&ac, &aw, vec2<f32>(-1.0, 0.0) - pp, dir, len2, lob, clp, e);
    easu_tap(&ac, &aw, vec2<f32>(1.0, 1.0) - pp, dir, len2, lob, clp, k);
    easu_tap(&ac, &aw, vec2<f32>(2.0, 1.0) - pp, dir, len2, lob, clp, l);
    easu_tap(&ac, &aw, vec2<f32>(2.0, 0.0) - pp, dir, len2, lob, clp, h);
    easu_tap(&ac, &aw, vec2<f32>(1.0, 0.0) - pp, dir, len2, lob, clp, g);
    easu_tap(&ac, &aw, vec2<f32>(1.0, 2.0) - pp, dir, len2, lob, clp, o);
    easu_tap(&ac, &aw, vec2<f32>(0.0, 2.0) - pp, dir, len2, lob, clp, n);
    return min(max4, max(min4, ac / aw));
}

// Passe 1 : agrandissement (EASU, ou bilinéaire en mode 0).
@fragment
fn fs_easu(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let ip = floor(pos.xy);
    if params.options.y < 0.5 {
        let uv = pos.xy / params.sizes.zw;
        return vec4<f32>(textureSampleLevel(source, linear_sampler, uv, 0.0).rgb, 1.0);
    }
    return vec4<f32>(easu(ip), 1.0);
}

const RCAS_LIMIT: f32 = 0.25 - 1.0 / 16.0;

fn out_tap(p: vec2<i32>) -> vec3<f32> {
    let size = vec2<i32>(params.sizes.zw);
    return textureLoad(source, clamp(p, vec2<i32>(0), size - 1), 0).rgb;
}

// Passe 2 : affûtage adaptatif au contraste (RCAS), à la taille de sortie.
@fragment
fn fs_rcas(@builtin(position) pos: vec4<f32>) -> @location(0) vec4<f32> {
    let sp = vec2<i32>(floor(pos.xy));
    let b = out_tap(sp + vec2<i32>(0, -1));
    let d = out_tap(sp + vec2<i32>(-1, 0));
    let e = out_tap(sp);
    let f = out_tap(sp + vec2<i32>(1, 0));
    let h = out_tap(sp + vec2<i32>(0, 1));
    let sharpness = params.options.x;
    if sharpness <= 0.0 {
        return vec4<f32>(e, 1.0);
    }
    let mn4 = min(min(b, d), min(f, h));
    let mx4 = max(max(b, d), max(f, h));
    let hit_min = min(mn4, e) / max(4.0 * mx4, vec3<f32>(1e-5));
    let hit_max = (1.0 - max(mx4, e)) / min(4.0 * mn4 - 4.0, vec3<f32>(-1e-5));
    let lobe3 = max(-hit_min, hit_max);
    let lobe = max(-RCAS_LIMIT, min(max(max(lobe3.r, lobe3.g), lobe3.b), 0.0)) * sharpness;
    let rcp_l = 1.0 / (4.0 * lobe + 1.0);
    return vec4<f32>((lobe * (b + d + h + f) + e) * rcp_l, 1.0);
}

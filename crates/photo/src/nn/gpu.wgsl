// Opérations des réseaux sur la carte graphique (phase 216). Chaque opération est un point
// d'entrée ; toutes partagent les mêmes liaisons, et `p` porte les dimensions.

struct Params {
    a: vec4<u32>,
    b: vec4<u32>,
    f: vec4<f32>,
}

@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> x: array<f32>;
@group(0) @binding(2) var<storage, read> y: array<f32>;
@group(0) @binding(3) var<storage, read> z: array<f32>;
@group(0) @binding(4) var<storage, read> u: array<f32>;
@group(0) @binding(5) var<storage, read> index: array<u32>;
@group(0) @binding(6) var<storage, read_write> out: array<f32>;
// Mêmes tampons, lus quatre nombres à la fois.
@group(0) @binding(1) var<storage, read> x4: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> y4: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> z4: array<vec4<f32>>;

fn erf(v: f32) -> f32 {
    let a = abs(v);
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let q = t * (0.2548296 + t * (-0.28449672 + t * (1.4214138 + t * (-1.453152 + t * 1.0614054))));
    return sign(v) * (1.0 - q * exp(-min(a * a, 80.0)));
}

fn gelu(v: f32) -> f32 {
    return 0.5 * v * (1.0 + erf(v * 0.70710678));
}

fn sigmoid(v: f32) -> f32 {
    return 1.0 / (1.0 + exp(clamp(-v, -80.0, 80.0)));
}

// x [n, c] · yᵀ [o, c] + z : un bloc de 4 × 4 sorties par invocation.
// a = (n, c, o, biais ?)
@compute @workgroup_size(8, 8)
fn linear(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = p.a.x;
    let c4 = p.a.y / 4u;
    let o = p.a.z;
    let r = vec4<u32>(0u, 1u, 2u, 3u) + id.y * 4u;
    let q = vec4<u32>(0u, 1u, 2u, 3u) + id.x * 4u;
    if r.x >= n || q.x >= o {
        return;
    }
    let rs = min(r, vec4<u32>(n - 1u)) * c4;
    let qs = min(q, vec4<u32>(o - 1u)) * c4;
    var s: mat4x4<f32>;
    for (var k = 0u; k < c4; k++) {
        let w = mat4x4<f32>(y4[qs.x + k], y4[qs.y + k], y4[qs.z + k], y4[qs.w + k]);
        s[0] += x4[rs.x + k] * w;
        s[1] += x4[rs.y + k] * w;
        s[2] += x4[rs.z + k] * w;
        s[3] += x4[rs.w + k] * w;
    }
    for (var i = 0u; i < 4u; i++) {
        for (var j = 0u; j < 4u; j++) {
            if r[i] < n && q[j] < o {
                var v = s[i][j];
                if p.a.w == 1u {
                    v += z[q[j]];
                }
                out[r[i] * o + q[j]] = v;
            }
        }
    }
}

// Normalisation par ligne : x [n, c], échelle y, décalage z. a = (n, c), f.x = eps
var<workgroup> part: array<f32, 64>;
@compute @workgroup_size(64)
fn layer_norm(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) i: u32,
) {
    let c = p.a.y;
    let row = wg.x + wg.y * 32768u;
    let at = row * c;
    if row >= p.a.x {
        return;
    }
    var s = 0.0;
    for (var k = i; k < c; k += 64u) {
        s += x[at + k];
    }
    part[i] = s;
    workgroupBarrier();
    var mean = 0.0;
    for (var k = 0u; k < 64u; k++) {
        mean += part[k];
    }
    mean /= f32(c);
    workgroupBarrier();
    s = 0.0;
    for (var k = i; k < c; k += 64u) {
        let d = x[at + k] - mean;
        s += d * d;
    }
    part[i] = s;
    workgroupBarrier();
    var variance = 0.0;
    for (var k = 0u; k < 64u; k++) {
        variance += part[k];
    }
    let g = 1.0 / sqrt(variance / f32(c) + p.f.x);
    for (var k = i; k < c; k += 64u) {
        out[at + k] = (x[at + k] - mean) * g * y[k] + z[k];
    }
}

// Attention : une ligne d'une tête par groupe. Questions x, clés y, valeurs z, biais u,
// sorte de biais par paquet index. a = (n, m, c, têtes), b = (biais ?, …)
var<workgroup> score: array<f32, SCORES>;
var<workgroup> high: array<f32, 64>;
@compute @workgroup_size(64)
fn attention(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) i: u32,
) {
    let n = p.a.x;
    let m = p.a.y;
    let c = p.a.z;
    let d = c / p.a.w;
    let q = ((wg.z * n + wg.x) * c + wg.y * d) / 4u;
    let from = (wg.z * m * c + wg.y * d) / 4u;
    var top = -1e30;
    for (var j = i; j < m; j += 64u) {
        var s = 0.0;
        for (var k = 0u; k < d / 4u; k++) {
            s += dot(x4[q + k], y4[from + j * (c / 4u) + k]);
        }
        s *= p.f.x;
        if p.b.x == 1u {
            s += u[((index[wg.z] * p.a.w + wg.y) * n + wg.x) * m + j];
        }
        score[j] = s;
        top = max(top, s);
    }
    high[i] = top;
    workgroupBarrier();
    top = -1e30;
    for (var k = 0u; k < 64u; k++) {
        top = max(top, high[k]);
    }
    workgroupBarrier();
    var sum = 0.0;
    for (var j = i; j < m; j += 64u) {
        let e = exp(max(score[j] - top, -80.0));
        score[j] = e;
        sum += e;
    }
    high[i] = sum;
    workgroupBarrier();
    sum = 0.0;
    for (var k = 0u; k < 64u; k++) {
        sum += high[k];
    }
    if i < d / 4u {
        var v = vec4<f32>(0.0);
        for (var j = 0u; j < m; j++) {
            v += score[j] * z4[from + j * (c / 4u) + i];
        }
        v /= sum;
        for (var k = 0u; k < 4u; k++) {
            out[(q + i) * 4u + k] = v[k];
        }
    }
}

fn flat_id(id: vec3<u32>) -> u32 {
    return id.x + id.y * 4194240u;
}

// a = (total, fonction)
@compute @workgroup_size(64)
fn act(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i >= p.a.x {
        return;
    }
    let v = x[i];
    switch p.a.y {
        case 0u: { out[i] = max(v, 0.0); }
        case 1u: { out[i] = gelu(v); }
        case 2u: {
            out[i] = 0.5 * v * (1.0 + tanh(clamp(0.7978846 * (v + 0.044715 * v * v * v), -20.0, 20.0)));
        }
        case 3u: { out[i] = v * sigmoid(v); }
        default: { out[i] = sigmoid(v); }
    }
}

// a = (total de sortie, moitié des canaux)
@compute @workgroup_size(64)
fn geglu(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i >= p.a.x {
        return;
    }
    let h = p.a.y;
    let at = i / h * 2u * h + i % h;
    out[i] = x[at] * gelu(x[at + h]);
}

@compute @workgroup_size(64)
fn add(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i < p.a.x {
        out[i] = x[i] + y[i];
    }
}

// a = (total, taille d'un plan)
@compute @workgroup_size(64)
fn mask(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i < p.a.x {
        out[i] = x[i] * y[i % p.a.y];
    }
}

@compute @workgroup_size(64)
fn affine(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i < p.a.x {
        out[i] = x[i] * y[i / p.a.y] + z[i / p.a.y];
    }
}

// a = (total, colonnes d'entrée, lignes d'entrée)
@compute @workgroup_size(64)
fn transpose_(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i < p.a.x {
        out[i] = x[i % p.a.z * p.a.y + i / p.a.z];
    }
}

@compute @workgroup_size(64)
fn rows(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i < p.a.x {
        let r = index[i / p.a.y];
        if r == 0xffffffffu {
            out[i] = 0.0;
        } else {
            out[i] = x[r * p.a.y + i % p.a.y];
        }
    }
}

// a = (canaux, hauteur, largeur, sorties), b = (côté du noyau, bord, biais ?, déformable ?)
// Images x, poids y, biais ou décalages z, poids par pixel u.
fn seen(ch: u32, k: u32, px: vec2<u32>) -> f32 {
    let size = p.a.zy;
    let side = p.b.x;
    let at = vec2<i32>(px) + vec2<i32>(vec2<u32>(k % side, k / side)) - i32(p.b.y);
    if any(at < vec2<i32>(0)) || any(at >= vec2<i32>(size)) {
        return 0.0;
    }
    return x[(ch * size.y + u32(at.y)) * size.x + u32(at.x)];
}

var<workgroup> patch_: array<f32, SCORES>;
@compute @workgroup_size(64)
fn conv(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) i: u32,
) {
    let area = p.a.y * p.a.z;
    let kk = p.b.x * p.b.x;
    let ckk = p.a.x * kk;
    let here = wg.y * p.a.z + wg.x;
    if p.b.w == 0u {
        for (var j = i; j < ckk; j += 64u) {
            patch_[j] = seen(j / kk, j % kk, wg.xy);
        }
    } else {
        // Un point du noyau par invocation : ses quatre voisins servent à tous les canaux.
        for (var k = i; k < kk; k += 64u) {
            let gain = u[k * area + here];
            let s = vec2<f32>(
                f32(wg.x + k % p.b.x) - f32(p.b.y) + z[(2u * k + 1u) * area + here],
                f32(wg.y + k / p.b.x) - f32(p.b.y) + z[2u * k * area + here],
            );
            let s0 = floor(s);
            let t = s - s0;
            let size = vec2<f32>(f32(p.a.z), f32(p.a.y));
            var at: vec4<u32>;
            var w = vec4<f32>((1.0 - t.x) * (1.0 - t.y), t.x * (1.0 - t.y), (1.0 - t.x) * t.y, t.x * t.y);
            for (var c = 0u; c < 4u; c++) {
                let q = s0 + vec2<f32>(f32(c & 1u), f32(c >> 1u));
                if any(q < vec2<f32>(0.0)) || any(q >= size) {
                    w[c] = 0.0;
                } else {
                    at[c] = u32(q.y) * p.a.z + u32(q.x);
                }
            }
            for (var ch = 0u; ch < p.a.x; ch++) {
                let o = ch * area;
                patch_[ch * kk + k] = gain
                    * dot(w, vec4<f32>(x[o + at.x], x[o + at.y], x[o + at.z], x[o + at.w]));
            }
        }
    }
    workgroupBarrier();
    for (var o = i; o < p.a.w; o += 64u) {
        var s = 0.0;
        for (var j = 0u; j < ckk; j++) {
            s += patch_[j] * y[o * ckk + j];
        }
        if p.b.z == 1u {
            s += z[o];
        }
        out[o * area + here] = s;
    }
}

// Même convolution quand un pixel voit trop de nombres pour la mémoire du groupe.
@compute @workgroup_size(64)
fn conv_big(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(local_invocation_index) i: u32,
) {
    let area = p.a.y * p.a.z;
    let kk = p.b.x * p.b.x;
    let ckk = p.a.x * kk;
    for (var o = i; o < p.a.w; o += 64u) {
        var s = 0.0;
        for (var j = 0u; j < ckk; j++) {
            s += seen(j / kk, j % kk, wg.xy) * y[o * ckk + j];
        }
        if p.b.z == 1u {
            s += z[o];
        }
        out[(o * p.a.y + wg.y) * p.a.z + wg.x] = s;
    }
}

// a = (total, hauteur, largeur, 0), b = (hauteur, largeur d'origine), f = pas
@compute @workgroup_size(64)
fn resize(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = flat_id(id);
    if i >= p.a.x {
        return;
    }
    let w = p.a.z;
    let area = p.a.y * w;
    let at = i % area;
    let base = i / area * p.b.x * p.b.y;
    let f = vec2<f32>(f32(at % w) * p.f.y, f32(at / w) * p.f.x);
    let last = p.b.yx - 1u;
    let lo = min(vec2<u32>(f), last);
    let hi = min(lo + 1u, last);
    let t = f - vec2<f32>(lo);
    let top = mix(x[base + lo.y * p.b.y + lo.x], x[base + lo.y * p.b.y + hi.x], t.x);
    let low = mix(x[base + hi.y * p.b.y + lo.x], x[base + hi.y * p.b.y + hi.x], t.x);
    out[i] = mix(top, low, t.y);
}

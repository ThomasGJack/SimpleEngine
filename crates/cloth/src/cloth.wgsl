// Tissu simulé (phase 32) : énergie d'Euler implicite + optimiseur appris NeDO (ou solveur
// classique de repli), collisions avec des capsules attachées aux os.
//
// Pas d'addition atomique flottante en WGSL : chaque face / charnière écrit ses
// contributions dans un tableau, puis chaque sommet les rassemble par listes d'adjacence.
// Les constantes W_* (décalages des poids du réseau) sont ajoutées en tête par `gpu.rs`.

// Voir `ClothParams::CLASSIC_REACH`.
const CLASSIC_REACH: f32 = 0.0085;

struct Params {
    // V, F, H, nombre de capsules
    n: vec4<u32>,
    // sommets rendus, mode (0 classique, 1 NeDO), sommets libres, sommets épinglés
    m: vec4<u32>,
    // décalages dans `iu` : faces, charnières, vf_ptr, vf_items
    ou0: vec4<u32>,
    // vh_ptr, vh_items, nb_ptr, nb_items
    ou1: vec4<u32>,
    // pin_index, render_map, début des poids du réseau
    ou2: vec4<u32>,
    // décalages (absolus) des flottants : dm (4 par face), aire, poids de flexion, masse
    of0: vec4<u32>,
    // diagonale élastique (solveur classique)
    of1: vec4<u32>,
    // décalages dans `st` : x, v, v_prev, inertial
    os0: vec4<u32>,
    // candidat, gradient, dernier gradient, dernière mise à jour
    os1: vec4<u32>,
    // direction, gradients des faces, gradients des charnières, statistiques
    os2: vec4<u32>,
    // cibles des épinglés, capsules
    os3: vec4<u32>,
    // décalages dans `hid` : h0, n1, sortie normalisée
    oh: vec4<u32>,
    // dt, gravité, mu, bulk
    p0: vec4<f32>,
    // slope, rayon de contact, raideur de contact, plafond du log du pas
    p1: vec4<f32>,
    // pas classique, epsilon LayerNorm, gravité × dt², 0
    p2: vec4<f32>,
    // Air (phase 158) : vent, demi-masse volumique × coefficient de plaque
    a0: vec4<f32>,
    // vitesse de travers du sillage, phase
    a1: vec4<f32>,
    // nombre d'onde le long du vent, demi-masse volumique × coefficient de frottement
    a2: vec4<f32>,
};

@group(0) @binding(0) var<uniform> P: Params;
// Données en lecture seule réunies dans un seul tampon (4 tampons de stockage au plus par
// étape sur le matériel modeste) : entiers, puis flottants (bitcast), puis poids du réseau.
@group(0) @binding(1) var<storage, read> ro: array<u32>;
@group(0) @binding(2) var<storage, read_write> st: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> hid: array<f32>;
// Sommets du maillage rendu (Vertex3d : position, normale, uv = 8 flottants).
@group(1) @binding(0) var<storage, read_write> out_vertices: array<f32>;

fn iu(i: u32) -> u32 { return ro[i]; }
fn fs(i: u32) -> f32 { return bitcast<f32>(ro[i]); }
// Poids du réseau (décalage du bloc de poids : `P.ou2.z`).
fn wt(i: u32) -> f32 { return bitcast<f32>(ro[P.ou2.z + i]); }

const NONE: u32 = 0xffffffffu;
const WIDTH: u32 = 96u;
const TINY: f32 = 1.17549435e-38;

fn xv(i: u32) -> vec3<f32> { return st[P.os0.x + i].xyz; }
fn cand(i: u32) -> vec3<f32> { return st[P.os1.x + i].xyz; }
fn pin_of(i: u32) -> u32 { return iu(P.ou2.x + i); }
fn mass(i: u32) -> f32 { return fs(P.of0.w + i); }

fn closest_on_capsule(p: vec3<f32>, c: u32) -> vec4<f32> {
    let a = st[P.os3.y + 2u * c];
    let b = st[P.os3.y + 2u * c + 1u].xyz;
    let ab = b - a.xyz;
    let len2 = dot(ab, ab);
    var t = 0.0;
    if len2 > 0.0 {
        t = clamp(dot(p - a.xyz, ab) / len2, 0.0, 1.0);
    }
    return vec4<f32>(a.xyz + ab * t, a.w);
}

fn project(p: vec3<f32>) -> vec3<f32> {
    var q = p;
    for (var c = 0u; c < P.n.w; c++) {
        let cl = closest_on_capsule(q, c);
        let d = q - cl.xyz;
        let len = length(d);
        if len < cl.w {
            var nrm = vec3<f32>(0.0, 0.0, 1.0);
            if len > 1e-9 {
                nrm = d / len;
            }
            q = cl.xyz + nrm * cl.w;
        }
    }
    return q;
}

// Gradient (et raideur diagonale) du contact avec les capsules.
fn contact(p: vec3<f32>) -> vec4<f32> {
    var g = vec3<f32>(0.0);
    var k = 0.0;
    let radius = P.p1.y;
    let stiffness = P.p1.z;
    for (var c = 0u; c < P.n.w; c++) {
        let cl = closest_on_capsule(p, c);
        let d = p - cl.xyz;
        let len = length(d);
        if len > 1e-9 {
            let gap = len - cl.w;
            let pen = max(radius - gap, 0.0);
            let load = stiffness * (pen / radius) * pen;
            g -= d / len * load;
            k += 2.0 * stiffness * pen / radius;
        }
    }
    return vec4<f32>(g, k);
}

// Une facette écrasée donne une énergie sans borne : une itération ne déplace jamais un sommet
// de plus de `CLASSIC_REACH`, sinon le tissu s'envole à l'infini.
fn bounded(d: vec3<f32>) -> vec3<f32> {
    let len = length(d);
    if len <= CLASSIC_REACH {
        return d;
    }
    return d / len * CLASSIC_REACH;
}

// Somme des normales des faces du sommet `i`, chacune longue de deux fois l'aire de la face.
fn area_normal(i: u32) -> vec3<f32> {
    var n = vec3<f32>(0.0);
    for (var k = iu(P.ou0.z + i); k < iu(P.ou0.z + i + 1u); k++) {
        let f = iu(P.ou0.w + k) / 3u;
        let a = xv(iu(P.ou0.x + 4u * f));
        let b = xv(iu(P.ou0.x + 4u * f + 1u));
        let c = xv(iu(P.ou0.x + 4u * f + 2u));
        n += cross(b - a, c - a);
    }
    return n;
}

// Vitesse donnée par l'air au sommet `i` pendant un sous-pas (implicite : ne dépasse jamais
// celle de l'air).
fn blown(i: u32, v: vec3<f32>, dt: f32) -> vec3<f32> {
    let sum = area_normal(i);
    let len = length(sum);
    if len < 1e-12 {
        return vec3<f32>(0.0);
    }
    let n = sum / len;
    let air = P.a0.xyz + P.a1.xyz * sin(dot(P.a2.xyz, xv(i)) - P.a1.w);
    let rel = air - v;
    let across = n * dot(rel, n);
    // Un tiers de l'aire de chaque face revient au sommet.
    let load = len / 6.0 / mass(i) * length(rel) * dt;
    let q = P.a0.w * load;
    let r = P.a2.w * load;
    return across * (q / (1.0 + q)) + (rel - across) * (r / (1.0 + r));
}

// --- Prédiction : position inertielle et candidat initial (« adaptive » de NeDO) ---
@compute @workgroup_size(64)
fn predict(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= P.n.x {
        return;
    }
    let dt = P.p0.x;
    let v = st[P.os0.y + i].xyz;
    let vp = st[P.os0.z + i].xyz;
    let pin = pin_of(i);
    if pin != NONE {
        let t = st[P.os3.x + pin].xyz;
        st[P.os0.w + i] = vec4<f32>(t, 0.0);
        st[P.os1.x + i] = vec4<f32>(t, 0.0);
        return;
    }
    var pushed = v;
    if P.a0.w > 0.0 {
        pushed += blown(i, v, dt);
    }
    let inert = xv(i) + dt * pushed;
    let dy = clamp((vp.y - v.y) * dt, 0.0, P.p2.z);
    st[P.os0.w + i] = vec4<f32>(inert, 0.0);
    st[P.os1.x + i] = vec4<f32>(project(inert - vec3<f32>(0.0, dy, 0.0)), 0.0);
}

// --- Élasticité : étirement par face, flexion par charnière ---
fn stretching(f: u32) {
    let fi = iu(P.ou0.x + 4u * f);
    let fj = iu(P.ou0.x + 4u * f + 1u);
    let fk = iu(P.ou0.x + 4u * f + 2u);
    let xi = cand(fi);
    let a = cand(fj) - xi;
    let b = cand(fk) - xi;
    let m00 = fs(P.of0.x + 4u * f);
    let m10 = fs(P.of0.x + 4u * f + 1u);
    let m01 = fs(P.of0.x + 4u * f + 2u);
    let m11 = fs(P.of0.x + 4u * f + 3u);
    let area = fs(P.of0.y + f);
    let mu = P.p0.z;
    let bulk = P.p0.w;
    let f0 = a * m00 + b * m10;
    let f1 = a * m01 + b * m11;
    let cr = cross(f0, f1);
    let det = dot(cr, cr);
    let ratio = sqrt(max(det, 1e-20));
    var derivative = (bulk * (ratio - 1.0) - mu) / (2.0 * ratio);
    if det < 1e-20 {
        derivative = P.p1.x;
    }
    let p0 = area * (mu * f0 + 2.0 * derivative * cross(f1, cr));
    let p1 = area * (mu * f1 + 2.0 * derivative * cross(cr, f0));
    let g1 = p0 * m00 + p1 * m01;
    let g2 = p0 * m10 + p1 * m11;
    let base = P.os2.y + 3u * f;
    st[base] = vec4<f32>(-g1 - g2, 0.0);
    st[base + 1u] = vec4<f32>(g1, 0.0);
    st[base + 2u] = vec4<f32>(g2, 0.0);
}

fn normal_derivative(n: vec3<f32>, len: f32, g: vec3<f32>) -> vec3<f32> {
    return (g - n * dot(n, g)) / len;
}

fn bending(h: u32) {
    let x0 = cand(iu(P.ou0.y + 4u * h));
    let x1 = cand(iu(P.ou0.y + 4u * h + 1u));
    let x2 = cand(iu(P.ou0.y + 4u * h + 2u));
    let x3 = cand(iu(P.ou0.y + 4u * h + 3u));
    let weight = fs(P.of0.z + h);
    let a = x2 - x0;
    let b = x3 - x0;
    let c = x3 - x1;
    let d = x2 - x1;
    let first = cross(a, b);
    let second = cross(c, d);
    let edge = x3 - x2;
    let al = length(first);
    let bl = length(second);
    let el = length(edge);
    var gi = vec3<f32>(0.0);
    var gj = vec3<f32>(0.0);
    var gk = vec3<f32>(0.0);
    var gl = vec3<f32>(0.0);
    if al >= 1e-6 && bl >= 1e-6 && el >= 1e-6 {
        let n1 = first / al;
        let n2 = second / bl;
        let tangent = edge / el;
        let cr = cross(n1, n2);
        let cosine = dot(n1, n2);
        let sine = dot(tangent, cr);
        let angle = atan2(sine, cosine);
        let scale = weight * angle / (cosine * cosine + sine * sine);
        let dc = -sine * scale;
        let ds = cosine * scale;
        let g1 = normal_derivative(n1, al, dc * n2 + ds * cross(n2, tangent));
        let g2 = normal_derivative(n2, bl, dc * n1 + ds * cross(tangent, n1));
        let ge = normal_derivative(tangent, el, ds * cr);
        let ga = cross(b, g1);
        let gb = cross(g1, a);
        let gc = cross(d, g2);
        let gd = cross(g2, c);
        gi = -ga - gb;
        gj = -gc - gd;
        gk = ga + gd - ge;
        gl = gb + gc + ge;
    }
    let base = P.os2.z + 4u * h;
    st[base] = vec4<f32>(gi, 0.0);
    st[base + 1u] = vec4<f32>(gj, 0.0);
    st[base + 2u] = vec4<f32>(gk, 0.0);
    st[base + 3u] = vec4<f32>(gl, 0.0);
}

@compute @workgroup_size(64)
fn elastic(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i < P.n.y {
        stretching(i);
    }
    if i < P.n.z {
        bending(i);
    }
}

// --- Rassemblement par sommet (+ mise à jour directe en mode classique) ---
@compute @workgroup_size(64)
fn gather(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= P.n.x {
        return;
    }
    let dt = P.p0.x;
    let x = cand(i);
    let m = mass(i);
    var g = m * (x - st[P.os0.w + i].xyz) / (dt * dt);
    g.y += P.p0.y * m;
    let ct = contact(x);
    g += ct.xyz;
    for (var k = iu(P.ou0.z + i); k < iu(P.ou0.z + i + 1u); k++) {
        g += st[P.os2.y + iu(P.ou0.w + k)].xyz;
    }
    for (var k = iu(P.ou1.x + i); k < iu(P.ou1.x + i + 1u); k++) {
        g += st[P.os2.z + iu(P.ou1.y + k)].xyz;
    }
    st[P.os1.y + i] = vec4<f32>(g, 0.0);
    if P.m.y == 0u && pin_of(i) == NONE {
        let diag = m / (dt * dt) + fs(P.of1.x + i) + ct.w;
        st[P.os1.x + i] = vec4<f32>(project(x - bounded(g * (P.p2.x / diag))), 0.0);
    }
}

// --- Statistiques globales du gradient (une seule invocation de groupe) ---
var<workgroup> red: array<f32, 256>;

fn raw_gradient(i: u32) -> vec3<f32> {
    if pin_of(i) != NONE {
        return vec3<f32>(0.0);
    }
    return st[P.os1.y + i].xyz;
}

@compute @workgroup_size(256)
fn grad_stats(@builtin(local_invocation_index) lid: u32) {
    var peak = 0.0;
    for (var i = lid; i < P.n.x; i += 256u) {
        let g = abs(raw_gradient(i));
        peak = max(peak, max(g.x, max(g.y, g.z)));
    }
    red[lid] = peak;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s >>= 1u) {
        if lid < s {
            red[lid] = max(red[lid], red[lid + s]);
        }
        workgroupBarrier();
    }
    let top = red[0];
    workgroupBarrier();
    var div = 1.0;
    if top > 0.0 {
        div = top;
    }
    var sum = 0.0;
    for (var i = lid; i < P.n.x; i += 256u) {
        let g = raw_gradient(i) / div;
        sum += dot(g, g);
    }
    red[lid] = sum;
    workgroupBarrier();
    for (var s = 128u; s > 0u; s >>= 1u) {
        if lid < s {
            red[lid] += red[lid + s];
        }
        workgroupBarrier();
    }
    if lid == 0u {
        let count = f32(max(P.m.z * 3u, 1u));
        let ms = red[0] / count;
        let rms = max(top * sqrt(max(ms, TINY)), TINY);
        st[P.os2.w] = vec4<f32>(rms, top, 0.0, 0.0);
    }
}

// --- Réseau NeDO : une invocation de groupe (96 fils) par sommet ---
var<workgroup> feat: array<f32, 9>;
var<workgroup> sa: array<f32, 384>;
var<workgroup> sb: array<f32, 96>;
var<workgroup> sc: array<f32, 96>;

fn soft_clip(x: f32) -> f32 {
    return 10.0 * tanh(x / 10.0);
}

fn silu(x: f32) -> f32 {
    return x / (1.0 + exp(-x));
}

// erf (Numerical Recipes « erfcc »), identique à `nedo::erf` côté CPU.
fn erf_approx(x: f32) -> f32 {
    let z = abs(x);
    let t = 1.0 / (1.0 + 0.5 * z);
    let poly = -z * z - 1.26551223 + t * (1.00002368 + t * (0.37409196 + t * (0.09678418
        + t * (-0.18628806 + t * (0.27886807 + t * (-1.13520398 + t * (1.48851587
        + t * (-0.82215223 + t * 0.17087277))))))));
    let erfc = t * exp(poly);
    return select(erfc - 1.0, 1.0 - erfc, x >= 0.0);
}

fn gelu(x: f32) -> f32 {
    return 0.5 * x * (1.0 + erf_approx(x * 0.70710678));
}

fn vertex_of(wid: vec3<u32>, nwg: vec3<u32>) -> u32 {
    return wid.x + wid.y * nwg.x;
}

// LayerNorm de `sb` (96 valeurs) : renvoie la valeur normalisée de l'indice j.
fn layer_norm_sb(j: u32, weight: u32, bias: u32) -> f32 {
    var mean = 0.0;
    for (var k = 0u; k < WIDTH; k++) {
        mean += sb[k];
    }
    mean /= f32(WIDTH);
    var var_sum = 0.0;
    for (var k = 0u; k < WIDTH; k++) {
        let d = sb[k] - mean;
        var_sum += d * d;
    }
    let inv = inverseSqrt(var_sum / f32(WIDTH) + P.p2.y);
    return (sb[j] - mean) * inv * wt(weight + j) + wt(bias + j);
}

@compute @workgroup_size(96)
fn encode(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(local_invocation_index) j: u32,
) {
    let v = vertex_of(wid, nwg);
    if v >= P.n.x {
        return;
    }
    if j == 0u {
        let stats = st[P.os2.w];
        let rms = stats.x;
        let scale = max(exp(st[P.os2.w + 1u].xyz), vec3<f32>(TINY));
        var g = vec3<f32>(0.0);
        var lg = vec3<f32>(0.0);
        var lu = vec3<f32>(0.0);
        if pin_of(v) == NONE {
            g = st[P.os1.y + v].xyz;
            lg = st[P.os1.z + v].xyz;
            lu = st[P.os1.w + v].xyz;
        }
        for (var a = 0u; a < 3u; a++) {
            feat[a] = soft_clip(g[a] / rms);
            feat[3u + a] = soft_clip(lg[a] / rms);
            feat[6u + a] = soft_clip(lu[a] / scale[a]);
        }
    }
    workgroupBarrier();
    var s = wt(W_INPUT_ENCODER_0_BIAS + j);
    for (var k = 0u; k < 9u; k++) {
        s += wt(W_INPUT_ENCODER_0_WEIGHT + j * 9u + k) * feat[k];
    }
    sa[j] = silu(s);
    workgroupBarrier();
    var h = wt(W_INPUT_ENCODER_2_BIAS + j);
    for (var k = 0u; k < WIDTH; k++) {
        h += wt(W_INPUT_ENCODER_2_WEIGHT + j * WIDTH + k) * sa[k];
    }
    sb[j] = h;
    hid[P.oh.x + v * WIDTH + j] = h;
    workgroupBarrier();
    hid[P.oh.y + v * WIDTH + j] = layer_norm_sb(j, W_BLOCKS_0_NORM1_WEIGHT, W_BLOCKS_0_NORM1_BIAS);
}

@compute @workgroup_size(96)
fn block(
    @builtin(workgroup_id) wid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(local_invocation_index) j: u32,
) {
    let v = vertex_of(wid, nwg);
    if v >= P.n.x {
        return;
    }
    // Moyenne des voisins (dont le sommet lui-même) de la sortie de norm1.
    let start = iu(P.ou1.z + v);
    let end = iu(P.ou1.z + v + 1u);
    var mean = 0.0;
    for (var k = start; k < end; k++) {
        mean += hid[P.oh.y + iu(P.ou1.w + k) * WIDTH + j];
    }
    sc[j] = mean / f32(max(end - start, 1u));
    workgroupBarrier();
    var h1 = hid[P.oh.x + v * WIDTH + j] + wt(W_BLOCKS_0_PROJECTION_BIAS + j);
    for (var k = 0u; k < WIDTH; k++) {
        h1 += wt(W_BLOCKS_0_PROJECTION_WEIGHT + j * WIDTH + k) * sc[k];
    }
    sb[j] = h1;
    workgroupBarrier();
    let n2 = layer_norm_sb(j, W_BLOCKS_0_NORM2_WEIGHT, W_BLOCKS_0_NORM2_BIAS);
    workgroupBarrier();
    sc[j] = n2;
    workgroupBarrier();
    for (var r = 0u; r < 4u; r++) {
        let o = j + r * WIDTH;
        var s = wt(W_BLOCKS_0_MLP_0_BIAS + o);
        for (var k = 0u; k < WIDTH; k++) {
            s += wt(W_BLOCKS_0_MLP_0_WEIGHT + o * WIDTH + k) * sc[k];
        }
        sa[o] = gelu(s);
    }
    workgroupBarrier();
    var h2 = h1 + wt(W_BLOCKS_0_MLP_2_BIAS + j);
    for (var k = 0u; k < 384u; k++) {
        h2 += wt(W_BLOCKS_0_MLP_2_WEIGHT + j * 384u + k) * sa[k];
    }
    sb[j] = h2;
    workgroupBarrier();
    let on = layer_norm_sb(j, W_OUTPUT_NORM_WEIGHT, W_OUTPUT_NORM_BIAS);
    hid[P.oh.z + v * WIDTH + j] = on;
    workgroupBarrier();
    sc[j] = on;
    workgroupBarrier();
    var d1 = wt(W_DIRECTION_HEAD_0_BIAS + j);
    for (var k = 0u; k < WIDTH; k++) {
        d1 += wt(W_DIRECTION_HEAD_0_WEIGHT + j * WIDTH + k) * sc[k];
    }
    sa[j] = silu(d1);
    workgroupBarrier();
    if j < 3u {
        var d = wt(W_DIRECTION_HEAD_2_BIAS + j);
        for (var k = 0u; k < WIDTH; k++) {
            d += wt(W_DIRECTION_HEAD_2_WEIGHT + j * WIDTH + k) * sa[k];
        }
        sb[j] = tanh(d);
    }
    workgroupBarrier();
    if j == 0u {
        st[P.os2.x + v] = vec4<f32>(sb[0], sb[1], sb[2], 0.0);
    }
}

// Moyenne sur tous les sommets puis tête d'échelle : nouveau log du pas (un par axe).
@compute @workgroup_size(96)
fn pool(@builtin(local_invocation_index) j: u32) {
    var sum = 0.0;
    for (var v = 0u; v < P.n.x; v++) {
        sum += hid[P.oh.z + v * WIDTH + j];
    }
    sc[j] = sum / f32(max(P.n.x, 1u));
    workgroupBarrier();
    var s = wt(W_SCALE_HEAD_0_BIAS + j);
    for (var k = 0u; k < WIDTH; k++) {
        s += wt(W_SCALE_HEAD_0_WEIGHT + j * WIDTH + k) * sc[k];
    }
    sa[j] = silu(s);
    workgroupBarrier();
    if j < 3u {
        var z = wt(W_SCALE_HEAD_2_BIAS + j);
        for (var k = 0u; k < WIDTH; k++) {
            z += wt(W_SCALE_HEAD_2_WEIGHT + j * WIDTH + k) * sa[k];
        }
        let controller = 2.0 * tanh(z / 2.0) - 1.0;
        let previous = st[P.os2.w + 1u][j];
        let next = max(previous + controller, -20.0);
        sb[j] = next;
    }
    workgroupBarrier();
    if j == 0u {
        let used = vec3<f32>(sb[0], sb[1], sb[2]);
        st[P.os2.w + 2u] = vec4<f32>(used, 0.0);
        st[P.os2.w + 1u] = vec4<f32>(min(used, vec3<f32>(P.p1.w)), 0.0);
    }
}

// Applique la mise à jour proposée par le réseau.
@compute @workgroup_size(64)
fn apply(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= P.n.x {
        return;
    }
    let c = cand(i);
    let pin = pin_of(i);
    var proposal: vec3<f32>;
    var raw = vec3<f32>(0.0);
    if pin != NONE {
        proposal = st[P.os3.x + pin].xyz;
    } else {
        let step = exp(st[P.os2.w + 2u].xyz);
        proposal = project(c + step * st[P.os2.x + i].xyz);
        raw = st[P.os1.y + i].xyz;
    }
    st[P.os1.z + i] = vec4<f32>(raw, 0.0);
    st[P.os1.w + i] = vec4<f32>(proposal - c, 0.0);
    st[P.os1.x + i] = vec4<f32>(proposal, 0.0);
}

// Fin du sous-pas : vitesses et positions.
@compute @workgroup_size(64)
fn finish(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if i >= P.n.x {
        return;
    }
    let c = cand(i);
    let v = st[P.os0.y + i];
    st[P.os0.z + i] = v;
    st[P.os0.y + i] = vec4<f32>((c - xv(i)) / P.p0.x, 0.0);
    st[P.os0.x + i] = vec4<f32>(c, 0.0);
}

// Écrit positions et normales dans le tampon de sommets du rendu (uv conservées).
@compute @workgroup_size(64)
fn write_vertices(@builtin(global_invocation_id) gid: vec3<u32>) {
    let r = gid.x;
    if r >= P.m.x {
        return;
    }
    let i = iu(P.ou2.y + r);
    let p = xv(i);
    var n = area_normal(i);
    let len = length(n);
    if len > 1e-12 {
        n /= len;
    } else {
        n = vec3<f32>(0.0, 1.0, 0.0);
    }
    let o = r * 8u;
    out_vertices[o] = p.x;
    out_vertices[o + 1u] = p.y;
    out_vertices[o + 2u] = p.z;
    out_vertices[o + 3u] = n.x;
    out_vertices[o + 4u] = n.y;
    out_vertices[o + 5u] = n.z;
}

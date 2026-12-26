// Tissu vivant : les étapes de `cpu.rs`, pour toutes les pièces de tous les porteurs à la fois.
//
// `data` porte ce qui ne change pas (maillages, peaux), `recs` une fiche par pièce et par porteur,
// `blocks` les groupes de 64 éléments à traiter. Une fiche se lit par rangs de mots.

struct Pass {
    from_t: f32,
    to_t: f32,
    // 1 : nombre impair de pas faits depuis le début de l'image.
    flip: u32,
    first_block: u32,
    level: u32,
    step: u32,
    last: u32,
    blocks: u32,
};

@group(0) @binding(0) var<uniform> pass_: Pass;
@group(0) @binding(1) var<storage, read> data: array<u32>;
@group(0) @binding(2) var<storage, read> recs: array<u32>;
@group(0) @binding(3) var<storage, read> blocks: array<vec4<u32>>;
@group(0) @binding(4) var<storage, read_write> state: array<vec4<f32>>;
@group(0) @binding(5) var<storage, read_write> tracks: array<u32>;
@group(0) @binding(6) var<storage, read_write> grid: array<atomic<u32>>;
@group(0) @binding(7) var<storage, read> bones: array<mat4x4<f32>>;
// La grille, seulement lue : une lecture atomique ne passe pas par la mémoire proche de la carte.
@group(0) @binding(6) var<storage, read> sorted: array<u32>;
// La mémoire de `state`, seulement lue : les pièces montrées ne s'attendent pas l'une l'autre.
@group(0) @binding(4) var<storage, read> laid: array<vec4<f32>>;
@group(1) @binding(0) var<storage, read_write> vertices: array<f32>;

const NONE: u32 = 0xffffffffu;
/// Éléments menés de front par le groupe qui tend une pièce.
const TEAM: u32 = 256u;
const BEHIND: u32 = 0x80000000u;

// Fiche d'une pièce.
const R_STATE: u32 = 0u;
const R_CAP: u32 = 1u;
const R_TRACK: u32 = 2u;
const R_GRID: u32 = 3u;
const R_GRID_MASK: u32 = 4u;
const R_LEVEL: u32 = 5u;
const R_FINEST: u32 = 6u;
const R_REST: u32 = 7u;
const R_LEASH: u32 = 8u;
const R_SKIN: u32 = 9u;
const R_BONES: u32 = 10u;
const R_BODY: u32 = 11u; // fiche du porteur, NONE sans corps
const R_UNDER: u32 = 12u;
const R_OVER: u32 = 13u;
const R_RESET: u32 = 14u; // 1 : reposer ; 2 : seulement oublier les couches
const R_STARTS: u32 = 15u;
const R_MESH: u32 = 16u; // 4 niveaux
const R_RENDER: u32 = 20u;
const R_STAT: u32 = 21u;
const R_AIR: u32 = 22u; // 0 : le vide
const R_PULL: u32 = 23u; // part ramenée vers le corps
const R_FABRIC: u32 = 24u;
const R_WIND: u32 = 32u;
const R_LOW: u32 = 56u;
const R_HIGH: u32 = 59u;
const R_CARRIED: u32 = 62u;
const R_FLUTTER: u32 = 65u;
const R_PHASE: u32 = 66u;
const R_SWAY: u32 = 67u;
const R_SHIFT: u32 = 68u;
const R_TURN: u32 = 71u; // avance du battement par pas
const R_FLIP: u32 = 72u; // région des positions au début de l'image
const R_NEXT: u32 = 73u; // couches d'après : deux rangs dessous, deux rangs dessus
const R_QUIET: u32 = 75u; // poids de cette image dans la place moyenne ; 0 : le corps bouge
const R_CALM: u32 = 76u; // part de vitesse gardée à chaque pas

/// Couches voisines suivies : dessous, dessus, puis un rang plus loin.
const LAYERS: u32 = 4u;

// Fiche d'un porteur.
const B_STATE: u32 = 0u;
const B_CAP: u32 = 1u;
const B_GRID: u32 = 2u;
const B_GRID_MASK: u32 = 3u;
const B_FACES: u32 = 4u;
const B_RING_START: u32 = 5u;
const B_RINGS: u32 = 6u;
const B_OPEN: u32 = 7u;
const B_SEEDS: u32 = 8u;
const B_REST: u32 = 9u;
const B_SKIN: u32 = 10u;
const B_BONES: u32 = 11u;
const B_RESET: u32 = 12u;
const B_SHIFT: u32 = 13u;
const B_ACROSS: u32 = 16u;

// Maillage d'un niveau.
const M_COUNT: u32 = 0u;
const M_PANELS: u32 = 1u;
const M_AROUND_START: u32 = 2u;
const M_AROUND: u32 = 3u;
const M_BEND_START: u32 = 4u;
const M_BENDS: u32 = 5u;
const M_STIFFNESS: u32 = 6u;
const M_RING_START: u32 = 7u;
const M_RINGS: u32 = 8u;
const M_BORDER: u32 = 9u;
const M_AREA: u32 = 10u;
const M_EDGE: u32 = 11u;
const M_BEND: u32 = 12u;
const M_MIDDLES: u32 = 13u;
const M_BATCHES: u32 = 14u;
const M_BATCH_COUNT: u32 = 15u;
const M_FANS: u32 = 16u;
const M_SPANS: u32 = 17u;
const M_ACROSS: u32 = 18u;

// Régions de l'état d'une pièce, puis d'un porteur.
const S_X: u32 = 0u;
const S_P: u32 = 2u;
const S_V: u32 = 3u;
const S_HOME: u32 = 4u;
const S_FACING: u32 = 6u;
const S_SAVED: u32 = 7u;
const S_MEAN: u32 = 8u;
const SKIN_AT: u32 = 0u;
const SKIN_NORMAL: u32 = 2u;

const T_SKIN: u32 = 0u;
const T_LIMB: u32 = 1u;
const T_LAYER: u32 = 2u;
const T_OWN: u32 = 6u;

fn num(at: u32) -> f32 { return bitcast<f32>(data[at]); }
fn vec(at: u32) -> vec3<f32> { return vec3(num(at), num(at + 1u), num(at + 2u)); }
/// Fiche de la couche voisine `k` ; les rangs impairs sont dessus.
fn layer_of(rec: u32, k: u32) -> u32 {
    return recs[rec + select(R_NEXT + k - 2u, R_UNDER + k, k < 2u)];
}
fn rec_num(at: u32) -> f32 { return bitcast<f32>(recs[at]); }
fn rec_vec(at: u32) -> vec3<f32> {
    return vec3(rec_num(at), rec_num(at + 1u), rec_num(at + 2u));
}

struct Unit {
    // Fiche, élément.
    rec: u32,
    i: u32,
    on: bool,
};

fn unit(group: vec3<u32>, local: u32) -> Unit {
    let k = group.x + group.y * GROUPS_WIDE;
    if k >= pass_.blocks { return Unit(0u, 0u, false); }
    let b = blocks[pass_.first_block + k];
    return Unit(b.x, b.y + local, local < b.z);
}

fn mesh_of(rec: u32, level: u32) -> u32 { return recs[rec + R_MESH + level]; }
fn mesh_now(rec: u32) -> u32 { return mesh_of(rec, recs[rec + R_LEVEL]); }

fn slot(rec: u32, region: u32, i: u32) -> u32 {
    return recs[rec + R_STATE] + region * recs[rec + R_CAP] + i;
}
fn track(rec: u32, kind: u32, i: u32) -> u32 {
    return recs[rec + R_TRACK] + kind * recs[rec + R_CAP] + i;
}
fn at_x(rec: u32, i: u32) -> u32 { return slot(rec, S_X + (pass_.flip ^ recs[rec + R_FLIP]), i); }
fn at_next(rec: u32, i: u32) -> u32 { return slot(rec, S_X + (1u ^ pass_.flip ^ recs[rec + R_FLIP]), i); }

fn rest_of(rec: u32, i: u32) -> vec4<f32> {
    let at = recs[rec + R_REST] + i * 4u;
    return vec4(vec(at), num(at + 3u));
}

fn inverse_mass(rec: u32, mesh: u32, i: u32) -> f32 {
    if rest_of(rec, i).w >= 1.0 { return 0.0; }
    return 1.0 / (num(data[mesh + M_AREA] + i) * rec_num(rec + R_FABRIC));
}

fn unit_or(v: vec3<f32>, other: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    if l > 1e-12 { return v / l; }
    return other;
}

// ---------------------------------------------------------------- pose

struct Posed {
    at: vec3<f32>,
    normal: vec3<f32>,
};

fn posed(skin: u32, bone: u32, p: vec3<f32>, n: vec3<f32>) -> Posed {
    let j01 = data[skin];
    let j23 = data[skin + 1u];
    let joints = vec4(j01 & 0xffffu, j01 >> 16u, j23 & 0xffffu, j23 >> 16u);
    var at = vec3(0.0);
    var normal = vec3(0.0);
    for (var k = 0u; k < 4u; k++) {
        let w = num(skin + 2u + k);
        if w > 0.0 {
            let m = bones[bone + joints[k]];
            at += (m * vec4(p, 1.0)).xyz * w;
            normal += (m * vec4(n, 0.0)).xyz * w;
        }
    }
    return Posed(at, unit_or(normal, vec3(0.0, 1.0, 0.0)));
}

/// Peau du porteur à la fin de l'image.
@compute @workgroup_size(64)
fn pose_body(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let cap = recs[u.rec + B_CAP];
    let base = recs[u.rec + B_STATE] + u.i;
    let rest = recs[u.rec + B_REST] + u.i * 6u;
    let now = posed(recs[u.rec + B_SKIN] + u.i * 6u, recs[u.rec + B_BONES], vec(rest), vec(rest + 3u));
    let shift = vec4(rec_vec(u.rec + B_SHIFT), 0.0);
    if recs[u.rec + B_RESET] == 1u {
        state[base] = vec4(now.at, 0.0);
        state[base + 2u * cap] = vec4(now.normal, 0.0);
    } else {
        state[base] = state[base + cap] + shift;
        state[base + 2u * cap] = state[base + 3u * cap];
    }
    state[base + cap] = vec4(now.at, 0.0);
    state[base + 3u * cap] = vec4(now.normal, 0.0);
}

/// Où le corps veut chaque sommet du tissu, et mise en place d'une pièce neuve.
@compute @workgroup_size(64)
fn pose_piece(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let rest = rest_of(u.rec, u.i);
    let now = posed(
        recs[u.rec + R_SKIN] + u.i * 6u, recs[u.rec + R_BONES], rest.xyz, vec3(0.0, 1.0, 0.0),
    ).at;
    let home = slot(u.rec, S_HOME, u.i);
    let last = home + recs[u.rec + R_CAP];
    let reset = recs[u.rec + R_RESET];
    let shift = vec4(rec_vec(u.rec + R_SHIFT), 0.0);
    if reset == 1u {
        state[home] = vec4(now, 0.0);
        state[at_x(u.rec, u.i)] = vec4(now, 0.0);
        state[slot(u.rec, S_V, u.i)] = vec4(0.0);
        state[slot(u.rec, S_FACING, u.i)] = vec4(0.0, 1.0, 0.0, 1e9);
        tracks[track(u.rec, T_SKIN, u.i)] = data[recs[u.rec + R_STARTS] + u.i];
        tracks[track(u.rec, T_LIMB, u.i)] = NONE;
    } else {
        state[home] = state[last] + shift;
        state[at_x(u.rec, u.i)] += shift;
    }
    if reset != 0u {
        for (var k = 0u; k < LAYERS; k++) { tracks[track(u.rec, T_LAYER + k, u.i)] = NONE; }
        tracks[track(u.rec, T_OWN, u.i)] = NONE;
    }
    state[last] = vec4(now, 0.0);
}

/// Sommets que le niveau `pass_.level` ajoute : au milieu de leurs deux voisins.
@compute @workgroup_size(64)
fn refine(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let mesh = mesh_of(u.rec, pass_.level);
    let first = data[mesh_of(u.rec, pass_.level - 1u) + M_COUNT];
    let at = data[mesh + M_MIDDLES] + (u.i - first) * 2u;
    let a = data[at];
    let b = data[at + 1u];
    state[at_x(u.rec, u.i)] = (state[at_x(u.rec, a)] + state[at_x(u.rec, b)]) * 0.5;
    let v = slot(u.rec, S_V, 0u);
    state[v + u.i] = (state[v + a] + state[v + b]) * 0.5;
    let facing = slot(u.rec, S_FACING, 0u);
    state[facing + u.i] = state[facing + a];
    // Le triangle de peau suivi à l'image d'avant, ou celui du voisin s'il est plus près.
    let skin = track(u.rec, T_SKIN, 0u);
    let body = recs[u.rec + R_BODY];
    if body != NONE {
        let p = state[at_x(u.rec, u.i)].xyz;
        if skin_away(p, tracks[skin + a], body) < skin_away(p, tracks[skin + u.i], body) {
            tracks[skin + u.i] = tracks[skin + a];
        }
    }
    for (var k = 0u; k < LAYERS; k++) {
        let layer = track(u.rec, T_LAYER + k, 0u);
        let known = tracks[layer + a];
        tracks[layer + u.i] = select(known, tracks[layer + b], known == NONE);
    }
}

// ---------------------------------------------------------------- étirement

struct Strain {
    e: vec3<f32>,
    gb: mat3x3<f32>,
    gc: mat3x3<f32>,
};

fn strains(a: vec3<f32>, b: vec3<f32>, c: vec3<f32>, m: vec4<f32>) -> Strain {
    let d1 = b - a;
    let d2 = c - a;
    var u = d1 * m.x + d2 * m.y;
    var v = d1 * m.z + d2 * m.w;
    let lu = max(length(u), SHORTEST);
    let lv = max(length(v), SHORTEST);
    u /= lu;
    v /= lv;
    let slant = dot(u, v);
    let su = (v - u * slant) / lu;
    let sv = (u - v * slant) / lv;
    return Strain(
        vec3(lu - 1.0, lv - 1.0, slant),
        mat3x3(u * m.x, v * m.z, su * m.x + sv * m.z),
        mat3x3(u * m.y, v * m.w, su * m.y + sv * m.w),
    );
}

fn both(a: f32, s: f32) -> f32 { return a + s - 0.5 * min(a, s); }

/// Mots d'un triangle à tendre : coins, inverse de repos, inverses des masses, souplesses.
const SPAN: u32 = 14u;

struct Panel {
    ids: vec3<u32>,
    inverse: vec4<f32>,
    weights: vec3<f32>,
    soft: vec4<f32>,
};

fn panel(at: u32) -> Panel {
    return Panel(
        vec3(data[at], data[at + 1u], data[at + 2u]),
        vec4(vec(at + 3u), num(at + 6u)),
        vec(at + 7u),
        vec4(vec(at + 10u), num(at + 13u)),
    );
}

/// Déplacements des coins `p` du triangle `t`.
fn settle(t: Panel, p: mat3x3<f32>, taut: bool) -> mat3x3<f32> {
    let still = mat3x3(vec3(0.0), vec3(0.0), vec3(0.0));
    var s = strains(p[0], p[1], p[2], t.inverse);
    if taut {
        if s.e.x <= 0.0 { s.e.x = 0.0; s.gb[0] = vec3(0.0); s.gc[0] = vec3(0.0); }
        if s.e.y <= 0.0 { s.e.y = 0.0; s.gb[1] = vec3(0.0); s.gc[1] = vec3(0.0); }
        s.e.z = 0.0;
        s.gb[2] = vec3(0.0);
        s.gc[2] = vec3(0.0);
        if all(s.e == vec3(0.0)) { return still; }
    }
    let w = t.weights;
    let ga = mat3x3(-(s.gb[0] + s.gc[0]), -(s.gb[1] + s.gc[1]), -(s.gb[2] + s.gc[2]));
    let grams = transpose(ga) * ga * w.x + transpose(s.gb) * s.gb * w.y + transpose(s.gc) * s.gc * w.z;
    let softer = 1.0 / sqrt(BUCKLED);
    let su = select(1.0, softer, s.e.x < 0.0);
    let sv = select(1.0, softer, s.e.y < 0.0);
    let soft = t.soft;
    let s01 = -soft.z * su * sv;
    var m = grams;
    m[0][0] = both(grams[0][0], soft.x * su * su);
    m[1][1] = both(grams[1][1], soft.y * sv * sv);
    m[2][2] = both(grams[2][2], soft.w);
    m[0][1] += s01;
    m[1][0] += s01;
    let size = max(max(m[0][0], m[1][1]), m[2][2]);
    if size <= 0.0 { return still; }
    m = m * (1.0 / size);
    let c0 = cross(m[1], m[2]);
    let c1 = cross(m[2], m[0]);
    let c2 = cross(m[0], m[1]);
    let det = dot(m[0], c0);
    if det < 1e-9 { return still; }
    let pull = vec3(dot(c0, s.e), dot(c1, s.e), dot(c2, s.e)) * (-1.0 / (det * size));
    return mat3x3(ga * pull * w.x, s.gb * pull * w.y, s.gc * pull * w.z);
}

/// Lots d'un niveau, dans l'ordre : ceux d'un même lot ne partagent aucun sommet.
/// Chacun demande son triangle du lot d'après avant de calculer le sien : le temps de l'attente
/// sert au calcul.
fn sweep(base: u32, mesh: u32, taut: bool, l: u32) {
    let batches = data[mesh + M_BATCHES];
    let count = data[mesh + M_BATCH_COUNT];
    let spans = data[mesh + M_SPANS];
    let last = data[batches + count] - 1u;
    var f = data[batches] + l;
    var end = data[batches + 1u];
    var t = panel(spans + min(f, last) * SPAN);
    for (var b = 0u; b < count; b++) {
        let first = end + l;
        let after = data[batches + min(b + 2u, count)];
        let next = panel(spans + min(first, last) * SPAN);
        while f < end {
            let ids = t.ids;
            let p = mat3x3(state[base + ids.x].xyz, state[base + ids.y].xyz, state[base + ids.z].xyz);
            let d = settle(t, p, taut);
            state[base + ids.x] = vec4(p[0] + d[0], 0.0);
            state[base + ids.y] = vec4(p[1] + d[1], 0.0);
            state[base + ids.z] = vec4(p[2] + d[2], 0.0);
            f += TEAM;
            if f < end { t = panel(spans + f * SPAN); }
        }
        f = first;
        end = after;
        t = next;
        storageBarrier();
    }
}

/// Tend une pièce, du maillage grossier au plus fin. Un seul groupe la mène d'un bout à l'autre :
/// attendre entre deux lots coûte bien moins qu'un lancement par lot. Pour les pièces trop grandes
/// pour `tighten_near`, sur les cartes qui ont peu de mémoire de groupe.
@compute @workgroup_size(TEAM)
fn tighten(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let rec = blocks[pass_.first_block + g.x + g.y * GROUPS_WIDE].x;
    if g.x + g.y * GROUPS_WIDE >= pass_.blocks { return; }
    let own = recs[rec + R_LEVEL];
    let base = slot(rec, S_P, 0u);
    let saved = slot(rec, S_SAVED, 0u);
    for (var level = 0u; level < own; level++) {
        // Ce que ce passage aura déplacé se lit en soustrayant ; les sommets plus fins suivent.
        let mesh = mesh_of(rec, level);
        let count = data[mesh + M_COUNT];
        for (var i = l; i < count; i += TEAM) { state[saved + i] = state[base + i]; }
        storageBarrier();
        sweep(base, mesh, true, l);
        for (var i = l; i < count; i += TEAM) { state[saved + i] = state[base + i] - state[saved + i]; }
        storageBarrier();
        for (var finer = level + 1u; finer <= own; finer++) {
            let first = data[mesh_of(rec, finer - 1u) + M_COUNT];
            let end = data[mesh_of(rec, finer) + M_COUNT];
            let middles = data[mesh_of(rec, finer) + M_MIDDLES];
            for (var i = first + l; i < end; i += TEAM) {
                let at = middles + (i - first) * 2u;
                let d = (state[saved + data[at]] + state[saved + data[at + 1u]]) * 0.5;
                state[saved + i] = d;
                if rest_of(rec, i).w < 1.0 { state[base + i] += d; }
            }
            storageBarrier();
        }
    }
    let mesh = mesh_of(rec, own);
    sweep(base, mesh, false, l);
    let leashes = recs[rec + R_LEASH];
    if leashes == NONE { return; }
    let count = data[mesh + M_COUNT];
    for (var i = l; i < count; i += TEAM) { leash(rec, base, leashes + i * 6u, i); }
}

/// Sommets de la pièce que tend le groupe ; le maillage grossier y tient deux fois, avec ce qu'il
/// vient de déplacer.
var<workgroup> near: array<f32, NEAR * 3u>;

fn near_at(i: u32) -> vec3<f32> { return vec3(near[i * 3u], near[i * 3u + 1u], near[i * 3u + 2u]); }
fn put_near(i: u32, p: vec3<f32>) {
    near[i * 3u] = p.x;
    near[i * 3u + 1u] = p.y;
    near[i * 3u + 2u] = p.z;
}

fn sweep_near(mesh: u32, taut: bool, l: u32) {
    let batches = data[mesh + M_BATCHES];
    let count = data[mesh + M_BATCH_COUNT];
    let spans = data[mesh + M_SPANS];
    let last = data[batches + count] - 1u;
    var f = data[batches] + l;
    var end = data[batches + 1u];
    var t = panel(spans + min(f, last) * SPAN);
    for (var b = 0u; b < count; b++) {
        let first = end + l;
        let after = data[batches + min(b + 2u, count)];
        let next = panel(spans + min(first, last) * SPAN);
        while f < end {
            let p = mat3x3(near_at(t.ids.x), near_at(t.ids.y), near_at(t.ids.z));
            let d = settle(t, p, taut);
            put_near(t.ids.x, p[0] + d[0]);
            put_near(t.ids.y, p[1] + d[1]);
            put_near(t.ids.z, p[2] + d[2]);
            f += TEAM;
            if f < end { t = panel(spans + f * SPAN); }
        }
        f = first;
        end = after;
        t = next;
        workgroupBarrier();
    }
}

/// `tighten`, les sommets gardés dans la mémoire du groupe : un lot n'attend plus celle de la carte.
/// D'une pièce trop grande, seuls les maillages grossiers y passent.
@compute @workgroup_size(TEAM)
fn tighten_near(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let k = g.x + g.y * GROUPS_WIDE;
    if k >= pass_.blocks { return; }
    let rec = blocks[pass_.first_block + k].x;
    let own = recs[rec + R_LEVEL];
    let base = slot(rec, S_P, 0u);
    let mesh = mesh_of(rec, own);
    let all = data[mesh + M_COUNT];
    // Les sommets que les maillages grossiers déplacent, puis de combien. Ceux du seul maillage fin
    // attendent leur tour dans la mémoire de la carte, chacun toujours suivi par le même calcul.
    var some = 0u;
    if own > 0u { some = data[mesh_of(rec, own - 1u) + M_COUNT]; }
    for (var i = l; i < some; i += TEAM) { put_near(i, state[base + i].xyz); }
    workgroupBarrier();
    for (var level = 0u; level < own; level++) {
        let coarse = mesh_of(rec, level);
        let count = data[coarse + M_COUNT];
        for (var i = l; i < count; i += TEAM) { put_near(some + i, near_at(i)); }
        workgroupBarrier();
        sweep_near(coarse, true, l);
        for (var i = l; i < count; i += TEAM) { put_near(some + i, near_at(i) - near_at(some + i)); }
        workgroupBarrier();
        for (var finer = level + 1u; finer <= own; finer++) {
            let first = data[mesh_of(rec, finer - 1u) + M_COUNT];
            let end = data[mesh_of(rec, finer) + M_COUNT];
            let middles = data[mesh_of(rec, finer) + M_MIDDLES];
            for (var i = first + l; i < end; i += TEAM) {
                let at = middles + (i - first) * 2u;
                let d = (near_at(some + data[at]) + near_at(some + data[at + 1u])) * 0.5;
                let free = rest_of(rec, i).w < 1.0;
                if finer < own {
                    put_near(some + i, d);
                    if free { put_near(i, near_at(i) + d); }
                } else if free {
                    state[base + i] += vec4(d, 0.0);
                }
            }
            workgroupBarrier();
        }
    }
    let leashes = recs[rec + R_LEASH];
    if all > NEAR {
        for (var i = l; i < some; i += TEAM) { state[base + i] = vec4(near_at(i), 0.0); }
        storageBarrier();
        sweep(base, mesh, false, l);
        if leashes == NONE { return; }
        for (var i = l; i < all; i += TEAM) { leash(rec, base, leashes + i * 6u, i); }
        return;
    }
    for (var i = some + l; i < all; i += TEAM) { put_near(i, state[base + i].xyz); }
    workgroupBarrier();
    sweep_near(mesh, false, l);
    for (var i = l; i < all; i += TEAM) {
        var p = near_at(i);
        if leashes != NONE && rest_of(rec, i).w < 1.0 {
            // Les sommets tenus, qui servent d'attaches, ne bougent pas ici.
            let at = leashes + i * 6u;
            for (var k = 0u; k < 3u; k++) {
                p = held_by(p, near_at(data[at + k * 2u]), num(at + k * 2u + 1u) * SLACK);
            }
        }
        state[base + i] = vec4(p, 0.0);
    }
}

/// Ramène `p` à `reach` de `anchor` ; 0 : pas de laisse.
fn held_by(p: vec3<f32>, anchor: vec3<f32>, reach: f32) -> vec3<f32> {
    let d = p - anchor;
    let away = length(d);
    if reach > 0.0 && away > reach { return anchor + d * (reach / away); }
    return p;
}

/// Retient un sommet à portée des points tenus par le corps.
fn leash(rec: u32, base: u32, at: u32, i: u32) {
    if rest_of(rec, i).w >= 1.0 { return; }
    var p = state[base + i].xyz;
    for (var k = 0u; k < 3u; k++) {
        p = held_by(p, state[base + data[at + k * 2u]].xyz, num(at + k * 2u + 1u) * SLACK);
    }
    state[base + i] = vec4(p, 0.0);
}

// ---------------------------------------------------------------- poids, air, pliage

fn wind_at(rec: u32, p: vec3<f32>) -> vec3<f32> {
    let lo = rec_vec(rec + R_LOW);
    let hi = rec_vec(rec + R_HIGH);
    let t = clamp((p - lo) / max(hi - lo, vec3(1e-3)), vec3(0.0), vec3(1.0));
    let w = rec + R_WIND;
    let near = mix(
        mix(rec_vec(w), rec_vec(w + 3u), t.x), mix(rec_vec(w + 6u), rec_vec(w + 9u), t.x), t.y,
    );
    let far = mix(
        mix(rec_vec(w + 12u), rec_vec(w + 15u), t.x), mix(rec_vec(w + 18u), rec_vec(w + 21u), t.x), t.y,
    );
    return mix(near, far, t.z);
}

/// Somme des normales des triangles du sommet `i`, placé en `x`, à la mesure de leurs aires.
fn fan(mesh: u32, i: u32, base: u32, x: vec3<f32>) -> vec3<f32> {
    let starts = data[mesh + M_AROUND_START] + i;
    let fans = data[mesh + M_FANS];
    let end = data[starts + 1u];
    var sum = vec3(0.0);
    for (var k = data[starts]; k < end; k++) {
        let b = state[base + data[fans + k * 2u]].xyz;
        let c = state[base + data[fans + k * 2u + 1u]].xyz;
        sum += cross(b - x, c - x);
    }
    return sum;
}

fn blown(rec: u32, mesh: u32, i: u32, x: vec3<f32>, v: vec3<f32>, inverse: f32) -> vec3<f32> {
    let sum = fan(mesh, i, at_x(rec, 0u), x);
    let size = length(sum);
    if size < 1e-12 { return vec3(0.0); }
    let n = sum / size;
    let carried = rec_vec(rec + R_CARRIED);
    var flow = wind_at(rec, x) - carried;
    let speed = length(flow);
    let flutter = rec_num(rec + R_FLUTTER);
    if speed > 1e-4 && flutter > 0.0 {
        let along = flow / speed;
        // La phase donnée est celle du début de l'image.
        let phase = rec_num(rec + R_PHASE) + rec_num(rec + R_TURN) * f32(pass_.step);
        let wave = sin(TURN / flutter * dot(along, x) - phase);
        flow += unit_or(cross(along, vec3(0.0, 1.0, 0.0)), vec3(0.0))
            * (rec_num(rec + R_SWAY) * speed * wave);
    }
    let facing = state[slot(rec, S_FACING, i)];
    if facing.w < WAKE_REACH && speed > 1e-4 {
        let front = -dot(flow, facing.xyz) / max(length(flow), 1e-4);
        let t = clamp((front + 0.5) / 0.5, 0.0, 1.0);
        let open = WAKE + (1.0 - WAKE) * t * t * (3.0 - 2.0 * t);
        flow *= open + (1.0 - open) * (max(facing.w, 0.0) / WAKE_REACH);
    }
    let rel = flow + carried - v;
    let across = n * dot(rel, n);
    let load = HALF_AIR * size / 6.0 * inverse * length(rel) * STEP;
    let q = PLATE * load;
    let r = rec_num(rec + R_FABRIC + 7u) * load;
    return across * (q / (1.0 + q)) + (rel - across) * (r / (1.0 + r));
}

fn bent(rec: u32, mesh: u32, i: u32, x: vec3<f32>) -> vec3<f32> {
    let starts = data[mesh + M_BEND_START] + i;
    let others = data[mesh + M_BENDS];
    let stiffness = data[mesh + M_STIFFNESS];
    let base = at_x(rec, 0u);
    let end = data[starts + 1u];
    var force = vec3(0.0);
    for (var k = data[starts]; k < end; k++) {
        force -= (state[base + data[others + k]].xyz - x) * num(stiffness + k);
    }
    return force * num(mesh + M_BEND);
}

@compute @workgroup_size(64)
fn predict(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let mesh = mesh_now(u.rec);
    let home_at = slot(u.rec, S_HOME, u.i);
    let home = mix(state[home_at].xyz, state[home_at + recs[u.rec + R_CAP]].xyz, pass_.to_t);
    let held = max(rest_of(u.rec, u.i).w, rec_num(u.rec + R_PULL));
    let inverse = inverse_mass(u.rec, mesh, u.i);
    let to = slot(u.rec, S_P, u.i);
    if inverse == 0.0 {
        state[to] = vec4(home, 0.0);
        return;
    }
    let x = state[at_x(u.rec, u.i)].xyz;
    var v = state[slot(u.rec, S_V, u.i)].xyz + vec3(0.0, -9.81 * STEP, 0.0);
    v += bent(u.rec, mesh, u.i, x) * (inverse * STEP);
    if recs[u.rec + R_AIR] != 0u { v += blown(u.rec, mesh, u.i, x, v, inverse); }
    var p = x + v * STEP;
    if held > 0.0 { p += (home - p) * (1.0 - pow(max(1.0 - held, 0.0), 60.0 * STEP)); }
    state[to] = vec4(p, 0.0);
}

// ---------------------------------------------------------------- contact

struct Close {
    face: u32,
    at: vec3<f32>,
    bary: vec3<f32>,
};

fn bary_point(a: vec3<f32>, ab: vec3<f32>, ac: vec3<f32>, v: f32, w: f32) -> Close {
    return Close(0u, a + ab * v + ac * w, vec3(1.0 - v - w, v, w));
}

fn nearest(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, c: vec3<f32>) -> Close {
    let ab = b - a;
    let ac = c - a;
    let ap = p - a;
    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 { return bary_point(a, ab, ac, 0.0, 0.0); }
    let bp = p - b;
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 { return bary_point(a, ab, ac, 1.0, 0.0); }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return bary_point(a, ab, ac, d1 / max(d1 - d3, 1e-20), 0.0);
    }
    let cp = p - c;
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 { return bary_point(a, ab, ac, 0.0, 1.0); }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return bary_point(a, ab, ac, 0.0, d2 / max(d2 - d6, 1e-20));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        let w = (d4 - d3) / max((d4 - d3) + (d5 - d6), 1e-20);
        return bary_point(a, ab, ac, 1.0 - w, w);
    }
    let sum = max(va + vb + vc, 1e-30);
    return bary_point(a, ab, ac, vb / sum, vc / sum);
}

fn skin_at(body: u32, i: u32, t: f32) -> vec3<f32> {
    let at = recs[body + B_STATE] + i;
    let cap = recs[body + B_CAP];
    return mix(state[at].xyz, state[at + cap].xyz, t);
}

/// Distance de `p` au triangle `face` de la peau, à la fin de l'image.
fn skin_away(p: vec3<f32>, face: u32, body: u32) -> f32 {
    return distance(on_skin(p, face, body, 1.0).at, p);
}

/// Avance d'un cran vers le triangle de peau le plus proche de `p`, ou reste sur `face`.
fn walk_skin(p: vec3<f32>, face: u32, body: u32, t: f32) -> Close {
    var best = 1e30;
    var out: Close;
    out.face = face;
    let starts = recs[body + B_RING_START] + face;
    let rings = recs[body + B_RINGS];
    for (var k = data[starts]; k < data[starts + 1u]; k++) {
        let at = rings + k * 4u;
        let f = data[at];
        let c = nearest(
            p, skin_at(body, data[at + 1u], t), skin_at(body, data[at + 2u], t), skin_at(body, data[at + 3u], t),
        );
        let d = p - c.at;
        let away = dot(d, d);
        if away < best {
            best = away;
            out = Close(f, c.at, c.bary);
        }
    }
    return out;
}

fn panel_ids(mesh: u32, f: u32) -> vec3<u32> {
    let at = data[mesh + M_PANELS] + f * 8u;
    return vec3(data[at], data[at + 1u], data[at + 2u]);
}

/// Même chose sur un tissu, lu dans la région qui commence à `base`.
fn walk_cloth(p: vec3<f32>, face: u32, mesh: u32, base: u32) -> Close {
    var best = 1e30;
    var out: Close;
    out.face = face;
    let starts = data[mesh + M_RING_START] + face;
    let rings = data[mesh + M_RINGS];
    for (var k = data[starts]; k < data[starts + 1u]; k++) {
        let at = rings + k * 4u;
        let f = data[at];
        let ids = vec3(data[at + 1u], data[at + 2u], data[at + 3u]);
        let c = nearest(p, state[base + ids.x].xyz, state[base + ids.y].xyz, state[base + ids.z].xyz);
        let d = p - c.at;
        let away = dot(d, d);
        if away < best {
            best = away;
            out = Close(f, c.at, c.bary);
        }
    }
    return out;
}

fn on_skin(p: vec3<f32>, face: u32, body: u32, t: f32) -> Close {
    let at = recs[body + B_FACES] + face * 3u;
    let c = nearest(
        p, skin_at(body, data[at], t), skin_at(body, data[at + 1u], t), skin_at(body, data[at + 2u], t),
    );
    return Close(face, c.at, c.bary);
}

fn on_cloth(p: vec3<f32>, face: u32, mesh: u32, base: u32) -> Close {
    let ids = panel_ids(mesh, face);
    let c = nearest(p, state[base + ids.x].xyz, state[base + ids.y].xyz, state[base + ids.z].xyz);
    return Close(face, c.at, c.bary);
}

/// Arête par laquelle un point sort d'un triangle, désignée par le coin d'en face ; NONE dedans.
/// Sur un coin, deux arêtes se valent : l'une aux pas pairs, l'autre aux pas impairs.
fn way_out(bary: vec3<f32>, step: u32) -> u32 {
    let out = bary <= vec3(EDGE);
    if !any(out) { return NONE; }
    if step % 2u == 0u { return select(select(2u, 1u, out.y), 0u, out.x); }
    return select(select(0u, 1u, out.y), 2u, out.z);
}

/// Tous les voisins un pas sur SEARCH ; entre deux, seulement par-delà l'arête la plus proche.
fn follow_skin(p: vec3<f32>, face: u32, body: u32, t: f32, step: u32) -> Close {
    if step % SEARCH == 0u { return walk_skin(p, face, body, t); }
    let here = on_skin(p, face, body, t);
    let edge = way_out(here.bary, step);
    if edge == NONE { return here; }
    let there = on_skin(p, data[recs[body + B_ACROSS] + face * 3u + edge], body, t);
    let a = p - here.at;
    let b = p - there.at;
    if dot(b, b) < dot(a, a) { return there; }
    return here;
}

fn follow_cloth(p: vec3<f32>, face: u32, mesh: u32, base: u32) -> Close {
    if pass_.step % SEARCH == 0u { return walk_cloth(p, face, mesh, base); }
    let here = on_cloth(p, face, mesh, base);
    let edge = way_out(here.bary, pass_.step);
    if edge == NONE { return here; }
    let there = on_cloth(p, data[data[mesh + M_ACROSS] + face * 3u + edge], mesh, base);
    let a = p - here.at;
    let b = p - there.at;
    if dot(b, b) < dot(a, a) { return there; }
    return here;
}

fn rub(slide: vec3<f32>, normal: vec3<f32>, push: f32, grip: f32) -> vec3<f32> {
    let along = slide - normal * dot(slide, normal);
    let size = length(along);
    if size < 1e-9 { return vec3(0.0); }
    return along * -min(grip * push / size, 1.0);
}

struct Neighbour {
    face: u32,
    on: bool,
    normal: vec3<f32>,
    height: f32,
    carried: vec3<f32>,
};

/// Triangle le plus proche du tissu `other`. `own` : le sommet qui cherche, s'il en fait partie.
fn against(p: vec3<f32>, face: u32, other: u32, own: u32) -> Neighbour {
    let mesh = mesh_now(other);
    let base = slot(other, S_P, 0u);
    let c = follow_cloth(p, face, mesh, base);
    let ids = panel_ids(mesh, c.face);
    let a = state[base + ids.x].xyz;
    let n = cross(state[base + ids.y].xyz - a, state[base + ids.z].xyz - a);
    let size = length(n);
    var out = Neighbour(c.face, false, vec3(0.0), 0.0, vec3(0.0));
    let outside = data[data[mesh + M_BORDER] + c.face] != 0u && min(min(c.bary.x, c.bary.y), c.bary.z) <= 0.0;
    if size < 1e-20 || outside { return out; }
    if own != NONE {
        let here = rest_of(other, own).xyz;
        let reach = 1.5 * num(mesh + M_EDGE);
        for (var k = 0u; k < 3u; k++) {
            if distance(rest_of(other, ids[k]).xyz, here) < reach { return out; }
        }
    }
    let was = state[at_x(other, ids.x)].xyz * c.bary.x + state[at_x(other, ids.y)].xyz * c.bary.y
        + state[at_x(other, ids.z)].xyz * c.bary.z;
    out.normal = n / size;
    out.height = dot(p - c.at, out.normal);
    // À côté d'un pli, pas en face.
    if length(p - c.at - out.normal * out.height) > rec_num(other + R_FABRIC + 5u) { return out; }
    out.on = true;
    out.carried = c.at - was;
    return out;
}

/// Ce qu'il y a en face de `p` sur le tissu `other` à la fin de l'image, `side` : 1 si `p` est
/// dessus, -1 dessous. Au-dessus d'une arête, la vraie direction est celle du point le plus proche.
fn facing_layer(p: vec3<f32>, face: u32, other: u32, side: f32) -> Neighbour {
    let mesh = mesh_now(other);
    let base = at_x(other, 0u);
    let c = walk_cloth(p, face, mesh, base);
    let ids = panel_ids(mesh, c.face);
    let a = state[base + ids.x].xyz;
    let n = unit_or(cross(state[base + ids.y].xyz - a, state[base + ids.z].xyz - a), vec3(0.0)) * side;
    let d = p - c.at;
    let height = dot(d, n);
    let size = length(d);
    let outside = data[data[mesh + M_BORDER] + c.face] != 0u && min(min(c.bary.x, c.bary.y), c.bary.z) <= 0.0;
    let on = !outside && any(n != vec3(0.0));
    if height > 0.0 && size > 1e-5 { return Neighbour(c.face, on, d / size, size, vec3(0.0)); }
    let aside = length(d - n * height) > rec_num(other + R_FABRIC + 5u);
    return Neighbour(c.face, on && !aside, n, height, vec3(0.0));
}

struct Parted {
    go: vec3<f32>,
    lift: vec3<f32>,
};

fn part(near: Neighbour, moved_by: vec3<f32>, side: f32, thickness: f32, grip: f32) -> Parted {
    let slide = moved_by - near.carried;
    let leaving = dot(slide, near.normal) * side;
    let stop = select(-leaving, -0.5 * leaving, leaving < 0.0);
    let push = min(0.5 * (thickness - near.height * side), SPREAD * STEP + stop);
    if push <= 0.0 { return Parted(vec3(0.0), vec3(0.0)); }
    let out = near.normal * side;
    return Parted(
        out * push + rub(slide, near.normal, push, grip) * 0.5,
        out * max(push - max(stop, 0.0), 0.0),
    );
}

struct Touch {
    face: u32,
    push: f32,
    normal: vec3<f32>,
    away: f32,
    carried: vec3<f32>,
};

fn feel(p: vec3<f32>, face: u32, body: u32, thickness: f32, step: u32) -> Touch {
    let c = follow_skin(p, face, body, pass_.to_t, step);
    let at = recs[body + B_FACES] + c.face * 3u;
    let ids = vec3(data[at], data[at + 1u], data[at + 2u]);
    let cap = recs[body + B_CAP];
    let normals = recs[body + B_STATE] + SKIN_NORMAL * cap;
    var normal = vec3(0.0);
    var was = vec3(0.0);
    for (var k = 0u; k < 3u; k++) {
        normal += mix(state[normals + ids[k]].xyz, state[normals + cap + ids[k]].xyz, pass_.to_t) * c.bary[k];
        was += skin_at(body, ids[k], pass_.from_t) * c.bary[k];
    }
    normal = unit_or(normal, vec3(0.0, 1.0, 0.0));
    let d = p - c.at;
    let height = dot(d, normal);
    let size = length(d);
    var away = height;
    if height > 0.0 && size > 1e-5 {
        away = size;
        normal = d / size;
    }
    var push = max(thickness - away, 0.0);
    if data[recs[body + B_OPEN] + c.face] != 0u && min(min(c.bary.x, c.bary.y), c.bary.z) <= 1e-4 {
        push = 0.0;
    }
    return Touch(c.face, push, normal, away, c.at - was);
}

@compute @workgroup_size(64)
fn hold_apart(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let rec = u.rec;
    let mesh = mesh_now(rec);
    let start = state[at_x(rec, u.i)].xyz;
    var p = state[slot(rec, S_P, u.i)].xyz;
    let speed_at = slot(rec, S_V, u.i);
    if rest_of(rec, u.i).w >= 1.0 {
        state[at_next(rec, u.i)] = vec4(p, 0.0);
        state[speed_at] = vec4((p - start) / STEP, 0.0);
        return;
    }
    let thickness = rec_num(rec + R_FABRIC + 5u);
    let grip = rec_num(rec + R_FABRIC + 6u);
    let own_at = track(rec, T_OWN, u.i);
    let own = tracks[own_at];
    let faced = state[slot(rec, S_FACING, u.i)].xyz;
    var lift = vec3(0.0);
    if own != NONE {
        let side = select(1.0, -1.0, (own & BEHIND) != 0u);
        let near = against(p, own & ~BEHIND, rec, u.i);
        var known = near.face | (own & BEHIND);
        if near.on {
            if near.height * side < -thickness {
                known = NONE;
            } else {
                let away = part(near, p - start, side, thickness, grip);
                p += away.go;
                lift += away.lift;
            }
        }
        tracks[own_at] = known;
    }
    for (var k = 0u; k < LAYERS; k++) {
        let other = layer_of(rec, k);
        if other == NONE { continue; }
        let at = track(rec, T_LAYER + k, u.i);
        let known = tracks[at];
        if known == NONE { continue; }
        let side = select(1.0, -1.0, (k & 1u) == 1u);
        let near = against(p, known, other, NONE);
        tracks[at] = near.face;
        // Un pli retourné, dont le dessus regarde la peau, pousserait du mauvais côté.
        if near.on && near.height * side > -DEEPEST && dot(near.normal, faced) >= 0.0 {
            let away = part(near, p - start, side, thickness, grip);
            p += away.go;
            lift += away.lift;
        }
    }
    let body = recs[rec + R_BODY];
    if body != NONE {
        let skin_track = track(rec, T_SKIN, u.i);
        let limb_track = track(rec, T_LIMB, u.i);
        var near = feel(p, tracks[skin_track], body, thickness, pass_.step);
        tracks[skin_track] = near.face;
        state[slot(rec, S_FACING, u.i)] = vec4(near.normal, near.away);
        let limb = tracks[limb_track];
        var far: Touch;
        far.push = 0.0;
        if limb != NONE {
            far = feel(p, limb, body, thickness, pass_.step);
            tracks[limb_track] = far.face;
            let room = near.away + far.away;
            if dot(near.normal, far.normal) < FACING && room < 2.0 * thickness {
                let short = thickness - 0.5 * room;
                near.push = max(near.push - short, 0.0);
                far.push = max(far.push - short, 0.0);
            } else if far.away < -0.03 {
                far.push = 0.0;
            }
        }
        for (var k = 0u; k < 2u; k++) {
            var t = far;
            if k == 1u { t = near; }
            if t.push > 0.0 {
                let leaving = dot(p - start - t.carried, t.normal);
                lift += t.normal * max(leaving + t.push - max(leaving, PART * STEP), 0.0);
                p += t.normal * t.push;
                p += rub(p - start - t.carried, t.normal, t.push, grip);
            }
        }
        if near.push > CREASE {
            let again = feel(p, tracks[skin_track], body, thickness, 0u);
            tracks[skin_track] = again.face;
            let push = again.normal * min(again.push, near.push);
            lift += push;
            p += push;
        }
    }
    var v = (p - start - lift) / STEP;
    let speed = length(v);
    let most = num(mesh + M_EDGE) / STEP;
    if speed > most { v *= most / speed; }
    state[speed_at] = vec4(v * rec_num(rec + R_CALM), 0.0);
    state[at_next(rec, u.i)] = vec4(p, 0.0);
    if pass_.last != 0u {
        // Vitesse par rapport au porteur, pour savoir quand dormir. Un pli serré tremble d'un pas
        // à l'autre sans aller nulle part : sur un corps arrêté, c'est l'écart à la place moyenne
        // des dernières images qui dit si le tissu bouge encore.
        var slip = length(v - rec_vec(rec + R_CARRIED));
        let weight = rec_num(rec + R_QUIET);
        if weight > 0.0 {
            let mean_at = slot(rec, S_MEAN, u.i);
            let mean = mix(state[mean_at].xyz, p, weight);
            state[mean_at] = vec4(mean, 0.0);
            slip = distance(p, mean) / SETTLING;
        }
        atomicMax(&grid[recs[rec + R_STAT]], bitcast<u32>(slip));
    }
}

// ---------------------------------------------------------------- voisins

fn cell_of(p: vec3<f32>) -> vec3<i32> { return vec3<i32>(floor(p / CELL)); }

/// Mots d'un point rangé : sa place, puis le suivant de sa case.
const NODE: u32 = 4u;
/// Mots d'un repère de la peau : son sommet, un de ses triangles, sa place au repos.
const SEED: u32 = 5u;

fn bucket(c: vec3<i32>, mask: u32) -> u32 {
    let k = bitcast<vec3<u32>>(c);
    return ((k.x * 73856093u) ^ (k.y * 19349663u) ^ (k.z * 83492791u)) & mask;
}

@compute @workgroup_size(64)
fn clear(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    // La fiche est ici le début de la région à vider ; la valeur est dans le quatrième mot.
    if u.on {
        let b = blocks[pass_.first_block + g.x + g.y * GROUPS_WIDE];
        atomicStore(&grid[u.rec + u.i], b.w);
    }
}

fn insert(base: u32, mask: u32, p: vec3<f32>, i: u32) {
    let head = atomicExchange(&grid[base + bucket(cell_of(p), mask)], i);
    let at = base + mask + 1u + i * NODE;
    atomicStore(&grid[at], bitcast<u32>(p.x));
    atomicStore(&grid[at + 1u], bitcast<u32>(p.y));
    atomicStore(&grid[at + 2u], bitcast<u32>(p.z));
    atomicStore(&grid[at + 3u], head);
}

@compute @workgroup_size(64)
fn insert_seeds(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let v = data[recs[u.rec + B_SEEDS] + u.i * SEED];
    insert(recs[u.rec + B_GRID], recs[u.rec + B_GRID_MASK], state[recs[u.rec + B_STATE] + v].xyz, u.i);
}

@compute @workgroup_size(64)
fn insert_cloth(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    insert(recs[u.rec + R_GRID], recs[u.rec + R_GRID_MASK], state[at_x(u.rec, u.i)].xyz, u.i);
}

struct Found {
    face: u32,
    away: f32,
};

/// La `k`-ième des 27 cases autour de `p`, les plus proches d'abord.
fn cell_around(p: vec3<f32>, k: i32) -> vec3<i32> {
    let c = cell_of(p);
    let side = select(vec3(-1), vec3(1), p / CELL - vec3<f32>(c) >= vec3(0.5));
    let turn = vec3(k % 3, (k / 3) % 3, k / 9);
    return c + select(select(-side, side, turn == vec3(1)), vec3(0), turn == vec3(0));
}

/// Distance de `p` à la case `c`, un cheveu en dessous : rien de plus près ne s'y trouve.
fn cell_away(p: vec3<f32>, c: vec3<i32>) -> f32 {
    let low = vec3<f32>(c) * CELL;
    return length(max(max(low - p, p - low - CELL), vec3(0.0))) - 1e-5;
}

/// Où chercher : la grille, et pour écarter les points voisins au repos, leurs places de repos
/// (premier mot, écart d'un point au suivant) et jusqu'où ils sont voisins de `here`.
struct Search {
    base: u32,
    mask: u32,
    rest: u32,
    stride: u32,
    here: vec3<f32>,
    apart: f32,
};

struct Nodes {
    away: vec4<f32>,
    after: vec4<u32>,
};

/// Distance à `p` des quatre points `at`, et le suivant de chacun ; `NONE` reste `NONE`.
fn visit(points: u32, at: vec4<u32>, p: vec3<f32>) -> Nodes {
    let none = at == vec4(NONE);
    let to = points + select(at, vec4(0u), none) * NODE;
    let x = vec4(sorted[to.x], sorted[to.y], sorted[to.z], sorted[to.w]);
    let y = vec4(
        sorted[to.x + 1u], sorted[to.y + 1u],
        sorted[to.z + 1u], sorted[to.w + 1u],
    );
    let z = vec4(
        sorted[to.x + 2u], sorted[to.y + 2u],
        sorted[to.z + 2u], sorted[to.w + 2u],
    );
    let after = vec4(
        sorted[to.x + 3u], sorted[to.y + 3u],
        sorted[to.z + 3u], sorted[to.w + 3u],
    );
    let dx = bitcast<vec4<f32>>(x) - p.x;
    let dy = bitcast<vec4<f32>>(y) - p.y;
    let dz = bitcast<vec4<f32>>(z) - p.z;
    return Nodes(sqrt(dx * dx + dy * dy + dz * dz), select(after, vec4(NONE), none));
}

/// Tête de la prochaine case utile autour de `p`, à partir de la `k`-ième ; `NONE` : plus aucune.
fn door(s: Search, p: vec3<f32>, k: ptr<function, i32>, best: f32) -> u32 {
    while *k < 27 {
        let c = cell_around(p, *k);
        *k += 1;
        if cell_away(p, c) <= best { return s.base + bucket(c, s.mask); }
    }
    return NONE;
}

/// Le point rangé `i` n'est pas un voisin au repos.
fn stranger(s: Search, i: u32) -> bool {
    return distance(vec(s.rest + select(i, 0u, i == NONE) * s.stride), s.here) > s.apart;
}

/// `closest`, une case après l'autre.
fn closest_in_turn(s: Search, p: vec3<f32>, reach: f32) -> u32 {
    let points = s.base + s.mask + 1u;
    var best = reach;
    var found = NONE;
    for (var k = 0; k < 27; k++) {
        let c = cell_around(p, k);
        if cell_away(p, c) > best { continue; }
        var i = sorted[s.base + bucket(c, s.mask)];
        for (var turns = 0; i != NONE && turns < 256; turns++) {
            let to = points + i * NODE;
            let there = vec3(sorted[to], sorted[to + 1u], sorted[to + 2u]);
            let after = sorted[to + 3u];
            let d = distance(bitcast<vec3<f32>>(there), p);
            if (d < best || (d <= best && i < found)) && (s.apart <= 0.0 || stranger(s, i)) {
                best = d;
                found = i;
            }
            i = after;
        }
    }
    return found;
}

const FOUR_CELLS: bool = true;

/// Point rangé le plus proche de `p`, à moins de `reach` (au plus `CELL`) ; à égalité, le premier.
/// Quatre cases se lisent à la fois : la carte attend une lecture bien plus qu'elle ne calcule.
fn closest(s: Search, p: vec3<f32>, reach: f32) -> u32 {
    if !FOUR_CELLS { return closest_in_turn(s, p, reach); }
    let points = s.base + s.mask + 1u;
    var best = reach;
    var found = NONE;
    var at = vec4(NONE);
    var k = 0;
    // Aucune chaîne ne boucle : la borne ne sert qu'à ne jamais figer la carte.
    for (var turns = 0; turns < 4096; turns++) {
        var doors = vec4(NONE);
        if at.x == NONE { doors.x = door(s, p, &k, best); }
        if at.y == NONE { doors.y = door(s, p, &k, best); }
        if at.z == NONE { doors.z = door(s, p, &k, best); }
        if at.w == NONE { doors.w = door(s, p, &k, best); }
        let opened = doors != vec4(NONE);
        if any(opened) {
            let to = select(vec4(s.base), doors, opened);
            let heads = vec4(
                sorted[to.x], sorted[to.y], sorted[to.z], sorted[to.w],
            );
            at = select(at, heads, opened);
        }
        let live = at != vec4(NONE);
        if !any(live) {
            if k >= 27 { break; }
            continue;
        }
        let nodes = visit(points, at, p);
        var fit = live & (nodes.away <= vec4(best));
        if s.apart > 0.0 && any(fit) {
            fit &= vec4(stranger(s, at.x), stranger(s, at.y), stranger(s, at.z), stranger(s, at.w));
        }
        for (var lane = 0; lane < 4; lane++) {
            let d = nodes.away[lane];
            if fit[lane] && (d < best || (d <= best && at[lane] < found)) {
                best = d;
                found = at[lane];
            }
        }
        at = nodes.after;
    }
    return found;
}

/// Repère de peau le plus proche ; `other` : seulement d'un autre membre que `far_from`, au repos.
fn seek_skin(p: vec3<f32>, body: u32, other: bool, far_from: vec3<f32>) -> Found {
    let seeds = recs[body + B_SEEDS];
    let apart = select(0.0, APART, other);
    let found = closest(
        Search(recs[body + B_GRID], recs[body + B_GRID_MASK], seeds + 2u, SEED, far_from, apart), p, CELL,
    );
    if found == NONE { return Found(NONE, 0.0); }
    var c: Close;
    c.face = data[seeds + found * SEED + 1u];
    for (var k = 0; k < 3; k++) { c = walk_skin(p, c.face, body, 0.0); }
    return Found(c.face, distance(c.at, p));
}

/// Sommet de tissu le plus proche ; `own` : celui qui cherche, dont les voisins sont écartés.
fn seek_cloth(p: vec3<f32>, other: u32, own: u32, reach: f32, apart: f32) -> u32 {
    var here = vec3(0.0);
    if own != NONE { here = rest_of(other, own).xyz; }
    return closest(
        Search(recs[other + R_GRID], recs[other + R_GRID_MASK], recs[other + R_REST], 4u, here, apart), p, reach,
    );
}

fn first_panel(mesh: u32, i: u32) -> u32 {
    return data[data[mesh + M_AROUND] + data[data[mesh + M_AROUND_START] + i]];
}

@compute @workgroup_size(64)
fn look_around(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let rec = u.rec;
    let mesh = mesh_now(rec);
    let p = state[at_x(rec, u.i)].xyz;
    let body = recs[rec + R_BODY];
    if body != NONE {
        let skin_track = track(rec, T_SKIN, u.i);
        var face = tracks[skin_track];
        let faces = recs[body + B_FACES];
        let known = distance(on_skin(p, face, body, 0.0).at, p);
        // Le tissu a-t-il glissé loin de ce qu'il suivait ?
        if known > 0.03 {
            let closer = seek_skin(p, body, false, vec3(0.0));
            if closer.face != NONE && closer.away + 0.03 < known {
                face = closer.face;
                tracks[skin_track] = face;
            }
        }
        let here = vec(recs[body + B_REST] + data[faces + face * 3u] * 6u);
        tracks[track(rec, T_LIMB, u.i)] = seek_skin(p, body, true, here).face;
    }
    for (var k = 0u; k < LAYERS; k++) {
        let other = layer_of(rec, k);
        if other == NONE { continue; }
        let found = seek_cloth(p, other, NONE, CELL, 0.0);
        if found == NONE { continue; }
        let theirs = mesh_now(other);
        let base = at_x(other, 0u);
        let c = walk_cloth(p, first_panel(theirs, found), theirs, base);
        let layer = track(rec, T_LAYER + k, u.i);
        let known = tracks[layer];
        if known != NONE {
            let ids = panel_ids(theirs, known);
            let before = nearest(p, state[base + ids.x].xyz, state[base + ids.y].xyz, state[base + ids.z].xyz);
            if distance(c.at, p) >= distance(before.at, p) { continue; }
        }
        tracks[layer] = c.face;
    }
    let own_track = track(rec, T_OWN, u.i);
    let edge = num(mesh + M_EDGE);
    let found = seek_cloth(p, rec, u.i, min(edge + rec_num(rec + R_FABRIC + 5u), CELL), 2.5 * edge);
    if found == NONE {
        tracks[own_track] = NONE;
        return;
    }
    let known = tracks[own_track];
    if known != NONE {
        let ids = panel_ids(mesh, known & ~BEHIND);
        let there = rest_of(rec, found).xyz;
        for (var k = 0u; k < 3u; k++) {
            if distance(rest_of(rec, ids[k]).xyz, there) < 2.0 * edge { return; }
        }
    }
    let base = at_x(rec, 0u);
    let c = walk_cloth(p, first_panel(mesh, found), mesh, base);
    let ids = panel_ids(mesh, c.face);
    let a = state[base + ids.x].xyz;
    let n = cross(state[base + ids.y].xyz - a, state[base + ids.z].xyz - a);
    tracks[own_track] = c.face | select(0u, BEHIND, dot(p - c.at, n) < 0.0);
}

// ---------------------------------------------------------------- sortie

/// Écart montré avec la peau, et moitié de celui entre deux couches (m).
const SHOWN_APART: f32 = 0.003;

/// Place et normale montrées de chaque sommet du tissu, rangées là où rien ne sert plus de l'image.
@compute @workgroup_size(64)
fn lay(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let i = u.i;
    let mesh = mesh_of(u.rec, recs[u.rec + R_FINEST]);
    var p = state[at_x(u.rec, i)].xyz;
    let n = unit_or(fan(mesh, i, at_x(u.rec, 0u), p), vec3(0.0, 1.0, 0.0));
    // Entre deux sommets, une couche peut percer l'autre d'un ou deux millimètres, bien plus quand le
    // tissu est grossier : à l'image seulement, chacune s'écarte un peu plus. Les sommets que le
    // calcul ne suit pas cherchent eux-mêmes ce qu'ils touchent.
    let followed = i < data[mesh_now(u.rec) + M_COUNT];
    let body = recs[u.rec + R_BODY];
    var skin = state[slot(u.rec, S_FACING, i)];
    if body != NONE && !followed {
        let near = feel(p, tracks[track(u.rec, T_SKIN, i)], body, 0.0, 0u);
        tracks[track(u.rec, T_SKIN, i)] = near.face;
        skin = vec4(near.normal, near.away);
    }
    var under = 0.0;
    var away = vec3(0.0);
    for (var k = 0u; k < LAYERS; k++) {
        let other = layer_of(u.rec, k);
        if other == NONE { continue; }
        let known = tracks[track(u.rec, T_LAYER + k, i)];
        if known == NONE { continue; }
        let side = select(1.0, -1.0, (k & 1u) == 1u);
        let near = facing_layer(p, known, other, side);
        let height = near.height;
        if !near.on || height < -DEEPEST || dot(near.normal, skin.xyz) * side < 0.0 { continue; }
        away += near.normal * max(2.0 * SHOWN_APART - height, 0.0);
        if side > 0.0 && height < DEEPEST { under += 1.0; }
    }
    if body != NONE {
        // Au-dessus d'une autre couche, sa place compte aussi.
        let room = SHOWN_APART * (1.0 + 2.0 * under) - skin.w - dot(away, skin.xyz);
        if skin.w > -DEEPEST { away += skin.xyz * max(room, 0.0); }
    }
    p += away;
    state[slot(u.rec, S_SAVED, i)] = vec4(p, 0.0);
    state[at_next(u.rec, i)] = vec4(n, 0.0);
}

/// Écrit positions et normales dans le tampon de sommets de la pièce (32 octets par sommet).
@compute @workgroup_size(64)
fn show(@builtin(workgroup_id) g: vec3<u32>, @builtin(local_invocation_index) l: u32) {
    let u = unit(g, l);
    if !u.on { return; }
    let i = data[recs[u.rec + R_RENDER] + u.i];
    let p = laid[slot(u.rec, S_SAVED, i)].xyz;
    let n = laid[at_next(u.rec, i)].xyz;
    let at = u.i * 8u;
    vertices[at] = p.x;
    vertices[at + 1u] = p.y;
    vertices[at + 2u] = p.z;
    vertices[at + 3u] = n.x;
    vertices[at + 4u] = n.y;
    vertices[at + 5u] = n.z;
}

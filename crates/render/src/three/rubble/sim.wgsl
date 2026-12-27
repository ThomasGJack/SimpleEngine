// Phase 174 : gravats et petits objets de décor sur la carte graphique. Chaque morceau est un
// vrai corps rigide, en forme de boîte.
//
// Une image : ranger les morceaux dans une grille, chercher les appuis de chacun (boîte contre
// boîte, décor et sol), puis avancer par petits pas. Dans un pas, tous les appuis se résolvent en
// même temps : chaque corps est partagé en autant de parts qu'il a d'appuis, ce qui garde la
// quantité de mouvement et ne peut pas s'emballer. Les impulsions s'additionnent en nombres
// entiers : l'ordre des calculs ne change pas la somme.
//
// Un appui appartient à un seul des deux corps, toujours le même : il garde sa poussée d'une
// image à l'autre sans table de recherche.

// Appuis qu'un morceau peut porter, points de chacun.
const SLOTS: u32 = 10u;
const POINTS: u32 = 4u;
const BLOCK: u32 = 256u;

// Partenaire d'un appui : 0 aucun, 1 + rang d'un morceau, ou :
const SOLID: u32 = 0x80000000u;
const FLOOR: u32 = 0x40000000u;

// Unités des sommes entières.
const FINE: f32 = 1048576.0;
const FINE_SPIN: f32 = 65536.0;

struct Sim {
    // Morceaux ; masques de la grille.
    count: vec4<u32>,
    // Décalages de la grille (y, z), nombre de cases, blocs de cases.
    grid: vec4<u32>,
    // Pas (s), son inverse, pesanteur, image (s).
    time: vec4<f32>,
    // Part de l'enfoncement rendue par seconde, part de la poussée gardée, vitesse de sortie au
    // plus, frottement.
    soft: vec4<f32>,
    // Case (m), plus grand rayon, plus grande vitesse, marge des appuis (m).
    scale: vec4<f32>,
    // Coin du relief, écart entre deux points (0 : pas de sol).
    floor: vec4<f32>,
    // Points du relief par axe ; début de la liste des appuis dans `cells`, et sa place.
    floor_size: vec4<u32>,
    // Coin de la grille du décor, côté d'une case.
    room: vec4<f32>,
    // Cases du décor par axe ; début de sa table dans `decor`.
    room_size: vec4<u32>,
    // Début des listes et des solides dans `decor`.
    decor_at: vec4<u32>,
    // Comme `soft`, contre le sol et le décor : rien ne cède de l'autre côté.
    firm: vec4<f32>,
}

struct Body {
    // Centre ; rayon de la sphère qui l'enferme (0 : place libre).
    at: vec4<f32>,
    turn: vec4<f32>,
    // Vitesse ; inverse de la masse.
    velocity: vec4<f32>,
    // Rotation ; temps de repos (s).
    spin: vec4<f32>,
    // Demi-côtés ; graine de son aspect.
    half: vec4<f32>,
    // Inverse de l'inertie sur ses axes ; nombre d'appuis.
    ease: vec4<f32>,
    // Vitesses données par les appuis au dernier pas.
    warm: vec4<f32>,
    warm_spin: vec4<f32>,
}

struct Point {
    // Point sur le premier corps, dans son repère ; poussée.
    a: vec4<f32>,
    // Point sur le second, dans le sien (dans le monde pour le sol).
    b: vec4<f32>,
}

struct Contact {
    // Direction qui écarte le premier corps du second ; partenaire.
    normal: vec4<f32>,
    // Frottement porté, couple autour de la normale ; nombre de points.
    drag: vec4<f32>,
    points: array<Point, 4>,
}

@group(0) @binding(0) var<uniform> sim: Sim;
@group(0) @binding(1) var<storage, read_write> bodies: array<Body>;
@group(0) @binding(2) var<storage, read_write> cells: array<atomic<u32>>;
@group(0) @binding(3) var<storage, read_write> order: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> contacts: array<Contact>;
@group(0) @binding(5) var<storage, read_write> pushes: array<atomic<i32>>;
@group(0) @binding(6) var<storage, read> decor: array<u32>;

fn rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn unrotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return rotate(vec4<f32>(-q.xyz, q.w), v);
}

fn axes(q: vec4<f32>) -> mat3x3<f32> {
    return mat3x3<f32>(
        rotate(q, vec3<f32>(1.0, 0.0, 0.0)),
        rotate(q, vec3<f32>(0.0, 1.0, 0.0)),
        rotate(q, vec3<f32>(0.0, 0.0, 1.0)),
    );
}

// --- Rangement ---------------------------------------------------------------------------------

fn cell_of(at: vec3<f32>) -> vec3<i32> {
    return vec3<i32>(floor(at / sim.scale.x));
}

// La grille se répète : deux cases lointaines peuvent partager un rang, la distance les trie.
fn rank(cell: vec3<i32>) -> u32 {
    let c = vec3<u32>(cell) & sim.count.yzw;
    return c.x | (c.y << sim.grid.x) | (c.z << sim.grid.y);
}

@compute @workgroup_size(256)
fn cs_count(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.count.x || bodies[id.x].at.w <= 0.0 {
        return;
    }
    atomicAdd(&cells[rank(cell_of(bodies[id.x].at.xyz))], 1u);
}

// Somme de chaque bloc de cases, après la table.
@compute @workgroup_size(64)
fn cs_sum_blocks(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.grid.w {
        return;
    }
    var sum = 0u;
    for (var i = 0u; i < BLOCK; i++) {
        sum += atomicLoad(&cells[id.x * BLOCK + i]);
    }
    atomicStore(&cells[sim.grid.z + 1u + id.x], sum);
}

@compute @workgroup_size(1)
fn cs_sum_all() {
    var sum = 0u;
    for (var i = 0u; i < sim.grid.w; i++) {
        let at = sim.grid.z + 1u + i;
        let here = atomicLoad(&cells[at]);
        atomicStore(&cells[at], sum);
        sum += here;
    }
    atomicStore(&cells[sim.grid.z], sum);
}

// Chaque case devient la fin de sa liste ; `place` la ramène à son début.
@compute @workgroup_size(64)
fn cs_sum_cells(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.grid.w {
        return;
    }
    var sum = atomicLoad(&cells[sim.grid.z + 1u + id.x]);
    for (var i = 0u; i < BLOCK; i++) {
        let at = id.x * BLOCK + i;
        sum += atomicLoad(&cells[at]);
        atomicStore(&cells[at], sum);
    }
}

@compute @workgroup_size(256)
fn cs_place(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.count.x || bodies[id.x].at.w <= 0.0 {
        return;
    }
    let at = bodies[id.x].at;
    let slot = atomicSub(&cells[rank(cell_of(at.xyz))], 1u) - 1u;
    // Rang et rayon, arrondi vers le haut : trier un voisin ne demande pas de lire son corps.
    let size = min(u32(at.w / sim.scale.y * 32767.0) + 1u, 32767u);
    order[slot] = vec4<f32>(at.xyz, bitcast<f32>(id.x | (size << 17u)));
}

// --- Appuis ------------------------------------------------------------------------------------

struct Shape {
    at: vec3<f32>,
    axes: mat3x3<f32>,
    half: vec3<f32>,
}

// Points trouvés entre deux formes, dans le monde.
struct Found {
    normal: vec3<f32>,
    count: u32,
    on_a: array<vec3<f32>, 4>,
    on_b: array<vec3<f32>, 4>,
}

var<private> polygon: array<vec3<f32>, 8>;
var<private> cut: array<vec3<f32>, 8>;
var<private> corners: u32;

// Coupe le polygone par `side * p[axis] <= limit`.
fn clip(axis: u32, side: f32, limit: f32) {
    var kept = 0u;
    for (var i = 0u; i < corners; i++) {
        let p = polygon[i];
        let q = polygon[select(i + 1u, 0u, i + 1u == corners)];
        let dp = side * p[axis] - limit;
        let dq = side * q[axis] - limit;
        if dp <= 0.0 && kept < 8u {
            cut[kept] = p;
            kept += 1u;
        }
        if (dp < 0.0 && dq > 0.0 || dp > 0.0 && dq < 0.0) && kept < 8u {
            cut[kept] = mix(p, q, dp / (dp - dq));
            kept += 1u;
        }
    }
    corners = kept;
    polygon = cut;
}

// La face `axis` de `r` contre la face de `o` la mieux tournée vers elle. `n` sort de `o` vers `r`.
fn faces(r: Shape, o: Shape, axis: u32, n: vec3<f32>, margin: f32) -> Found {
    let facing = n * o.axes;
    let size = abs(facing);
    var j = 0u;
    if size.y > size.x {
        j = 1u;
    }
    if size.z > size[j] {
        j = 2u;
    }
    let u = (j + 1u) % 3u;
    let v = (j + 2u) % 3u;
    let middle = o.at + o.axes[j] * (o.half[j] * sign(facing[j])) - r.at;
    let du = o.axes[u] * o.half[u];
    let dv = o.axes[v] * o.half[v];
    // Tout dans le repère de `r`.
    polygon[0] = (middle + du + dv) * r.axes;
    polygon[1] = (middle - du + dv) * r.axes;
    polygon[2] = (middle - du - dv) * r.axes;
    polygon[3] = (middle + du - dv) * r.axes;
    corners = 4u;
    let k = (axis + 1u) % 3u;
    let l = (axis + 2u) % 3u;
    clip(k, 1.0, r.half[k]);
    clip(k, -1.0, r.half[k]);
    clip(l, 1.0, r.half[l]);
    clip(l, -1.0, r.half[l]);

    var out: Found;
    out.normal = n;
    let away = -sign(dot(n, r.axes[axis]));
    let top = r.half[axis];
    // Quatre points au plus : le plus enfoncé, le plus loin de lui, puis les plus écartés de
    // chaque côté de ce segment.
    var picks: array<u32, 4>;
    var deepest = margin;
    var found = 0u;
    for (var i = 0u; i < corners; i++) {
        let gap = away * polygon[i][axis] - top;
        // À égalité, un ordre fixe : le choix ne doit pas sauter d'une image à l'autre.
        if gap < deepest - 1e-5 {
            deepest = gap;
            picks[0] = i;
            found = 1u;
        }
    }
    if found == 0u {
        return out;
    }
    let first = polygon[picks[0]];
    var far = 1e-6;
    for (var i = 0u; i < corners; i++) {
        let d = polygon[i] - first;
        let gap = away * polygon[i][axis] - top;
        let size = dot(d, d);
        if gap < margin && size > far * 1.001 {
            far = size;
            picks[1] = i;
            found = 2u;
        }
    }
    if found == 2u {
        let line = polygon[picks[1]] - first;
        var most = vec2<f32>(far * 1e-3);
        var sides = vec2<u32>(8u);
        for (var i = 0u; i < corners; i++) {
            let d = polygon[i] - first;
            let gap = away * polygon[i][axis] - top;
            let area = line[k] * d[l] - line[l] * d[k];
            if gap < margin && area > most.x * 1.001 {
                most.x = area;
                sides.x = i;
            }
            if gap < margin && -area > most.y * 1.001 {
                most.y = -area;
                sides.y = i;
            }
        }
        for (var s = 0u; s < 2u; s++) {
            if sides[s] < 8u {
                picks[found] = sides[s];
                found += 1u;
            }
        }
    }
    out.count = found;
    for (var i = 0u; i < found; i++) {
        let p = polygon[picks[i]];
        let gap = away * p[axis] - top;
        let world = r.at + r.axes * p;
        out.on_b[i] = world;
        out.on_a[i] = world + n * gap;
    }
    return out;
}

fn boxes(a: Shape, b: Shape, margin: f32) -> Found {
    var none: Found;
    let d = b.at - a.at;
    let da = d * a.axes;
    let db = d * b.axes;
    // c[j][i] : axe i de `a` sur l'axe j de `b`.
    let c = transpose(a.axes) * b.axes;
    let s = mat3x3<f32>(abs(c[0]), abs(c[1]), abs(c[2]));
    let on_a = abs(da) - a.half - s * b.half;
    let on_b = abs(db) - b.half - a.half * s;
    var best = on_a.x;
    var axis = 0u;
    for (var i = 1u; i < 3u; i++) {
        if on_a[i] > best + 1e-4 {
            best = on_a[i];
            axis = i;
        }
    }
    for (var i = 0u; i < 3u; i++) {
        if on_b[i] > best + 1e-4 {
            best = on_b[i];
            axis = 3u + i;
        }
    }
    if best > margin {
        return none;
    }
    // Arête contre arête, si elle écarte nettement mieux.
    var edge = vec3<f32>(0.0);
    var edges = vec2<u32>(0u);
    var crossed = false;
    let better = 0.02 * min(length(a.half), length(b.half));
    var most = best + better;
    for (var i = 0u; i < 3u; i++) {
        for (var j = 0u; j < 3u; j++) {
            let long = 1.0 - c[j][i] * c[j][i];
            if long < 1e-3 {
                continue;
            }
            let way = cross(a.axes[i], b.axes[j]) * inverseSqrt(long);
            let reach = dot(abs(way * a.axes), a.half) + dot(abs(way * b.axes), b.half);
            let apart = dot(d, way);
            let gap = abs(apart) - reach;
            if gap > margin {
                return none;
            }
            if gap > most {
                most = gap;
                edge = way * select(1.0, -1.0, apart > 0.0);
                edges = vec2<u32>(i, j);
                crossed = true;
            }
        }
    }
    if crossed {
        // `edge` va de `b` vers `a` : les arêtes en regard, puis leurs points les plus proches.
        var pa = a.half * -sign(edge * a.axes);
        var pb = b.half * sign(edge * b.axes);
        pa[edges.x] = 0.0;
        pb[edges.y] = 0.0;
        let ea = a.at + a.axes * pa;
        let eb = b.at + b.axes * pb;
        let ua = a.axes[edges.x];
        let ub = b.axes[edges.y];
        let w = ea - eb;
        let k = dot(ua, ub);
        let low = 1.0 / (1.0 - k * k);
        let ta = clamp((k * dot(ub, w) - dot(ua, w)) * low, -a.half[edges.x], a.half[edges.x]);
        let tb = clamp((dot(ub, w) - k * dot(ua, w)) * low, -b.half[edges.y], b.half[edges.y]);
        var out: Found;
        out.normal = edge;
        out.count = 1u;
        out.on_a[0] = ea + ua * ta;
        out.on_b[0] = eb + ub * tb;
        return out;
    }
    if axis < 3u {
        return faces(a, b, axis, a.axes[axis] * -sign(da[axis]), margin);
    }
    let found = faces(b, a, axis - 3u, b.axes[axis - 3u] * sign(db[axis - 3u]), margin);
    var out: Found;
    out.normal = -found.normal;
    out.count = found.count;
    out.on_a = found.on_b;
    out.on_b = found.on_a;
    return out;
}

fn decor_vec(at: u32) -> vec4<f32> {
    return vec4<f32>(
        bitcast<f32>(decor[at]),
        bitcast<f32>(decor[at + 1u]),
        bitcast<f32>(decor[at + 2u]),
        bitcast<f32>(decor[at + 3u]),
    );
}

// Hauteur du sol en `at`, ou très bas hors du relief.
fn height(at: vec2<f32>) -> f32 {
    let across = (at - sim.floor.xz) / sim.floor.w;
    let most = vec2<f32>(sim.floor_size.xy) - 1.0;
    if any(across < vec2<f32>(0.0)) || any(across > most) {
        return -1e9;
    }
    let low = min(vec2<u32>(across), sim.floor_size.xy - 2u);
    let part = across - vec2<f32>(low);
    let row = low.y * sim.floor_size.x + low.x;
    let next = row + sim.floor_size.x;
    let near = mix(bitcast<f32>(decor[row]), bitcast<f32>(decor[row + 1u]), part.x);
    let far = mix(bitcast<f32>(decor[next]), bitcast<f32>(decor[next + 1u]), part.x);
    return mix(near, far, part.y);
}

fn ground(a: Shape, margin: f32) -> Found {
    var out: Found;
    if sim.floor.w <= 0.0 {
        return out;
    }
    let step = sim.floor.w;
    let here = height(a.at.xz);
    if here < -1e8 {
        return out;
    }
    let right = height(a.at.xz + vec2<f32>(step, 0.0));
    let front = height(a.at.xz + vec2<f32>(0.0, step));
    let slope = vec2<f32>(
        select((here - right) / step, 0.0, right < -1e8),
        select((here - front) / step, 0.0, front < -1e8),
    );
    let n = normalize(vec3<f32>(slope.x, 1.0, slope.y));
    // La face tournée vers le sol.
    let down = n * a.axes;
    let size = abs(down);
    var j = 0u;
    if size.y > size.x {
        j = 1u;
    }
    if size.z > size[j] {
        j = 2u;
    }
    let u = (j + 1u) % 3u;
    let v = (j + 2u) % 3u;
    out.normal = n;
    for (var i = 0u; i < 4u; i++) {
        var p: vec3<f32>;
        p[j] = -sign(down[j]) * a.half[j];
        p[u] = select(-1.0, 1.0, (i & 1u) == 1u) * a.half[u];
        p[v] = select(-1.0, 1.0, i >= 2u) * a.half[v];
        let world = a.at + a.axes * p;
        let floor_y = height(world.xz);
        let gap = (world.y - floor_y) * n.y;
        if gap < margin {
            out.on_a[out.count] = world;
            out.on_b[out.count] = world - n * gap;
            out.count += 1u;
        }
    }
    return out;
}

// Ce que les appuis d'un morceau portaient à l'image d'avant.
struct Known {
    partner: u32,
    normal: vec3<f32>,
    drag: vec4<f32>,
    points: array<vec4<f32>, 4>,
}

var<private> known: array<Known, 10>;
var<private> used: u32;
// Appuis d'un seul point, un bit chacun.
var<private> single: u32;
// Voisins assez près pour se toucher.
var<private> close_by: array<u32, 40>;
var<private> near_count: u32;

fn keep(index: u32, body: Body, partner: u32, other: vec4<f32>, center: vec3<f32>, found: Found) {
    if found.count == 0u || used >= SLOTS {
        return;
    }
    var c: Contact;
    c.normal = vec4<f32>(found.normal, bitcast<f32>(partner));
    c.drag = vec4<f32>(0.0, 0.0, 0.0, bitcast<f32>(found.count));
    var old = SLOTS;
    for (var i = 0u; i < SLOTS; i++) {
        if known[i].partner == partner && dot(known[i].normal, found.normal) > 0.9 {
            old = i;
            break;
        }
    }
    if old < SLOTS {
        c.drag = vec4<f32>(known[old].drag.xyz, c.drag.w);
    }
    let near = 0.15 * body.at.w;
    for (var i = 0u; i < found.count; i++) {
        let a = unrotate(body.turn, found.on_a[i] - body.at.xyz);
        var load = 0.0;
        if old < SLOTS {
            let count = bitcast<u32>(known[old].drag.w);
            for (var k = 0u; k < count; k++) {
                let d = known[old].points[k].xyz - a;
                if dot(d, d) < near * near {
                    load = known[old].points[k].w;
                    break;
                }
            }
        }
        c.points[i].a = vec4<f32>(a, load);
        c.points[i].b = vec4<f32>(unrotate(other, found.on_b[i] - center), 0.0);
    }
    contacts[index * SLOTS + used] = c;
    if found.count == 1u {
        single |= 1u << used;
    }
    used += 1u;
    atomicAdd(&pushes[index * 8u + 7u], 1);
    if partner < FLOOR {
        atomicAdd(&pushes[(partner - 1u) * 8u + 7u], 1);
    }
}

@compute @workgroup_size(64)
fn cs_find(@builtin(global_invocation_id) id: vec3<u32>) {
    let index = id.x;
    if index >= sim.count.x {
        return;
    }
    let body = bodies[index];
    let first = index * SLOTS;
    for (var i = 0u; i < SLOTS; i++) {
        let c = contacts[first + i];
        let partner = bitcast<u32>(c.normal.w);
        known[i].partner = partner;
        if partner == 0u {
            break;
        }
        known[i].normal = c.normal.xyz;
        known[i].drag = c.drag;
        for (var k = 0u; k < POINTS; k++) {
            known[i].points[k] = c.points[k].a;
        }
    }
    used = 0u;
    single = 0u;
    near_count = 0u;
    if body.at.w > 0.0 {
        let shape = Shape(body.at.xyz, axes(body.turn), body.half.xyz);
        let small = min(body.half.x, min(body.half.y, body.half.z));
        // Le sol et le décor d'abord : ce sont les appuis qu'il ne faut jamais perdre.
        let fall = sim.scale.w + min(length(body.velocity.xyz) * sim.time.w, 4.0 * small);
        keep(index, body, FLOOR, vec4<f32>(0.0, 0.0, 0.0, 1.0), vec3<f32>(0.0), ground(shape, fall));
        solids(index, body, shape, fall);
        let here = cell_of(body.at.xyz);
        for (var z = -1; z <= 1; z++) {
            for (var y = -1; y <= 1; y++) {
                for (var x = -1; x <= 1; x++) {
                    let cell = rank(here + vec3<i32>(x, y, z));
                    let start = atomicLoad(&cells[cell]);
                    var end = sim.count.x;
                    if cell + 1u < sim.grid.z {
                        end = atomicLoad(&cells[cell + 1u]);
                    } else {
                        end = atomicLoad(&cells[sim.grid.z]);
                    }
                    for (var i = start; i < end; i++) {
                        sort_out(index, body, small, order[i]);
                    }
                }
            }
        }
        // Le tri d'abord, les boîtes ensuite : les calculs voisins avancent ensemble.
        for (var i = 0u; i < near_count; i++) {
            near(index, body, shape, close_by[i]);
        }
    }
    for (var i = used; i < SLOTS; i++) {
        contacts[first + i].normal.w = 0.0;
    }
    enlist(first);
}

// Range les appuis dans la liste que les pas parcourent : à plusieurs points au début, à un seul à
// la fin.
fn enlist(first: u32) {
    if used == 0u {
        return;
    }
    let ones = countOneBits(single);
    let list = sim.floor_size.z;
    var front = 0u;
    var back = 0u;
    if ones < used {
        front = atomicAdd(&cells[list], used - ones);
    }
    if ones > 0u {
        back = atomicAdd(&cells[list + 1u], ones);
    }
    for (var i = 0u; i < used; i++) {
        if (single & (1u << i)) == 0u {
            atomicStore(&cells[list + 2u + front], first + i);
            front += 1u;
        } else {
            atomicStore(&cells[list + 1u + sim.floor_size.w - back], first + i);
            back += 1u;
        }
    }
}

// Rang du `i`-ième appui de l'image, ou un rang impossible.
fn listed(i: u32) -> u32 {
    let list = sim.floor_size.z;
    let front = atomicLoad(&cells[list]);
    if i < front {
        return atomicLoad(&cells[list + 2u + i]);
    }
    let back = i - front;
    if back < atomicLoad(&cells[list + 1u]) {
        return atomicLoad(&cells[list + 1u + sim.floor_size.w - back]);
    }
    return 0xffffffffu;
}

@group(1) @binding(0) var<storage, read_write> told: array<u32, 3>;

// Combien de calculs lancer pour tous les appuis.
@compute @workgroup_size(1)
fn cs_tell() {
    let all = atomicLoad(&cells[sim.floor_size.z]) + atomicLoad(&cells[sim.floor_size.z + 1u]);
    told[0] = (all + 63u) / 64u;
    told[1] = 1u;
    told[2] = 1u;
}

// Garde un voisin si les deux sphères, marge comprise, se touchent.
fn sort_out(index: u32, body: Body, small: f32, spot: vec4<f32>) {
    let packed = bitcast<u32>(spot.w);
    let other = packed & 0x1ffffu;
    // Un seul des deux cherche, chacun la moitié du temps.
    if other == index || (other > index) == (((index + other) & 1u) == 1u) {
        return;
    }
    let d = spot.xyz - body.at.xyz;
    let radius = f32(packed >> 17u) / 32767.0 * sim.scale.y;
    let far = body.at.w + radius + sim.scale.w + small;
    if dot(d, d) > far * far || near_count >= 40u {
        return;
    }
    close_by[near_count] = other;
    near_count += 1u;
}

fn near(index: u32, body: Body, shape: Shape, other: u32) {
    let d = bodies[other].at.xyz - body.at.xyz;
    let b = bodies[other];
    let closing = length(body.velocity.xyz - b.velocity.xyz) * sim.time.w;
    let small = min(min(body.half.x, min(body.half.y, body.half.z)), min(b.half.x, min(b.half.y, b.half.z)));
    let margin = sim.scale.w + min(closing, small);
    let touch = body.at.w + b.at.w + margin;
    if dot(d, d) > touch * touch {
        return;
    }
    let found = boxes(shape, Shape(b.at.xyz, axes(b.turn), b.half.xyz), margin);
    keep(index, body, other + 1u, b.turn, b.at.xyz, found);
}

fn solids(index: u32, body: Body, shape: Shape, margin: f32) {
    if sim.room_size.w == 0u {
        return;
    }
    let across = (body.at.xyz - sim.room.xyz) / sim.room.w;
    if any(across < vec3<f32>(0.0)) || any(across >= vec3<f32>(sim.room_size.xyz)) {
        return;
    }
    let c = vec3<u32>(across);
    let cell = sim.decor_at.x + (c.z * sim.room_size.y + c.y) * sim.room_size.x + c.x;
    for (var i = decor[cell]; i < decor[cell + 1u]; i++) {
        let which = decor[sim.decor_at.y + i];
        let at = sim.decor_at.z + which * 20u;
        let place = decor_vec(at);
        let turn = decor_vec(at + 4u);
        let half = decor_vec(at + 8u).xyz;
        let found = boxes(shape, Shape(place.xyz, axes(turn), half), margin);
        keep(index, body, SOLID | which, turn, place.xyz, found);
    }
}

// --- Vitesses ----------------------------------------------------------------------------------

fn give(index: u32, linear: vec3<f32>, angular: vec3<f32>) {
    let l = vec3<i32>(round(clamp(linear, vec3<f32>(-400.0), vec3<f32>(400.0)) * FINE));
    let a = vec3<i32>(round(clamp(angular, vec3<f32>(-6000.0), vec3<f32>(6000.0)) * FINE_SPIN));
    let at = index * 8u;
    atomicAdd(&pushes[at], l.x);
    atomicAdd(&pushes[at + 1u], l.y);
    atomicAdd(&pushes[at + 2u], l.z);
    atomicAdd(&pushes[at + 3u], a.x);
    atomicAdd(&pushes[at + 4u], a.y);
    atomicAdd(&pushes[at + 5u], a.z);
}

struct Moving {
    at: vec3<f32>,
    turn: vec4<f32>,
    v: vec3<f32>,
    w: vec3<f32>,
    // Mobilité vraie, sans le partage entre appuis.
    ease: vec4<f32>,
    parts: f32,
}

fn mobile(b: Body) -> Moving {
    return Moving(b.at.xyz, b.turn, b.velocity.xyz, b.spin.xyz, vec4<f32>(b.ease.xyz, b.velocity.w), max(b.ease.w, 1.0));
}

fn partner_of(partner: u32) -> Moving {
    if (partner & SOLID) != 0u {
        let at = sim.decor_at.z + (partner & 0x3fffffffu) * 20u;
        return Moving(
            decor_vec(at).xyz,
            decor_vec(at + 4u),
            decor_vec(at + 12u).xyz,
            decor_vec(at + 16u).xyz,
            vec4<f32>(0.0),
            1.0,
        );
    }
    if partner == FLOOR {
        return Moving(vec3<f32>(0.0), vec4<f32>(0.0, 0.0, 0.0, 1.0), vec3<f32>(0.0), vec3<f32>(0.0), vec4<f32>(0.0), 1.0);
    }
    return mobile(bodies[partner - 1u]);
}

fn swing(m: Moving, torque: vec3<f32>) -> vec3<f32> {
    return rotate(m.turn, m.ease.xyz * unrotate(m.turn, torque));
}

fn tangent(n: vec3<f32>) -> vec3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    return vec3<f32>(1.0 + s * n.x * n.x * a, s * n.x * n.y * a, -s * n.x);
}

// Ce que les appuis portaient, rendu aux corps une fois par image : ensuite chaque corps s'en
// souvient.
@compute @workgroup_size(64)
fn cs_recall(@builtin(global_invocation_id) id: vec3<u32>) {
    let slot = listed(id.x);
    if slot == 0xffffffffu {
        return;
    }
    let index = slot / SLOTS;
    let me = mobile(bodies[index]);
    let c = contacts[slot];
    let partner = bitcast<u32>(c.normal.w);
    let it = partner_of(partner);
    let n = c.normal.xyz;
    let t = tangent(n);
    let count = bitcast<u32>(c.drag.w);
    var push = vec3<f32>(0.0);
    var ta = vec3<f32>(0.0);
    var tb = vec3<f32>(0.0);
    var center = vec3<f32>(0.0);
    for (var k = 0u; k < count; k++) {
        let ra = rotate(me.turn, c.points[k].a.xyz);
        center += ra;
        let p = n * c.points[k].a.w;
        push += p;
        ta += cross(ra, p);
        tb += cross(ra + me.at - it.at, p);
    }
    center /= f32(count);
    let drag = t * c.drag.x + cross(n, t) * c.drag.y;
    push += drag;
    ta += cross(center, drag) + n * c.drag.z;
    tb += cross(center + me.at - it.at, drag) + n * c.drag.z;
    give(index, push * me.ease.w, swing(me, ta));
    if partner < FLOOR {
        give(partner - 1u, -push * it.ease.w, swing(it, -tb));
    }
}

// Résout un appui.
fn settle(slot: u32, opening: bool) {
    if slot == 0xffffffffu {
        return;
    }
    let index = slot / SLOTS;
    let me = mobile(bodies[index]);
    let c = contacts[slot];
    let partner = bitcast<u32>(c.normal.w);
    let it = partner_of(partner);
    let n = c.normal.xyz;
    let count = bitcast<u32>(c.drag.w);
    let soft = select(sim.firm, sim.soft, partner < FLOOR);
    let light_a = me.ease.w * me.parts;
    let light_b = it.ease.w * it.parts;
    var va = me.v;
    var wa = me.w;
    var vb = it.v;
    var wb = it.w;
    // Impulsions données par cet appui.
    var push = vec3<f32>(0.0);
    var ta = vec3<f32>(0.0);
    var tb = vec3<f32>(0.0);
    var held = 0.0;
    var moved = 0.0;
    var center = vec3<f32>(0.0);
    var arms: array<vec3<f32>, 4>;
    var loads: array<f32, 4>;
    for (var k = 0u; k < count; k++) {
        let ra = rotate(me.turn, c.points[k].a.xyz);
        let pb = it.at + rotate(it.turn, c.points[k].b.xyz);
        let gap = dot(me.at + ra - pb, n);
        // Le même point pour les deux corps : les couples se compensent exactement.
        let rb = ra + me.at - it.at;
        arms[k] = ra;
        center += ra;
        let na = cross(ra, n);
        let nb = cross(rb, n);
        let ia = swing(me, na) * me.parts;
        let ib = swing(it, nb) * it.parts;
        let stiff = light_a + light_b + dot(na, ia) + dot(nb, ib);
        let speed = dot(va - vb, n) + dot(wa, na) - dot(wb, nb);
        let old = c.points[k].a.w;
        var load: f32;
        let ahead = max(gap, 0.0) * sim.time.y;
        if opening {
            let back = max(min(gap * soft.x, 0.0), -soft.z);
            let kept = select(1.0, soft.y, gap <= 0.0);
            load = kept * max(old - (speed + ahead + back) / stiff, 0.0);
        } else {
            load = max(old - (speed + ahead) / stiff, 0.0);
        }
        let d = load - old;
        loads[k] = load;
        held += load;
        moved += abs(d);
        contacts[slot].points[k].a.w = load;
        va += n * (d * light_a);
        vb -= n * (d * light_b);
        wa += ia * d;
        wb -= ib * d;
        push += n * d;
        ta += na * d;
        tb += nb * d;
    }
    // Sans poussée ni frottement à rendre, il n'y a rien à retenir.
    if !opening && (held > 0.0 || any(c.drag.xyz != vec3<f32>(0.0))) {
        center /= f32(count);
        let rb = center + me.at - it.at;
        let t = tangent(n);
        let s = cross(n, t);
        var reach = 0.0;
        for (var k = 0u; k < count; k++) {
            reach += loads[k] * distance(arms[k], center);
        }
        // Pivotement, puis glissement.
        let limit = held * sim.soft.w;
        var drag = c.drag.xyz;
        if count > 1u {
            let ia = swing(me, n) * me.parts;
            let ib = swing(it, n) * it.parts;
            let twist = clamp(
                drag.z - dot(wa - wb, n) / max(dot(n, ia + ib), 1e-12),
                -reach * sim.soft.w,
                reach * sim.soft.w,
            );
            let d = twist - drag.z;
            drag.z = twist;
            moved += abs(d);
            wa += ia * d;
            wb -= ib * d;
            ta += n * d;
            tb += n * d;
        } else {
            drag.z = 0.0;
        }
        let slip = va + cross(wa, center) - vb - cross(wb, rb);
        let at = cross(center, t);
        let as_ = cross(center, s);
        let bt = cross(rb, t);
        let bs = cross(rb, s);
        let iat = swing(me, at) * me.parts;
        let ias = swing(me, as_) * me.parts;
        let ibt = swing(it, bt) * it.parts;
        let ibs = swing(it, bs) * it.parts;
        let light = light_a + light_b;
        let k11 = light + dot(at, iat) + dot(bt, ibt);
        let k22 = light + dot(as_, ias) + dot(bs, ibs);
        let k12 = dot(as_, iat) + dot(bs, ibt);
        let low = 1.0 / max(k11 * k22 - k12 * k12, 1e-20);
        let x = dot(slip, t);
        let y = dot(slip, s);
        var next = drag.xy - vec2<f32>(k22 * x - k12 * y, k11 * y - k12 * x) * low;
        let size = length(next);
        if size > limit {
            next *= limit / size;
        }
        let d = next - drag.xy;
        let p = t * d.x + s * d.y;
        push += p;
        moved += abs(d.x) + abs(d.y);
        ta += cross(center, p);
        tb += cross(rb, p);
        contacts[slot].drag = vec4<f32>(next, drag.z, c.drag.w);
    }
    // Deux corps qui se frôlent sans se toucher ne se donnent rien.
    if moved == 0.0 {
        return;
    }
    give(index, push * me.ease.w, swing(me, ta));
    if partner < FLOOR {
        give(partner - 1u, -push * it.ease.w, swing(it, -tb));
    }
}

@compute @workgroup_size(64)
fn cs_open(@builtin(global_invocation_id) id: vec3<u32>) {
    settle(listed(id.x), true);
}

@compute @workgroup_size(64)
fn cs_rest(@builtin(global_invocation_id) id: vec3<u32>) {
    settle(listed(id.x), false);
}

// Reprend ce que les appuis ont donné au corps.
fn take(index: u32) -> array<vec3<f32>, 2> {
    var got: array<i32, 6>;
    for (var i = 0u; i < 6u; i++) {
        got[i] = atomicExchange(&pushes[index * 8u + i], 0);
    }
    return array<vec3<f32>, 2>(
        vec3<f32>(f32(got[0]), f32(got[1]), f32(got[2])) / FINE,
        vec3<f32>(f32(got[3]), f32(got[4]), f32(got[5])) / FINE_SPIN,
    );
}

fn within(v: vec3<f32>, most: f32) -> vec3<f32> {
    let size = length(v);
    return select(v, v * (most / size), size > most);
}

// Début d'un pas : la pesanteur, et ce que les appuis portaient au pas d'avant.
fn start(b: ptr<function, Body>) {
    let v = (*b).velocity.xyz + (*b).warm.xyz - vec3<f32>(0.0, sim.time.z * sim.time.x, 0.0);
    (*b).velocity = vec4<f32>(v, (*b).velocity.w);
    (*b).spin = vec4<f32>((*b).spin.xyz + (*b).warm_spin.xyz, (*b).spin.w);
}

// Avant le premier pas de l'image.
@compute @workgroup_size(256)
fn cs_begin(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.count.x {
        return;
    }
    let got = take(id.x);
    var b = bodies[id.x];
    b.warm = vec4<f32>(got[0], 0.0);
    b.warm_spin = vec4<f32>(got[1], 0.0);
    b.ease.w = f32(atomicExchange(&pushes[id.x * 8u + 7u], 0));
    if b.at.w > 0.0 {
        start(&b);
    }
    bodies[id.x] = b;
}

// Après `open` : avance le corps.
@compute @workgroup_size(256)
fn cs_advance(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.count.x || bodies[id.x].at.w <= 0.0 {
        return;
    }
    let got = take(id.x);
    var b = bodies[id.x];
    let h = sim.time.x;
    let v = within(b.velocity.xyz + got[0], sim.scale.z);
    // Un huitième de tour par pas au plus.
    let w = within(b.spin.xyz + got[1], 0.8 * sim.time.y);
    b.velocity = vec4<f32>(v, b.velocity.w);
    b.spin = vec4<f32>(w, b.spin.w);
    b.warm = vec4<f32>(b.warm.xyz + got[0], 0.0);
    b.warm_spin = vec4<f32>(b.warm_spin.xyz + got[1], 0.0);
    b.at = vec4<f32>(b.at.xyz + v * h, b.at.w);
    let half = w * (0.5 * h);
    let q = b.turn;
    b.turn = normalize(q + vec4<f32>(half * q.w + cross(half, q.xyz), -dot(half, q.xyz)));
    bodies[id.x] = b;
}

fn close(index: u32, last: bool) {
    if index >= sim.count.x || bodies[index].at.w <= 0.0 {
        return;
    }
    let got = take(index);
    var b = bodies[index];
    b.velocity = vec4<f32>(b.velocity.xyz + got[0], b.velocity.w);
    b.spin = vec4<f32>(b.spin.xyz + got[1], b.spin.w);
    b.warm = vec4<f32>(b.warm.xyz + got[0], 0.0);
    b.warm_spin = vec4<f32>(b.warm_spin.xyz + got[1], 0.0);
    if !last {
        start(&b);
    }
    bodies[index] = b;
}

// Après `rest` : fin du pas et début du suivant.
@compute @workgroup_size(256)
fn cs_turn_over(@builtin(global_invocation_id) id: vec3<u32>) {
    close(id.x, false);
}

// Fin de l'image.
@compute @workgroup_size(256)
fn cs_finish(@builtin(global_invocation_id) id: vec3<u32>) {
    close(id.x, true);
}

// Phase 176 : grains de sable, de neige et de boue sur la carte graphique. Même calcul que la
// référence sur processeur (crates/grains/src/heap.rs et matter.rs), qui l'explique : points
// matériels MLS-MPM, par carreaux de 4 nœuds et fenêtres de 8.
//
// Un groupe de calcul traite les grains d'un carreau. Il additionne dans sa mémoire propre, en
// nombres entiers : l'ordre des grains ne change pas le résultat.
//
// La masse d'un grain vaut 1 ici ; les places partent du coin de la zone calculée.

const TILE: i32 = 4;
const SPAN: i32 = 8;
const NODES: u32 = 64u;
const WINDOW: u32 = 512u;
const PER_CELL: f32 = 8.0;
const LOOSE: f32 = 0.002;
const FLYING: f32 = 0.5;
// Dilatation d'une pâte, au plus.
const APART: f32 = 1.0;
const DAMPING: f32 = 0.2;
const STONE: f32 = 2650.0;
const INERTIA: f32 = 0.279;
// Tassements extrêmes d'une neige (logarithmes) : 917 kg/m³ pour la glace, partie de 200.
const ICE: f32 = 1.52;
const SPARSE: f32 = -3.0;

// Unités des sommes entières.
const FINE: f32 = 524288.0;
const FINEST: f32 = 16777216.0;

const DRY: u32 = 0u;
const SNOW: u32 = 1u;
const PASTE: u32 = 2u;

struct Sim {
    // Carreaux par axe ; w : place pour les grains.
    tiles: vec4<u32>,
    // Paquets et carreaux de nœuds au plus, solides, grains à faire naître.
    limits: vec4<u32>,
    // Cellule (m), durée d'un pas (s), pesanteur (m/s²), masse volumique (kg/m³).
    scale: vec4<f32>,
    // Module de compression, de cisaillement, vitesse du son, frottement du décor (< 0 : colle).
    stiff: vec4<f32>,
    // Réglages du calcul : part gardée de la vitesse propre, dilatation partagée, densité
    // tolérée, part rejointe.
    tuning: vec4<f32>,
    // Loi de la matière.
    law: vec4<f32>,
    // x : dernière valeur de la loi ; y : dilatation où une pâte se déchire ; z : 1 pour tout
    // calculer, même ce qui dort ; w : repos au bout duquel un grain redevient du sol (s).
    law_end: vec4<f32>,
    // Déplacement de la zone depuis la dernière image (m) ; w : sorte de matière.
    shift: vec4<f32>,
    // Relief du fond : points par axe, écart (m), place des naissances dans `feed`.
    floor: vec4<f32>,
    // Décalage de la grille (cellules) : les grains d'une pâte se rangeraient sinon en couches.
    offset: vec4<f32>,
}

struct Step {
    // Temps depuis le début de l'image (s).
    time: f32,
    // Numéro du pas dans l'image.
    index: u32,
    // Durée jusqu'au rangement suivant (s).
    span: f32,
    spare: u32,
}

struct Solid {
    // Centre au début de l'image ; w : 0 boule, 1 boîte, 2 roue, 3 gélule.
    at: vec4<f32>,
    turn: vec4<f32>,
    // Vitesse ; w : frottement.
    velocity: vec4<f32>,
    // Rotation (rad/s) ; w : rayon de la boule qui le contient.
    spin: vec4<f32>,
    // Tailles, dans l'ordre de `Shape`.
    size: vec4<f32>,
}

struct Grain {
    // Place ; dilatation.
    at: vec4<f32>,
    // Vitesse ; tassement.
    velocity: vec4<f32>,
    // Gradient de vitesse, une ligne par composante ; déviateur xx, yy, zz.
    spin: array<vec4<f32>, 3>,
    // Variation de la dilatation ; déviateur xy.
    lean: vec4<f32>,
    // Déviateur yz, zx ; temps passé au repos ; rang dans son carreau.
    rest: vec4<f32>,
}

struct Block {
    // Grains ; bit de poids fort : quelque chose y bouge.
    count: atomic<u32>,
    // Numéro du paquet de grains + 1, et ce qu'on en fait : `AWAKE`, `NEAR`.
    batch: atomic<u32>,
    // Numéro du carreau de nœuds + 1, et bit de poids fort : déjà demandé.
    tile: atomic<u32>,
    start: atomic<u32>,
}

struct Book {
    grains: atomic<u32>,
    batches: atomic<u32>,
    tiles: atomic<u32>,
    placed: atomic<u32>,
    // Paquets qui posent leurs efforts, et paquets qui avancent.
    near: atomic<u32>,
    awake: atomic<u32>,
    // Adresses : carreau de chaque paquet, puis de chaque carreau de nœuds. Viennent ensuite les
    // numéros des paquets `NEAR`, puis `AWAKE`.
    keys: array<u32>,
}

@group(0) @binding(0) var<uniform> sim: Sim;
@group(0) @binding(1) var<uniform> now: Step;
@group(0) @binding(2) var<uniform> solids: array<Solid, 48>;
@group(0) @binding(3) var<storage, read_write> grains: array<Grain>;
@group(0) @binding(4) var<storage, read_write> sorted: array<Grain>;
@group(0) @binding(5) var<storage, read_write> blocks: array<Block>;
@group(0) @binding(6) var<storage, read_write> book: Book;
@group(0) @binding(7) var<storage, read_write> windows: array<vec4<f32>>;
@group(0) @binding(8) var<storage, read_write> flows: array<vec4<f32>>;
@group(0) @binding(9) var<storage, read> feed: array<f32>;
// À part : un tampon d'ordres ne peut pas être écrit et suivi en même temps.
@group(1) @binding(0) var<storage, read_write> orders: array<u32>;

const NONE: u32 = 0xffffffffu;
const ASKED: u32 = 0x80000000u;
const STIRRED: u32 = 0x80000000u;
// Un paquet sans rien qui bouge autour de lui dort : ses grains ne changent plus. Ceux qui
// touchent un paquet éveillé posent quand même leurs efforts : ils le portent.
const AWAKE: u32 = 0x80000000u;
const NEAR: u32 = 0x40000000u;
const BATCH: u32 = 0x3fffffffu;
// Temps de calme avant de s'endormir (s).
const DROWSY: f32 = 0.3;

fn block_of(key: vec3<i32>) -> u32 {
    if any(key < vec3<i32>(0)) || any(vec3<u32>(key) >= sim.tiles.xyz) {
        return NONE;
    }
    let k = vec3<u32>(key);
    return k.x + (k.y + k.z * sim.tiles.y) * sim.tiles.x;
}

fn key_of(block: u32) -> vec3<i32> {
    let t = sim.tiles.xyz;
    return vec3<i32>(vec3<u32>(block % t.x, block / t.x % t.y, block / (t.x * t.y)));
}

// Carreau d'un grain.
fn home(at: vec3<f32>) -> vec3<i32> {
    return vec3<i32>(floor((at / sim.scale.x + sim.offset.xyz - 0.5) / f32(TILE)));
}

fn alive(g: Grain) -> bool {
    return g.rest.w >= 0.0;
}

// ---------------------------------------------------------------- naissances et rangement

@compute @workgroup_size(256)
fn cs_birth(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= sim.limits.w {
        return;
    }
    let slot = atomicAdd(&book.grains, 1u);
    if slot >= sim.tiles.w {
        return;
    }
    let start_at = u32(sim.floor.w) + id.x * 4u;
    var g: Grain;
    g.at = vec4<f32>(feed[start_at], feed[start_at + 1u], feed[start_at + 2u], 0.0);
    g.velocity.w = feed[start_at + 3u];
    grains[slot] = g;
}

// Vrai si un solide en mouvement est à moins d'un carreau de celui-ci.
fn solid_near(key: vec3<i32>) -> bool {
    let side = f32(TILE) * sim.scale.x;
    let middle = (vec3<f32>(key) + 0.5) * side - sim.offset.xyz * sim.scale.x;
    for (var s = 0u; s < sim.limits.z; s++) {
        let solid = solids[s];
        if dot(solid.velocity.xyz, solid.velocity.xyz) + dot(solid.spin.xyz, solid.spin.xyz) < 1e-4 {
            continue;
        }
        let gap = middle - solid.at.xyz - solid.velocity.xyz * now.time;
        if length(gap) < solid.spin.w + 1.5 * side {
            return true;
        }
    }
    return false;
}

// Déplace la zone, retire ce qui en est sorti et compte les grains de chaque carreau.
@compute @workgroup_size(256)
fn cs_count(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= min(atomicLoad(&book.grains), sim.tiles.w) {
        return;
    }
    var g = grains[id.x];
    if !alive(g) {
        return;
    }
    if now.index == 0u {
        g.at = vec4<f32>(g.at.xyz - sim.shift.xyz, g.at.w);
    }
    let key = home(g.at.xyz);
    // Le tour de la zone reste vide : les fenêtres n'en sortent jamais.
    let block = block_of(key);
    if block == NONE || any(key < vec3<i32>(1)) || any(key >= vec3<i32>(sim.tiles.xyz) - 1) {
        grains[id.x].rest.w = -1.0;
        return;
    }
    // Oublié au repos, ou recouvert par le sol qui remonte : il est redevenu du sol.
    g.rest.z += now.span;
    if g.rest.z > sim.law_end.w || g.at.y < floor_at(g.at.xz).x - 0.75 * sim.scale.x {
        grains[id.x].rest.w = -1.0;
        return;
    }
    let before = atomicAdd(&blocks[block].count, 1u);
    let rank = before & ~STIRRED;
    var stirs = g.rest.z < DROWSY || sim.law_end.z > 0.0;
    if rank == 0u {
        stirs = stirs || solid_near(key);
        let batch = atomicAdd(&book.batches, 1u);
        if batch < sim.limits.x {
            book.keys[batch] = block;
            atomicStore(&blocks[block].batch, batch + 1u);
        }
    }
    if stirs && (before & STIRRED) == 0u {
        atomicOr(&blocks[block].count, STIRRED);
    }
    g.rest.w = f32(rank);
    grains[id.x] = g;
}

// Donne une place à chaque paquet et réserve les carreaux de nœuds qu'il touche.
@compute @workgroup_size(64)
fn cs_reserve(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= min(atomicLoad(&book.batches), sim.limits.x) {
        return;
    }
    let block = book.keys[id.x];
    let count = atomicLoad(&blocks[block].count) & ~STIRRED;
    atomicStore(&blocks[block].start, atomicAdd(&book.placed, count));
    let key = key_of(block);
    // Éveillé : ça bouge chez lui ou chez un voisin. Un carreau plus loin, il porte seulement.
    var reach = 3;
    for (var n = 0; n < 125 && reach > 1; n++) {
        let away = vec3<i32>(n % 5, n / 5 % 5, n / 25) - 2;
        let far = max(abs(away.x), max(abs(away.y), abs(away.z)));
        if far >= reach {
            continue;
        }
        let near = block_of(key + away);
        if near != NONE && (atomicLoad(&blocks[near].count) & STIRRED) != 0u {
            reach = far;
        }
    }
    if reach > 2 {
        return;
    }
    let lists = sim.limits.x + sim.limits.y;
    book.keys[lists + atomicAdd(&book.near, 1u)] = id.x;
    if reach > 1 {
        atomicOr(&blocks[block].batch, NEAR);
        return;
    }
    atomicOr(&blocks[block].batch, NEAR | AWAKE);
    book.keys[lists + sim.limits.x + atomicAdd(&book.awake, 1u)] = id.x;
    for (var n = 0; n < 27; n++) {
        let near = block_of(key + vec3<i32>(n % 3, n / 3 % 3, n / 9) - 1);
        if (atomicOr(&blocks[near].tile, ASKED) & ASKED) != 0u {
            continue;
        }
        let tile = atomicAdd(&book.tiles, 1u);
        if tile < sim.limits.y {
            book.keys[sim.limits.x + tile] = near;
            atomicOr(&blocks[near].tile, tile + 1u);
        }
    }
}

@compute @workgroup_size(256)
fn cs_place(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= min(atomicLoad(&book.grains), sim.tiles.w) {
        return;
    }
    let g = grains[id.x];
    if !alive(g) {
        return;
    }
    let block = block_of(home(g.at.xyz));
    if atomicLoad(&blocks[block].batch) == 0u {
        return;
    }
    sorted[atomicLoad(&blocks[block].start) + u32(g.rest.w)] = g;
}

fn order(slot: u32, groups: u32) {
    orders[slot * 3u] = groups;
    orders[slot * 3u + 1u] = 1u;
    orders[slot * 3u + 2u] = 1u;
}

// Nombre de groupes des calculs suivants : 0 grains, 1 paquets par 64, 2 paquets, 3 carreaux ;
// 4 et 5 servent au
// dessin ; 6 paquets qui posent leurs efforts, 7 paquets qui avancent.
@compute @workgroup_size(1)
fn cs_order() {
    let batches = min(atomicLoad(&book.batches), sim.limits.x);
    order(0u, (min(atomicLoad(&book.grains), sim.tiles.w) + 255u) / 256u);
    order(1u, (batches + 63u) / 64u);
    order(2u, batches);
    order(3u, min(atomicLoad(&book.tiles), sim.limits.y));
    order(6u, atomicLoad(&book.near));
    order(7u, atomicLoad(&book.awake));
}

// Les grains rangés deviennent les grains.
@compute @workgroup_size(1)
fn cs_sorted() {
    let placed = atomicLoad(&book.placed);
    atomicStore(&book.grains, placed);
    order(0u, (placed + 255u) / 256u);
    orders[12] = 4u;
    orders[13] = placed;
    orders[14] = 0u;
    orders[15] = 0u;
}

// ---------------------------------------------------------------- un pas

fn slot(l: vec3<u32>) -> u32 {
    return l.x + (l.y + l.z * 8u) * 8u;
}

fn place(l: vec3<u32>) -> u32 {
    return l.x + (l.y + l.z * 4u) * 4u;
}

fn node_in(i: u32, side: u32) -> vec3<u32> {
    return vec3<u32>(i % side, i / side % side, i / (side * side));
}

struct Seat {
    first: vec3<u32>,
    f: vec3<f32>,
    w: array<vec3<f32>, 3>,
}

fn seat(at: vec3<f32>, key: vec3<i32>) -> Seat {
    var s: Seat;
    let x = at / sim.scale.x + sim.offset.xyz - vec3<f32>(key * TILE - 1);
    let base = clamp(floor(x - 0.5), vec3<f32>(0.0), vec3<f32>(f32(SPAN - 3)));
    s.first = vec3<u32>(base);
    // Hors de la fenêtre, les poids resteraient justes mais pas la place : borné.
    s.f = clamp(x - base, vec3<f32>(0.5), vec3<f32>(1.5));
    s.w[0] = 0.5 * (1.5 - s.f) * (1.5 - s.f);
    s.w[1] = 0.75 - (s.f - 1.0) * (s.f - 1.0);
    s.w[2] = 0.5 * (s.f - 0.5) * (s.f - 0.5);
    return s;
}

fn pressure(swell: f32) -> f32 {
    let p = -sim.stiff.x * swell;
    switch u32(sim.shift.w) {
        case SNOW: { return p; }
        // Une pâte se tient, jusqu'à ce qu'elle se déchire.
        case PASTE: { return select(p, 0.0, swell > sim.law_end.y); }
        default: { return max(p, 0.0); }
    }
}

// Dilatation au-delà de laquelle un grain ne partage plus la sienne avec ses voisins.
fn loose() -> f32 {
    return select(LOOSE, max(LOOSE, sim.law_end.y), u32(sim.shift.w) == PASTE);
}

var<workgroup> sums: array<atomic<i32>, 4096>;

fn add(at: u32, push: vec4<f32>, kick: vec4<f32>) {
    let p = vec4<i32>(round(push * FINE));
    let k = vec4<i32>(round(vec4<f32>(kick.xyz * FINE, kick.w * FINEST)));
    atomicAdd(&sums[at], p.x);
    atomicAdd(&sums[at + 1u], p.y);
    atomicAdd(&sums[at + 2u], p.z);
    atomicAdd(&sums[at + 3u], p.w);
    atomicAdd(&sums[at + 4u], k.x);
    atomicAdd(&sums[at + 5u], k.y);
    atomicAdd(&sums[at + 6u], k.z);
    atomicAdd(&sums[at + 7u], k.w);
}

// Les grains d'un paquet posent leur élan et leurs efforts.
@compute @workgroup_size(256)
fn cs_gather(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    // Remis à zéro ensemble : le pipeline le ferait avec un seul fil.
    for (var n = local; n < WINDOW * 8u; n += 256u) {
        atomicStore(&sums[n], 0);
    }
    workgroupBarrier();
    let batch = book.keys[sim.limits.x + sim.limits.y + group.x];
    let block = book.keys[batch];
    let key = key_of(block);
    let start = atomicLoad(&blocks[block].start);
    let count = atomicLoad(&blocks[block].count) & ~STIRRED;
    let asleep = (atomicLoad(&blocks[block].batch) & AWAKE) == 0u;
    let cell = sim.scale.x;
    let calm = DAMPING * sim.scale.w * sim.stiff.z * cell;
    let push_of = -sim.scale.y * 4.0 / (cell * cell * sim.scale.w);
    for (var i = local; i < count; i += 256u) {
        var g = grains[start + i];
        if !alive(g) {
            continue;
        }
        if asleep {
            g.velocity = vec4<f32>(0.0, 0.0, 0.0, g.velocity.w);
            for (var n = 0; n < 3; n++) {
                g.spin[n] = vec4<f32>(0.0, 0.0, 0.0, g.spin[n].w);
            }
        }
        let s = seat(g.at.xyz, key);
        let k = push_of * exp(g.at.w - g.velocity.w);
        let xx = g.spin[0].w * k;
        let yy = g.spin[1].w * k;
        let zz = g.spin[2].w * k;
        let xy = g.lean.w * k;
        let yz = g.rest.x * k;
        let zx = g.rest.y * k;
        var p = pressure(g.at.w);
        if p > 0.0 {
            p -= calm * (g.spin[0].x + g.spin[1].y + g.spin[2].z);
        }
        p *= k;
        let lean = g.lean.xyz / cell;
        let kick = mat3x4<f32>(
            vec4<f32>(xx - p, xy, zx, lean.x) * cell,
            vec4<f32>(xy, yy - p, yz, lean.y) * cell,
            vec4<f32>(zx, yz, zz - p, lean.z) * cell,
        );
        let push = mat3x4<f32>(
            vec4<f32>(g.spin[0].x, g.spin[1].x, g.spin[2].x, 0.0) * cell,
            vec4<f32>(g.spin[0].y, g.spin[1].y, g.spin[2].y, 0.0) * cell,
            vec4<f32>(g.spin[0].z, g.spin[1].z, g.spin[2].z, 0.0) * cell,
        );
        let push0 = vec4<f32>(g.velocity.xyz, 1.0) - push * s.f;
        let kick0 = vec4<f32>(0.0, 0.0, 0.0, min(g.at.w, loose())) - kick * s.f;
        for (var n = 0u; n < 27u; n++) {
            let o = node_in(n, 3u);
            let weight = s.w[o.x].x * s.w[o.y].y * s.w[o.z].z;
            let d = vec3<f32>(o);
            add(slot(s.first + o) * 8u, (push0 + push * d) * weight, (kick0 + kick * d) * weight);
        }
    }
    workgroupBarrier();
    let out = batch * WINDOW * 2u;
    for (var n = local; n < WINDOW; n += 256u) {
        let a = n * 8u;
        windows[out + n * 2u] = vec4<f32>(vec4<i32>(
            atomicLoad(&sums[a]),
            atomicLoad(&sums[a + 1u]),
            atomicLoad(&sums[a + 2u]),
            atomicLoad(&sums[a + 3u]),
        )) / FINE;
        windows[out + n * 2u + 1u] = vec4<f32>(vec4<i32>(
            atomicLoad(&sums[a + 4u]),
            atomicLoad(&sums[a + 5u]),
            atomicLoad(&sums[a + 6u]),
            atomicLoad(&sums[a + 7u]),
        )) / vec4<f32>(vec3<f32>(FINE), FINEST);
    }
}

fn turn(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

fn corner(q: vec3<f32>) -> f32 {
    return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}

fn shape_gap(s: u32, p: vec3<f32>) -> f32 {
    let size = solids[s].size;
    switch u32(solids[s].at.w) {
        case 0u: { return length(p) - size.x; }
        case 1u: { return corner(abs(p) - size.xyz + size.w) - size.w; }
        case 2u: {
            return corner(vec3<f32>(abs(p.x) - size.y, length(p.yz) - size.x, -1e9));
        }
        default: {
            return length(p - vec3<f32>(0.0, clamp(p.y, -size.y, size.y), 0.0)) - size.x;
        }
    }
}

// Du solide `s` à `p` : direction de sa surface, puis distance, négative dedans. Loin de lui, ou
// dehors, seule compte une distance positive.
fn meet(s: u32, p: vec3<f32>, margin: f32) -> vec4<f32> {
    let solid = solids[s];
    let away = p - solid.at.xyz - solid.velocity.xyz * now.time;
    if length(away) > solid.spin.w + margin {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    // Une rotation courte se compose à l'ordre un, puis se norme.
    let half = 0.5 * now.time * solid.spin.xyz;
    let q0 = solid.turn;
    let q = normalize(q0 + vec4<f32>(half * q0.w + cross(half, q0.xyz), -dot(half, q0.xyz)));
    let near = turn(vec4<f32>(-q.xyz, q.w), away);
    let gap = shape_gap(s, near);
    if gap > 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, gap);
    }
    let e = vec2<f32>(1e-3, 0.0);
    let normal = turn(q, normalize(vec3<f32>(
        shape_gap(s, near + e.xyy) - shape_gap(s, near - e.xyy),
        shape_gap(s, near + e.yxy) - shape_gap(s, near - e.yxy),
        shape_gap(s, near + e.yyx) - shape_gap(s, near - e.yyx),
    ) + vec3<f32>(0.0, 1e-9, 0.0)));
    return vec4<f32>(normal, gap);
}

// Vitesse le long d'une paroi : rien n'y entre, et le frottement freine.
fn slide(v: vec3<f32>, normal: vec3<f32>, friction: f32) -> vec3<f32> {
    let into = dot(v, normal);
    if into >= 0.0 {
        return v;
    }
    let along = v - normal * into;
    let speed = length(along);
    if friction < 0.0 || speed <= -friction * into {
        return vec3<f32>(0.0);
    }
    return along * (1.0 + friction * into / speed);
}

// Part de l'étendue d'un nœud qui est hors du décor, à `gap` cellules de sa surface.
fn open(gap: f32) -> f32 {
    let far = abs(gap);
    let start_at = max(1.5 - far, 0.0);
    let less = select(
        start_at * start_at * start_at / 6.0,
        0.5 - far * (0.75 - gap * gap / 3.0),
        far < 0.5,
    );
    return max(select(less, 1.0 - less, gap >= 0.0), 0.02);
}

// Fond sous la zone : hauteur, et pente en x et en z.
fn floor_at(p: vec2<f32>) -> vec3<f32> {
    let across = u32(sim.floor.x);
    let q = clamp(p / sim.floor.z, vec2<f32>(0.0), vec2<f32>(sim.floor.x, sim.floor.y) - 1.001);
    let c = vec2<u32>(q);
    let f = q - vec2<f32>(c);
    let i = c.x + c.y * across;
    let a = feed[i];
    let b = feed[i + 1u];
    let d = feed[i + across];
    let e = feed[i + across + 1u];
    let slope = vec2<f32>(mix(b - a, e - d, f.y), mix(d - a, e - b, f.x)) / sim.floor.z;
    return vec3<f32>(mix(mix(a, b, f.x), mix(d, e, f.x), f.y), slope);
}

struct Load {
    push: vec4<f32>,
    kick: vec4<f32>,
}

// Ce que les paquets ont posé sur un nœud de la zone.
fn load_at(node: vec3<i32>) -> Load {
    let key = node >> vec3<u32>(2u);
    let l = node - key * TILE;
    var sum: Load;
    // Par axe, seuls deux paquets voisins écrivent sur un nœud.
    for (var n = 0; n < 8; n++) {
        let side = vec3<i32>(n & 1, (n >> 1) & 1, n >> 2);
        let away = side * select(vec3<i32>(-1), vec3<i32>(1), l == vec3<i32>(3));
        let block = block_of(key + away);
        if block == NONE {
            continue;
        }
        let marked = atomicLoad(&blocks[block].batch);
        let batch = marked & BATCH;
        if (marked & NEAR) == 0u || batch > sim.limits.x {
            continue;
        }
        let start_at = ((batch - 1u) * WINDOW + slot(vec3<u32>(l - away * TILE + 1))) * 2u;
        sum.push += windows[start_at];
        sum.kick += windows[start_at + 1u];
    }
    return sum;
}

// Une pâte colle au fond : elle y est prolongée par son reflet, qui va en sens inverse. Voir
// `Heap::reflect` ; ici le reflet se prend à la verticale, le fond étant un relief.
fn ghost_of(node: vec3<i32>, gap: f32) -> Load {
    let across = f32(node.y) - 2.0 * gap;
    let low = floor(across);
    let f = across - low;
    let shares = vec4<f32>(
        f * (f - 1.0) * (2.0 - f) / 6.0,
        (f * f - 1.0) * (f - 2.0) * 0.5,
        f * (f + 1.0) * (2.0 - f) * 0.5,
        f * (f * f - 1.0) / 6.0,
    );
    var sum: Load;
    for (var n = 0; n < 4; n++) {
        if abs(shares[n]) < 1e-3 {
            continue;
        }
        let one = load_at(vec3<i32>(node.x, i32(low) + n - 1, node.z));
        sum.push += one.push * shares[n];
        sum.kick += one.kick * shares[n];
    }
    if sum.push.w <= 0.0 {
        sum.push = vec4<f32>(0.0);
        sum.kick = vec4<f32>(0.0);
    }
    return sum;
}

// Efforts, pesanteur, décor et solides, nœud par nœud.
@compute @workgroup_size(64)
fn cs_resolve(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) i: u32,
) {
    let node = key_of(book.keys[sim.limits.x + group.x]) * TILE + vec3<i32>(node_in(i, 4u));
    let cell = sim.scale.x;
    let p = (vec3<f32>(node) - sim.offset.xyz) * cell;
    let ground = floor_at(p.xz);
    let up = normalize(vec3<f32>(-ground.y, 1.0, -ground.z));
    let gap = (p.y - ground.x) * up.y / cell;
    let load = load_at(node);
    var push = load.push;
    var kick = load.kick;
    var pull = push.w;
    let glued = sim.stiff.w < 0.0 && abs(gap) < 1.5;
    if glued {
        let ghost = ghost_of(node, (p.y - ground.x) / cell);
        let back = vec4<f32>(-1.0, -1.0, -1.0, 1.0);
        push += ghost.push * back;
        kick += ghost.kick * back;
        pull -= ghost.push.w;
    }
    let out = (group.x * NODES + i) * 2u;
    let mass = push.w;
    if mass <= 0.0 {
        flows[out] = vec4<f32>(0.0);
        flows[out + 1u] = vec4<f32>(0.0);
        return;
    }
    let before_v = push.xyz / mass;
    var v = before_v + kick.xyz / mass;
    v.y -= sim.scale.z * sim.scale.y * pull / mass;
    for (var s = 0u; s < sim.limits.z; s++) {
        let met = meet(s, p, cell);
        if met.w > 0.0 {
            continue;
        }
        let away = p - solids[s].at.xyz - solids[s].velocity.xyz * now.time;
        let own = solids[s].velocity.xyz + cross(solids[s].spin.xyz, away);
        v = own + slide(v - own, met.xyz, solids[s].velocity.w);
    }
    let room = select(open(gap), 1.0, glued);
    if gap <= 0.0 && !glued {
        v = slide(v, up, sim.stiff.w);
    }
    let dense = select(mass / (PER_CELL * room), 1.0, room < 0.3);
    flows[out] = vec4<f32>(before_v, dense);
    flows[out + 1u] = vec4<f32>(v, kick.w / mass);
}

fn follow(
    grain: ptr<function, Grain>,
    r0: vec3<f32>,
    r1: vec3<f32>,
    r2: vec3<f32>,
    dt: f32,
) {
    let g = *grain;
    let trace = r0.x + r1.y + r2.z;
    let third = trace / 3.0;
    let wz = 0.5 * (r0.y - r1.x) * dt;
    let wx = 0.5 * (r1.z - r2.y) * dt;
    let wy = 0.5 * (r2.x - r0.z) * dt;
    let own = vec3<f32>(g.spin[0].w, g.spin[1].w, g.spin[2].w);
    let mixed = vec3<f32>(g.lean.w, g.rest.x, g.rest.y);
    let k = 2.0 * sim.stiff.y * dt;
    var d = own + vec3<f32>(
        2.0 * (wz * mixed.x - wy * mixed.z) + k * (r0.x - third),
        2.0 * (wx * mixed.y - wz * mixed.x) + k * (r1.y - third),
        2.0 * (wy * mixed.z - wx * mixed.y) + k * (r2.z - third),
    );
    var m = mixed + vec3<f32>(
        wz * (own.y - own.x) + wx * mixed.z - wy * mixed.y + k * 0.5 * (r0.y + r1.x),
        wx * (own.z - own.y) + wy * mixed.x - wz * mixed.z + k * 0.5 * (r1.z + r2.y),
        wy * (own.x - own.z) + wz * mixed.y - wx * mixed.x + k * 0.5 * (r2.x + r0.z),
    );
    var swell = g.at.w + trace * dt;
    var packed = g.velocity.w;
    let felt = sqrt(0.5 * dot(d, d) + dot(m, m));
    var ease = 1.0;
    switch u32(sim.shift.w) {
        case 0u: {
            let p = pressure(swell);
            if p <= 0.0 {
                ease = 0.0;
            } else {
                let stretch = vec3<f32>(r0.x, r1.y, r2.z) - third;
                let slip = vec3<f32>(r0.y + r1.x, r1.z + r2.y, r2.x + r0.z);
                let rate = sqrt(2.0 * dot(stretch, stretch) + dot(slip, slip));
                let inertia = rate * sim.law.z * sqrt(STONE / p);
                let most = p * (sim.law.x + sim.law.y * inertia / (INERTIA + inertia));
                ease = min(1.0, most / max(felt, 1e-9));
            }
        }
        case 1u: {
            // Pas plus que ce que la matière assouplie peut porter, écrasée de moitié : au-delà, le
            // cisaillement monterait sans que la pression puisse suivre, et la neige exploserait.
            let crush = min(sim.law.y * exp(sim.law.z * packed), sim.stiff.x);
            let hold = sim.law.w * max(1.0 + min(packed, 0.0) / sim.law_end.x, 0.0);
            let half = 0.5 * (crush + hold);
            let middle = 0.5 * (crush - hold);
            let p = pressure(swell) - middle;
            let q = 1.7320508 * felt / sim.law.x;
            let far = sqrt(p * p + q * q);
            if far > half {
                ease = half / far;
                let held = -(middle + p * ease) / sim.stiff.x;
                packed -= swell - held;
                swell = held;
            }
            // Écrasée entre une roue et le fond dans moins d'une cellule, elle dépasserait la
            // glace, puis s'emballerait : aucune neige n'est plus dense, ni plus éparse en l'air.
            packed = clamp(packed, SPARSE, ICE);
            swell = clamp(swell, -1.0, 1.0);
        }
        default: {
            // Cisaillement le plus fort (Tresca), par l'angle de Lode.
            let whole = d.x * (d.y * d.z - m.y * m.y) - m.x * (m.x * d.z - m.y * m.z)
                + m.z * (m.x * m.y - d.y * m.z);
            let lode = clamp(2.5980762 * whole / max(felt * felt * felt, 1e-9), -1.0, 1.0);
            let felt = felt * cos(asin(lode) / 3.0);
            if swell > sim.law_end.y {
                ease = 0.0;
            } else if felt > sim.law.x {
                let give = sim.stiff.y * dt;
                let over = felt - sim.law.x;
                let rate = over / (give + sim.law.y);
                ease = max(felt - give * rate, sim.law.x) / felt;
            }
        }
    }
    d *= ease;
    m *= ease;
    (*grain).at.w = swell;
    (*grain).velocity.w = packed;
    (*grain).spin[0] = vec4<f32>(r0, d.x);
    (*grain).spin[1] = vec4<f32>(r1, d.y);
    (*grain).spin[2] = vec4<f32>(r2, d.z);
    (*grain).lean.w = m.x;
    (*grain).rest.x = m.y;
    (*grain).rest.y = m.z;
}

var<workgroup> olds: array<vec4<f32>, 512>;
var<workgroup> news: array<vec4<f32>, 512>;

// Les grains d'un paquet reprennent leur vitesse et avancent.
@compute @workgroup_size(256)
fn cs_scatter(
    @builtin(workgroup_id) group: vec3<u32>,
    @builtin(local_invocation_index) local: u32,
) {
    let block = book.keys[book.keys[2u * sim.limits.x + sim.limits.y + group.x]];
    let key = key_of(block);
    for (var n = local; n < WINDOW; n += 256u) {
        let l = vec3<i32>(node_in(n, 8u)) - 1 + TILE;
        let t = l / TILE;
        let tile = atomicLoad(&blocks[block_of(key + t - 1)].tile) & ~ASKED;
        if tile == 0u {
            olds[n] = vec4<f32>(0.0);
            news[n] = vec4<f32>(0.0);
            continue;
        }
        let start_at = ((tile - 1u) * NODES + place(vec3<u32>(l - t * TILE))) * 2u;
        olds[n] = flows[start_at];
        news[n] = flows[start_at + 1u];
    }
    workgroupBarrier();
    let start = atomicLoad(&blocks[block].start);
    let count = atomicLoad(&blocks[block].count) & ~STIRRED;
    let cell = sim.scale.x;
    let dt = sim.scale.y;
    for (var i = local; i < count; i += 256u) {
        var g = grains[start + i];
        if !alive(g) {
            continue;
        }
        let s = seat(g.at.xyz, key);
        var before_v = vec4<f32>(0.0);
        var fresh = vec4<f32>(0.0);
        var thick = 0.0;
        var counted = 0.0;
        var tx = vec4<f32>(0.0);
        var ty = vec4<f32>(0.0);
        var tz = vec4<f32>(0.0);
        for (var n = 0u; n < 27u; n++) {
            let o = node_in(n, 3u);
            let weight = s.w[o.x].x * s.w[o.y].y * s.w[o.z].z;
            let at = slot(s.first + o);
            let v = news[at] * weight;
            let before = olds[at];
            before_v += before * weight;
            let counts = clamp(olds[at].w * 2.5 - 1.0, 0.0, 1.0) * weight;
            counted += counts;
            thick += counts * olds[at].w;
            fresh += v;
            let d = vec3<f32>(o) - s.f;
            tx += v * d.x;
            ty += v * d.y;
            tz += v * d.z;
        }
        // Une ligne par composante de la vitesse.
        let c = 4.0 / cell;
        let r0 = vec3<f32>(tx.x, ty.x, tz.x) * c;
        let r1 = vec3<f32>(tx.y, ty.y, tz.y) * c;
        let r2 = vec3<f32>(tx.z, ty.z, tz.z) * c;
        // Un grain ne quitte pas sa fenêtre entre deux rangements.
        let most = 0.24 * cell;
        var own = fresh.xyz + (g.velocity.xyz - before_v.xyz) * sim.tuning.x;
        // Pas plus vite que ce qu'il peut avancer : pincé, il gagnerait sans fin de la vitesse.
        own *= min(1.0, most / max(length(own) * dt, 1e-9));
        g.velocity = vec4<f32>(own, g.velocity.w);
        let moved = fresh.xyz * dt;
        var at = g.at.xyz + moved * min(1.0, most / max(length(moved), 1e-9));
        if sim.stiff.w < 0.0 {
            // Ni dans un pied ou une paroi : il revient vers leur surface, sans quitter sa fenêtre.
            for (var n = 0u; n < sim.limits.z; n++) {
                let met = meet(n, at, 0.0);
                at -= met.xyz * clamp(met.w, -most, 0.0);
            }
            // La grille ne tombe pas juste sur le fond : le grain y rebondit.
            let under = floor_at(at.xz);
            let up = normalize(vec3<f32>(-under.y, 1.0, -under.z));
            let gap = (at.y - under.x) * up.y;
            at -= up * min(2.0 * gap, 0.0);
            if gap < cell {
                // Pincé contre le fond, un grain gagnerait sans fin de la vitesse propre : pas plus
                // que celle de la matière autour et d'une chute d'une cellule.
                let most_own = length(fresh.xyz) + sqrt(2.0 * sim.scale.z * cell);
                let gained = own - fresh.xyz;
                g.velocity = vec4<f32>(
                    fresh.xyz + gained * min(1.0, most_own / max(length(gained), 1e-9)),
                    g.velocity.w,
                );
            }
        }
        // Densité vue là où est la matière : un bord n'y paraît pas creux.
        let dense = select(max(before_v.w, 1e-3), thick / max(counted, 1e-3), counted > 1e-3);
        var swell = g.at.w;
        let paste = u32(sim.shift.w) == PASTE;
        let known = log(dense) + swell - select(g.velocity.w, 0.0, paste);
        if known > sim.tuning.z {
            swell -= (known - sim.tuning.z) * sim.tuning.w;
        } else if paste {
            swell -= known * sim.tuning.w * counted * counted;
        }
        if paste {
            // Un grain compte pour la place qu'il occupe vraiment.
            g.velocity.w = clamp(known, -0.5, 0.5) * counted;
        }
        let loose = loose();
        let even_swell = min(swell, loose);
        swell += (fresh.w - even_swell) * sim.tuning.y;
        if swell > 0.0 && dense < FLYING {
            swell = max(swell, -log(dense));
        }
        let limit = loose + abs(even_swell);
        g.lean = vec4<f32>(
            clamp(vec3<f32>(tx.w, ty.w, tz.w) * 4.0, vec3<f32>(-limit), vec3<f32>(limit)),
            g.lean.w,
        );
        g.at = vec4<f32>(at, swell);
        follow(&g, r0, r1, r2, dt);
        if paste {
            // Coincé entre un pied et le fond, il ne se comprime pas sans fin ; projeté, sa place,
            // donc ses efforts, ne grandissent pas sans fin.
            g.at.w = clamp(g.at.w, -APART, APART);
        }
        // Au repos, le temps passe à chaque rangement ; en mouvement, il repart de zéro. Une pâte
        // coule encore quand elle paraît arrêtée.
        let slow = select(0.05, 0.01, paste);
        if dot(fresh.xyz, fresh.xyz) > slow * slow {
            g.rest.z = 0.0;
        }
        grains[start + i] = g;
    }
}

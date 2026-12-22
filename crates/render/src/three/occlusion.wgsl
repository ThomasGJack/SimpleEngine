// Phase 93 — Tamis 3 : tri des instances de la caméra sur le GPU.
// Chaque candidat (instance opaque gardée par le tri CPU de la phase 91) est testé contre
// la pyramide Hi-Z ; les visibles sont recopiés, groupe par groupe, dans le tampon
// d'instances compacté, et leur nombre devient celui des dessins indirects.
//
// L'ordre des instances est gardé (phase 105) : à profondeur égale ou avec un mélange, le
// dernier dessiné gagne. Un rang tiré d'un compteur atomique dépendrait de l'ordre
// d'exécution des fils du GPU, et l'image changerait d'une capture à l'autre. D'où trois
// étapes : `cull` note les visibles (un bit par candidat), `scan` cumule les blocs de 256
// candidats, `compact` recopie chaque visible à son rang.

struct Candidate {
    lo: vec3<f32>,
    group_index: u32,
    hi: vec3<f32>,
    src: u32,
};

struct CullParams {
    view_proj: mat4x4<f32>,
    // x, y : taille de la pyramide (pixels du niveau 0) ; z : niveaux ; w : inutilisé.
    size: vec4<f32>,
    // x : candidats ; y : groupes ; z : test d'occlusion (0 = tout est gardé) ;
    // w : entrées de dessin indirect.
    counts: vec4<u32>,
};

// Mots de 32 bits d'une instance (`InstanceRaw`, 144 octets).
const WORDS: u32 = 36u;

@group(0) @binding(0) var<uniform> params: CullParams;
@group(0) @binding(1) var<storage, read> candidates: array<Candidate>;
@group(0) @binding(2) var<storage, read> src: array<u32>;
@group(0) @binding(3) var<storage, read_write> dst: array<u32>;
// [0, groupes) : visibles par groupe ; [groupes] : total ; puis début de chaque groupe dans
// le tampon d'instances ; puis premier candidat de chaque groupe.
@group(0) @binding(4) var<storage, read_write> counters: array<atomic<u32>>;
@group(0) @binding(5) var hiz: texture_2d<f32>;
// Un bit par candidat visible, puis visibles avant chaque bloc de 256 candidats.
@group(0) @binding(6) var<storage, read_write> ranks: array<atomic<u32>>;

// Mots de 32 candidats par bloc.
const BLOCK_WORDS: u32 = 8u;

fn block_base() -> u32 {
    return (params.counts.x + 31u) / 32u;
}

fn hiz_texel(p: vec2<u32>, level: u32, dims: vec2<u32>) -> vec2<u32> {
    return min(p >> vec2<u32>(level, level), dims - vec2<u32>(1u, 1u));
}

fn visible(c: Candidate) -> bool {
    // Bornes inconnues (lo > hi) : toujours dessiné.
    if (any(c.lo > c.hi)) {
        return true;
    }
    var lo_uv = vec2<f32>(1.0e9, 1.0e9);
    var hi_uv = vec2<f32>(-1.0e9, -1.0e9);
    var zmin = 1.0e9;
    for (var i = 0u; i < 8u; i = i + 1u) {
        let p = vec3<f32>(
            select(c.lo.x, c.hi.x, (i & 1u) != 0u),
            select(c.lo.y, c.hi.y, (i & 2u) != 0u),
            select(c.lo.z, c.hi.z, (i & 4u) != 0u),
        );
        let clip = params.view_proj * vec4<f32>(p, 1.0);
        // Un coin derrière la caméra : la boîte traverse le plan proche, on garde.
        if (clip.w <= 1.0e-4) {
            return true;
        }
        let ndc = clip.xyz / clip.w;
        let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        lo_uv = min(lo_uv, uv);
        hi_uv = max(hi_uv, uv);
        zmin = min(zmin, ndc.z);
    }
    if (zmin <= 0.0 || any(hi_uv < vec2<f32>(0.0)) || any(lo_uv > vec2<f32>(1.0))) {
        return true;
    }
    let size = params.size.xy;
    let lo_px = clamp(lo_uv, vec2<f32>(0.0), vec2<f32>(1.0)) * size;
    let hi_px = clamp(hi_uv, vec2<f32>(0.0), vec2<f32>(1.0)) * size;
    let extent = max(hi_px.x - lo_px.x, hi_px.y - lo_px.y);
    let mips = u32(params.size.z);
    let level = min(u32(ceil(log2(max(extent, 1.0)))), mips - 1u);
    let max_px = vec2<u32>(size) - vec2<u32>(1u, 1u);
    let lo_texel = min(vec2<u32>(floor(lo_px)), max_px);
    let hi_texel = min(vec2<u32>(floor(hi_px)), max_px);
    var zmax = 0.0;
    // Le niveau lu est le compteur de la boucle (uniforme entre les fils) : certains
    // pilotes (lavapipe) lisent mal un niveau de mip qui diffère d'un fil à l'autre.
    for (var l = 0u; l < mips; l = l + 1u) {
        if (l != level) {
            continue;
        }
        // Taille calculée, pas demandée à la texture : lavapipe la donne fausse au dernier
        // niveau, et la lecture hors de la texture (0) cachait les plus grands objets.
        let dims = max(vec2<u32>(size) >> vec2<u32>(l, l), vec2<u32>(1u, 1u));
        let a = hiz_texel(lo_texel, l, dims);
        // L'étendue tient dans deux texels du niveau choisi ; trois par prudence au plus.
        let b = min(hiz_texel(hi_texel, l, dims), a + vec2<u32>(2u, 2u));
        for (var y = a.y; y <= b.y; y = y + 1u) {
            for (var x = a.x; x <= b.x; x = x + 1u) {
                zmax = max(zmax, textureLoad(hiz, vec2<i32>(i32(x), i32(y)), i32(l)).r);
            }
        }
    }
    // Marge d'arrondi : une façade parallèle à l'écran a la même profondeur que sa boîte, au
    // dernier bit près ; sans marge elle pouvait se cacher elle-même.
    return zmin <= zmax + 1.0e-6;
}

@compute @workgroup_size(64)
fn cull(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.counts.x) {
        return;
    }
    let c = candidates[i];
    if (params.counts.z != 0u && !visible(c)) {
        return;
    }
    let word = i / 32u;
    atomicOr(&ranks[word], 1u << (i & 31u));
    atomicAdd(&ranks[block_base() + word / BLOCK_WORDS], 1u);
    atomicAdd(&counters[c.group_index], 1u);
    atomicAdd(&counters[params.counts.y], 1u);
}

// Visibles de chaque bloc → visibles avant le bloc (un seul fil : quelques centaines de blocs).
@compute @workgroup_size(1)
fn scan() {
    let words = block_base();
    let blocks = (words + BLOCK_WORDS - 1u) / BLOCK_WORDS;
    var sum = 0u;
    for (var b = 0u; b < blocks; b = b + 1u) {
        let n = atomicLoad(&ranks[words + b]);
        atomicStore(&ranks[words + b], sum);
        sum = sum + n;
    }
}

// Visibles avant le candidat `i`.
fn rank_of(i: u32) -> u32 {
    let word = i / 32u;
    let block = word / BLOCK_WORDS;
    var rank = atomicLoad(&ranks[block_base() + block]);
    for (var w = block * BLOCK_WORDS; w < word; w = w + 1u) {
        rank = rank + countOneBits(atomicLoad(&ranks[w]));
    }
    let before = (1u << (i & 31u)) - 1u;
    return rank + countOneBits(atomicLoad(&ranks[word]) & before);
}

@compute @workgroup_size(64)
fn compact(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.counts.x) {
        return;
    }
    if ((atomicLoad(&ranks[i / 32u]) & (1u << (i & 31u))) == 0u) {
        return;
    }
    let c = candidates[i];
    let groups = params.counts.y;
    let start = atomicLoad(&counters[groups + 1u + c.group_index]);
    let first = atomicLoad(&counters[2u * groups + 1u + c.group_index]);
    let src_at = c.src * WORDS;
    let to = (start + rank_of(i) - rank_of(first)) * WORDS;
    for (var w = 0u; w < WORDS; w = w + 1u) {
        dst[to + w] = src[src_at + w];
    }
}

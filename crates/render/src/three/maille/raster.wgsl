// Maille : rastérisation logicielle des petits triangles (un groupe de travail par cluster,
// deux triangles par invocation). Tampon de visibilité : `vis[0..n]` = profondeur inversée
// (bits de 1 − z, maximum atomique), `vis[n..2n]` = identifiant (cluster logiciel global << 7 |
// triangle) + 1. `raster_depth` remplit la profondeur, `raster_id` écrit l'identifiant des
// triangles qui ont gagné.

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> counters: array<u32, 20>;
@group(0) @binding(2) var<storage, read> visible: array<vec2<u32>>;
@group(0) @binding(3) var<storage, read> clusters: array<Cluster>;
@group(0) @binding(4) var<storage, read> instances: array<Instance>;
@group(0) @binding(5) var<storage, read> vertices: array<u32>;
@group(0) @binding(6) var<storage, read> indices: array<u32>;
@group(0) @binding(7) var<storage, read_write> vis: array<atomic<u32>>;

// Plus grand côté (en pixels) qu'un triangle logiciel peut couvrir : au-delà, il est ignoré
// (un cluster logiciel est petit à l'écran, voir `MailleSettings::software_radius`).
const MAX_SPAN: i32 = 48;

fn to_screen(clip: vec4<f32>) -> vec3<f32> {
    let ndc = clip.xyz / clip.w;
    return vec3<f32>((ndc.x * 0.5 + 0.5) * params.screen.x, (0.5 - ndc.y * 0.5) * params.screen.y, ndc.z);
}

fn edge_i(a: vec2<i32>, b: vec2<i32>, c: vec2<i32>) -> i32 {
    return (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
}

fn raster(wid: u32, t: u32, write_id: bool) {
    let cap = params.info2.x;
    let e = visible[cap + wid];
    let c = clusters[e.y];
    if t >= c.triangles {
        return;
    }
    let m = instances[e.x].m;
    var s: array<vec3<f32>, 3>;
    for (var k = 0u; k < 3u; k++) {
        let v = indices[c.first_index + t * 3u + k];
        let clip = params.view_proj * vec4<f32>(world_position(params, m, vertex_position(v)), 1.0);
        if clip.w <= params.lod.z * 0.5 {
            return;
        }
        s[k] = to_screen(clip);
    }
    // Arithmétique entière exacte (sous-pixels de 1/16, relatifs au coin de la boîte) : deux
    // triangles voisins calculent exactement la même arête, donc aucun pixel ne tombe entre
    // eux (sinon des points de l'arrière-plan transpercent la surface).
    let lo = vec2<i32>(floor(min(min(s[0].xy, s[1].xy), s[2].xy)));
    let hi = vec2<i32>(ceil(max(max(s[0].xy, s[1].xy), s[2].xy)));
    if hi.x - lo.x > MAX_SPAN || hi.y - lo.y > MAX_SPAN {
        return;
    }
    let origin = vec2<f32>(lo) * 16.0;
    var q: array<vec2<i32>, 3>;
    for (var k = 0u; k < 3u; k++) {
        q[k] = vec2<i32>(round(s[k].xy * 16.0 - origin));
    }
    var area = edge_i(q[0], q[1], q[2]);
    if area == 0 {
        return;
    }
    // Écran (y vers le bas) : une face avant a une aire négative. Les triangles de moins
    // d'un pixel ne sont jamais éliminés : la simplification par grille en retourne
    // quelques-uns, et les retirer laisserait des points sombres sur la surface.
    if params.flags.x == 0u && area > 512 {
        return;
    }
    let sign = select(-1, 1, area > 0);
    area = area * sign;
    let size = vec2<i32>(i32(params.screen.x), i32(params.screen.y));
    let x0 = max(lo.x, 0);
    let y0 = max(lo.y, 0);
    let x1 = min(hi.x, size.x - 1);
    let y1 = min(hi.y, size.y - 1);
    let n = params.info2.y;
    // +1 : 0 veut dire « aucun identifiant écrit ».
    let id = (((params.info2.w + wid) << 7u) | t) + 1u;
    for (var y = y0; y <= y1; y++) {
        for (var x = x0; x <= x1; x++) {
            let p = vec2<i32>((x - lo.x) * 16 + 8, (y - lo.y) * 16 + 8);
            let w0 = edge_i(q[1], q[2], p) * sign;
            let w1 = edge_i(q[2], q[0], p) * sign;
            let w2 = edge_i(q[0], q[1], p) * sign;
            if w0 < 0 || w1 < 0 || w2 < 0 {
                continue;
            }
            let z = (f32(w0) * s[0].z + f32(w1) * s[1].z + f32(w2) * s[2].z) / f32(area);
            if z < 0.0 || z >= 1.0 {
                continue;
            }
            let bits = bitcast<u32>(1.0 - z);
            let pix = u32(y) * params.info2.z + u32(x);
            if write_id {
                // Petite tolérance : les deux passes peuvent arrondir différemment (FMA).
                let stored = atomicLoad(&vis[pix]);
                if abs(i32(stored) - i32(bits)) <= 8 {
                    atomicStore(&vis[n + pix], id);
                }
            } else {
                atomicMax(&vis[pix], bits);
            }
        }
    }
}

fn group_index(wg: vec3<u32>, groups: vec3<u32>) -> u32 {
    return wg.x + wg.y * groups.x;
}

@compute @workgroup_size(64)
fn raster_depth(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let wid = group_index(wg, groups);
    if wid >= counters[C_SW] {
        return;
    }
    raster(wid, li, false);
    raster(wid, li + 64u, false);
}

@compute @workgroup_size(64)
fn raster_id(
    @builtin(workgroup_id) wg: vec3<u32>,
    @builtin(num_workgroups) groups: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let wid = group_index(wg, groups);
    if wid >= counters[C_SW] {
        return;
    }
    raster(wid, li, true);
    raster(wid, li + 64u, true);
}

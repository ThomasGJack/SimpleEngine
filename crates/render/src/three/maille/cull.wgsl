// Maille : parcours hiérarchique sur le GPU.
//
// `init_main` évalue chaque (occurrence, racine) ; `traverse_main` évalue les nœuds de la file
// d'entrée, niveau par niveau (dispatch indirect préparé par `args_main`). Un nœud hors du cône
// de vue est abandonné avec tout son sous-arbre ; un nœud assez précis (erreur projetée ≤ seuil)
// ou au niveau résident le plus fin est dessiné ; sinon ses enfants partent dans la file de
// sortie. Chaque cluster dessiné va dans la liste matérielle (gros clusters, dessin indirect) ou
// logicielle (petits triangles, rastérisation en compute). `finalize_main` borne les listes.

struct Dir {
    in_slot: u32,
    out_slot: u32,
    pad0: u32,
    pad1: u32,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> nodes: array<Node>;
@group(0) @binding(2) var<storage, read> clusters: array<Cluster>;
@group(0) @binding(3) var<storage, read> instances: array<Instance>;
@group(0) @binding(4) var<storage, read> queue_in: array<vec2<u32>>;
@group(0) @binding(5) var<storage, read_write> queue_out: array<vec2<u32>>;
@group(0) @binding(6) var<storage, read_write> counters: array<atomic<u32>, 24>;
@group(0) @binding(7) var<storage, read_write> visible: array<vec2<u32>>;
@group(0) @binding(8) var<uniform> dir: Dir;
// Arguments de dispatch indirect (0..3 : parcours, 4..7 : rastérisation logicielle), dans un
// tampon à part : wgpu interdit qu'un tampon soit à la fois lu en indirect et écrit en stockage.
@group(0) @binding(9) var<storage, read_write> indirect: array<u32, 8>;

fn outside(center: vec3<f32>, radius: f32) -> bool {
    for (var i = 0; i < 6; i++) {
        let pl = params.planes[i];
        if dot(pl.xyz, center) + pl.w < -radius {
            return true;
        }
    }
    return false;
}

// Phase 73 : pyramide de profondeur de l'image précédente (texel = profondeur la plus
// lointaine de la zone couverte).
@group(1) @binding(0) var hzb: texture_2d<f32>;

// Vrai si la sphère était entièrement cachée à l'image précédente : sa boîte, projetée avec la
// vue de cette image, est plus loin que tout ce qui avait été dessiné devant. Prudent : une
// boîte qui touche le plan proche ou sort de l'ancien écran est gardée.
fn occluded(center: vec3<f32>, radius: f32) -> bool {
    let mips = u32(params.occlusion.x);
    if mips == 0u {
        return false;
    }
    var lo = vec3<f32>(1e9);
    var hi = vec3<f32>(-1e9);
    for (var i = 0u; i < 8u; i++) {
        let corner = center + radius * vec3<f32>(
            select(-1.0, 1.0, (i & 1u) != 0u),
            select(-1.0, 1.0, (i & 2u) != 0u),
            select(-1.0, 1.0, (i & 4u) != 0u),
        );
        let clip = params.prev_view_proj * vec4<f32>(corner, 1.0);
        if clip.w <= 1e-4 {
            return false;
        }
        let ndc = clip.xyz / clip.w;
        lo = min(lo, ndc);
        hi = max(hi, ndc);
    }
    if lo.z <= 0.0 || lo.x < -1.0 || lo.y < -1.0 || hi.x > 1.0 || hi.y > 1.0 {
        return false;
    }
    let uv_lo = vec2<f32>(lo.x * 0.5 + 0.5, 0.5 - hi.y * 0.5);
    let uv_hi = vec2<f32>(hi.x * 0.5 + 0.5, 0.5 - lo.y * 0.5);
    let base = textureDimensions(hzb, 0);
    let extent = (uv_hi - uv_lo) * vec2<f32>(base);
    let mip = min(u32(ceil(log2(max(max(extent.x, extent.y), 1.0)))), mips - 1u);
    // Taille du niveau (règle de wgpu : moitié arrondie vers le bas, au moins 1).
    let size = max(base >> vec2<u32>(mip), vec2<u32>(1u));
    let fsize = vec2<f32>(size);
    let a = min(vec2<u32>(uv_lo * fsize), size - 1u);
    let b = min(vec2<u32>(uv_hi * fsize), size - 1u);
    var far = 0.0;
    for (var y = a.y; y <= min(b.y, a.y + 3u); y++) {
        for (var x = a.x; x <= min(b.x, a.x + 3u); x++) {
            far = max(far, textureLoad(hzb, vec2<u32>(x, y), mip).x);
        }
    }
    return lo.z > far;
}

fn emit_clusters(inst: u32, node: Node, m: mat4x4<f32>, scale: f32) {
    let cap = params.info2.x;
    let near = params.lod.z;
    // Marge du vent : un arbre qui se penche ne doit pas sortir de sa sphère.
    let sway = 1.0 + params.wind.x * 4.0;
    for (var k = 0u; k < node.cluster_count; k++) {
        let ci = node.first_cluster + k;
        let c = clusters[ci];
        let center = (m * vec4<f32>(c.sphere.xyz, 1.0)).xyz;
        let radius = c.sphere.w * scale * sway;
        if outside(center, radius) || occluded(center, radius) {
            continue;
        }
        let d = distance(center, params.camera.xyz);
        let radius_px = radius * params.camera.w / max(d, near);
        atomicAdd(&counters[C_TRIS], c.triangles);
        if radius_px < params.lod.y && d - radius > near * 4.0 {
            let slot = atomicAdd(&counters[C_SW], 1u);
            if slot < cap {
                visible[cap + slot] = vec2<u32>(inst, ci);
                atomicAdd(&counters[C_SW_TRIS], c.triangles);
            } else {
                atomicOr(&counters[C_OVERFLOW], 2u);
            }
        } else {
            let slot = atomicAdd(&counters[C_HW], 1u);
            if slot < cap {
                visible[slot] = vec2<u32>(inst, ci);
            } else {
                atomicOr(&counters[C_OVERFLOW], 4u);
            }
        }
    }
}

fn evaluate(inst: u32, node_id: u32) {
    let node = nodes[node_id];
    let m = instances[inst].m;
    let scale = inst_scale(m);
    let center = (m * vec4<f32>(node.sphere.xyz, 1.0)).xyz;
    let radius = node.sphere.w * scale * (1.0 + params.wind.x * 4.0);
    if outside(center, radius) || occluded(center, radius) {
        return;
    }
    let d = max(distance(center, params.camera.xyz) - radius, params.lod.z);
    let err = node.error * scale * params.camera.w / d;
    // Phase 73 : objet minuscule à l'écran → son volume (niveau du haut) suffit.
    let tiny = node.level == u32(params.wind.w) && radius * params.camera.w / d < params.wind.z;
    if node.level <= params.info.z || err <= params.lod.x || node.child_count == 0u || tiny {
        atomicAdd(&counters[C_NODES], 1u);
        emit_clusters(inst, node, m, scale);
        return;
    }
    let slot = atomicAdd(&counters[dir.out_slot], node.child_count);
    if slot + node.child_count > params.info.w {
        // File pleine : on dessine ce nœud, un peu moins précis, plutôt qu'un trou.
        atomicOr(&counters[C_OVERFLOW], 1u);
        atomicAdd(&counters[C_NODES], 1u);
        emit_clusters(inst, node, m, scale);
        return;
    }
    for (var k = 0u; k < node.child_count; k++) {
        queue_out[slot + k] = vec2<u32>(inst, node.first_child + k);
    }
}

fn thread_index(gid: vec3<u32>, groups: vec3<u32>) -> u32 {
    return gid.x + gid.y * groups.x * 64u;
}

@compute @workgroup_size(64)
fn init_main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = thread_index(gid, groups);
    let roots = params.info.x;
    if i >= roots * params.info.y {
        return;
    }
    // Forêt hybride : au-delà, les imposteurs de la phase 21 prennent le relais (même critère,
    // même position : aucun trou ni doublon à la frontière).
    let max_distance = params.occlusion.y;
    if max_distance > 0.0
        && distance(instances[i / roots].m[3].xyz, params.camera.xyz) >= max_distance {
        return;
    }
    evaluate(i / roots, i % roots);
}

@compute @workgroup_size(64)
fn traverse_main(@builtin(global_invocation_id) gid: vec3<u32>, @builtin(num_workgroups) groups: vec3<u32>) {
    let i = thread_index(gid, groups);
    let count = min(atomicLoad(&counters[dir.in_slot]), params.info.w);
    if i >= count {
        return;
    }
    let e = queue_in[i];
    evaluate(e.x, e.y);
}

fn write_groups(base: u32, items: u32, per_group: u32) {
    let groups = (items + per_group - 1u) / per_group;
    let x = min(groups, 65535u);
    var y = 0u;
    if x > 0u {
        y = (groups + x - 1u) / x;
    }
    indirect[base] = x;
    indirect[base + 1u] = y;
    indirect[base + 2u] = 1u;
}

@compute @workgroup_size(1)
fn args_main() {
    let count = min(atomicLoad(&counters[dir.in_slot]), params.info.w);
    write_groups(0u, count, 64u);
    atomicStore(&counters[dir.out_slot], 0u);
}

@compute @workgroup_size(1)
fn finalize_main() {
    let cap = params.info2.x;
    let sw = min(atomicLoad(&counters[C_SW]), cap);
    atomicStore(&counters[C_SW], sw);
    atomicStore(&counters[C_HW], min(atomicLoad(&counters[C_HW]), cap));
    write_groups(4u, sw, 1u);
    // Phase 73 : les clusters logiciels passent aussi en matériel dans les cartes d'ombre
    // (premier « instance_index » = cap : début de la liste logicielle).
    atomicStore(&counters[21u], sw);
    atomicStore(&counters[23u], cap);
}

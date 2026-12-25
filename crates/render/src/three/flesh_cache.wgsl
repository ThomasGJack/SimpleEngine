// Chair des personnages (phase 181), calculée une fois par image : chaque sommet est placé par ses
// os et par la chair, puis relu par toutes les passes (ombres, scène, vitesse).

@group(0) @binding(0) var<storage, read_write> joints: array<mat4x4<f32>>;
@group(0) @binding(1) var<storage, read> jobs: array<vec4<u32>>;
// `Vertex3d` : position, normale, coordonnées de texture.
@group(0) @binding(2) var<storage, read> vertices: array<f32>;
// `SkinVertex` : os (et numéro du sommet), puis poids.
@group(0) @binding(3) var<storage, read> skins: array<vec4<u32>>;

//#flesh

fn packed_direction(v: vec3<f32>) -> u32 {
    let n = v / max(abs(v.x) + abs(v.y) + abs(v.z), 1e-20);
    let side = vec2<f32>(select(-1.0, 1.0, n.x >= 0.0), select(-1.0, 1.0, n.y >= 0.0));
    return pack2x16snorm(select((1.0 - abs(n.yx)) * side, n.xy, n.z >= 0.0));
}

@compute @workgroup_size(64)
fn cs_flesh(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&skins) / 2u {
        return;
    }
    // x : premier os ; y : cellules ; z : colonne du premier sommet du modèle.
    let job = jobs[id.y];
    let v = id.x * 8u;
    let position = vec3<f32>(vertices[v], vertices[v + 1u], vertices[v + 2u]);
    let normal = vec3<f32>(vertices[v + 3u], vertices[v + 4u], vertices[v + 5u]);
    let packed = skins[id.x * 2u];
    let ids = flesh_bones(packed);
    let weights = bitcast<vec4<f32>>(skins[id.x * 2u + 1u]);
    let m = joints[job.x + ids.x] * weights.x
        + joints[job.x + ids.y] * weights.y
        + joints[job.x + ids.z] * weights.z
        + joints[job.x + ids.w] * weights.w;
    let f = flesh(
        job.y, job.x, position, normal, packed, weights,
        (m * vec4<f32>(position, 1.0)).xyz, (m * vec4<f32>(normal, 0.0)).xyz,
    );
    let at = job.z + flesh_number(packed);
    joints[at / 4u][at % 4u] = vec4<f32>(f.position, bitcast<f32>(packed_direction(f.normal)));
}

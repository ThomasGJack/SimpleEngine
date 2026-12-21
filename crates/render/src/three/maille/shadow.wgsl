// Maille (phase 73) : passe d'ombre du soleil. Clusters retenus pour la caméra (matériels et
// logiciels, tous dessinés en matériel ici), vent compris.

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_pass: ShadowUniform;
@group(1) @binding(0) var<uniform> params: Params;
@group(1) @binding(1) var<storage, read> visible: array<vec2<u32>>;
@group(1) @binding(2) var<storage, read> clusters: array<Cluster>;
@group(1) @binding(3) var<storage, read> instances: array<Instance>;
@group(1) @binding(4) var<storage, read> vertices: array<u32>;
@group(1) @binding(5) var<storage, read> indices: array<u32>;

@vertex
fn vs_shadow(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> @builtin(position) vec4<f32> {
    let e = visible[ii];
    let c = clusters[e.y];
    if vi / 3u >= c.triangles {
        return vec4<f32>(2.0, 2.0, 2.0, 1.0);
    }
    let m = instances[e.x].m;
    let v = indices[c.first_index + vi];
    return shadow_pass.light_view_proj * vec4<f32>(world_position(params, m, vertex_position(v)), 1.0);
}

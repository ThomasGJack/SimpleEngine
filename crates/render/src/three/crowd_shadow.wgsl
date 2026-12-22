// Foules (phase 33) : passe d'ombre des personnages en maillage (animation sur GPU).

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_pass: ShadowUniform;

@vertex
fn vs_crowd_shadow(v: CrowdVertexIn, inst: CrowdInstance) -> @builtin(position) vec4<f32> {
    let skinned = crowd_skin_matrix(v, inst) * vec4<f32>(v.position, 1.0);
    return shadow_pass.light_view_proj * instance_matrix(inst) * skinned;
}

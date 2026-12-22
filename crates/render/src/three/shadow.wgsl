// Passe d'ombre de SimpleEngine : profondeur seule, vue depuis la lumière directionnelle.

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_pass: ShadowUniform;
@group(0) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(11) joint_info: vec4<u32>,
};

struct SkinIn {
    @location(12) joint_ids: vec4<u32>,
    @location(13) weights: vec4<f32>,
};

@vertex
fn vs_shadow(in: VertexIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    return shadow_pass.light_view_proj * model * vec4<f32>(in.position, 1.0);
}

// Pré-passe des occulteurs (phase 93) : mêmes opérations, dans le même ordre, que `vs_main`
// de pbr.wgsl, pour la même profondeur au bit près.
@vertex
fn vs_occluder(in: VertexIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    let world = model * vec4<f32>(in.position, 1.0);
    return shadow_pass.light_view_proj * world;
}

@vertex
fn vs_shadow_skinned(in: VertexIn, skin: SkinIn) -> @builtin(position) vec4<f32> {
    let base = in.joint_info.x;
    let m = joints[base + skin.joint_ids.x] * skin.weights.x
        + joints[base + skin.joint_ids.y] * skin.weights.y
        + joints[base + skin.joint_ids.z] * skin.weights.z
        + joints[base + skin.joint_ids.w] * skin.weights.w;
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    return shadow_pass.light_view_proj * model * (m * vec4<f32>(in.position, 1.0));
}

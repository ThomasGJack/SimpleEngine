// Passe d'ombre de SimpleEngine : profondeur seule, vue depuis la lumière directionnelle.

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_pass: ShadowUniform;
@group(0) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;
// Matériaux remplacés, comme `overrides` de pbr.wgsl.
@group(0) @binding(2) var<storage, read> overrides: array<vec4<f32>>;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(10) tint: vec4<f32>,
    @location(11) joint_info: vec4<u32>,
};

struct SkinIn {
    @location(12) joint_ids: vec4<u32>,
    @location(13) weights: vec4<f32>,
};

fn placed(in: VertexIn) -> vec4<f32> {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    return shadow_pass.light_view_proj * model * vec4<f32>(in.position, 1.0);
}

@vertex
fn vs_shadow(in: VertexIn) -> @builtin(position) vec4<f32> {
    return placed(in);
}

// Pré-passe des occulteurs (phase 93) : mêmes opérations, dans le même ordre, que `vs_main`
// de pbr.wgsl, pour la même profondeur au bit près.
@vertex
fn vs_occluder(in: VertexIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    let world = model * vec4<f32>(in.position, 1.0);
    return shadow_pass.light_view_proj * world;
}

fn placed_skinned(in: VertexIn, skin: SkinIn) -> vec4<f32> {
    let base = in.joint_info.x;
    let m = joints[base + skin.joint_ids.x] * skin.weights.x
        + joints[base + skin.joint_ids.y] * skin.weights.y
        + joints[base + skin.joint_ids.z] * skin.weights.z
        + joints[base + skin.joint_ids.w] * skin.weights.w;
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    return shadow_pass.light_view_proj * model * (m * vec4<f32>(in.position, 1.0));
}

@vertex
fn vs_shadow_skinned(in: VertexIn, skin: SkinIn) -> @builtin(position) vec4<f32> {
    return placed_skinned(in, skin);
}

// Phase 121 : lumière du soleil teintée par les objets transparents.
struct TintOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) through: vec3<f32>,
};

// Part laissée par une face ; même calcul que `MaterialOverride::let_through`.
fn face_through(index: u32, tint: vec4<f32>) -> vec3<f32> {
    let base = clamp(overrides[7u * index] * tint, vec4<f32>(0.0), vec4<f32>(1.0));
    if overrides[7u * index + 1u].w != 4.0 {
        return vec3<f32>(1.0 - base.a);
    }
    let params = overrides[7u * index + 2u];
    let r = (params.w - 1.0) / (params.w + 1.0);
    return (1.0 - r * r) * clamp(1.0 - params.z, 0.0, 1.0) * sqrt(base.rgb);
}

@vertex
fn vs_tint(in: VertexIn) -> TintOut {
    return TintOut(placed(in), face_through(in.joint_info.z, in.tint));
}

@vertex
fn vs_tint_skinned(in: VertexIn, skin: SkinIn) -> TintOut {
    return TintOut(placed_skinned(in, skin), face_through(in.joint_info.z, in.tint));
}

@fragment
fn fs_tint(in: TintOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.through, in.clip.z);
}

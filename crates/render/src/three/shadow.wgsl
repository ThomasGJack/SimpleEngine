// Passe d'ombre de SimpleEngine : profondeur seule, vue depuis la lumière directionnelle.

struct ShadowUniform {
    light_view_proj: mat4x4<f32>,
};

@group(0) @binding(0) var<uniform> shadow_pass: ShadowUniform;
@group(0) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;
// Matériaux remplacés, comme `overrides` de pbr.wgsl.
@group(0) @binding(2) var<storage, read> overrides: array<vec4<f32>>;

// Poids des blend shapes, comme `morph_weights` de pbr.wgsl.
@group(0) @binding(3) var<storage, read> morph_weights: array<f32>;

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

// Vide un morceau de carte avant de le redessiner : rien jusqu'au fond, lumière intacte.
@vertex
fn vs_wipe(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 1.0, 1.0);
}

@fragment
fn fs_wipe() -> @location(0) vec4<f32> {
    return vec4<f32>(1.0);
}

// Pré-passe des occulteurs (phase 93) : mêmes opérations, dans le même ordre, que `vs_main`
// de pbr.wgsl, pour la même profondeur au bit près.
@vertex
fn vs_occluder(in: VertexIn) -> @builtin(position) vec4<f32> {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    let world = model * vec4<f32>(in.position, 1.0);
    return shadow_pass.light_view_proj * world;
}

//#flesh

fn placed_skinned(in: VertexIn, skin: SkinIn) -> vec4<f32> {
    let base = in.joint_info.x;
    let up = vec3<f32>(0.0, 1.0, 0.0);
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    if (in.joint_info.w & FLESH_READY) != 0u {
        let f = flesh(in.joint_info.w, base, in.position, up, skin.joint_ids, skin.weights, up, up);
        return shadow_pass.light_view_proj * model * vec4<f32>(f.position, 1.0);
    }
    let ids = flesh_bones(skin.joint_ids);
    let m = joints[base + ids.x] * skin.weights.x
        + joints[base + ids.y] * skin.weights.y
        + joints[base + ids.z] * skin.weights.z
        + joints[base + ids.w] * skin.weights.w;
    let p = (m * vec4<f32>(in.position, 1.0)).xyz;
    let f = flesh(in.joint_info.w, base, in.position, up, skin.joint_ids, skin.weights, p, up);
    return shadow_pass.light_view_proj * model * vec4<f32>(f.position, 1.0);
}

@vertex
fn vs_shadow_skinned(in: VertexIn, skin: SkinIn) -> @builtin(position) vec4<f32> {
    return placed_skinned(in, skin);
}

// Blend shapes d'un maillage : mêmes données que dans pbr.wgsl. Sans elles, l'ombre d'un visage
// était celle d'un autre visage, et le menton ou la bouche se faisaient de l'ombre à eux-mêmes.
struct MorphInfo {
    // x : nombre de sommets ; y : nombre de formes qui touchent ce maillage.
    counts: vec4<u32>,
    // Place dans `morph_deltas` de chaque forme du modèle, plus un ; 0 : elle ne touche pas ce maillage.
    map: array<vec4<u32>, 16>,
};
@group(1) @binding(0) var<uniform> morph: MorphInfo;
@group(1) @binding(1) var<storage, read> morph_deltas: array<vec4<f32>>;

fn morphed(in: VertexIn, vertex: u32) -> VertexIn {
    var out = in;
    let base = in.joint_info.y;
    let moving = u32(morph_weights[base]);
    for (var k = 0u; k < moving; k++) {
        let shape = u32(morph_weights[base + 1u + 2u * k]);
        let place = morph.map[shape / 4u][shape % 4u];
        if place != 0u {
            let i = ((place - 1u) * morph.counts.x + vertex) * 2u;
            out.position += morph_deltas[i].xyz * morph_weights[base + 2u + 2u * k];
        }
    }
    return out;
}

@vertex
fn vs_shadow_morph(in: VertexIn, @builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    return placed(morphed(in, vertex));
}

@vertex
fn vs_shadow_morph_skinned(in: VertexIn, skin: SkinIn, @builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    return placed_skinned(morphed(in, vertex), skin);
}

// Matières découpées (feuilles, grilles, cheveux en cartes) : l'ombre a les mêmes trous.
// Mêmes champs que `Material` de pbr.wgsl.
struct CutMaterial {
    base_color: vec4<f32>,
    emissive: vec4<f32>,
    params: vec4<f32>,
    factors: vec4<f32>,
    glow: vec4<f32>,
    finish: vec4<f32>,
    places: array<vec4<f32>, 8>,
};
@group(1) @binding(0) var<uniform> cut_material: CutMaterial;
@group(1) @binding(1) var cut_texture: texture_2d<f32>;
@group(1) @binding(2) var cut_sampler: sampler;

struct CutOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) uv1: vec2<f32>,
    @location(2) alpha: f32,
};

@vertex
fn vs_shadow_cut(in: VertexIn, @location(2) uv: vec2<f32>, @location(14) detail: vec4<u32>) -> CutOut {
    let a = unpack4x8unorm(detail.y).a;
    return CutOut(placed(in), uv, bitcast<vec2<f32>>(detail.zw), a * a);
}

@vertex
fn vs_shadow_cut_skinned(in: VertexIn, skin: SkinIn, @location(2) uv: vec2<f32>, @location(14) detail: vec4<u32>) -> CutOut {
    let a = unpack4x8unorm(detail.y).a;
    return CutOut(placed_skinned(in, skin), uv, bitcast<vec2<f32>>(detail.zw), a * a);
}

@fragment
fn fs_shadow_cut(in: CutOut) {
    let u = cut_material.places[0];
    let uv = vec3<f32>(select(in.uv, in.uv1, u.w > 0.5), 1.0);
    let at = vec2<f32>(dot(u.xyz, uv), dot(cut_material.places[1].xyz, uv));
    // Mélange (alpha −1) : ombre des parties plus opaques que transparentes.
    let limit = select(0.5, cut_material.finish.w, cut_material.finish.w > 0.0);
    if textureSample(cut_texture, cut_sampler, at).a * cut_material.base_color.a * in.alpha < limit {
        discard;
    }
}

// Phase 121 : lumière du soleil teintée par les objets transparents.
struct TintOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) @interpolate(flat) through: vec3<f32>,
};

// Part laissée par une face ; même calcul que `ModelInstance::let_through`.
fn face_through(index: u32, tint: vec4<f32>) -> vec3<f32> {
    if index == 0u {
        // Aucun matériau posé : seule la teinte efface l'objet.
        return vec3<f32>(1.0 - clamp(tint.a, 0.0, 1.0));
    }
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

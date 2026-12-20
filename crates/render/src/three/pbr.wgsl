// Rendu 3D de SimpleEngine : PBR metallic-roughness simplifié + ombre d'une lumière
// directionnelle (carte d'ombre, filtrage PCF 3×3). Sortie HDR linéaire (le tone mapping est
// fait par le post-traitement) + normales monde et rugosité pour SSAO / SSR.

struct Scene {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    // xyz : direction de propagation de la lumière ; w : 1 si les ombres sont actives.
    light_dir: vec4<f32>,
    // rgb × intensité.
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    // x : 1 / taille de la carte d'ombre ; y : neige accumulée (phase 22).
    shadow: vec4<f32>,
};

struct Material {
    base_color: vec4<f32>,
    emissive: vec4<f32>,
    // x : metallic, y : roughness, z : 1 si texture de couleur.
    params: vec4<f32>,
};

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;
// Matrices des os de toutes les instances animées (une pose par instance, à la suite).
@group(0) @binding(3) var<storage, read> joints: array<mat4x4<f32>>;
// Poids des blend shapes de toutes les instances (phase 32) ; `joint_info.y` = premier poids.
@group(0) @binding(4) var<storage, read> morph_weights: array<f32>;

// Blend shapes d'un maillage (pipelines « morph » seulement).
struct MorphInfo {
    // x : nombre de sommets ; y : nombre de blend shapes du maillage.
    counts: vec4<u32>,
    // Indice du poids (dans les poids du modèle) de chaque blend shape du maillage.
    map: array<vec4<u32>, 16>,
};
@group(2) @binding(0) var<uniform> morph: MorphInfo;
// Par blend shape puis par sommet : décalage de position, puis décalage de normale.
@group(2) @binding(1) var<storage, read> morph_deltas: array<vec4<f32>>;

@group(1) @binding(0) var<uniform> material: Material;
@group(1) @binding(1) var base_texture: texture_2d<f32>;
@group(1) @binding(2) var base_sampler: sampler;

struct VertexIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) model_0: vec4<f32>,
    @location(4) model_1: vec4<f32>,
    @location(5) model_2: vec4<f32>,
    @location(6) model_3: vec4<f32>,
    @location(7) normal_0: vec4<f32>,
    @location(8) normal_1: vec4<f32>,
    @location(9) normal_2: vec4<f32>,
    @location(10) tint: vec4<f32>,
    // x : premier os de l'instance dans `joints`.
    @location(11) joint_info: vec4<u32>,
};

struct SkinIn {
    @location(12) joint_ids: vec4<u32>,
    @location(13) weights: vec4<f32>,
};

struct VertexOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>,
};

fn transform_vertex(in: VertexIn, position: vec3<f32>, normal: vec3<f32>) -> VertexOut {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    let normal_matrix = mat3x3<f32>(in.normal_0.xyz, in.normal_1.xyz, in.normal_2.xyz);
    let world = model * vec4<f32>(position, 1.0);
    var out: VertexOut;
    out.clip = scene.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normal_matrix * normal;
    out.uv = in.uv;
    out.tint = in.tint;
    return out;
}

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    return transform_vertex(in, in.position, in.normal);
}

// Sommet déformé par jusqu'à 4 os (skinning linéaire).
@vertex
fn vs_skinned(in: VertexIn, skin: SkinIn) -> VertexOut {
    let base = in.joint_info.x;
    let m = joints[base + skin.joint_ids.x] * skin.weights.x
        + joints[base + skin.joint_ids.y] * skin.weights.y
        + joints[base + skin.joint_ids.z] * skin.weights.z
        + joints[base + skin.joint_ids.w] * skin.weights.w;
    let position = (m * vec4<f32>(in.position, 1.0)).xyz;
    let normal = (m * vec4<f32>(in.normal, 0.0)).xyz;
    return transform_vertex(in, position, normal);
}

struct Morphed {
    position: vec3<f32>,
    normal: vec3<f32>,
};

// Ajoute les blend shapes pondérées (avant le skinning).
fn apply_morphs(in: VertexIn, vertex: u32) -> Morphed {
    var out: Morphed;
    out.position = in.position;
    out.normal = in.normal;
    let base = in.joint_info.y;
    let count = morph.counts.x;
    for (var t = 0u; t < morph.counts.y; t++) {
        let w = morph_weights[base + morph.map[t / 4u][t % 4u]];
        if w != 0.0 {
            let i = (t * count + vertex) * 2u;
            out.position += morph_deltas[i].xyz * w;
            out.normal += morph_deltas[i + 1u].xyz * w;
        }
    }
    return out;
}

@vertex
fn vs_morph(in: VertexIn, @builtin(vertex_index) vertex: u32) -> VertexOut {
    let m = apply_morphs(in, vertex);
    return transform_vertex(in, m.position, m.normal);
}

@vertex
fn vs_morph_skinned(in: VertexIn, skin: SkinIn, @builtin(vertex_index) vertex: u32) -> VertexOut {
    let morphed = apply_morphs(in, vertex);
    let base = in.joint_info.x;
    let m = joints[base + skin.joint_ids.x] * skin.weights.x
        + joints[base + skin.joint_ids.y] * skin.weights.y
        + joints[base + skin.joint_ids.z] * skin.weights.z
        + joints[base + skin.joint_ids.w] * skin.weights.w;
    let position = (m * vec4<f32>(morphed.position, 1.0)).xyz;
    let normal = (m * vec4<f32>(morphed.normal, 0.0)).xyz;
    return transform_vertex(in, position, normal);
}

const PI: f32 = 3.14159265;

fn shadow_factor(world_pos: vec3<f32>, n_dot_l: f32) -> f32 {
    if scene.light_dir.w < 0.5 {
        return 1.0;
    }
    let p = scene.light_view_proj * vec4<f32>(world_pos, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
        return 1.0;
    }
    // Biais proportionnel à l'inclinaison : évite l'« acné » sur les surfaces rasantes.
    let bias = max(0.0025 * (1.0 - n_dot_l), 0.0006);
    let texel = scene.shadow.x;
    var lit = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, uv + offset, ndc.z - bias);
        }
    }
    return lit / 9.0;
}

fn distribution_ggx(n_dot_h: f32, roughness: f32) -> f32 {
    let a = roughness * roughness;
    let a2 = a * a;
    let d = n_dot_h * n_dot_h * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn geometry_smith(n_dot_v: f32, n_dot_l: f32, roughness: f32) -> f32 {
    let r = roughness + 1.0;
    let k = r * r / 8.0;
    let gv = n_dot_v / (n_dot_v * (1.0 - k) + k);
    let gl = n_dot_l / (n_dot_l * (1.0 - k) + k);
    return gv * gl;
}

fn fresnel_schlick(cos_theta: f32, f0: vec3<f32>) -> vec3<f32> {
    return f0 + (vec3<f32>(1.0) - f0) * pow(clamp(1.0 - cos_theta, 0.0, 1.0), 5.0);
}

struct FragmentOut {
    @location(0) color: vec4<f32>,
    // xyz : normale monde, w : rugosité.
    @location(1) normal: vec4<f32>,
};

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> FragmentOut {
    var base = material.base_color * in.tint;
    if material.params.z > 0.5 {
        base = base * textureSample(base_texture, base_sampler, in.uv);
    }
    let metallic = clamp(material.params.x, 0.0, 1.0);
    let roughness = clamp(material.params.y, 0.04, 1.0);

    var n = normalize(in.normal);
    if !front {
        // Faces arrière (plans à une seule face) : on éclaire le côté visible.
        n = -n;
    }
    // Neige accumulée (phase 22) : les surfaces tournées vers le ciel blanchissent.
    let snow = scene.shadow.y * smoothstep(0.55, 0.9, n.y);
    base = vec4<f32>(mix(base.rgb, vec3<f32>(0.92, 0.94, 0.97), snow), base.a);
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let l = normalize(-scene.light_dir.xyz);
    let h = normalize(v + l);
    let n_dot_l = max(dot(n, l), 0.0);
    let n_dot_v = max(dot(n, v), 1e-4);
    let n_dot_h = max(dot(n, h), 0.0);

    let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);
    let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
    let specular = distribution_ggx(n_dot_h, roughness) * geometry_smith(n_dot_v, n_dot_l, roughness) * f
        / (4.0 * n_dot_v * n_dot_l + 1e-4);
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let shadow = shadow_factor(in.world_pos, n_dot_l);
    let direct = (kd * base.rgb / PI + specular) * scene.light_color.rgb * n_dot_l * shadow;

    // Ambiante hémisphérique : un peu plus claire vers le haut.
    let sky = 0.75 + 0.25 * n.y;
    let ambient_diffuse = scene.ambient.rgb * sky * base.rgb * (1.0 - metallic);
    // Reflet approximatif de l'environnement (sans carte d'environnement) : sans lui, les
    // métaux, qui n'ont pas de diffus, paraîtraient noirs à l'ombre.
    let reflected = reflect(-v, n);
    let env = scene.ambient.rgb * (2.0 + 4.0 * max(reflected.y, 0.0));
    let ambient_specular = env * fresnel_schlick(n_dot_v, f0) * (1.0 - 0.7 * roughness);
    let ambient = ambient_diffuse + ambient_specular;
    let color = direct + ambient + material.emissive.rgb;
    var out: FragmentOut;
    out.color = vec4<f32>(color, base.a);
    out.normal = vec4<f32>(n, roughness);
    return out;
}

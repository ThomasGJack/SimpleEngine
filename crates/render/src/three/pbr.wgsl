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
    // x : 1 / taille de la carte d'ombre ; y : neige accumulée (phase 22) ; z : temps (s).
    shadow: vec4<f32>,
};

// Matériau d'instance (phase 23, composant Material3d). Indice 0 = aucun.
struct Override {
    base_color: vec4<f32>,
    // rgb : émission ; w : modèle d'éclairage (0 standard, 1 subsurface, 2 tissu,
    // 3 cheveux, 4 verre, 5 sans éclairage).
    emissive: vec4<f32>,
    // metallic, roughness, opacité, ior.
    params: vec4<f32>,
    // rgb : couleur diffusée / du reflet ; w : force.
    sss: vec4<f32>,
    // rgb : couleur du motif ; w : part du motif.
    pattern: vec4<f32>,
    // x : motif ; y : répétitions par mètre ; z : 1 si toon ; w : contour (m).
    info: vec4<f32>,
    // rgb : couleur du contour.
    outline: vec4<f32>,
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
@group(0) @binding(5) var<storage, read> overrides: array<Override>;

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
    // x : premier os de l'instance dans `joints` ; y : matériau d'instance (0 = aucun).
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
    // Position dans le repère du modèle (motifs qui suivent l'objet).
    @location(4) local_pos: vec3<f32>,
    @location(5) @interpolate(flat) material_index: u32,
};

// `outline` > 0 : coque de contour (sommet poussé le long de la normale, en mètres).
fn transform_vertex(in: VertexIn, position: vec3<f32>, normal: vec3<f32>, outline: f32) -> VertexOut {
    let model = mat4x4<f32>(in.model_0, in.model_1, in.model_2, in.model_3);
    let normal_matrix = mat3x3<f32>(in.normal_0.xyz, in.normal_1.xyz, in.normal_2.xyz);
    let world_normal = normalize(normal_matrix * normal);
    let world = model * vec4<f32>(position, 1.0) + vec4<f32>(world_normal * outline, 0.0);
    var out: VertexOut;
    out.clip = scene.view_proj * world;
    out.world_pos = world.xyz;
    out.normal = normal_matrix * normal;
    out.uv = in.uv;
    out.tint = in.tint;
    out.local_pos = position;
    out.material_index = in.joint_info.z;
    return out;
}

fn skin_matrix(in: VertexIn, skin: SkinIn) -> mat4x4<f32> {
    let base = in.joint_info.x;
    return joints[base + skin.joint_ids.x] * skin.weights.x
        + joints[base + skin.joint_ids.y] * skin.weights.y
        + joints[base + skin.joint_ids.z] * skin.weights.z
        + joints[base + skin.joint_ids.w] * skin.weights.w;
}

@vertex
fn vs_main(in: VertexIn) -> VertexOut {
    return transform_vertex(in, in.position, in.normal, 0.0);
}

// Sommet déformé par jusqu'à 4 os (skinning linéaire).
@vertex
fn vs_skinned(in: VertexIn, skin: SkinIn) -> VertexOut {
    let m = skin_matrix(in, skin);
    let position = (m * vec4<f32>(in.position, 1.0)).xyz;
    let normal = (m * vec4<f32>(in.normal, 0.0)).xyz;
    return transform_vertex(in, position, normal, 0.0);
}

// Coque de contour (matériaux avec `outline`).
@vertex
fn vs_outline(in: VertexIn) -> VertexOut {
    return transform_vertex(in, in.position, in.normal, overrides[in.joint_info.z].info.w);
}

@vertex
fn vs_outline_skinned(in: VertexIn, skin: SkinIn) -> VertexOut {
    let m = skin_matrix(in, skin);
    let position = (m * vec4<f32>(in.position, 1.0)).xyz;
    let normal = (m * vec4<f32>(in.normal, 0.0)).xyz;
    return transform_vertex(in, position, normal, overrides[in.joint_info.z].info.w);
}

@fragment
fn fs_outline(in: VertexOut) -> @location(0) vec4<f32> {
    return vec4<f32>(overrides[in.material_index].outline.rgb, 1.0);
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
    return transform_vertex(in, m.position, m.normal, 0.0);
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
    return transform_vertex(in, position, normal, 0.0);
}

const PI: f32 = 3.14159265;

// Phase 24 : ombres ray tracées (variante RT) ou -1 = carte d'ombre.
//#raytrace

fn shadow_factor(world_pos: vec3<f32>, n_dot_l: f32) -> f32 {
    if scene.light_dir.w < 0.5 {
        return 1.0;
    }
    let traced = rt_shadow(world_pos, n_dot_l);
    if traced >= 0.0 {
        return traced;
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

// Sortie HDR linéaire (le tone mapping est fait par le post-traitement, phase 19).
fn scene_out(color: vec3<f32>, alpha: f32, n: vec3<f32>, roughness: f32) -> FragmentOut {
    var out: FragmentOut;
    out.color = vec4<f32>(max(color, vec3<f32>(0.0)), alpha);
    out.normal = vec4<f32>(n, roughness);
    return out;
}


// Prélude des matériaux (`Surface`, se_noise, se_fbm) + fonction `surface` du shader
// personnalisé (ou celle par défaut), insérés par `se_shader::compose`.
//#surface

// Motifs procéduraux (phase 23), en coordonnées du modèle. Modifie `s` en place.
fn apply_pattern(s: ptr<function, Surface>, o: Override, p: vec3<f32>) {
    let kind = u32(o.info.x + 0.5);
    let q = p * o.info.y;
    let amount = clamp(o.pattern.w, 0.0, 1.0);
    let color = o.pattern.rgb;
    switch kind {
        // Rouille : taches orangées, mates et non métalliques, piqûres sombres.
        case 1u: {
            let n = se_fbm(q);
            let fine = se_noise(q * 7.0);
            let edge = 1.0 - amount;
            let m = smoothstep(edge - 0.12, edge + 0.12, n + 0.25 * (fine - 0.5));
            let rust = mix(color * 0.6, color * 1.9, fine) * (0.75 + 0.5 * se_noise(q * 23.0));
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, rust, m), (*s).base_color.a);
            (*s).metallic = mix((*s).metallic, 0.05, m);
            (*s).roughness = mix((*s).roughness, 0.92, m);
        }
        // Bruit doux.
        case 2u: {
            let n = se_fbm(q);
            (*s).base_color = vec4<f32>((*s).base_color.rgb * mix(1.0, 0.55 + 0.9 * n, amount), (*s).base_color.a);
        }
        // Rayures fines : bruit étiré, plus claires et plus rugueuses.
        case 3u: {
            let n = se_noise(vec3<f32>(q.x * 0.6, q.y * 40.0, q.z * 0.6));
            let m = smoothstep(0.82, 0.9, n) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
            (*s).roughness = mix((*s).roughness, 0.8, m);
        }
        // Bandes.
        case 4u: {
            let m = step(0.5, fract(q.x + q.z * 0.0)) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
        }
        // Damier.
        case 5u: {
            let c = floor(q.x) + floor(q.y) + floor(q.z);
            let m = step(0.5, fract(c * 0.5)) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
        }
        // Bois : cernes autour de l'axe Y, déformés par du bruit.
        case 6u: {
            let r = length(q.xz) * 4.0 + se_fbm(q * 0.7) * 2.5;
            let ring = smoothstep(0.2, 0.8, abs(fract(r) * 2.0 - 1.0));
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, ring * amount), (*s).base_color.a);
        }
        // Marbre : veines sinueuses.
        case 7u: {
            let v = abs(sin(q.x * 2.0 + se_fbm(q) * 7.0));
            let m = (1.0 - smoothstep(0.0, 0.18, v)) * amount;
            (*s).base_color = vec4<f32>(mix((*s).base_color.rgb, color, m), (*s).base_color.a);
        }
        default: {}
    }
}

@fragment
fn fs_main(in: VertexOut, @builtin(front_facing) front: bool) -> FragmentOut {
    var base = material.base_color * in.tint;
    if material.params.z > 0.5 {
        base = base * textureSample(base_texture, base_sampler, in.uv);
    }
    var n = normalize(in.normal);
    if !front {
        // Faces arrière (plans à une seule face) : on éclaire le côté visible.
        n = -n;
    }

    var s: Surface;
    s.base_color = base;
    s.emissive = material.emissive.rgb;
    s.metallic = clamp(material.params.x, 0.0, 1.0);
    s.roughness = material.params.y;
    s.opacity = 1.0;
    s.normal = n;
    s.world_pos = in.world_pos;
    s.uv = in.uv;
    s.time = scene.shadow.z;
    var shading = 0u;
    var toon = false;
    var sss = vec4<f32>(0.0);
    var ior = 1.5;
    if in.material_index > 0u {
        let o = overrides[in.material_index];
        var color = o.base_color * in.tint;
        if material.params.z > 0.5 {
            color = color * textureSample(base_texture, base_sampler, in.uv);
        }
        s.base_color = color;
        s.emissive = o.emissive.rgb;
        s.metallic = o.params.x;
        s.roughness = o.params.y;
        s.opacity = o.params.z;
        ior = o.params.w;
        shading = u32(o.emissive.w + 0.5);
        sss = o.sss;
        toon = o.info.z > 0.5;
        apply_pattern(&s, o, in.local_pos);
    }
    s = surface(s);

    let metallic = clamp(s.metallic, 0.0, 1.0);
    let roughness = clamp(s.roughness, 0.04, 1.0);
    n = normalize(s.normal);
    base = s.base_color;
    if shading == 5u {
        return scene_out(base.rgb + s.emissive, base.a, n, roughness);
    }

    // Neige accumulée (phase 22) : les surfaces tournées vers le ciel blanchissent.
    let snow = scene.shadow.y * smoothstep(0.55, 0.9, n.y);
    base = vec4<f32>(mix(base.rgb, vec3<f32>(0.92, 0.94, 0.97), snow), base.a);
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let l = normalize(-scene.light_dir.xyz);
    let h = normalize(v + l);
    let n_dot_l_raw = dot(n, l);
    var n_dot_l = max(n_dot_l_raw, 0.0);
    let n_dot_v = max(dot(n, v), 1e-4);
    let n_dot_h = max(dot(n, h), 0.0);
    if toon {
        // Aplats : trois niveaux de lumière aux bords nets.
        n_dot_l = smoothstep(0.0, 0.04, n_dot_l) * 0.55 + smoothstep(0.45, 0.5, n_dot_l) * 0.45;
    }

    let f0 = mix(vec3<f32>(0.04), base.rgb, metallic);
    let f = fresnel_schlick(max(dot(h, v), 0.0), f0);
    var specular = distribution_ggx(n_dot_h, roughness) * geometry_smith(n_dot_v, n_dot_l, roughness) * f
        / (4.0 * n_dot_v * n_dot_l + 1e-4);
    if toon {
        specular = vec3<f32>(step(0.5, max(specular.r, max(specular.g, specular.b)))) * 0.6;
    }
    let kd = (vec3<f32>(1.0) - f) * (1.0 - metallic);
    let shadow = shadow_factor(in.world_pos, n_dot_l);
    var diffuse = kd * base.rgb / PI * n_dot_l * shadow;
    var extra = vec3<f32>(0.0);
    switch shading {
        // Diffusion sous la surface : lumière enroulée autour du terminateur, teintée, et
        // transmise quand la lumière est derrière l'objet.
        case 1u: {
            let w = 0.5 * sss.w;
            let wrap = max((n_dot_l_raw + w) / (1.0 + w), 0.0);
            let scatter = max(wrap - n_dot_l, 0.0);
            let back = pow(clamp(dot(v, -l), 0.0, 1.0), 4.0) * (1.0 - n_dot_v * 0.5);
            diffuse = kd * base.rgb / PI * (n_dot_l * shadow + scatter * 0.6)
                + sss.rgb * sss.w * (scatter * 0.35 + back * 0.6) / PI;
        }
        // Tissu : diffus enroulé + reflet velouté sur les bords (sheen).
        case 2u: {
            let wrap = max((n_dot_l_raw + 0.3) / 1.3, 0.0);
            diffuse = kd * base.rgb / PI * wrap * shadow;
            let sheen = pow(1.0 - n_dot_v, 4.0) * sss.w;
            extra = sss.rgb * sheen * (0.4 + wrap) * scene.light_color.rgb * 0.25;
            specular = specular * 0.2;
        }
        // Cheveux : reflet de Kajiya-Kay le long des mèches (tangente = haut projeté).
        case 3u: {
            var t = vec3<f32>(0.0, 1.0, 0.0) - n * n.y;
            if dot(t, t) < 1e-4 {
                t = vec3<f32>(1.0, 0.0, 0.0);
            }
            t = normalize(t);
            let th = dot(t, h);
            let sin_th = sqrt(max(1.0 - th * th, 0.0));
            let spec1 = pow(sin_th, 80.0) * 0.6;
            let spec2 = pow(sqrt(max(1.0 - pow(dot(t, normalize(h + n * 0.15)), 2.0), 0.0)), 20.0) * 0.4;
            specular = (vec3<f32>(spec1) + sss.rgb * spec2) * sss.w * n_dot_l * 2.0;
        }
        default: {}
    }
    let direct = (diffuse + specular * n_dot_l * shadow) * scene.light_color.rgb;

    // Ambiante hémisphérique : un peu plus claire vers le haut.
    let sky = 0.75 + 0.25 * n.y;
    let ambient_diffuse = scene.ambient.rgb * sky * base.rgb * (1.0 - metallic);
    // Reflet approximatif de l'environnement (sans carte d'environnement) : sans lui, les
    // métaux, qui n'ont pas de diffus, paraîtraient noirs à l'ombre.
    let reflected = reflect(-v, n);
    let env = scene.ambient.rgb * (2.0 + 4.0 * max(reflected.y, 0.0));
    let ambient_specular = env * fresnel_schlick(n_dot_v, f0) * (1.0 - 0.7 * roughness);
    if shading == 4u {
        // Verre : très peu de diffus, reflet de Fresnel fort (selon l'ior), teinte
        // transmise ; l'opacité monte sur les bords.
        let r0 = pow((ior - 1.0) / (ior + 1.0), 2.0);
        let fr = r0 + (1.0 - r0) * pow(1.0 - n_dot_v, 5.0);
        let tint = base.rgb * scene.ambient.rgb * 3.0;
        let color = tint * (1.0 - fr) + env * 1.5 * fr + specular * n_dot_l * shadow * scene.light_color.rgb * 4.0 + s.emissive;
        let alpha = clamp(mix(s.opacity, 1.0, fr), 0.0, 1.0);
        return scene_out(color, alpha, n, roughness);
    }
    let ambient = ambient_diffuse + ambient_specular;
    let color = direct + extra + ambient + s.emissive;
    return scene_out(color, base.a, n, roughness);
}

// Foules (phase 33) : passe principale — personnages en maillage (LOD 0 à 2, animation sur
// GPU) et imposteurs animés (billboards tirés d'un atlas pré-rendu par le moteur).
// Éclairage : le même PBR simplifié que `pbr.wgsl`.

struct Scene {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    shadow: vec4<f32>,
};

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var shadow_map: texture_depth_2d;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

struct MeshOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) tint: vec4<f32>,
    @location(4) @interpolate(flat) material: u32,
    @location(5) @interpolate(flat) fade: f32,
    @location(6) @interpolate(flat) colors: vec4<u32>,
};

@vertex
fn vs_crowd(v: CrowdVertexIn, inst: CrowdInstance) -> MeshOut {
    let model = instance_matrix(inst) * skin_matrix(v, inst);
    let world = model * vec4<f32>(v.position, 1.0);
    var out: MeshOut;
    out.clip = scene.view_proj * world;
    out.world_pos = world.xyz;
    // Échelle uniforme supposée (personnages) : pas de matrice des normales à calculer.
    out.normal = (model * vec4<f32>(v.normal, 0.0)).xyz;
    out.uv = v.uv;
    out.tint = inst.tint;
    out.material = v.material;
    out.fade = inst.anim.y;
    out.colors = inst.colors;
    return out;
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

struct CrowdOut {
    @location(0) color: vec4<f32>,
    // xyz : normale monde, w : rugosité (SSAO / SSR, phase 19).
    @location(1) normal: vec4<f32>,
};

@fragment
fn fs_crowd(in: MeshOut, @builtin(front_facing) front: bool) -> CrowdOut {
    // Fondu tramé vers l'imposteur : le maillage garde les pixels au-dessus du seuil.
    if in.fade > 0.0 && dither_threshold(in.clip.xy) < in.fade {
        discard;
    }
    let material = crowd_materials[in.material];
    var albedo = material.base_color;
    // Phase 81 (Cohue) : couleur propre au personnage pour cet emplacement.
    let look = look_color(in.colors, u32(material.params.z + 0.5));
    if look.w > 0.0 {
        albedo = vec4<f32>(look.rgb, albedo.a);
    }
    var base = albedo * in.tint;
    if in.tint.a > 1.5 {
        // Couleurs de débogage (alpha 2) : la couleur du niveau remplace celle du matériau.
        base = vec4<f32>(in.tint.rgb, 1.0);
    }
    let layer = i32(material.emissive.w);
    if layer >= 0 {
        base = base * textureSample(material_textures, crowd_sampler, in.uv, layer);
    }
    let metallic = clamp(material.params.x, 0.0, 1.0);
    let roughness = clamp(material.params.y, 0.04, 1.0);

    var n = normalize(in.normal);
    if !front {
        n = -n;
    }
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
    let sky = 0.75 + 0.25 * n.y;
    let ambient_diffuse = scene.ambient.rgb * sky * base.rgb * (1.0 - metallic);
    let reflected = reflect(-v, n);
    let env = scene.ambient.rgb * (2.0 + 4.0 * max(reflected.y, 0.0));
    let ambient_specular = env * fresnel_schlick(n_dot_v, f0) * (1.0 - 0.7 * roughness);
    let color = direct + ambient_diffuse + ambient_specular + material.emissive.rgb;
    // Couleur linéaire HDR : le tone mapping est fait par le post-traitement.
    var out: CrowdOut;
    out.color = vec4<f32>(color, base.a);
    out.normal = vec4<f32>(n, roughness);
    return out;
}

struct ImpostorOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) tint: vec4<f32>,
    @location(2) @interpolate(flat) fade: f32,
    @location(3) world_pos: vec3<f32>,
    @location(4) @interpolate(flat) colors: vec4<u32>,
};

// Billboard cylindrique (tourne autour de Y) : 6 sommets générés, aucun tampon de sommets.
@vertex
fn vs_impostor(@builtin(vertex_index) index: u32, inst: CrowdInstance) -> ImpostorOut {
    let corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    );
    let corner = corners[index % 6u];
    let model = instance_matrix(inst);
    let origin = model[3].xyz;
    let axis_x = model[0].xyz;
    let axis_y = model[1].xyz;
    let axis_z = model[2].xyz;
    let scale = length(axis_y);
    var to_cam = scene.camera_pos.xyz - origin;
    to_cam.y = 0.0;
    if dot(to_cam, to_cam) < 1e-6 {
        to_cam = vec3<f32>(0.0, 0.0, 1.0);
    }
    to_cam = normalize(to_cam);
    // Angle de vue dans le repère du personnage → colonne de l'atlas.
    let local_x = dot(to_cam, normalize(axis_x));
    let local_z = dot(to_cam, normalize(axis_z));
    let cols = crowd_model.dims.z;
    let angle = atan2(local_x, local_z) / (2.0 * PI) * f32(cols);
    let col = u32(i32(round(angle)) + i32(cols) * 4) % cols;
    let right = vec3<f32>(to_cam.z, 0.0, -to_cam.x);
    let half_width = crowd_model.billboard.x * scale;
    let bottom = crowd_model.billboard.y * scale;
    let top = crowd_model.billboard.z * scale;
    let world = origin + right * mix(-half_width, half_width, corner.x)
        + vec3<f32>(0.0, mix(bottom, top, corner.y), 0.0);
    var out: ImpostorOut;
    out.clip = scene.view_proj * vec4<f32>(world, 1.0);
    let tile = vec2<f32>(1.0 / f32(cols), 1.0 / f32(crowd_model.dims.w));
    out.uv = (vec2<f32>(f32(col), f32(inst.frames.z)) + vec2<f32>(corner.x, 1.0 - corner.y)) * tile;
    out.tint = inst.tint;
    out.fade = inst.anim.y;
    out.world_pos = world;
    out.colors = inst.colors;
    return out;
}

@fragment
fn fs_impostor(in: ImpostorOut) -> @location(0) vec4<f32> {
    // L'imposteur garde les pixels sous le seuil : complémentaire du maillage.
    if in.fade < 1.0 && dither_threshold(in.clip.xy) >= in.fade {
        discard;
    }
    let texel = textureSampleLevel(impostor_atlas, crowd_sampler, in.uv, 0.0);
    if texel.a < 0.5 {
        discard;
    }
    // L'atlas est déjà éclairé (soleil par défaut) ; on module par la lumière de la scène.
    // 5,196 = longueur de la couleur du soleil par défaut (blanc × 3) utilisé pour l'atlas.
    let light = clamp(length(scene.light_color.rgb) / 5.196, 0.3, 1.5);
    let shadow = shadow_factor(in.world_pos, 1.0);
    var color = texel.rgb * in.tint.rgb;
    // Phase 81 : le masque dit quel emplacement recolorer ; l'éclairage pré-calculé est gardé
    // (luminance du pixel ramenée à celle de la couleur d'origine).
    let mask = textureSampleLevel(impostor_mask, crowd_sampler, in.uv, 0.0).rgb;
    var slot = 0u;
    if mask.r > 0.5 && mask.g > 0.5 && mask.b > 0.5 {
        slot = 4u;
    } else if mask.r > 0.5 {
        slot = 1u;
    } else if mask.g > 0.5 {
        slot = 2u;
    } else if mask.b > 0.5 {
        slot = 3u;
    }
    let look = look_color(in.colors, slot);
    if look.w > 0.0 {
        let luma = dot(texel.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
        color = look.rgb * (luma / max(crowd_model.slot_luma[slot - 1u], 0.02)) * in.tint.rgb;
    }
    if in.tint.a > 1.5 {
        color = in.tint.rgb * (0.35 + 0.8 * dot(texel.rgb, vec3<f32>(0.3, 0.5, 0.2)));
    }
    return vec4<f32>(color * light * (0.6 + 0.4 * shadow), 1.0);
}

// Sprites 2D éclairés (phase 25). Repère monde : Y vers le haut, 1 unité = 1 mètre.
//
// Chaque pixel reçoit : couleur × (ambiante + Σ lumières), où chaque lumière tient compte de
// la normal map (relief), de la distance, du cône (spot) et des ombres. Les ombres sont
// calculées en marchant de la position du pixel vers la lumière dans le masque des
// occulteurs (rendu juste avant, même caméra).

struct Params {
    view_proj: mat4x4<f32>,
    // rgb : ambiante ; w : 1 si l'éclairage est actif.
    ambient: vec4<f32>,
    // x : nombre de lumières ; y : 1 si ombres actives ; z, w : inutilisés.
    counts: vec4<f32>,
    // Matrice de couleur du joueur (daltonisme), en RGB linéaire.
    color_matrix: mat3x3<f32>,
};

struct Light {
    // xy : position ; z : hauteur ; w : portée.
    position: vec4<f32>,
    // rgb : couleur × intensité ; w : 1 si la lumière projette des ombres.
    color: vec4<f32>,
    // xy : direction du cône (unitaire) ; z : cos(demi-angle), -2 = point ; w : inutilisé.
    cone: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> lights: array<Light>;
@group(0) @binding(2) var occluder_mask: texture_2d<f32>;
@group(0) @binding(3) var mask_sampler: sampler;

@group(1) @binding(0) var color_texture: texture_2d<f32>;
@group(1) @binding(1) var normal_texture: texture_2d<f32>;
@group(1) @binding(2) var sprite_sampler: sampler;

struct VertexInput {
    @location(0) corner: vec2<f32>,
    @location(1) position: vec2<f32>,
    @location(2) size: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) rotation: vec2<f32>,
    @location(5) uv_rect: vec4<f32>,
    // x : 1 si éclairé.
    @location(6) flags: vec2<f32>,
};

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec2<f32>,
    @location(3) rotation: vec2<f32>,
    @location(4) flags: vec2<f32>,
    @location(5) flip: vec2<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    let local = (in.corner - vec2<f32>(0.5, 0.5)) * in.size;
    let c = in.rotation.x;
    let s = in.rotation.y;
    let world = in.position + vec2<f32>(local.x * c - local.y * s, local.x * s + local.y * c);
    var out: VertexOutput;
    out.clip = params.view_proj * vec4<f32>(world, 0.0, 1.0);
    let t = vec2<f32>(in.corner.x, 1.0 - in.corner.y);
    out.uv = mix(in.uv_rect.xy, in.uv_rect.zw, t);
    out.color = in.color;
    out.world = world;
    out.rotation = in.rotation;
    out.flags = in.flags;
    // Image retournée (taille négative ou UV inversés) : la normale doit suivre.
    out.flip = vec2<f32>(
        sign(in.size.x) * sign(in.uv_rect.z - in.uv_rect.x + 1e-9),
        sign(in.size.y) * sign(in.uv_rect.w - in.uv_rect.y + 1e-9),
    );
    return out;
}

fn mask_uv(world: vec2<f32>) -> vec2<f32> {
    let clip = params.view_proj * vec4<f32>(world, 0.0, 1.0);
    return vec2<f32>(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5);
}

const SHADOW_STEPS: i32 = 32;

// 1 = éclairé, 0 = dans l'ombre.
fn shadow(world: vec2<f32>, light_pos: vec2<f32>) -> f32 {
    let start = mask_uv(world);
    // Un pixel situé dans un occulteur (le mur lui-même) reste éclairé.
    if textureSampleLevel(occluder_mask, mask_sampler, start, 0.0).r > 0.5 {
        return 1.0;
    }
    let end = mask_uv(light_pos);
    var lit = 1.0;
    for (var i = 1; i < SHADOW_STEPS; i++) {
        let t = f32(i) / f32(SHADOW_STEPS);
        let uv = mix(start, end, t);
        if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
            break;
        }
        if textureSampleLevel(occluder_mask, mask_sampler, uv, 0.0).r > 0.5 {
            lit = 0.0;
            break;
        }
    }
    return lit;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let albedo = textureSample(color_texture, sprite_sampler, in.uv) * in.color;
    // Normale en espace texture (rouge = droite, vert = haut), tournée avec le sprite.
    var n_tex = textureSample(normal_texture, sprite_sampler, in.uv).xyz * 2.0 - vec3<f32>(1.0);
    // Normale compressée (BC5, ASTC, EAC) : deux canaux, bleu à 0, le troisième se recalcule.
    if n_tex.z < -0.5 {
        n_tex.z = sqrt(max(1.0 - dot(n_tex.xy, n_tex.xy), 0.0));
    }
    if params.ambient.w < 0.5 || in.flags.x < 0.5 {
        return vec4<f32>(params.color_matrix * albedo.rgb, albedo.a);
    }
    let nl = vec2<f32>(n_tex.x * in.flip.x, n_tex.y * in.flip.y);
    let c = in.rotation.x;
    let s = in.rotation.y;
    let normal = normalize(vec3<f32>(nl.x * c - nl.y * s, nl.x * s + nl.y * c, max(n_tex.z, 0.05)));

    var light_sum = params.ambient.rgb;
    let count = u32(params.counts.x);
    let shadows_on = params.counts.y > 0.5;
    for (var i = 0u; i < count; i++) {
        let light = lights[i];
        let to_light = light.position.xy - in.world;
        let dist = length(to_light);
        let radius = light.position.w;
        if dist >= radius {
            continue;
        }
        var atten = 1.0 - dist / radius;
        atten = atten * atten;
        if light.cone.z > -1.5 {
            let dir = to_light / max(dist, 1e-4);
            let cos_angle = dot(-dir, light.cone.xy);
            // Bord du cône adouci sur ~5 % du cosinus.
            atten *= smoothstep(light.cone.z, min(light.cone.z + 0.05, 1.0), cos_angle);
        }
        if atten <= 0.0 {
            continue;
        }
        let l = normalize(vec3<f32>(to_light, light.position.z));
        let n_dot_l = max(dot(normal, l), 0.0);
        var vis = 1.0;
        if shadows_on && light.color.w > 0.5 {
            vis = shadow(in.world, light.position.xy);
        }
        light_sum += light.color.rgb * atten * n_dot_l * vis;
    }
    return vec4<f32>(params.color_matrix * (albedo.rgb * light_sum), albedo.a);
}

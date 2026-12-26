// Phase 176 : grains dessinés comme des billes, avec la matière et la lumière du sol qu'ils
// quittent. Placé après `pbr.wgsl`.

struct SeenGrain {
    at: vec4<f32>,
    velocity: vec4<f32>,
    spin: array<vec4<f32>, 3>,
    lean: vec4<f32>,
    rest: vec4<f32>,
}

struct GrainLook {
    // Coin de la zone dans l'image ; rayon d'un grain (m).
    corner: vec4<f32>,
    // Place de ce coin sur les images de la matière ; mètres par image ; part de la bille dans
    // la normale (le reste suit la surface du tas).
    skin: vec4<f32>,
}

@group(2) @binding(6) var<storage, read> seen_grains: array<SeenGrain>;
@group(2) @binding(7) var<uniform> grain_look: GrainLook;

struct GrainOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) disc: vec2<f32>,
    @location(1) @interpolate(flat) middle: vec3<f32>,
    // Taille ; hasard propre au grain.
    @location(2) @interpolate(flat) own: vec2<f32>,
}

fn grain_axes(middle: vec3<f32>) -> mat3x3<f32> {
    let back = normalize(scene.camera_pos.xyz - middle);
    let side = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(back.y) > 0.99);
    let right = normalize(cross(side, back));
    return mat3x3<f32>(right, cross(back, right), back);
}

@vertex
fn vs_grain(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> GrainOut {
    let g = seen_grains[index];
    var out: GrainOut;
    if g.rest.w < 0.0 {
        out.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    // Le tirage suit le grain : son rang change à chaque rangement, pas son décalage dans la
    // cellule quand il est au repos.
    let luck = fract(sin(dot(floor(g.at.xyz * 400.0), vec3<f32>(12.9898, 78.233, 37.719))) * 43758.5453);
    out.middle = grain_look.corner.xyz + g.at.xyz;
    out.own = vec2<f32>(grain_look.corner.w * (0.85 + 0.3 * luck), luck);
    // Un grain resté longtemps immobile s'efface.
    out.own.x *= clamp((4.0 - g.rest.z) * 2.0, 0.0, 1.0);
    out.disc = vec2<f32>(f32(vertex & 1u), f32(vertex >> 1u)) * 2.0 - 1.0;
    let axes = grain_axes(out.middle);
    let place = out.middle + (axes[0] * out.disc.x + axes[1] * out.disc.y) * out.own.x;
    out.clip = scene.view_proj * vec4<f32>(place, 1.0);
    return out;
}

@fragment
fn fs_grain(in: GrainOut) -> FragmentOut {
    let far = dot(in.disc, in.disc);
    if far > 1.0 {
        discard;
    }
    let ball = grain_axes(in.middle) * vec3<f32>(in.disc, sqrt(1.0 - far));
    var v: VertexOut;
    v.clip = in.clip;
    // Relevé de 5 cm : sinon, au soleil rasant, un grain serait dans l'ombre du sol qui le porte
    // ou du bord que le jeu a abaissé pour lui.
    let point = in.middle + ball * in.own.x;
    v.world_pos = point + vec3<f32>(0.0, 0.05, 0.0);
    v.normal = normalize(mix(vec3<f32>(0.0, 1.0, 0.0), ball, grain_look.skin.w));
    v.uv = grain_look.skin.xy + (point.xz - grain_look.corner.xz) / grain_look.skin.z;
    v.tint = vec4<f32>(vec3<f32>(0.9 + 0.12 * in.own.y), 1.0);
    v.local_pos = v.world_pos;
    v.material_index = 0u;
    // Niveau de réduction fixe : d'un grain à l'autre, les dérivées ne veulent rien dire.
    let base = textureSampleLevel(base_texture, base_sampler, v.uv, 1.0);
    return shade(v, true, base, plain_detail());
}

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
    // x : 1 pour une matière qui s'éparpille (sable, neige), 0 pour une pâte.
    crumble: vec4<f32>,
}

@group(2) @binding(6) var<storage, read> seen_grains: array<SeenGrain>;
@group(2) @binding(7) var<uniform> grain_look: GrainLook;

struct GrainOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) disc: vec2<f32>,
    @location(1) @interpolate(flat) middle: vec3<f32>,
    // Taille ; hasard propre au grain ; part éparpillée.
    @location(2) @interpolate(flat) own: vec3<f32>,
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
    // Un grain calculé porte des milliers de vrais grains : seul en l'air, il se défait en une
    // pincée au lieu de rester une grosse bille.
    let loose = grain_look.crumble.x * smoothstep(1.2, 2.4, g.at.w);
    out.own = vec3<f32>(grain_look.corner.w * (0.85 + 0.3 * luck) * (1.0 + 0.8 * loose), luck, loose);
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
    var disc = in.disc;
    if in.own.z > 0.0 {
        // Une pincée : sept brins par côté, chacun à sa place, plus épars vers le bord.
        let across = (in.disc + 1.0) * 3.5;
        let cell = floor(across);
        let seed = vec3<f32>(cell, in.own.y * 97.0);
        let luck = fract(sin(vec3<f32>(
            dot(seed, vec3<f32>(12.9898, 78.233, 37.719)),
            dot(seed, vec3<f32>(39.3467, 11.135, 83.155)),
            dot(seed, vec3<f32>(73.1562, 52.235, 9.151)),
        )) * 43758.5453);
        let size = mix(0.75, 0.17, in.own.z);
        let inside = (across - cell - 0.5 - (luck.xy - 0.5) * (1.0 - 2.0 * min(size, 0.5))) / size;
        if dot(inside, inside) > 1.0 || luck.z < in.own.z * (0.35 + 0.6 * far) {
            discard;
        }
        disc = mix(in.disc, inside, in.own.z);
    }
    let round = sqrt(max(1.0 - dot(disc, disc), 0.0));
    let ball = grain_axes(in.middle) * vec3<f32>(disc, round);
    var v: VertexOut;
    v.clip = in.clip;
    // Relevé de 5 cm : sinon, au soleil rasant, un grain serait dans l'ombre du sol qui le porte
    // ou du bord que le jeu a abaissé pour lui.
    let point = in.middle + ball * in.own.x;
    v.world_pos = point + vec3<f32>(0.0, 0.05, 0.0);
    v.normal = normalize(mix(vec3<f32>(0.0, 1.0, 0.0), normalize(ball), grain_look.skin.w));
    v.uv = grain_look.skin.xy + (point.xz - grain_look.corner.xz) / grain_look.skin.z;
    v.tint = vec4<f32>(vec3<f32>(0.9 + 0.12 * in.own.y), 1.0);
    v.local_pos = v.world_pos;
    v.material_index = 0u;
    v.unseen = 1u;
    // Niveau de réduction fixe : d'un grain à l'autre, les dérivées ne veulent rien dire.
    let base = textureSampleLevel(base_texture, base_sampler, v.uv, 1.0);
    return shade(v, true, base, plain_detail());
}

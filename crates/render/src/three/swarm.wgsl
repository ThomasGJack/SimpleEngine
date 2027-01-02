// Nuées et bancs (phase 199) : toute une espèce en un seul dessin. Ajouté à la suite de `pbr.wgsl` :
// mêmes ombres reçues, mêmes lumières et même éclairage indirect que les objets.
//
// Un individu, c'est une place, une direction et un moment de son battement. La carte graphique
// l'oriente et mélange les deux poses qui encadrent ce moment.

struct SwarmPoint {
    // w : rugosité.
    position: vec4<f32>,
    // w : part de métal.
    normal: vec4<f32>,
    color: vec4<f32>,
};

@group(1) @binding(0) var<storage, read> swarm_points: array<SwarmPoint>;
// Par espèce : premier point, points d'une pose, poses.
@group(1) @binding(1) var<uniform> swarm_kinds: array<vec4<u32>, 8>;

struct SwarmOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // w : rugosité.
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) metallic: f32,
};

@vertex
fn vs_swarm(
    @builtin(vertex_index) index: u32,
    @location(0) place: vec3<f32>,
    @location(1) beat: f32,
    @location(2) ahead: vec3<f32>,
    @location(3) kind: u32,
) -> SwarmOut {
    let k = swarm_kinds[kind];
    let moment = fract(beat) * f32(k.z);
    let pose = min(u32(moment), k.z - 1u);
    let this_pose = swarm_points[k.x + pose * k.y + index];
    let next_pose = swarm_points[k.x + ((pose + 1u) % k.z) * k.y + index];
    let part = moment - f32(pose);
    // Repère d'un corps qui avance vers `ahead`, tête vers -Z.
    let back = -ahead;
    let side = vec3<f32>(back.z, 0.0, -back.x);
    let flat_way = dot(side, side);
    var right = vec3<f32>(1.0, 0.0, 0.0);
    if flat_way > 1e-8 {
        right = side * inverseSqrt(flat_way);
    }
    let turn = mat3x3<f32>(right, cross(back, right), back);
    var out: SwarmOut;
    out.world_pos = place + turn * mix(this_pose.position.xyz, next_pose.position.xyz, part);
    out.clip = scene.view_proj * vec4<f32>(out.world_pos, 1.0);
    out.normal = turn * mix(this_pose.normal.xyz, next_pose.normal.xyz, part);
    out.color = vec4<f32>(this_pose.color.rgb, this_pose.position.w);
    out.metallic = this_pose.normal.w;
    return out;
}

@fragment
fn fs_swarm(in: SwarmOut, @builtin(front_facing) front: bool) -> FragmentOut {
    // Dérivées prises avant tout branchement, comme l'exigent les navigateurs.
    let footprint = mat2x3<f32>(dpdx(in.world_pos), dpdy(in.world_pos));
    let base = in.color.rgb;
    let roughness = clamp(in.color.w, 0.04, 1.0);
    let n = normalize(select(-in.normal, in.normal, front));
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let m = brdf_view(base, in.metallic, roughness, dot(n, v));
    let clustered = myriade_active();
    var direct = vec3<f32>(0.0);
    if clustered {
        direct = myriade_shade(in.clip.xy, in.world_pos, n, v, m, false);
    }
    let l = normalize(-scene.light_dir.xyz);
    let sun = brdf_eval(m, n, v, l);
    var shadow = vec3<f32>(0.0);
    if dot(n, l) > 0.0 {
        shadow = sun_shadow_over(in.world_pos, n, dot(n, l), in.clip.xy, footprint)
            * cloud_shadow(in.world_pos);
    }
    let sunlight = (sun.diffuse + sun.specular) * scene.light_color.rgb * shadow;
    direct += sunlight;
    direct += mapped_point_lights(in.world_pos, n, v, m, clustered, direct);
    let indirect = indirect_light(in.world_pos, n, v, m, base, in.metallic, roughness);
    return scene_out_lit(direct, sunlight, 1.0, n, m, indirect, 1.0);
}

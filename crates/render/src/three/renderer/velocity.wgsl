// Vitesse des objets (phase 124) : pour chaque pixel d'un objet qui bouge, l'écart (en UV)
// entre l'endroit où la caméra seule le placerait à l'image précédente et celui où il était
// vraiment, et en z l'écart de profondeur (m). Zéro partout ailleurs : le décor suit la caméra, par reprojection.

struct Params {
    // Projection : x = P[2][2], y = P[3][2], z : 1 = perspective.
    proj: vec4<f32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var<storage, read> joints: array<mat4x4<f32>>;
@group(0) @binding(2) var depth_tex: texture_2d<f32>;
// Os de la scène, où se trouvent les peaux déjà calculées (`FLESH_READY`).
@group(0) @binding(3) var<storage, read> solved: array<mat4x4<f32>>;

struct Instance {
    // Modèle → écran de cette image, gigue comprise.
    @location(3) raster_0: vec4<f32>,
    @location(4) raster_1: vec4<f32>,
    @location(5) raster_2: vec4<f32>,
    @location(6) raster_3: vec4<f32>,
    // Placement actuel vu par la caméra précédente.
    @location(7) still_0: vec4<f32>,
    @location(8) still_1: vec4<f32>,
    @location(9) still_2: vec4<f32>,
    @location(10) still_3: vec4<f32>,
    // Placement précédent vu par la caméra précédente.
    @location(11) past_0: vec4<f32>,
    @location(12) past_1: vec4<f32>,
    @location(13) past_2: vec4<f32>,
    @location(14) past_3: vec4<f32>,
    // Os (maillages) : x = premier os actuel, y = premier os précédent,
    // z et w = leur chair (0 = aucune).
    @location(15) joint_info: vec4<u32>,
};

struct BoxShape {
    // Boîte dans l'espace du modèle, et caméra (`eye`) dans ce même espace.
    @location(0) lo: vec4<f32>,
    @location(1) hi: vec4<f32>,
    @location(2) eye: vec4<f32>,
};

struct Out {
    @builtin(position) clip: vec4<f32>,
    @location(0) still: vec3<f32>,
    @location(1) past: vec3<f32>,
    @location(2) distance: f32,
};

struct BoxOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec3<f32>,
    @location(1) distance: f32,
    @location(2) @interpolate(flat) instance: u32,
    @location(3) @interpolate(flat) lo: vec3<f32>,
    @location(4) @interpolate(flat) hi: vec3<f32>,
    @location(5) @interpolate(flat) eye: vec3<f32>,
};

// Éloignement de la caméra (m) d'une profondeur NDC.
fn distance_of(depth: f32) -> f32 {
    if params.proj.z > 0.5 {
        return params.proj.y / (depth + params.proj.x);
    }
    return (depth - params.proj.y) / -params.proj.x;
}

fn scene_distance(pixel: vec4<f32>) -> f32 {
    return distance_of(textureLoad(depth_tex, vec2<i32>(pixel.xy), 0).r);
}

fn displacement(still: vec3<f32>, past: vec3<f32>) -> vec4<f32> {
    if still.z <= 1e-4 || past.z <= 1e-4 {
        return vec4<f32>(0.0);
    }
    let d = still.xy / still.z - past.xy / past.z;
    return vec4<f32>(d.x * 0.5, -d.y * 0.5, still.z - past.z, 0.0);
}

fn transform(in: Instance, now: vec4<f32>, before: vec4<f32>) -> Out {
    let raster = mat4x4<f32>(in.raster_0, in.raster_1, in.raster_2, in.raster_3);
    let still = mat4x4<f32>(in.still_0, in.still_1, in.still_2, in.still_3) * now;
    let past = mat4x4<f32>(in.past_0, in.past_1, in.past_2, in.past_3) * before;
    var out: Out;
    out.clip = raster * now;
    out.still = still.xyw;
    out.past = past.xyw;
    out.distance = distance_of(out.clip.z / out.clip.w);
    if params.proj.z > 0.5 {
        out.distance = out.clip.w;
    }
    return out;
}

@vertex
fn vs_rigid(@location(0) position: vec3<f32>, in: Instance) -> Out {
    let p = vec4<f32>(position, 1.0);
    return transform(in, p, p);
}

fn skin(base: u32, packed: vec4<u32>, weights: vec4<f32>) -> mat4x4<f32> {
    let ids = flesh_bones(packed);
    return joints[base + ids.x] * weights.x
        + joints[base + ids.y] * weights.y
        + joints[base + ids.z] * weights.z
        + joints[base + ids.w] * weights.w;
}

//#flesh

fn fleshed(start: u32, base: u32, position: vec3<f32>, ids: vec4<u32>, weights: vec4<f32>) -> vec4<f32> {
    if (start & FLESH_READY) != 0u {
        let at = (start & ~FLESH_MARKS) + flesh_number(ids);
        return vec4<f32>(solved[at / 4u][at % 4u].xyz, 1.0);
    }
    let p = (skin(base, ids, weights) * vec4<f32>(position, 1.0)).xyz;
    let up = vec3<f32>(0.0, 1.0, 0.0);
    return vec4<f32>(flesh(start, base, position, up, ids, weights, p, up).position, 1.0);
}

@vertex
fn vs_skinned(
    @location(0) position: vec3<f32>,
    @location(1) ids: vec4<u32>,
    @location(2) weights: vec4<f32>,
    in: Instance,
) -> Out {
    return transform(
        in,
        fleshed(in.joint_info.z, in.joint_info.x, position, ids, weights),
        fleshed(in.joint_info.w, in.joint_info.y, position, ids, weights),
    );
}

// Seule la surface visible compte : la profondeur est comparée à celle de la scène, avec une
// marge pour le niveau de détail, les visages déformés et le tissu simulé.
@fragment
fn fs_mesh(in: Out) -> @location(0) vec4<f32> {
    if abs(scene_distance(in.clip) - in.distance) > 0.01 + 0.004 * in.distance {
        discard;
    }
    return displacement(in.still, in.past);
}

struct Motion {
    raster: mat4x4<f32>,
    still: mat4x4<f32>,
    past: mat4x4<f32>,
    joint_info: vec4<u32>,
};

@group(1) @binding(0) var<storage, read> motions: array<Motion>;

// Personnages de foule et objets animés lointains : une boîte par objet. Le point de la scène
// vu par chaque pixel suit le mouvement d'ensemble de la boîte qui le contient.
@vertex
fn vs_box(
    @builtin(vertex_index) vertex: u32,
    @builtin(instance_index) index: u32,
    shape: BoxShape,
) -> BoxOut {
    var corners = array<u32, 36>(
        0u, 1u, 3u, 0u, 3u, 2u, 4u, 6u, 7u, 4u, 7u, 5u,
        0u, 4u, 5u, 0u, 5u, 1u, 2u, 3u, 7u, 2u, 7u, 6u,
        0u, 2u, 6u, 0u, 6u, 4u, 1u, 5u, 7u, 1u, 7u, 3u,
    );
    let c = corners[vertex];
    let side = vec3<f32>(f32(c & 1u), f32((c >> 1u) & 1u), f32(c >> 2u));
    var out: BoxOut;
    out.local = mix(shape.lo.xyz, shape.hi.xyz, side);
    out.clip = motions[index].raster * vec4<f32>(out.local, 1.0);
    out.distance = out.clip.w;
    out.instance = index;
    out.lo = shape.lo.xyz;
    out.hi = shape.hi.xyz;
    out.eye = shape.eye.xyz;
    return out;
}

@fragment
fn fs_box(in: BoxOut) -> @location(0) vec4<f32> {
    let ratio = scene_distance(in.clip) / max(in.distance, 1e-4);
    let p = in.eye + (in.local - in.eye) * ratio;
    if any(p < in.lo) || any(p > in.hi) {
        discard;
    }
    let still = motions[in.instance].still * vec4<f32>(p, 1.0);
    let past = motions[in.instance].past * vec4<f32>(p, 1.0);
    return displacement(still.xyw, past.xyw);
}

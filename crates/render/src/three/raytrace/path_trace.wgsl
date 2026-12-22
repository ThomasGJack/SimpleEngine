// Phase 24 : path tracing des captures (requêtes de rayons + sommets du triangle touché).
// Diffus (Lambert), soleil avec ombre, ciel en dégradé, N rebonds, M échantillons par pixel.
enable wgpu_ray_query;
enable wgpu_ray_query_vertex_return;

struct Params {
    inv_view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    // xyz : direction de propagation de la lumière du soleil.
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // Couleur du ciel au zénith (rgb) ; w : force de l'ambiance.
    sky: vec4<f32>,
    // échantillons, rebonds, largeur, hauteur.
    opts: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(0) @binding(1) var tlas: acceleration_structure<vertex_return>;
@group(0) @binding(4) var tlas_moving: acceleration_structure<vertex_return>;
@group(0) @binding(2) var<storage, read> colors: array<vec4<f32>>;
@group(0) @binding(3) var out_tex: texture_storage_2d<rgba16float, write>;

var<private> seed: u32;

fn rand() -> f32 {
    // PCG.
    seed = seed * 747796405u + 2891336453u;
    var w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    w = (w >> 22u) ^ w;
    return f32(w) / 4294967295.0;
}

struct Hit {
    found: bool,
    t: f32,
    normal: vec3<f32>,
    color: vec3<f32>,
};

fn trace_static(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    var out: Hit;
    out.found = false;
    var rq: ray_query<vertex_return>;
    rayQueryInitialize(&rq, tlas, RayDesc(0u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    let v = getCommittedHitVertexPositions(&rq);
    let n_obj = cross(v[1] - v[0], v[2] - v[0]);
    var n = normalize(h.object_to_world * vec4<f32>(n_obj, 0.0));
    if dot(n, dir) > 0.0 {
        n = -n;
    }
    out.found = true;
    out.t = h.t;
    out.normal = n;
    out.color = colors[h.instance_custom_data].rgb;
    return out;
}

fn trace_moving(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    var out: Hit;
    out.found = false;
    var rq: ray_query<vertex_return>;
    rayQueryInitialize(&rq, tlas_moving, RayDesc(0u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    let v = getCommittedHitVertexPositions(&rq);
    let n_obj = cross(v[1] - v[0], v[2] - v[0]);
    var n = normalize(h.object_to_world * vec4<f32>(n_obj, 0.0));
    if dot(n, dir) > 0.0 {
        n = -n;
    }
    out.found = true;
    out.t = h.t;
    out.normal = n;
    out.color = colors[h.instance_custom_data].rgb;
    return out;
}

// Point touché le plus proche, décor immobile et objets qui bougent confondus.
fn trace(origin: vec3<f32>, dir: vec3<f32>) -> Hit {
    let still = trace_static(origin, dir, 100000.0);
    let moving = trace_moving(origin, dir, max(select(100000.0, still.t, still.found), 0.002));
    if moving.found && (!still.found || moving.t < still.t) {
        return moving;
    }
    return still;
}

fn occluded(origin: vec3<f32>, dir: vec3<f32>) -> bool {
    var rq: ray_query<vertex_return>;
    rayQueryInitialize(&rq, tlas, RayDesc(4u, 0xFFu, 0.001, 100000.0, origin, dir));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return true;
    }
    var moving: ray_query<vertex_return>;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(4u, 0xFFu, 0.001, 100000.0, origin, dir));
    rayQueryProceed(&moving);
    return rayQueryGetCommittedIntersection(&moving).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn sky(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    let horizon = vec3<f32>(0.75, 0.8, 0.85);
    return mix(horizon, params.sky.rgb, up) * params.sky.w;
}

fn cosine_dir(n: vec3<f32>) -> vec3<f32> {
    let r1 = rand();
    let r2 = rand();
    let phi = 6.2831853 * r1;
    let r = sqrt(r2);
    let local = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(1.0 - r2));
    let t = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let b1 = normalize(cross(n, t));
    let b2 = cross(n, b1);
    return normalize(local.x * b1 + local.y * b2 + local.z * n);
}

@compute @workgroup_size(8, 8)
fn cs_trace(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.opts.zw;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    seed = id.x * 1973u + id.y * 9277u + 26699u;
    let to_light = -normalize(params.sun_dir.xyz);
    var total = vec3<f32>(0.0);
    let samples = max(params.opts.x, 1u);
    for (var s = 0u; s < samples; s++) {
        let jitter = vec2<f32>(rand(), rand());
        let uv = (vec2<f32>(id.xy) + jitter) / vec2<f32>(size);
        let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
        let far = params.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
        var dir = normalize(far.xyz / far.w - params.camera.xyz);
        var origin = params.camera.xyz;
        var throughput = vec3<f32>(1.0);
        var radiance = vec3<f32>(0.0);
        for (var b = 0u; b <= params.opts.y; b++) {
            let hit = trace(origin, dir);
            if !hit.found {
                radiance += throughput * sky(dir);
                break;
            }
            let p = origin + dir * hit.t + hit.normal * 0.002;
            let n_dot_l = dot(hit.normal, to_light);
            if n_dot_l > 0.0 && !occluded(p, to_light) {
                radiance += throughput * hit.color * params.sun_color.rgb * (n_dot_l / 3.14159265);
            }
            throughput *= hit.color;
            origin = p;
            dir = cosine_dir(hit.normal);
        }
        total += radiance;
    }
    let color = total / f32(samples);
    textureStore(out_tex, vec2<i32>(id.xy), vec4<f32>(color, 1.0));
}

// Phase 104 — Rayons : reflets et occlusion ambiante ray tracés depuis le G-buffer
// (profondeur + normales/rugosité de la scène tramée), et path tracing temps réel.
// Requêtes de rayons wgpu : marche sur tout GPU qui annonce le ray tracing matériel.
enable wgpu_ray_query;
//#vertex_return_enable

struct Params {
    inv_view_proj: mat4x4<f32>,
    view_proj: mat4x4<f32>,
    camera: vec4<f32>,
    // xyz : direction de propagation de la lumière du soleil ; w : 1 si soleil actif.
    sun_dir: vec4<f32>,
    sun_color: vec4<f32>,
    // Couleur du ciel au zénith (rgb) ; w : force de l'ambiance.
    sky: vec4<f32>,
    // Taille de la sortie (l, h), numéro d'image, drapeaux (1 reflets, 2 AO, 4 mi-résolution).
    opts: vec4<u32>,
    // x : portée AO (m), y : rugosité max des reflets, z : rayons AO, w : rebonds (path).
    tune: vec4<f32>,
    // Taille du G-buffer (l, h), échantillons déjà accumulés (path), rayons par pixel
    // multipliés (captures : image unique, sans historique).
    full: vec4<u32>,
};

@group(0) @binding(0) var<uniform> params: Params;
//#tlas_binding
@group(0) @binding(2) var<storage, read> colors: array<vec4<f32>>;
@group(0) @binding(3) var depth_tex: texture_2d<f32>;
@group(0) @binding(4) var normal_tex: texture_2d<f32>;
@group(0) @binding(5) var hdr_tex: texture_2d<f32>;
@group(0) @binding(6) var refl_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(7) var ao_out: texture_storage_2d<rgba16float, write>;
@group(0) @binding(8) var accum_in: texture_2d<f32>;
@group(0) @binding(9) var accum_out: texture_storage_2d<rgba32float, write>;

var<private> seed: u32;

fn rand() -> f32 {
    // PCG.
    seed = seed * 747796405u + 2891336453u;
    var w = ((seed >> ((seed >> 28u) + 4u)) ^ seed) * 277803737u;
    w = (w >> 22u) ^ w;
    return f32(w) / 4294967295.0;
}

fn init_seed(p: vec2<u32>, salt: u32) {
    seed = (p.x * 1973u + p.y * 9277u + params.opts.z * 26699u + salt) | 1u;
    // Deux tours pour décorréler les pixels voisins.
    rand();
    rand();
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
    var rq: RAY_QUERY_TYPE;
    rayQueryInitialize(&rq, tlas, RayDesc(1u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    out.found = true;
    out.t = h.t;
    // Normale géométrique du triangle touché (sommets lus si le GPU le permet).
    //#hit_normal
    out.color = colors[h.instance_custom_data].rgb;
    return out;
}

fn trace_moving(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    var out: Hit;
    out.found = false;
    var rq: RAY_QUERY_TYPE;
    rayQueryInitialize(&rq, tlas_moving, RayDesc(1u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    let h = rayQueryGetCommittedIntersection(&rq);
    if h.kind == RAY_QUERY_INTERSECTION_NONE {
        return out;
    }
    out.found = true;
    out.t = h.t;
    // Normale géométrique du triangle touché (sommets lus si le GPU le permet).
    //#hit_normal
    out.color = colors[h.instance_custom_data].rgb;
    return out;
}

// Point touché le plus proche, décor immobile et objets qui bougent confondus.
fn trace(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> Hit {
    let still = trace_static(origin, dir, t_max);
    let moving = trace_moving(origin, dir, max(select(t_max, still.t, still.found), 0.002));
    if moving.found && (!still.found || moving.t < still.t) {
        return moving;
    }
    return still;
}

fn occluded(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> bool {
    var rq: RAY_QUERY_TYPE;
    // 1 opaque | 4 arrêt au premier obstacle.
    rayQueryInitialize(&rq, tlas, RayDesc(5u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return true;
    }
    var moving: RAY_QUERY_TYPE;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(5u, 0xFFu, 0.001, t_max, origin, dir));
    rayQueryProceed(&moving);
    return rayQueryGetCommittedIntersection(&moving).kind != RAY_QUERY_INTERSECTION_NONE;
}

fn sky(dir: vec3<f32>) -> vec3<f32> {
    let up = clamp(dir.y * 0.5 + 0.5, 0.0, 1.0);
    let horizon = vec3<f32>(0.75, 0.8, 0.85);
    return mix(horizon, params.sky.rgb, up) * params.sky.w;
}

fn basis(n: vec3<f32>) -> mat3x3<f32> {
    let t = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(n.x) > 0.9);
    let b1 = normalize(cross(n, t));
    let b2 = cross(n, b1);
    return mat3x3<f32>(b1, b2, n);
}

fn cosine_dir(n: vec3<f32>) -> vec3<f32> {
    let r1 = rand();
    let r2 = rand();
    let phi = 6.2831853 * r1;
    let r = sqrt(r2);
    let local = vec3<f32>(r * cos(phi), r * sin(phi), sqrt(1.0 - r2));
    return normalize(basis(n) * local);
}

// Direction de reflet tirée dans le lobe GGX autour de la direction miroir.
fn glossy_dir(r: vec3<f32>, n: vec3<f32>, roughness: f32) -> vec3<f32> {
    let a = roughness * roughness;
    let r1 = rand();
    let r2 = rand();
    let phi = 6.2831853 * r1;
    let cos_t = sqrt((1.0 - r2) / (1.0 + (a * a - 1.0) * r2));
    let sin_t = sqrt(max(0.0, 1.0 - cos_t * cos_t));
    let local = vec3<f32>(sin_t * cos(phi), sin_t * sin(phi), cos_t);
    var d = normalize(basis(r) * local);
    // Jamais sous la surface.
    if dot(d, n) < 0.02 {
        d = r;
    }
    return d;
}

fn world_at(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let w = params.inv_view_proj * ndc;
    return w.xyz / w.w;
}

// Lumière directe (soleil ombré) + ciel sur une surface touchée hors écran.
fn shade(p: vec3<f32>, n: vec3<f32>, albedo: vec3<f32>) -> vec3<f32> {
    var c = albedo * sky(n) * 0.5;
    if params.sun_dir.w > 0.5 {
        let to_light = -normalize(params.sun_dir.xyz);
        let n_dot_l = dot(n, to_light);
        if n_dot_l > 0.0 && !occluded(p + n * 0.01, to_light, 2000.0) {
            c += albedo * params.sun_color.rgb * (n_dot_l / 3.14159265);
        }
    }
    return c;
}

// Pixel du G-buffer lu pour un pixel de sortie (coin du bloc 2×2 à mi-résolution).
fn source_pixel(id: vec2<u32>) -> vec2<u32> {
    let scale = select(1u, 2u, (params.opts.w & 4u) != 0u);
    return min(id * scale, params.full.xy - vec2<u32>(1u));
}

@compute @workgroup_size(8, 8)
fn cs_hybrid(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.opts.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let src = source_pixel(id.xy);
    let depth = textureLoad(depth_tex, vec2<i32>(src), 0).r;
    if depth >= 1.0 {
        textureStore(refl_out, vec2<i32>(id.xy), vec4<f32>(0.0));
        textureStore(ao_out, vec2<i32>(id.xy), vec4<f32>(1.0));
        return;
    }
    init_seed(id.xy, 17u);
    let full = vec2<f32>(params.full.xy);
    let uv = (vec2<f32>(src) + 0.5) / full;
    let p = world_at(uv, depth);
    let nr = textureLoad(normal_tex, vec2<i32>(src), 0);
    let n = normalize(nr.xyz);
    let roughness = nr.w;
    let to_cam = params.camera.xyz - p;
    let dist = length(to_cam);
    let v = to_cam / max(dist, 1e-4);
    // Départ décollé selon la distance (précision de la profondeur).
    let origin = p + n * (0.01 + dist * 0.0015);

    // Occlusion ambiante : rayons cosinus courts, arrêt au premier obstacle.
    if (params.opts.w & 2u) != 0u {
        let count = max(u32(params.tune.z), 1u) * max(params.full.w, 1u);
        var open = 0.0;
        for (var i = 0u; i < count; i++) {
            let d = cosine_dir(n);
            // Rayon de longueur variable : obstacle proche = plus sombre.
            let reach = params.tune.x * (0.35 + 0.65 * rand());
            if !occluded(origin, d, reach) {
                open += 1.0;
            }
        }
        textureStore(ao_out, vec2<i32>(id.xy), vec4<f32>(open / f32(count)));
    }

    // Reflets : un rayon dans le lobe GGX ; couleur relue à l'écran si visible, sinon
    // éclairage direct de la surface touchée. Alpha = part touchée (prémultipliée).
    if (params.opts.w & 1u) != 0u {
        var out = vec4<f32>(0.0);
        let max_rough = params.tune.y;
        if roughness <= max_rough {
            let r = reflect(-v, n);
            let rays = max(params.full.w, 1u);
            // Lissage doux de la rugosité vers la limite : pas de cassure nette.
            let fade = 1.0 - smoothstep(max_rough * 0.75, max_rough, roughness);
            for (var k = 0u; k < rays; k++) {
                let d = glossy_dir(r, n, roughness);
                let hit = trace(origin, d, 1000.0);
                if !hit.found {
                    continue;
                }
                let hp = origin + d * hit.t;
                var radiance = vec3<f32>(0.0);
                var on_screen = false;
                let clip = params.view_proj * vec4<f32>(hp, 1.0);
                if clip.w > 0.0 {
                    let ndc = clip.xyz / clip.w;
                    let suv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
                    if all(suv > vec2<f32>(0.0)) && all(suv < vec2<f32>(1.0)) {
                        let sp = vec2<i32>(suv * full);
                        let sd = textureLoad(depth_tex, sp, 0).r;
                        let seen = world_at(suv, sd);
                        // Le point touché est bien celui que la caméra voit (pas caché).
                        if sd < 1.0 && distance(seen, hp) < 0.05 + 0.02 * hit.t {
                            radiance = textureLoad(hdr_tex, sp, 0).rgb;
                            on_screen = true;
                        }
                    }
                }
                if !on_screen {
                    radiance = shade(hp + hit.normal * 0.01, hit.normal, hit.color);
                }
                out += vec4<f32>(min(radiance, vec3<f32>(64.0)) * fade, fade);
            }
            out /= f32(rays);
        }
        textureStore(refl_out, vec2<i32>(id.xy), out);
    }
}

// Path tracing temps réel : un échantillon par pixel et par image, accumulé tant que la
// vue ne change pas (`full.z` = échantillons déjà dans `accum_in`).
@compute @workgroup_size(8, 8)
fn cs_path(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = params.opts.xy;
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    init_seed(id.xy, params.full.z * 7919u);
    let to_light = -normalize(params.sun_dir.xyz);
    let spp = max(params.full.w, 1u);
    var total = vec3<f32>(0.0);
    for (var s = 0u; s < spp; s++) {
    let jitter = vec2<f32>(rand(), rand());
    let uv = (vec2<f32>(id.xy) + jitter) / vec2<f32>(size);
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let far = params.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    var dir = normalize(far.xyz / far.w - params.camera.xyz);
    var origin = params.camera.xyz;
    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    let bounces = u32(params.tune.w);
    for (var b = 0u; b <= bounces; b++) {
        let hit = trace(origin, dir, 100000.0);
        if !hit.found {
            radiance += throughput * sky(dir);
            break;
        }
        let p = origin + dir * hit.t + hit.normal * 0.002;
        let n_dot_l = dot(hit.normal, to_light);
        if params.sun_dir.w > 0.5 && n_dot_l > 0.0 && !occluded(p, to_light, 100000.0) {
            radiance += throughput * hit.color * params.sun_color.rgb * (n_dot_l / 3.14159265);
        }
        throughput *= hit.color;
        // Roulette russe après deux rebonds.
        if b >= 2u {
            let keep = clamp(max(throughput.r, max(throughput.g, throughput.b)), 0.05, 1.0);
            if rand() > keep {
                break;
            }
            throughput /= keep;
        }
        origin = p;
        dir = cosine_dir(hit.normal);
    }
    total += min(radiance, vec3<f32>(64.0));
    }
    let n = f32(params.full.z);
    let m = f32(spp);
    let prev = textureLoad(accum_in, vec2<i32>(id.xy), 0);
    let acc = select((prev.rgb * n + total) / (n + m), total / m, params.full.z == 0u);
    textureStore(accum_out, vec2<i32>(id.xy), vec4<f32>(acc, 1.0));
}

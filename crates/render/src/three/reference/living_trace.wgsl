// Phase 193 — peau, yeux et cheveux dans l'image de référence. Les surfaces et les lois sont celles
// du temps réel (`living.wgsl`) ; ce que le temps réel approche est ici suivi sans raccourci : la
// lumière sous la peau par une marche au hasard dans le maillage, la chevelure cheveu par cheveu.

var<private> living_at: u32;

fn living_row(row: u32) -> vec4<f32> {
    return lights[living_at + row];
}

// Cheveu sur lequel se trouve le chemin.
var<private> on_fiber: bool;
var<private> fiber: Fiber;
var<private> fiber_x: vec3<f32>;
var<private> fiber_y: vec3<f32>;
var<private> fiber_z: vec3<f32>;
var<private> fiber_h: f32;
// Vrai quand la lumière ressort de sous la surface : aucun reflet à compter.
var<private> matte: bool;

fn living_surface(p: ptr<function, Point>, index: u32, triangle: u32, bary: vec2<f32>, local: vec3<f32>, uv: vec2<f32>, dir: vec3<f32>) {
    let mesh = instances[index].mesh;
    let block = instances[index].texture.w;
    let r0 = instances[index].rows[0].xyz;
    let r1 = instances[index].rows[1].xyz;
    let r2 = instances[index].rows[2].xyz;
    living_at = u32(instances[index].params.z);
    (*p).nature = u32(instances[index].params.w + 0.5);
    (*p).alpha = 1.0;
    (*p).opacity = 1.0;
    (*p).ior = 1.5;
    (*p).inner = (*p).normal;
    var uv1 = vec2<f32>(0.0);
    var t = vec3<f32>(1.0, 0.0, 0.0);
    if block > 0u {
        let da = load_detail(mesh, block, triangle * 3u);
        let db = load_detail(mesh, block, triangle * 3u + 1u);
        let dc = load_detail(mesh, block, triangle * 3u + 2u);
        let w = 1.0 - bary.x - bary.y;
        uv1 = da.uv * w + db.uv * bary.x + dc.uv * bary.y;
        t = da.tangent.xyz * w + db.tangent.xyz * bary.x + dc.tangent.xyz * bary.y;
    }
    let tangent = vec3<f32>(dot(r0, t), dot(r1, t), dot(r2, t));
    // Le détail plus petit qu'un pixel est rendu par le nombre de tirages, pas par une moyenne.
    let fine = 1e-6;
    var s: Living;
    switch (*p).nature {
        case LIVING_HAIR: {
            (*p).dark = clamp(uv1.y, 0.0, 1.0);
            (*p).base = living_row(6u).rgb;
            (*p).roughness = 0.45;
            (*p).fiber = normalize(tangent);
            (*p).across = clamp(uv.x, -0.98, 0.98);
            return;
        }
        case LIVING_EYE: {
            s = living_eye(uv, uv1.x > 0.5, uv1.y, (*p).normal, tangent, -dir, fine);
        }
        case LIVING_TEETH: {
            s = living_teeth(local, uv.x, fine);
            s.normal = (*p).normal;
            s.inner = (*p).normal;
        }
        default: {
            let tint = (instances[index].base_color * instances[index].tint).rgb;
            var slope = vec3<f32>(0.0);
            s = living_skin(tint, vec4<f32>(uv, uv1), local, fine, &slope);
            let a = load_vertex(mesh, triangle * 3u).position;
            let e1 = load_vertex(mesh, triangle * 3u + 1u).position - a;
            let e2 = load_vertex(mesh, triangle * 3u + 2u).position - a;
            let w1 = vec3<f32>(dot(r0, e1), dot(r1, e1), dot(r2, e1));
            let w2 = vec3<f32>(dot(r0, e2), dot(r1, e2), dot(r2, e2));
            s.inner = (*p).normal;
            s.normal = living_bump((*p).normal, slope, w1, w2, e1, e2);
        }
    }
    (*p).base = s.color;
    (*p).normal = s.normal;
    (*p).inner = s.inner;
    (*p).roughness = max(s.roughness, BRDF_MIN_ROUGHNESS);
    (*p).f0 = s.f0;
    (*p).deep = s.deep > 0.5;
    if s.film > 0.0 {
        (*p).coat = s.film;
        (*p).coat_roughness = max(s.film_roughness, BRDF_MIN_ROUGHNESS);
        (*p).smooth_normal = s.normal;
    }
}

// Ce que le chemin suit au point `s` : le reflet seul (couleur nulle), ou la lumière ressortie.
fn living_part(s: Point, v: vec3<f32>) -> BrdfView {
    if s.f0 >= 0.0 {
        var m = living_view(vec3<f32>(0.0), s.f0, s.roughness, dot(s.normal, v));
        m.diffuse_albedo = vec3<f32>(0.0);
        return m;
    }
    var m = living_view(vec3<f32>(1.0), 0.0, s.roughness, 1.0);
    m.diffuse = vec3<f32>(1.0);
    m.diffuse_albedo = vec3<f32>(1.0);
    m.diffuse_scale = 1.0 / PI;
    m.specular_albedo = vec3<f32>(0.0);
    return m;
}

// --- Sous la peau -------------------------------------------------------------------------------

const WALK_STEPS: u32 = 512u;

fn skin_leave(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    let size = max(abs(p.x), max(abs(p.y), abs(p.z)));
    return p + n * (2e-6 + size * 1e-6);
}

// Marche au hasard dans la peau à partir de `s`, jusqu'au point où elle ressort : `s` y est déplacé.
// Rend la part de lumière gardée. Une longueur de parcours par couleur : la couleur du pas est tirée
// au sort et les trois sont réunies par pondération.
fn skin_walk(s: ptr<function, Point>) -> vec3<f32> {
    let alpha = living_single_albedo((*s).base);
    let sigma = 1.0 / (living_row(0u).rgb * living_free_path(alpha));
    // Un dixième de millimètre, le décalage habituel, compterait déjà dans la peau.
    var origin = skin_leave((*s).position, -(*s).geometric);
    var dir = cosine_direction(-(*s).geometric, vec2<f32>(rand(), rand()));
    // Au départ, chaque couleur compte pour ce que la peau en renvoie.
    let first_weight = max((*s).base, vec3<f32>(1e-3));
    var weight = first_weight;
    for (var step = 0u; step < WALK_STEPS; step++) {
        // La couleur qui porte encore le plus de lumière est choisie plus souvent.
        let chance = weight / (weight.r + weight.g + weight.b);
        let pick = rand();
        let color = select(select(2u, 1u, pick < chance.r + chance.g), 0u, pick < chance.r);
        var left = -log(max(1.0 - rand(), 1e-9)) / sigma[color];
        var gone = 0.0;
        var out = false;
        // Ce qui n'est pas de la peau (œil, dents, vêtement) ne compte pas dans la chair.
        for (var skip = 0u; skip < 8u; skip++) {
            let hit = trace_ray(origin, dir, left, MASK_ALL);
            if !hit.found {
                break;
            }
            origin += dir * hit.t;
            gone += hit.t;
            left -= hit.t;
            if instances[hit.instance].params.w == f32(LIVING_SKIN) && skin_exit(s, hit, dir) {
                out = true;
                break;
            }
            let past = skin_leave(origin, dir) - origin;
            let ahead = length(past);
            origin += past;
            gone += ahead;
            left = max(left - ahead, 1e-7);
        }
        if out {
            let kept = exp(-sigma * gone);
            return weight / first_weight * kept / max(dot(kept, chance), 1e-20);
        }
        origin += dir * left;
        gone += left;
        let met = sigma * exp(-sigma * gone);
        weight *= alpha * met / max(dot(met, chance), 1e-20);
        if step > 6u {
            let kept = weight / first_weight;
            let keep = clamp(max(kept.r, max(kept.g, kept.b)), 0.02, 0.99);
            if rand() > keep {
                break;
            }
            weight /= keep;
        }
        let z = 2.0 * rand() - 1.0;
        let phi = 2.0 * PI * rand();
        let r = sqrt(max(1.0 - z * z, 0.0));
        dir = vec3<f32>(r * cos(phi), r * sin(phi), z);
    }
    return vec3<f32>(0.0);
}

// Vrai si le rayon sort de la peau à cet endroit ; `s` prend sa place et sa normale.
fn skin_exit(s: ptr<function, Point>, hit: RayHit, dir: vec3<f32>) -> bool {
    let mesh = instances[hit.instance].mesh;
    let a = load_vertex(mesh, hit.triangle * 3u);
    let b = load_vertex(mesh, hit.triangle * 3u + 1u);
    let c = load_vertex(mesh, hit.triangle * 3u + 2u);
    let w = 1.0 - hit.barycentrics.x - hit.barycentrics.y;
    let r0 = instances[hit.instance].rows[0];
    let r1 = instances[hit.instance].rows[1];
    let r2 = instances[hit.instance].rows[2];
    let e1 = b.position - a.position;
    let e2 = c.position - a.position;
    var g = cross(
        vec3<f32>(dot(r0.xyz, e1), dot(r1.xyz, e1), dot(r2.xyz, e1)),
        vec3<f32>(dot(r0.xyz, e2), dot(r1.xyz, e2), dot(r2.xyz, e2)),
    );
    let n = a.normal * w + b.normal * hit.barycentrics.x + c.normal * hit.barycentrics.y;
    let normal = instances[hit.instance].normal[0].xyz * n.x + instances[hit.instance].normal[1].xyz * n.y
        + instances[hit.instance].normal[2].xyz * n.z;
    if dot(g, normal) < 0.0 {
        g = -g;
    }
    if dot(g, dir) <= 0.0 {
        return false;
    }
    let at = a.position * w + b.position * hit.barycentrics.x + c.position * hit.barycentrics.y;
    (*s).position = vec3<f32>(dot(r0.xyz, at) + r0.w, dot(r1.xyz, at) + r1.w, dot(r2.xyz, at) + r2.w);
    (*s).geometric = normalize(g);
    (*s).inner = normalize(normal);
    return true;
}

// --- Cheveux ------------------------------------------------------------------------------------

fn enter_fiber(s: Point, v: vec3<f32>) {
    on_fiber = true;
    fiber = living_fiber(s.dark);
    fiber_x = s.fiber;
    fiber_h = s.across;
    let y = v - s.fiber * dot(v, s.fiber);
    fiber_y = normalize(select(s.normal, y, dot(y, y) > 1e-6));
    fiber_z = cross(fiber_x, fiber_y);
}

// Départ d'un rayon : un cheveu laisse partir la lumière de tous les côtés.
fn fiber_leave(origin: vec3<f32>, position: vec3<f32>, l: vec3<f32>) -> vec3<f32> {
    return select(origin, position + l * 2e-4, on_fiber);
}

// Probabilité de suivre chaque chemin de la lumière dans le cheveu.
fn fiber_chances(sin_o: f32, cos_o: f32) -> vec4<f32> {
    let shares = fiber_shares(fiber, sin_o, cos_o, fiber_h);
    let y = vec4<f32>(luminance(shares[0]), luminance(shares[1]), luminance(shares[2]), luminance(shares[3])) + 1e-5;
    return y / (y.x + y.y + y.z + y.w);
}

fn fiber_inside() -> f32 {
    return 2.0 / (1.0 + exp(-PI / fiber.around)) - 1.0;
}

fn fiber_center(p: u32, sin_o: f32, cos_o: f32) -> f32 {
    let gamma_t = asin(clamp(fiber_h * max(cos_o, 1e-4) / sqrt(FIBER_IOR * FIBER_IOR - sin_o * sin_o), -1.0, 1.0));
    return f32(p) * (2.0 * gamma_t + PI) - 2.0 * asin(clamp(fiber_h, -1.0, 1.0));
}

fn fiber_pdf(o: vec3<f32>, i: vec3<f32>) -> f32 {
    let sin_o = clamp(dot(o, fiber_x), -1.0, 1.0);
    let sin_i = clamp(dot(i, fiber_x), -1.0, 1.0);
    let cos_o = sqrt(max(1.0 - sin_o * sin_o, 0.0));
    let cos_i = sqrt(max(1.0 - sin_i * sin_i, 0.0));
    let phi = atan2(dot(i, fiber_z), dot(i, fiber_y)) - atan2(dot(o, fiber_z), dot(o, fiber_y));
    let chance = fiber_chances(sin_o, cos_o);
    var sum = 0.0;
    for (var p = 0u; p < 4u; p++) {
        let lobe = fiber_lobe(fiber, p);
        let sin_p = sin_o * lobe.y + cos_o * lobe.x;
        let cos_p = abs(cos_o * lobe.y - sin_o * lobe.x);
        var around = 0.5 / PI;
        if p < 3u {
            around = fiber_logistic(fiber_wrap(phi - fiber_center(p, sin_o, cos_o)), fiber.around) / fiber_inside();
        }
        sum += chance[p] * fiber_along(cos_i, cos_p, sin_i, sin_p, lobe.z) * around;
    }
    return sum;
}

fn fiber_sample(o: vec3<f32>) -> vec3<f32> {
    let sin_o = clamp(dot(o, fiber_x), -1.0, 1.0);
    let cos_o = sqrt(max(1.0 - sin_o * sin_o, 0.0));
    let chance = fiber_chances(sin_o, cos_o);
    var pick = rand();
    var p = 0u;
    while p < 3u && pick >= chance[p] {
        pick -= chance[p];
        p++;
    }
    let lobe = fiber_lobe(fiber, p);
    let sin_p = sin_o * lobe.y + cos_o * lobe.x;
    let cos_p = abs(cos_o * lobe.y - sin_o * lobe.x);
    let u = max(rand(), 1e-6);
    let c = clamp(1.0 + lobe.z * log(u + (1.0 - u) * exp(-2.0 / lobe.z)), -1.0, 1.0);
    let sin_i = clamp(-c * sin_p + sqrt(max(1.0 - c * c, 0.0)) * cos(2.0 * PI * rand()) * cos_p, -1.0, 1.0);
    let cos_i = sqrt(max(1.0 - sin_i * sin_i, 0.0));
    var phi = atan2(dot(o, fiber_z), dot(o, fiber_y));
    if p < 3u {
        let first_part = 1.0 / (1.0 + exp(PI / fiber.around));
        let q = clamp(rand() * fiber_inside() + first_part, 1e-6, 0.999999);
        phi += fiber_center(p, sin_o, cos_o) + clamp(-fiber.around * log(1.0 / q - 1.0), -PI, PI);
    } else {
        phi += 2.0 * PI * rand();
    }
    return normalize(fiber_x * sin_i + (fiber_y * cos(phi) + fiber_z * sin(phi)) * cos_i);
}

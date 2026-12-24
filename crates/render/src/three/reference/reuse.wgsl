// Phase 151 — réemploi des tirages : un pixel qui vient d'apparaître (bord d'un objet qui bouge,
// côté de l'écran quand la caméra tourne) profite des points trouvés par les chemins de ses
// voisins aux images précédentes, en plus du sien.
//
// Chaque pixel garde un point du premier rebond et la lumière qui en repart. Le nouveau tirage et
// ceux des voisins passent dans un réservoir (« resampled importance sampling », Talbot 2005 ;
// Bitterli et al. 2020 ; Ouyang et al. 2021) : le point gardé est tiré selon ce qu'il apporte ici,
// avec la formule exacte du matériau d'ici, et un rayon vérifie qu'il est bien visible d'ici.
// Les poids sont rapportés à l'aire autour du point : le même poids vaut depuis tous les pixels.

const RESERVOIR_WORDS: u32 = 6u;
// Tirages comptés au plus dans un réservoir : au-delà, une lumière qui change traînerait.
const RESERVOIR_MOST: f32 = 8.0;
// Voisins consultés, en plus du même point de la surface.
const REUSE_NEIGHBOURS: u32 = 4u;
// Distance à laquelle ils sont pris, en part de la hauteur de l'image.
const REUSE_REACH: f32 = 0.02;
// Rugosité en dessous de laquelle un reflet ne convient pas à un autre pixel.
const REUSE_ROUGHNESS: f32 = 0.25;

struct Reservoir {
    // Point atteint, ou direction si le rayon a rejoint le ciel.
    at: vec3<f32>,
    normal: vec3<f32>,
    sky: bool,
    // Lumière qui repart du point.
    light: vec3<f32>,
    // Inverse de la densité du tirage, par m² autour du point (par stéradian pour le ciel).
    weight: f32,
    count: f32,
};

// Trois mantisses de 9 bits et un exposant commun.
fn pack_light(c: vec3<f32>) -> u32 {
    let v = clamp(c, vec3<f32>(0.0), vec3<f32>(65000.0));
    let top = max(v.r, max(v.g, v.b));
    if top < 1e-5 {
        return 0u;
    }
    let e = clamp(i32(floor(log2(top))) + 1, -15, 16);
    let q = min(vec3<u32>(v * exp2(f32(9 - e)) + 0.5), vec3<u32>(511u));
    return q.x | (q.y << 9u) | (q.z << 18u) | (u32(e + 15) << 27u);
}

fn unpack_light(v: u32) -> vec3<f32> {
    let q = vec3<f32>(f32(v & 511u), f32((v >> 9u) & 511u), f32((v >> 18u) & 511u));
    return q * exp2(f32(i32(v >> 27u) - 24));
}

fn unpack_normal(v: u32) -> vec3<f32> {
    let p = vec2<f32>(f32(v & 4095u), f32((v >> 12u) & 4095u)) / 4095.0 * 2.0 - 1.0;
    var n = vec3<f32>(p, 1.0 - abs(p.x) - abs(p.y));
    if n.z < 0.0 {
        n = vec3<f32>((1.0 - abs(p.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0)), n.z);
    }
    return normalize(n);
}

fn reservoir_place(p: vec2<i32>) -> u32 {
    return (u32(p.y) * params.size.x + u32(p.x)) * RESERVOIR_WORDS;
}

fn keep_reservoir(p: vec2<i32>, r: Reservoir) {
    let i = reservoir_place(p);
    atomicStore(&reservoirs[i], bitcast<u32>(r.at.x));
    atomicStore(&reservoirs[i + 1u], bitcast<u32>(r.at.y));
    atomicStore(&reservoirs[i + 2u], bitcast<u32>(r.at.z));
    atomicStore(&reservoirs[i + 3u], octahedral(r.normal) | (u32(r.count) << 24u) | (u32(r.sky) << 31u));
    atomicStore(&reservoirs[i + 4u], pack_light(r.light));
    atomicStore(&reservoirs[i + 5u], bitcast<u32>(r.weight));
}

fn past_reservoir(p: vec2<i32>) -> Reservoir {
    let i = reservoir_place(p);
    let word = past_reservoirs[i + 3u];
    var r: Reservoir;
    r.at = vec3<f32>(bitcast<f32>(past_reservoirs[i]), bitcast<f32>(past_reservoirs[i + 1u]), bitcast<f32>(past_reservoirs[i + 2u]));
    r.normal = unpack_normal(word & 0xffffffu);
    r.sky = (word >> 31u) != 0u;
    r.count = f32((word >> 24u) & 127u);
    r.light = unpack_light(past_reservoirs[i + 4u]);
    r.weight = bitcast<f32>(past_reservoirs[i + 5u]);
    return r;
}

struct Seen {
    dir: vec3<f32>,
    dist: f32,
    // Aire vue autour du point → angle solide (1 pour le ciel, 0 si le point tourne le dos).
    solid: f32,
};

fn see(r: Reservoir, origin: vec3<f32>) -> Seen {
    if r.sky {
        return Seen(r.at, FAR, 1.0);
    }
    let to = r.at - origin;
    let d2 = max(dot(to, to), 1e-8);
    let dist = sqrt(d2);
    let dir = to / dist;
    return Seen(dir, dist, max(-dot(r.normal, dir), 0.0) / d2);
}

// Lumière que le point enverrait vers la caméra par ce pixel, sans l'ombre.
fn offered(r: Reservoir, s: Point, v: vec3<f32>, m: BrdfView, origin: vec3<f32>) -> f32 {
    let to = see(r, origin);
    return luminance(material_eval(m, s, v, to.dir) * r.light) * to.solid;
}

// Pixel de l'image précédente qui montre la même surface, ou un voisin ; vrai si ses tirages
// valent ici.
fn same_surface(q: vec2<i32>, s: Point) -> bool {
    if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(params.size.xy)) {
        return false;
    }
    let raw = textureLoad(past_guide, q, 0);
    if (raw.z >> 30u) == 0u || (raw.w >> 30u) != 0u {
        return false;
    }
    let t = distance(s.position, params.prev_camera.xyz);
    return dot(unpack_normal(raw.x & 0xffffffu), s.normal) > 0.9
        && abs(bitcast<f32>(raw.y) - t) < 0.05 * t + 0.02
        && abs(f32(raw.x >> 24u) / 255.0 - s.roughness) < 0.1;
}

// Pixel de l'image précédente qui montrait le point `position`, vu maintenant en `uv`.
fn came_from(p: vec2<i32>, uv: vec2<f32>, position: vec3<f32>) -> vec2<f32> {
    let a = params.steady_view_proj * vec4<f32>(position, 1.0);
    let b = params.prev_view_proj * vec4<f32>(position, 1.0);
    let moved = b.xy / max(b.w, 1e-4) - a.xy / max(a.w, 1e-4);
    var from_uv = uv + vec2<f32>(moved.x, -moved.y) * 0.5;
    if textureDimensions(velocity_tex).x > 1u {
        from_uv -= textureLoad(velocity_tex, p, 0).xy;
    }
    return from_uv * vec2<f32>(params.size.xy);
}

// Ajoute la lumière du point `r`, au poids `weight`, à celle de la première surface.
fn receive(r: Reservoir, weight: f32, to: Seen) {
    let light = r.light * (to.solid * weight);
    let parts = brdf_eval(found.material, found.surface.normal, found.view, to.dir);
    first.diffuse += parts.diffuse * light;
    first.specular += parts.specular * light;
}

// Met à jour le réservoir du pixel `p` et ajoute à `first` la lumière du premier rebond.
//
// `fresh` : le pixel vient d'apparaître, sa moyenne est vide ; il est éclairé par le point gardé
// parmi les siens et ceux des voisins. Les autres pixels tiennent leur réservoir à jour, mais
// sont éclairés par leur seul tirage du moment : réemployer le même point à chaque image
// empêcherait leur moyenne d'effacer le grain.
fn reuse_light(p: vec2<i32>, uv: vec2<f32>, dir: vec3<f32>, lit: bool, fresh: bool) {
    let known = params.prev_camera.w > 1.5;
    if !found.asked {
        var idle: Reservoir;
        if !lit && known && first.seen {
            // Pixel laissé de côté à cette image : il garde son réservoir.
            var s: Point;
            s.position = params.camera.xyz + dir * first.t;
            s.normal = first.normal;
            s.roughness = first.roughness;
            let q = vec2<i32>(floor(came_from(p, uv, s.position)));
            if same_surface(q, s) {
                idle = past_reservoir(q);
            }
        }
        keep_reservoir(p, idle);
        return;
    }
    let s = found.surface;
    let m = found.material;
    let v = found.view;
    let origin = leave(s.position, s.geometric);
    var own = found.sample;
    own.count = 1.0;
    own.weight = 0.0;
    var best = 0.0;
    var total = 0.0;
    var count = 1.0;
    if found.usable {
        let to = see(own, origin);
        if to.solid > 0.0 {
            own.weight = 1.0 / max(found.pdf * to.solid, 1e-20);
            best = offered(own, s, v, m, origin);
            total = best * own.weight;
            if !fresh {
                receive(own, own.weight, to);
            }
        }
    }
    var kept = own;
    var borrowed = false;
    if known {
        let base = came_from(p, uv, s.position);
        let reach = max(f32(params.size.y) * REUSE_REACH, 3.0);
        let turn = rand();
        let last = select(0u, REUSE_NEIGHBOURS, fresh);
        for (var k = 0u; k <= last; k++) {
            var o = vec2<f32>(0.0);
            if k > 0u {
                let angle = 2.0 * PI * (turn + f32(k) * 0.618034);
                o = vec2<f32>(cos(angle), sin(angle)) * reach * sqrt((f32(k) - rand()) / f32(REUSE_NEIGHBOURS));
            }
            let q = vec2<i32>(floor(base + o));
            if !same_surface(q, s) {
                continue;
            }
            let r = past_reservoir(q);
            if r.count < 0.5 {
                continue;
            }
            count += r.count;
            if r.weight <= 0.0 {
                continue;
            }
            let value = offered(r, s, v, m, origin);
            let w = value * r.weight * r.count;
            if !(w > 0.0 && w < 1e20) {
                continue;
            }
            total += w;
            if rand() * total < w {
                kept = r;
                best = value;
                borrowed = true;
            }
        }
    }
    kept.count = min(count, RESERVOIR_MOST);
    kept.weight = 0.0;
    if best > 0.0 {
        kept.weight = total / (count * best);
        if fresh {
            let to = see(kept, origin);
            let far = select(to.dist * (1.0 - 1e-4) - 2e-4, FAR, kept.sky);
            if borrowed && blocked(origin, to.dir, far, MASK_ALL) {
                kept.weight = 0.0;
            } else {
                receive(kept, kept.weight, to);
            }
        }
    }
    keep_reservoir(p, kept);
}

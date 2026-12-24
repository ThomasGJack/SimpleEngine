// Phase 106 — nuages et rideaux de pluie devant le décor, calculés pour un pixel sur quatre puis
// ramenés à l'écran en suivant la profondeur. Concaténé derrière `vault.wgsl`.

@group(3) @binding(0) var scene_depth: texture_2d<f32>;
@group(3) @binding(1) var half_color: texture_2d<f32>;
@group(3) @binding(2) var half_reach: texture_2d<f32>;

// Pluie proche : dessinée goutte par goutte, le voile commence plus loin.
const NEAREST_VEIL: f32 = 200.0;

// Rayon de la caméra au décor du pixel `at` ; w : sa longueur (m), 0 si on y voit le ciel.
fn scene_ray(at: vec2<i32>) -> vec4<f32> {
    let depth = textureLoad(scene_depth, at, 0).r;
    if depth >= 1.0 {
        return vec4<f32>(0.0);
    }
    let uv = (vec2<f32>(at) + 0.5) / vec2<f32>(textureDimensions(scene_depth));
    let hit = nature.inv_view_proj * vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    let ray = hit.xyz / hit.w - nature.camera.xyz;
    let reach = length(ray);
    return vec4<f32>(ray / max(reach, 1e-6), reach);
}

// Vrai si un nuage ou une averse peut se trouver sur ce rayon.
fn may_cover(ray: vec4<f32>) -> bool {
    if ray.w < NEAREST_VEIL {
        return false;
    }
    let lowest = select(
        cloud_data.near_map.w,
        min(cloud_data.near_map.w, cloud_data.stratus.y),
        cloud_data.stratus.x > 0.003,
    ) - 60.0;
    let y = in_world(nature.camera.xyz).y;
    // Sous les nuages, seule la pluie peut cacher le décor.
    return cloud_data.ground.w > 0.5 || max(y, y + ray.y * ray.w) >= lowest;
}

struct Half {
    @location(0) color: vec4<f32>,
    @location(1) reach: vec4<f32>,
};

@fragment
fn fs_half(in: Full) -> Half {
    let cell = vec2<i32>(in.clip.xy);
    let last = vec2<i32>(textureDimensions(scene_depth)) - 1;
    // En damier, le plus proche ou le plus lointain des quatre pixels : un bord a ainsi toujours,
    // tout près, un rayon de chaque côté.
    let farther = ((cell.x + cell.y) & 1) == 1;
    var ray = scene_ray(min(cell * 2, last));
    for (var i = 1; i < 4; i++) {
        let other = scene_ray(min(cell * 2 + vec2<i32>(i & 1, i >> 1u), last));
        if other.w > 0.0 && (ray.w <= 0.0 || (other.w > ray.w) == farther) {
            ray = other;
        }
    }
    var out = Half(vec4<f32>(0.0), vec4<f32>(ray.w));
    if !may_cover(ray) {
        return out;
    }
    let pixel = floor(in.clip.xy) + 0.5 + 5.588238 * cloud_data.sky.w;
    let jitter = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let c = march_clouds(in_world(nature.camera.xyz), ray.xyz, ray.w, jitter, cloud_data.sun.w);
    let covered = 1.0 - c.transmit;
    if covered > 0.0 {
        let clear = haze(c.distance, ray.xyz);
        out.color = vec4<f32>((c.color * bounce_ratio(ray.xyz, c.distance) + c.flash) * clear + table_air(ray.xyz) * (1.0 - clear) * covered, covered);
    }
    return out;
}

// L'alpha des deux dernières cibles atténue l'occlusion et les reflets de ce qui est couvert.
struct Veil {
    @location(0) color: vec4<f32>,
    @location(1) indirect: vec4<f32>,
    @location(2) specular: vec4<f32>,
};

@fragment
fn fs_over(in: Full) -> Veil {
    let at = vec2<i32>(in.clip.xy);
    let ray = scene_ray(at);
    if !may_cover(ray) {
        discard;
    }
    let p = (vec2<f32>(at) + 0.5) * 0.5 - 0.5;
    let first = vec2<i32>(floor(p));
    let f = p - floor(p);
    let last = vec2<i32>(textureDimensions(half_color)) - 1;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    var best = vec4<f32>(0.0);
    var closest = 1e9;
    for (var i = 0; i < 4; i++) {
        let corner = vec2<i32>(i & 1, i >> 1u);
        let q = clamp(first + corner, vec2<i32>(0), last);
        let c = textureLoad(half_color, q, 0);
        // Écart de profondeur, en part de la distance.
        let gap = abs(textureLoad(half_reach, q, 0).r / ray.w - 1.0);
        let side = mix(1.0 - f, f, vec2<f32>(corner));
        let w = (side.x * side.y + 0.01) * exp(-gap * gap * 100.0);
        sum += c * w;
        total += w;
        if gap < closest {
            closest = gap;
            best = c;
        }
    }
    let color = select(best, sum / max(total, 1e-6), total > 1e-3);
    if color.a <= 0.0 {
        discard;
    }
    return Veil(color, vec4<f32>(color.a), vec4<f32>(color.a));
}

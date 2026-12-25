// Après les objets (phase 22) : air et brume jusqu'au décor + pluie / neige + éclair.
// Couleur prémultipliée, mélangée par-dessus l'image (One, OneMinusSrcAlpha).

@group(1) @binding(0) var depth_tex: texture_2d<f32>;

// Couleur, puis opacité : la lumière indirecte et le reflet de la scène s'effacent dans le
// brouillard comme sa couleur.
struct Veil {
    @location(0) color: vec4<f32>,
    @location(1) indirect: vec4<f32>,
    @location(2) specular: vec4<f32>,
};

struct PostOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_post(@builtin(vertex_index) vi: u32) -> PostOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    var out: PostOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.ndc = ndc;
    return out;
}

// Une couche de gouttes ou de flocons sur un cylindre de rayon `d` autour de la caméra.
fn precip_layer(rd: vec3<f32>, wind: vec2<f32>, d: f32, scene_dist: f32, snowing: bool, seed: f32) -> f32 {
    let horizontal = length(rd.xz);
    if horizontal < 0.05 {
        return 0.0;
    }
    let t = d / horizontal;
    if t > scene_dist {
        return 0.0;
    }
    let p = nature.camera.xyz + rd * t;
    let angle = atan2(rd.z, rd.x);
    var u = angle * d;
    var v = p.y;
    let time = nature.camera.w;
    var cell = vec2<f32>(0.25, 1.4);
    var speed = 9.0;
    if snowing {
        cell = vec2<f32>(0.3, 0.3);
        speed = 1.2;
        u += sin(time * 0.7 + v * 0.8 + seed) * 0.15;
    }
    // Une goutte dérive avec le vent pendant qu'elle tombe : la pente est le rapport des deux
    // vitesses, vue depuis la caméra.
    let across = dot(wind, vec2<f32>(-rd.z, rd.x)) / horizontal;
    u += clamp(across / speed, -4.0, 4.0) * (v - nature.camera.y);
    v += time * speed + seed * 13.0;
    let id = floor(vec2<f32>(u, v) / cell);
    let h = hash21(id + vec2<f32>(seed * 17.0, seed * 3.0));
    if h > nature.params.z * 0.9 {
        return 0.0;
    }
    // Rien ne tombe à travers un toit.
    if !drop_falls(p) {
        return 0.0;
    }
    let local = fract(vec2<f32>(u, v) / cell) - vec2<f32>(0.5);
    let offset = (hash21(id * 1.7 + 4.1) - 0.5) * 0.6;
    if snowing {
        let r = length(vec2<f32>(local.x - offset, local.y * 1.0));
        let size = 0.06 * cell.x / max(d * 0.08, 0.04);
        return smoothstep(0.12, 0.0, r) * clamp(size, 0.3, 1.0);
    }
    let width = 0.012 / cell.x;
    let line = smoothstep(width, 0.0, abs(local.x - offset));
    let streak = smoothstep(0.5, 0.1, abs(local.y));
    return line * streak * 0.55;
}

// L'air entre l'œil et le décor : la lumière qu'il ajoute (rgb) et la part du décor qu'il cache.
struct Air {
    light: vec3<f32>,
    hidden: f32,
};

// Longueur d'air traversée, ramenée à la densité du sol : la densité baisse de 1/e tous les
// `scale` mètres. `high` : hauteur de l'œil ; `rise` : montée jusqu'au point, à `reach` mètres.
fn dense_length(high: f32, rise: f32, reach: f32, scale: f32) -> f32 {
    let at_eye = exp(-max(high, 0.0) / scale);
    if abs(rise) < 0.01 * scale {
        return reach * at_eye;
    }
    return reach * max(at_eye - exp(-max(high + rise, 0.0) / scale), 0.0) * scale / rise;
}

// Deux airs mêlés, comme dans le ciel (`atmosphere`) : les molécules, qui bleuissent les
// montagnes à quelques kilomètres, et la brume, blanche et près du sol. Chacun rend la lumière
// du ciel de tous les côtés et celle du soleil selon sa fonction de phase. L'intégrale le long
// du regard est exacte : ni pas, ni grain.
fn air_between(high: f32, rise: f32, reach: f32, rd: vec3<f32>) -> Air {
    let here = 1.0 - nature.origin.w;
    // `params.y` vaut 0,0004 par temps clair : on y voit alors à 40 km (3,9 / 0,0001), comme
    // en montagne ; une vraie brume ou une averse garde toute sa densité.
    let thick = nature.params.y * mix(0.25, 1.0, smoothstep(0.0006, 0.003, nature.params.y));
    let air_tau = BETA_R * here * dense_length(high, rise, reach, H_R);
    let mist_scale = mix(H_M, nature.fog_color.w, smoothstep(0.0006, 0.003, nature.params.y));
    let mist_tau = thick * dense_length(high, rise, reach, mist_scale);
    let tau = air_tau + vec3<f32>(mist_tau);
    let mu = dot(rd, nature.sun.xyz);
    let sun = nature.sun_color.rgb * nature.sun_color.w;
    // Lumière du ciel : la force de l'horizon, la couleur de la voûte entière. L'horizon seul,
    // vu à travers des centaines de kilomètres d'air, jaunirait un décor à deux kilomètres.
    let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
    let dome = max(nature.ambient.rgb, vec3<f32>(1e-5));
    let sky = dome * dot(nature.fog_color.rgb, weights) / dot(dome, weights);
    let from_air = sky + sun * (3.0 / (16.0 * PI) * (1.0 + mu * mu));
    let g = 0.6;
    let phase = 3.0 / (8.0 * PI) * (1.0 - g * g) * (1.0 + mu * mu)
        / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    let from_mist = sky * 0.8 + sun * phase;
    let source = (from_air * air_tau + from_mist * mist_tau) / max(tau, vec3<f32>(1e-9));
    let seen = exp(-tau);
    return Air(source * (1.0 - seen), clamp(1.0 - dot(seen, vec3<f32>(1.0 / 3.0)), 0.0, 1.0));
}

@fragment
fn fs_post(in: PostOut) -> Veil {
    let coord = vec2<i32>(in.clip.xy);
    let depth = textureLoad(depth_tex, coord, 0).r;
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let cam = nature.camera.xyz;
    let rd = normalize(far.xyz / far.w - near.xyz / near.w);
    var scene_dist = 1e9;
    var air = Air(vec3<f32>(0.0), 0.0);
    if depth < 1.0 {
        let wp = nature.inv_view_proj * vec4<f32>(in.ndc, depth, 1.0);
        let p = wp.xyz / wp.w;
        scene_dist = distance(p, cam);
        air = air_between(cam.y + nature.origin.y, p.y - cam.y, scene_dist, rd);
    }

    var pa = 0.0;
    if nature.params.z > 0.0 {
        let snowing = nature.wind.z > 0.5;
        let wind = wind_near_ground(cam.xz, nature.wind.xy);
        for (var i = 0; i < 4; i++) {
            let d = 3.0 * pow(2.0, f32(i));
            pa += precip_layer(rd, wind, d, scene_dist, snowing, f32(i));
        }
        pa = clamp(pa, 0.0, 0.85);
    }
    var precip_rgb = vec3<f32>(0.75, 0.8, 0.85);
    if nature.wind.z > 0.5 {
        precip_rgb = vec3<f32>(0.95);
    }
    // Gouttes et flocons renvoient la lumière du ciel et des éclairs : presque rien la nuit.
    let around = dot(nature.fog_color.rgb, vec3<f32>(0.2126, 0.7152, 0.0722));
    precip_rgb *= clamp((around + 0.7 * max(-nature.wind.w, 0.0)) / 0.3, 0.0, 1.0);
    // Éclair d'un ciel simple : flash blanc sur toute l'image.
    let flash = max(nature.wind.w, 0.0) * 0.5;
    let f = air.hidden;
    var rgb = precip_rgb * pa + tonemap(air.light) * (1.0 - pa);
    var a = 1.0 - (1.0 - f) * (1.0 - pa);
    rgb = rgb * (1.0 - flash) + vec3<f32>(flash);
    a = 1.0 - (1.0 - a) * (1.0 - flash);
    return Veil(vec4<f32>(rgb, a), vec4<f32>(a), vec4<f32>(a));
}

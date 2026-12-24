// Après les objets (phase 22) : brouillard de hauteur + pluie / neige + éclair.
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

@fragment
fn fs_post(in: PostOut) -> Veil {
    let coord = vec2<i32>(in.clip.xy);
    let depth = textureLoad(depth_tex, coord, 0).r;
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let cam = nature.camera.xyz;
    let rd = normalize(far.xyz / far.w - near.xyz / near.w);
    var scene_dist = 1e9;
    var fog = 0.0;
    if depth < 1.0 {
        let wp = nature.inv_view_proj * vec4<f32>(in.ndc, depth, 1.0);
        let p = wp.xyz / wp.w;
        scene_dist = distance(p, cam);
        // Brouillard de hauteur : densité qui décroît avec l'altitude.
        let hscale = nature.fog_color.w;
        let dy = p.y - cam.y;
        let high = cam.y + nature.origin.y;
        var height_factor = exp(-max(high, 0.0) / hscale);
        if abs(dy) > 0.01 {
            height_factor = (exp(-max(high, 0.0) / hscale) - exp(-max(high + dy, 0.0) / hscale))
                / (dy / hscale);
        }
        fog = 1.0 - exp(-nature.params.y * scene_dist * max(height_factor, 0.05));
    }
    let inscatter = pow(max(dot(rd, nature.sun.xyz), 0.0), 8.0) * (1.0 - nature.sun.w);
    let fog_rgb = tonemap(nature.fog_color.rgb + nature.sun_color.rgb * nature.sun_color.w * inscatter * 0.15);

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
    let f = clamp(fog, 0.0, 1.0);
    var rgb = precip_rgb * pa + fog_rgb * f * (1.0 - pa);
    var a = 1.0 - (1.0 - f) * (1.0 - pa);
    rgb = rgb * (1.0 - flash) + vec3<f32>(flash);
    a = 1.0 - (1.0 - a) * (1.0 - flash);
    return Veil(vec4<f32>(rgb, a), vec4<f32>(a), vec4<f32>(a));
}

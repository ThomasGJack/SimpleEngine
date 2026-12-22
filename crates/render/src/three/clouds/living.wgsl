// Phase 159 — nuages du ciel vivant. Concaténé derrière `nature/common.wgsl`.
//
// La forme vient d'une carte vue de dessus (`se_sky::SkyMap`) rongée par un bruit 3D ; la
// quantité d'eau vient du refroidissement de l'air qui monte. Tout est en mètres et en
// extinction par mètre.

struct Clouds {
    // xy : centre de la carte proche (X, Z), z : son demi-côté, w : base des nuages (m).
    near_map: vec4<f32>,
    // xy : centre de la carte lointaine, z : son demi-côté, w : altitude du gel (m).
    far_map: vec4<f32>,
    // x : couverture de stratus, y : sa base, z : son sommet (m), w : sa pluie (mm/h).
    stratus: vec4<f32>,
    // x : couverture de cirrus, y : altitude (m), z : base des enclumes, w : leur sommet (m).
    cirrus: vec4<f32>,
    // Dérive de l'air (X, Z), modulo le bruit : xy basse altitude, zw haute altitude.
    drift: vec4<f32>,
    // rgb : soleil au-dessus de l'atmosphère, w : pas de marche.
    sun: vec4<f32>,
    // xyz : vers l'astre qui éclaire (soleil, ou lune la nuit).
    toward: vec4<f32>,
    // rgb : lumière du ciel (luminance moyenne), w : numéro d'image pour le bruit, 0 sinon.
    sky: vec4<f32>,
    // rgb : lumière renvoyée par le sol (luminance).
    ground: vec4<f32>,
    // Éclairs : xyz position, w intensité.
    flashes: array<vec4<f32>, 4>,
};

@group(1) @binding(0) var<uniform> C: Clouds;
@group(1) @binding(1) var near_tex: texture_2d<f32>;
@group(1) @binding(2) var far_tex: texture_2d<f32>;
@group(1) @binding(3) var noise_tex: texture_3d<f32>;
@group(1) @binding(4) var wrap: sampler;
@group(1) @binding(5) var border: sampler;
@group(1) @binding(6) var<storage, read> phases: array<vec4<f32>>;

const PHASE_ANGLES: f32 = 1440.0;
// Côté du bruit (m).
const NOISE_SIZE: f32 = 4096.0;
// Extinction (1/m) d'un gramme d'eau par m³ : 3 / (2 ρ r), gouttes de 10 µm.
const PER_GRAM: f32 = 0.15;
// Fin de la marche (m).
const FARTHEST: f32 = 45000.0;

fn phase(row: u32, cos_angle: f32) -> vec3<f32> {
    let x = clamp(acos(clamp(cos_angle, -1.0, 1.0)) / PI * PHASE_ANGLES - 0.5, 0.0, PHASE_ANGLES - 1.001);
    let i = u32(x);
    let at = row * u32(PHASE_ANGLES) + i;
    return mix(phases[at].rgb, phases[at + 1u].rgb, fract(x));
}

// Carte des nuages : épaisseur (km), matière, pluie, enclume.
fn cloud_map(p: vec2<f32>) -> vec4<f32> {
    let a = (p - C.near_map.xy) / (2.0 * C.near_map.z) + 0.5;
    let edge = max(abs(a.x - 0.5), abs(a.y - 0.5));
    if edge > 0.5 {
        let b = (p - C.far_map.xy) / (2.0 * C.far_map.z) + 0.5;
        return textureSampleLevel(far_tex, border, b, 0.0);
    }
    let near = textureSampleLevel(near_tex, border, a, 0.0);
    if edge < 0.44 {
        return near;
    }
    let b = (p - C.far_map.xy) / (2.0 * C.far_map.z) + 0.5;
    return mix(near, textureSampleLevel(far_tex, border, b, 0.0), (edge - 0.44) / 0.06);
}

fn remap(x: f32, a: f32, b: f32) -> f32 {
    return clamp((x - a) / (b - a), 0.0, 1.0);
}

struct Matter {
    // Extinction des gouttes, de la glace, de la pluie (1/m).
    water: f32,
    ice: f32,
    rain: f32,
};

// Ce qu'il y a au point `p`. `fine` : avec les petits détails.
fn matter(p: vec3<f32>, m: vec4<f32>, fine: bool) -> Matter {
    var out = Matter(0.0, 0.0, 0.0);
    let base = C.near_map.w;
    let q = p - vec3<f32>(C.drift.x, 0.0, C.drift.y);
    if m.y > 0.003 && p.y > base - 60.0 {
        let above = p.y - base;
        let thick = m.x * 1000.0;
        if above < thick * 1.05 {
            // Bourgeons : gros bruit, plus serré quand le nuage est petit.
            let n = textureSampleLevel(noise_tex, wrap, q / NOISE_SIZE * 2.0, 0.0);
            let shape = n.r;
            // Le bord : dessus et côtés rongés, dessous plat.
            let room = clamp((thick - above) / max(thick * 0.35, 150.0), 0.0, 1.0);
            let fill = m.y * room;
            var d = remap(shape, 1.0 - fill, 1.0) * smoothstep(-60.0, 40.0, above + (n.g - 0.5) * 80.0);
            if fine && d > 0.0 {
                let detail = textureSampleLevel(noise_tex, wrap, q / NOISE_SIZE * 11.0, 0.0);
                let bite = mix(detail.b, 1.0 - detail.b, clamp(above / 300.0, 0.0, 1.0));
                d = remap(d, bite * 0.35 * (1.0 - d * 0.6), 1.0);
            }
            // Air qui se refroidit en montant : l'eau condensée croît avec la hauteur, diluée
            // par l'air sec entraîné.
            let grams = min(0.12 + above * 0.00055, 2.5);
            let density = smoothstep(0.0, 0.35, d) * grams * PER_GRAM;
            let frozen = smoothstep(C.far_map.w + 1500.0, C.far_map.w + 4500.0, p.y);
            // La glace, en gros cristaux, est bien moins opaque.
            out.water += density * (1.0 - frozen);
            out.ice += density * frozen * 0.25;
        }
    }
    if m.w > 0.003 && p.y > C.cirrus.z && p.y < C.cirrus.w {
        let n = textureSampleLevel(noise_tex, wrap, q / NOISE_SIZE * vec3<f32>(0.6, 1.0, 0.6), 0.0);
        let h = (p.y - C.cirrus.z) / (C.cirrus.w - C.cirrus.z);
        let slab = smoothstep(0.0, 0.5, h) * smoothstep(1.0, 0.85, h);
        out.ice += remap(n.r, 1.0 - m.w * slab, 1.0) * 0.006;
    }
    if C.stratus.x > 0.003 && p.y > C.stratus.y && p.y < C.stratus.z {
        let n = textureSampleLevel(noise_tex, wrap, q / NOISE_SIZE * vec3<f32>(0.9, 1.4, 0.9), 0.0);
        let h = (p.y - C.stratus.y) / (C.stratus.z - C.stratus.y);
        let slab = smoothstep(0.0, 0.15, h) * smoothstep(1.0, 0.7, h);
        let d = remap(mix(n.r, 1.0, C.stratus.x * C.stratus.x), 1.0 - C.stratus.x * slab, 1.0);
        out.water += smoothstep(0.0, 0.4, d) * 0.25 * PER_GRAM;
    }
    // Pluie sous les nuages : extinction mesurée des averses, 0,25 R^0,67 par km.
    var rain = m.z * step(p.y, base + 400.0);
    rain += C.stratus.w * step(p.y, C.stratus.y);
    if rain > 0.01 {
        // Les rideaux de pluie ne sont pas uniformes.
        let streak = textureSampleLevel(noise_tex, wrap, vec3<f32>(q.x, 0.0, q.z) / NOISE_SIZE * 2.7, 0.0).g;
        out.rain = 0.00025 * pow(rain, 0.67) * (0.4 + 1.2 * streak);
    }
    return out;
}

// Épaisseur optique vers le soleil depuis `p`.
fn sun_depth(p: vec3<f32>, sun: vec3<f32>) -> f32 {
    var tau = 0.0;
    var before = 0.0;
    var after = 40.0;
    for (var i = 0; i < 6; i++) {
        let q = p + sun * 0.5 * (before + after);
        let m = matter(q, cloud_map(q.xz), i < 2);
        tau += (m.water + m.ice + m.rain) * (after - before);
        before = after;
        after *= 2.4;
    }
    return tau;
}

// Lumière du soleil renvoyée vers l'œil à la profondeur optique `tau` : une diffusion exacte,
// puis les suivantes, de plus en plus étalées et de moins en moins éteintes (Wrenninge, 2013).
fn sun_scatter(tau: f32, first: vec3<f32>, cos_angle: f32) -> vec3<f32> {
    var sum = first * exp(-tau);
    var energy = 1.0;
    var fade = 1.0;
    var g = 0.8;
    for (var i = 0; i < 4; i++) {
        energy *= MS_ENERGY;
        fade *= MS_FADE;
        g *= MS_SPREAD;
        let hg = (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * cos_angle, 1.5));
        sum += vec3<f32>(energy * hg * exp(-tau * fade));
    }
    return sum;
}

const MS_ENERGY: f32 = 0.75;
const MS_FADE: f32 = 0.45;
const MS_SPREAD: f32 = 0.6;

struct CloudLight {
    color: vec3<f32>,
    transmit: f32,
    // Distance moyenne de la matière vue (m).
    distance: f32,
};

// Marche dans les nuages depuis `ro` vers `rd`, jusqu'à `limit` mètres.
fn march_clouds(ro: vec3<f32>, rd: vec3<f32>, limit: f32, jitter: f32) -> CloudLight {
    var out = CloudLight(vec3<f32>(0.0), 1.0, 0.0);
    // La Terre est ronde : au loin, les nuages descendent sous l'horizon.
    let top = max(C.cirrus.w, C.stratus.z);
    var t0 = 0.0;
    var t1 = min(limit, FARTHEST);
    if rd.y > 0.0 {
        t1 = min(t1, max(top - ro.y, 0.0) / max(rd.y, 1e-4));
    }
    let sun = C.toward.xyz;
    let mu = dot(rd, sun);
    let phase_water = phase(0u, mu);
    let phase_ice = phase(1u, mu);
    let phase_rain = phase(2u, mu);
    // Pas plus longs au loin, deux fois plus courts dans un nuage.
    let fineness = 72.0 / C.sun.w;
    var t = t0;
    var weight = 0.0;
    var inside = false;
    for (var i = 0; i < i32(C.sun.w) * 2 && t < t1; i++) {
        let dt = max(60.0, t * 0.05) * fineness * select(1.0, 0.5, inside);
        let here = t + dt * jitter;
        t += dt;
        var p = ro + rd * here;
        p.y += here * here * (1.0 - rd.y * rd.y) / (2.0 * EARTH_R);
        inside = false;
        if p.y > top || p.y < -200.0 {
            continue;
        }
        let map = cloud_map(p.xz);
        let m = matter(p, map, dt < 400.0);
        let sigma = m.water + m.ice + m.rain;
        inside = m.water + m.ice > 1e-6;
        if sigma < 1e-6 {
            continue;
        }
        let tau = sun_depth(p, sun);
        let single = (phase_water * m.water + phase_ice * m.ice + phase_rain * m.rain) / sigma;
        // Ciel au-dessus, sol en dessous : plus on est au fond du nuage, moins on en reçoit.
        let up = clamp((p.y - C.near_map.w) / max(map.x * 1000.0, 400.0), 0.0, 1.0);
        let ambient = C.sky.rgb * mix(0.35, 1.0, up) + C.ground.rgb * mix(0.6, 0.15, up);
        var light = C.sun.rgb * sun_scatter(tau, single, mu) + ambient;
        for (var k = 0; k < 4; k++) {
            let flash = C.flashes[k];
            if flash.w > 0.0 {
                let away = flash.xyz - p;
                let d2 = dot(away, away) + 90000.0;
                // La lumière diffuse dans le nuage : elle faiblit moins vite que tout droit.
                light += vec3<f32>(0.75, 0.82, 1.0) * flash.w * exp(-sqrt(d2) / 1800.0) * 9e6 / d2;
            }
        }
        let kept = exp(-sigma * dt);
        let part = out.transmit * (1.0 - kept);
        out.color += part * light;
        out.distance += part * here;
        weight += part;
        out.transmit *= kept;
        if out.transmit < 0.01 {
            out.transmit = 0.0;
            break;
        }
    }
    out.distance /= max(weight, 1e-5);
    return out;
}

// Voile de cirrus : si mince qu'une seule diffusion suffit. Renvoie lumière et transmittance.
fn cirrus_veil(ro: vec3<f32>, rd: vec3<f32>) -> vec4<f32> {
    if C.cirrus.x <= 0.003 || rd.y < 0.015 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let t = max(C.cirrus.y - ro.y, 0.0) / rd.y;
    if t <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let p = (ro + rd * t).xz - C.drift.zw;
    // Filaments couchés d'ouest en est.
    let along = vec2<f32>(1.0, 0.0);
    let s = vec2<f32>(dot(p, along) * 0.22, dot(p, vec2<f32>(-along.y, along.x)));
    let bend = textureSampleLevel(noise_tex, wrap, vec3<f32>(p / 60000.0, 0.31), 0.0).rg - 0.5;
    let a = textureSampleLevel(noise_tex, wrap, vec3<f32>(s / 16000.0 + bend * 0.35, 0.13), 0.0);
    let b = textureSampleLevel(noise_tex, wrap, vec3<f32>(s / 5200.0 + bend, 0.67), 0.0);
    let patches = textureSampleLevel(noise_tex, wrap, vec3<f32>(p / 45000.0, 0.83), 0.0).r;
    let cover = C.cirrus.x;
    let strands = remap(a.g * 0.65 + b.b * 0.35, 0.62 - cover * 0.45, 0.95);
    let tau = strands * smoothstep(1.0 - cover * 1.2, 1.25 - cover * 0.8, patches + 0.25) * (0.3 + 0.7 * cover);
    let slant = min(tau / max(rd.y, 0.08), 3.0);
    let mu = dot(rd, C.toward.xyz);
    let lit = C.sun.rgb * (phase(1u, mu) + vec3<f32>(0.03)) + C.sky.rgb * 0.5;
    let kept = exp(-slant);
    let fade = exp(-t / 90000.0);
    return vec4<f32>(lit * (1.0 - kept) * fade, mix(1.0, kept, fade));
}

// Part de la lumière de l'air (`air`, tout le trajet) qui se trouve devant `distance`.
fn haze(distance: f32, rd: vec3<f32>) -> vec3<f32> {
    let up = max(rd.y, 0.0);
    let dense_r = select((1.0 - exp(-distance * up / H_R)) * H_R / max(up, 1e-4), distance, up < 0.002);
    let dense_m = select((1.0 - exp(-distance * up / H_M)) * H_M / max(up, 1e-4), distance, up < 0.002);
    return exp(-(BETA_R * dense_r + vec3<f32>(BETA_M * 0.5 * dense_m)));
}

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_living(@builtin(vertex_index) vi: u32) -> SkyOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    return SkyOut(vec4<f32>(ndc, 1.0, 1.0), ndc);
}

// L'air affiché compte deux fois une seule diffusion, à l'échelle du soleil du moteur (3,4) :
// les suivantes apportent à peu près autant de lumière.
const AIR_SCALE: f32 = 6.8 / SUN_POWER;

// Ciel vivant complet dans la direction `rd`. `disk` : avec le disque du soleil.
fn living_sky(ro: vec3<f32>, rd: vec3<f32>, jitter: f32, disk: bool) -> vec3<f32> {
    let night = nature.sun.w;
    let air = atmosphere(rd, nature.sun.xyz) * AIR_SCALE + vec3<f32>(0.004, 0.006, 0.014) * night;
    var sky = air;
    if disk {
        if night > 0.01 && rd.y > 0.0 {
            sky += vec3<f32>(step(0.9975, hash31(floor(rd * 300.0))) * night * 2.0);
        }
        if dot(rd, nature.sun.xyz) > 0.99996 && rd.y > -0.01 {
            sky += nature.sun_color.rgb * 60.0;
        }
    }
    let veil = cirrus_veil(ro, rd);
    sky = sky * veil.a + veil.rgb;
    // Sous l'horizon : sol sombre, en général caché par le terrain.
    if rd.y < 0.0 {
        sky = mix(sky, C.ground.rgb, clamp(-rd.y * 8.0, 0.0, 1.0));
    }
    let c = march_clouds(ro, rd, FARTHEST, jitter);
    if c.transmit < 1.0 {
        let clear = haze(c.distance, rd);
        sky = sky * c.transmit + c.color * clear + air * (1.0 - clear) * (1.0 - c.transmit);
    }
    return sky;
}

@fragment
fn fs_living(in: SkyOut) -> @location(0) vec4<f32> {
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let rd = normalize(far.xyz / far.w - near.xyz / near.w);
    // Bruit d'écran à répartition régulière (Jimenez, 2014).
    let pixel = in.clip.xy + 5.588238 * C.sky.w;
    let jitter = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    var color = living_sky(nature.camera.xyz, rd, jitter, true);
    let fog = 1.0 - exp(-nature.params.y * 400.0);
    color = mix(color, nature.fog_color.rgb, clamp(fog, 0.0, 1.0));
    return vec4<f32>(tonemap(color), 1.0);
}

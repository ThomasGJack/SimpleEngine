// Code partagé des shaders de nature (phase 22) : uniforme, bruit, atmosphère, nuages.
// Ce fichier est concaténé devant sky.wgsl, post.wgsl, liquid.wgsl et grass.wgsl.

const PI: f32 = 3.14159265;
const EARTH_R: f32 = 6360000.0;
const ATMO_R: f32 = 6420000.0;
const BETA_R: vec3<f32> = vec3<f32>(5.8e-6, 13.5e-6, 33.1e-6);
const BETA_M: f32 = 21e-6;
const H_R: f32 = 7994.0;
const H_M: f32 = 1200.0;
// Soleil au-dessus de l'atmosphère (3,4, comme `Sky::light`) × 2 : le calcul ne suit qu'une
// diffusion, les suivantes doublent à peu près la lumière. Même valeur dans `atmosphere.rs`.
const SUN_POWER: f32 = 6.8;

struct Nature {
    view_proj: mat4x4<f32>,
    inv_view_proj: mat4x4<f32>,
    // xyz : caméra ; w : temps en secondes.
    camera: vec4<f32>,
    // xyz : direction vers le soleil ; w : 1 la nuit (0 le jour).
    sun: vec4<f32>,
    // rgb : couleur du soleil au sol (atténuée) ; w : intensité.
    sun_color: vec4<f32>,
    // x : nuages, y : brouillard, z : précipitations, w : neige au sol.
    params: vec4<f32>,
    // xy : vent (X, Z) en m/s ; z : 1 s'il neige ; w : éclair (0..1).
    wind: vec4<f32>,
    // rgb : teinte saisonnière du feuillage ; w : éclat des étoiles (0 le jour et au crépuscule).
    tint: vec4<f32>,
    // rgb : couleur du brouillard (horizon) ; w : hauteur caractéristique du brouillard.
    fog_color: vec4<f32>,
    // rgb : lumière ambiante (ciel) ; w : 0 sans ciel (fond uni, dans `fog_color`).
    ambient: vec4<f32>,
    // xyz : origine de l'image dans le monde (phase 113) ; les positions en partent.
    origin: vec4<f32>,
};

@group(0) @binding(0) var<uniform> nature: Nature;

// Phase 19 : la scène est en HDR linéaire, le tone mapping est fait par le post-traitement.
fn tonemap(x: vec3<f32>) -> vec3<f32> {
    return max(x, vec3<f32>(0.0));
}

fn hash31(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.1031);
    q += dot(q, q.zyx + 31.32);
    return fract((q.x + q.y) * q.z);
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(vec3<f32>(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise3(p: vec3<f32>) -> f32 {
    return noise3_from(p, vec3<f32>(0.0));
}

// Bruit au point `base` + `p` : `base` entier, aussi grand qu'on veut, sans perte de finesse.
fn noise3_from(p: vec3<f32>, base: vec3<f32>) -> f32 {
    let i = floor(p) + base;
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let n000 = hash31(i);
    let n100 = hash31(i + vec3<f32>(1.0, 0.0, 0.0));
    let n010 = hash31(i + vec3<f32>(0.0, 1.0, 0.0));
    let n110 = hash31(i + vec3<f32>(1.0, 1.0, 0.0));
    let n001 = hash31(i + vec3<f32>(0.0, 0.0, 1.0));
    let n101 = hash31(i + vec3<f32>(1.0, 0.0, 1.0));
    let n011 = hash31(i + vec3<f32>(0.0, 1.0, 1.0));
    let n111 = hash31(i + vec3<f32>(1.0, 1.0, 1.0));
    return mix(
        mix(mix(n000, n100, u.x), mix(n010, n110, u.x), u.y),
        mix(mix(n001, n101, u.x), mix(n011, n111, u.x), u.y),
        u.z,
    );
}

fn fbm(p: vec3<f32>) -> f32 {
    return fbm_from(p, vec3<f32>(0.0));
}

fn fbm_from(p: vec3<f32>, from_base: vec3<f32>) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var q = p;
    var base = from_base;
    for (var i = 0; i < 4; i++) {
        sum += noise3_from(q, base) * amp;
        let next = base * 2.03;
        base = floor(next);
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1) + (next - base);
        amp *= 0.5;
    }
    return sum;
}

// Distances d'entrée et de sortie d'une sphère centrée à l'origine (sortie < 0 : raté).
fn ray_sphere(ro: vec3<f32>, rd: vec3<f32>, r: f32) -> vec2<f32> {
    let b = dot(ro, rd);
    let c = dot(ro, ro) - r * r;
    let h = b * b - c;
    if h < 0.0 {
        return vec2<f32>(-1.0, -1.0);
    }
    let s = sqrt(h);
    return vec2<f32>(-b - s, -b + s);
}

// Lumière diffusée par l'air (`r`) et par les brumes (`m`), sans leur fonction de phase : elle
// varie doucement avec la direction, donc se range dans une petite table (phase 106).
struct AirLight {
    r: vec3<f32>,
    m: vec3<f32>,
};

// Couleur de l'air vu sous l'angle de cosinus `mu` avec le soleil.
fn air_color(air: AirLight, mu: f32) -> vec3<f32> {
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let g = 0.76;
    let phase_m = 3.0 / (8.0 * PI) * ((1.0 - g * g) * (1.0 + mu * mu))
        / ((2.0 + g * g) * pow(1.0 + g * g - 2.0 * g * mu, 1.5));
    return air.r * phase_r + air.m * phase_m;
}

// Direction du calcul de l'air : jamais sous l'horizon.
fn air_direction(dir: vec3<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(dir.x, max(dir.y, 0.002), dir.z));
}

// Diffusion simple Rayleigh + Mie (modèle de Nishita), en luminance HDR.
fn atmosphere(dir: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    return air_color(atmosphere_light(dir, sun), dot(air_direction(dir), sun));
}

fn atmosphere_light(dir: vec3<f32>, sun: vec3<f32>) -> AirLight {
    let rd = air_direction(dir);
    let ro = vec3<f32>(0.0, EARTH_R + 2.0, 0.0);
    let t = ray_sphere(ro, rd, ATMO_R).y;
    let steps = 12;
    let seg = t / f32(steps);
    var sum_r = vec3<f32>(0.0);
    var sum_m = vec3<f32>(0.0);
    var od_r = 0.0;
    var od_m = 0.0;
    for (var i = 0; i < steps; i++) {
        let p = ro + rd * (seg * (f32(i) + 0.5));
        let h = length(p) - EARTH_R;
        let hr = exp(-h / H_R) * seg;
        let hm = exp(-h / H_M) * seg;
        od_r += hr;
        od_m += hm;
        let tl = ray_sphere(p, sun, ATMO_R).y;
        let segl = tl / 4.0;
        var odl_r = 0.0;
        var odl_m = 0.0;
        var lit = true;
        for (var j = 0; j < 4; j++) {
            let pl = p + sun * (segl * (f32(j) + 0.5));
            let hl = length(pl) - EARTH_R;
            if hl < 0.0 {
                lit = false;
                break;
            }
            odl_r += exp(-hl / H_R) * segl;
            odl_m += exp(-hl / H_M) * segl;
        }
        if lit {
            let tau = BETA_R * (od_r + odl_r) + vec3<f32>(BETA_M * 1.1 * (od_m + odl_m));
            let att = exp(-tau);
            sum_r += att * hr;
            sum_m += att * hm;
        }
    }
    return AirLight(sum_r * BETA_R * SUN_POWER, sum_m * BETA_M * SUN_POWER);
}

// Nuages volumétriques : couche de 1200 à 2400 m, marche de rayon dans un bruit fbm.
// Renvoie la couleur ajoutée (rgb) et la transmittance restante (a).
fn clouds(ro: vec3<f32>, rd: vec3<f32>) -> vec4<f32> {
    let cover = nature.params.x;
    if rd.y < 0.01 || cover <= 0.01 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let bottom = 1200.0;
    let top = 2400.0;
    let t0 = max((bottom - ro.y) / rd.y, 0.0);
    let t1 = (top - ro.y) / rd.y;
    let steps = 20;
    let seg = (t1 - t0) / f32(steps);
    let drift = vec3<f32>(nature.wind.x, 0.0, nature.wind.y) * nature.camera.w * 3.0
        + nature.origin.xyz;
    let sun = nature.sun.xyz;
    let sun_light = nature.sun_color.rgb * nature.sun_color.w;
    let sky_light = nature.ambient.rgb * 2.5;
    var transmit = 1.0;
    var color = vec3<f32>(0.0);
    // Éclat autour du soleil (diffusion vers l'avant).
    let forward = 1.0 + 1.5 * pow(max(dot(rd, sun), 0.0), 8.0);
    // Direction arrondie : le hasard ne change pas avec le dernier chiffre de `rd`, qui dépend du
    // point d'où l'image est mesurée (phase 113).
    let jitter = hash21(floor(rd.xz * 4000.0)) * seg;
    for (var i = 0; i < steps; i++) {
        let p = ro + rd * (t0 + jitter + seg * f32(i));
        let h = (p.y - bottom) / (top - bottom);
        let profile = smoothstep(0.0, 0.2, h) * smoothstep(1.0, 0.6, h);
        let q = (p + drift) * 0.00045;
        let n = fbm(q) + 0.35 * fbm(q * 3.1);
        let density = clamp((n - (1.05 - cover * 0.75)) * 3.0, 0.0, 1.0) * profile;
        if density > 0.001 {
            let pl = p + sun * 180.0;
            let nl = fbm((pl + drift) * 0.00045);
            let shade = exp(-max(nl - (1.05 - cover * 0.75), 0.0) * 6.0);
            let lum = sun_light * shade * forward * 0.35 + sky_light * (0.4 + 0.6 * h);
            let a = 1.0 - exp(-density * seg * 0.012);
            color += transmit * a * lum;
            transmit *= 1.0 - a;
            if transmit < 0.02 {
                break;
            }
        }
    }
    // Les nuages très lointains se fondent dans l'horizon.
    let fade = exp(-t0 / 45000.0);
    return vec4<f32>(color * fade, mix(1.0, transmit, fade));
}

// Ciel complet vu dans la direction `rd` (HDR, avant tonemapping).
fn sky_radiance(rd: vec3<f32>) -> vec3<f32> {
    return sky_parts(rd, 60.0);
}

// Même ciel sans le disque du soleil (phase 149 : image de référence).
fn sky_without_sun(rd: vec3<f32>) -> vec3<f32> {
    return sky_parts(rd, 0.0);
}

// `disk` : luminance du disque du soleil.
fn sky_parts(rd: vec3<f32>, disk: f32) -> vec3<f32> {
    return sky_over(rd, disk, atmosphere(rd, nature.sun.xyz), clouds(nature.camera.xyz, rd));
}

// Assemble le ciel : `air` sans nuage, `c` nuages (couleur et transmittance).
fn sky_over(rd: vec3<f32>, disk: f32, air: vec3<f32>, c: vec4<f32>) -> vec3<f32> {
    let sun = nature.sun.xyz;
    var sky = air;
    // Nuit : un peu de bleu nuit et des étoiles.
    let night = nature.sun.w;
    sky += vec3<f32>(0.004, 0.006, 0.014) * night;
    let stars = nature.tint.w;
    if stars > 0.0 && rd.y > 0.0 {
        let cell = floor(rd * 300.0);
        let star = step(0.9975, hash31(cell)) * stars * (1.0 - nature.params.x);
        sky += vec3<f32>(star * 2.0);
    }
    // Disque du soleil.
    let mu = dot(rd, sun);
    if mu > 0.99996 && rd.y > -0.01 {
        sky += nature.sun_color.rgb * disk;
    }
    sky = sky * c.a + c.rgb;
    // Pluie / orage : ciel délavé, gris.
    let gray = dot(sky, vec3<f32>(0.3, 0.5, 0.2));
    sky = mix(sky, vec3<f32>(gray), nature.params.z * 0.6);
    sky += vec3<f32>(nature.wind.w * 3.0);
    // Sous l'horizon : sol sombre (il est en général caché par le terrain).
    if rd.y < 0.0 {
        sky = mix(sky, nature.fog_color.rgb * 0.6, clamp(-rd.y * 8.0, 0.0, 1.0));
    }
    return sky;
}

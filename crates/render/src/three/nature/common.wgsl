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
    // xy : vent (X, Z) en m/s ; z : 1 s'il neige ; w : éclair d'un ciel simple (0..1),
    // ou, en négatif, lueur des éclairs d'un ciel vivant.
    wind: vec4<f32>,
    // rgb : teinte saisonnière du feuillage ; w : échelle de la lumière du ciel (`Sky::scale`).
    tint: vec4<f32>,
    // rgb : couleur du brouillard (horizon) ; w : hauteur caractéristique du brouillard.
    fog_color: vec4<f32>,
    // rgb : lumière ambiante (ciel) ; w : 0 sans ciel (fond uni, dans `fog_color`).
    ambient: vec4<f32>,
    // xyz : origine de l'image dans le monde (phase 113) ; les positions en partent.
    // w : part de l'air laissée sous soi (phase 170) : 0 au sol, 1 dans l'espace.
    origin: vec4<f32>,
    // Phase 170, astre sous la caméra. xyz : son centre vu de la caméra ; w : rayon (km).
    // `planet_turn` : son orientation (quaternion).
    // `planet_air` : x altitude (km), y épaisseur de l'air (km), z 1 s'il est vivant, w pixel (rad).
    planet: vec4<f32>,
    planet_turn: vec4<f32>,
    planet_air: vec4<f32>,
    // Phase 211. rgb : lueur du ciel de nuit ; w : aplatissement du soleil par la réfraction.
    night: vec4<f32>,
    // rgb : couleur et force du soleil (blanc : le nôtre) ; w : son rayon apparent (rad).
    sun_look: vec4<f32>,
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
    return (air.r * phase_r + air.m * phase_m) * nature.sun_look.rgb;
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
        + vec3<f32>(nature.origin.x, 0.0, nature.origin.z);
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

// Point de l'image, avec sa vraie hauteur : l'origine de l'image monte avec un vaisseau.
fn in_world(p: vec3<f32>) -> vec3<f32> {
    return p + vec3<f32>(0.0, nature.origin.y, 0.0);
}

fn unturned(v: vec3<f32>) -> vec3<f32> {
    let q = vec4<f32>(-nature.planet_turn.xyz, nature.planet_turn.w);
    return v + 2.0 * cross(q.xyz, cross(q.xyz, v) + q.w * v);
}

// Bruit dont le détail suit la taille d'un pixel : `finest` est le plus petit motif visible.
fn relief(p: vec3<f32>, finest: f32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var size = 1.0;
    var q = p;
    for (var i = 0; i < 13; i++) {
        let seen = clamp(size / finest - 1.0, 0.0, 1.0);
        if seen <= 0.0 {
            sum += amp;
            break;
        }
        sum += mix(0.5, noise3(q), seen) * amp;
        q = q * 2.03 + vec3<f32>(1.7, 9.2, 3.1);
        size /= 2.03;
        amp *= 0.5;
    }
    return sum;
}

// Rayon d'un pixel ramené au motif d'un bruit de fréquence `f`.
fn planet_ground(n: vec3<f32>, finest: f32, alive: f32) -> vec4<f32> {
    if alive < 0.5 {
        let mare = clamp((relief(n * 1.7 + 3.0, finest * 1.7) - 0.46) * 6.0, 0.0, 1.0);
        var shade = 0.16 + 0.12 * mare + 0.16 * (relief(n * 14.0, finest * 14.0) - 0.5);
        var scale = 5.0;
        for (var i = 0; i < 9; i++) {
            if finest * scale > 0.3 {
                break;
            }
            let p = n * scale;
            let cell = floor(p);
            let jitter = vec3<f32>(hash31(cell + 0.31), hash31(cell + 5.7), hash31(cell + 9.1));
            let size = 0.12 + 0.16 * hash31(cell + 3.3);
            let d = length(p - cell - 0.3 - jitter * 0.4) / size;
            shade += (smoothstep(0.75, 0.9, d) * 0.05 - 0.03) * (1.0 - smoothstep(0.9, 1.1, d));
            scale *= 2.3;
        }
        return vec4<f32>(max(shade, 0.03) * vec3<f32>(1.0, 0.97, 0.92), 0.0);
    }
    let land = relief(n * 2.1 + 8.0, finest * 2.1) - 0.5;
    let cold = clamp(abs(n.y) + 0.12 * (relief(n * 6.0, finest * 6.0) - 0.5), 0.0, 1.0);
    let snow = clamp((cold - 0.86) * 14.0, 0.0, 1.0);
    if land < 0.0 {
        let shore = exp(land * 60.0);
        let sea = mix(vec3<f32>(0.006, 0.022, 0.065), vec3<f32>(0.02, 0.11, 0.14), shore);
        return vec4<f32>(mix(sea, vec3<f32>(0.75), snow), 1.0 - snow);
    }
    let dry = clamp(relief(n * 3.3 + 11.0, finest * 3.3) * 4.0 - 1.7 - abs(cold - 0.35), 0.0, 1.0);
    let grain = 0.7 + 0.6 * relief(n * 40.0, finest * 40.0);
    var color = mix(vec3<f32>(0.035, 0.07, 0.022), vec3<f32>(0.32, 0.18, 0.075), dry) * grain;
    color = mix(color, vec3<f32>(0.17, 0.14, 0.11), clamp(land * 6.0 - 1.2, 0.0, 1.0));
    return vec4<f32>(mix(color, vec3<f32>(0.75), snow), 0.0);
}

// L'astre sous la caméra, son air et ses nuages, à partir du fond `behind`. En kilomètres.
fn planet_view(rd: vec3<f32>, behind: vec3<f32>) -> vec3<f32> {
    let radius = nature.planet.w;
    let center = nature.planet.xyz;
    let h = max(nature.planet_air.x, 0.001);
    let air = nature.planet_air.y;
    let alive = nature.planet_air.z;
    let sun = nature.sun.xyz;
    // Le soleil sans air (3,4) sur une surface mate.
    let power = 1.08 * nature.tint.w;
    let b = dot(center, rd);
    // `b² − (|c|² − R²)`, écrit avec l'altitude pour rester juste tout près du sol.
    let near = h * (2.0 * radius + h);
    let disc = b * b - near;
    let hit = b > 0.0 && disc > 0.0;
    var color = behind;
    var t = max(b, 0.0);
    if hit {
        t = near / (b + sqrt(disc));
    }
    let n = normalize(rd * t - center);
    let day = dot(n, sun);
    // Jour, crépuscule, nuit : l'air adoucit la limite.
    let soft = select(0.01, 0.12, air > 0.0);
    let lit = smoothstep(-soft, soft, day);
    if hit {
        let slant = max(dot(n, -rd), 0.03);
        let finest = 2.0 * t * nature.planet_air.w / (radius * sqrt(slant));
        let at = unturned(n);
        let ground = planet_ground(at, finest, alive);
        color = ground.rgb * power * max(day, 0.0);
        if ground.w > 0.0 {
            let half_way = normalize(sun - rd);
            let glint = pow(max(dot(n, half_way), 0.0), 180.0);
            color += vec3<f32>(1.0, 0.92, 0.8) * glint * ground.w * 1.6 * lit;
        }
        if alive > 0.5 {
            let swirl = vec3<f32>(at.x, at.y * 2.4, at.z) * 3.4;
            let warp = vec3<f32>(relief(swirl, 0.05), relief(swirl + 7.0, 0.05), 0.0);
            let q = swirl + warp * 2.0;
            let c = relief(q, finest * 3.4) + 0.25 * (relief(q * 9.0, finest * 31.0) - 0.5);
            let cover = smoothstep(0.55, 0.74, c) * 0.92;
            color = mix(color, vec3<f32>(0.8) * power * max(day, 0.0), cover);
        }
    }
    if air > 0.0 {
        // Masse d'air traversée, en épaisseurs verticales au sol.
        let low = select(max(length(rd * t - center) - radius, 0.0), 0.0, hit);
        // Air jusqu'à l'infini vu sous l'angle `c` : `1 / (c + ε)`, exact au zénith et, à
        // l'horizon, égal à `√(π R / 2 H)`.
        let e = 1.0 / sqrt(0.5 * PI * radius / air);
        let c = b / length(center);
        let above = exp(-h / air) / (abs(c) + e);
        var mass = above;
        if hit {
            mass = max(1.0 / (max(dot(n, -rd), 0.0) + e) - above, 0.0);
        } else if b > 0.0 {
            mass = max(2.0 / e * exp(-low / air) - above, 0.0);
        }
        let tau = vec3<f32>(0.046, 0.108, 0.265) * mass;
        let through = exp(-tau);
        // Soleil rasant : l'air rougit.
        let dusk = exp(-vec3<f32>(0.046, 0.108, 0.265) * 1.0 / max(day + 0.1, 0.03));
        let mu = dot(rd, sun);
        let phase = 0.75 * (1.0 + mu * mu);
        let glow = (1.0 - through) * dusk * lit * phase * power * 0.5;
        color = color * through + glow;
    }
    return color;
}

// Luminance du disque du soleil, avant l'échelle de la lumière.
const SUN_DISK: f32 = 60.0;

// Ciel complet vu dans la direction `rd` (HDR, avant tonemapping).
fn sky_radiance(rd: vec3<f32>) -> vec3<f32> {
    return sky_with(rd, heavens_light(rd, SUN_DISK * nature.tint.w));
}

// Même ciel sans le disque du soleil (phase 149 : image de référence).
fn sky_without_sun(rd: vec3<f32>) -> vec3<f32> {
    return sky_with(rd, vec3<f32>(0.0));
}

// `stars` : lumière des astres (`heavens_light`).
fn sky_with(rd: vec3<f32>, stars: vec3<f32>) -> vec3<f32> {
    var c = vec4<f32>(0.0, 0.0, 0.0, 1.0);
    if nature.origin.w < 0.3 {
        c = clouds(in_world(nature.camera.xyz), rd);
    }
    return sky_over(rd, stars, atmosphere(rd, nature.sun.xyz), c);
}

// Lueur de la nuit, ajoutée à l'air.
fn night_air() -> vec3<f32> {
    return nature.night.rgb;
}

// Couleur du disque du soleil dans la direction `rd` (0 à côté), aplati près de l'horizon.
fn sun_disk(rd: vec3<f32>) -> vec3<f32> {
    var d = rd - nature.sun.xyz;
    d.y /= nature.night.w;
    let r = nature.sun_look.w;
    return select(vec3<f32>(0.0), nature.sun_color.rgb, dot(d, d) < r * r);
}

// Lumière des seuls astres dans la direction `rd` ; `disk` : luminance du disque du soleil. Long à
// compiler, une copie par appel : un shader ne l'appelle qu'à un endroit par rayon.
fn heavens_light(rd: vec3<f32>, disk: f32) -> vec3<f32> {
    return celestial(rd, vec3<f32>(0.0), disk);
}

// Assemble le ciel : `stars` (`heavens_light`), `air` sans nuage, `c` nuages (couleur et
// transmittance).
fn sky_over(rd: vec3<f32>, stars: vec3<f32>, air: vec3<f32>, c: vec4<f32>) -> vec3<f32> {
    let vacuum = nature.origin.w;
    var sky = air * (1.0 - vacuum);
    // Nuit : un peu de bleu nuit et les astres.
    sky += night_air() * (1.0 - vacuum) + stars;
    if vacuum < 0.3 {
        sky = mix(sky, sky * c.a + c.rgb, 1.0 - vacuum / 0.3);
    }
    // Pluie / orage : ciel délavé, gris.
    let gray = dot(sky, vec3<f32>(0.3, 0.5, 0.2));
    sky = mix(sky, vec3<f32>(gray), nature.params.z * 0.6);
    sky += vec3<f32>(max(nature.wind.w, 0.0) * 3.0 * nature.tint.w);
    if vacuum > 0.0 && nature.planet.w > 0.0 {
        sky = mix(sky, planet_view(rd, sky), smoothstep(0.0, 0.5, vacuum));
    }
    // Sous l'horizon : sol sombre (il est en général caché par le terrain).
    if rd.y < 0.0 {
        sky = mix(sky, nature.fog_color.rgb * 0.6, clamp(-rd.y * 8.0, 0.0, 1.0) * (1.0 - vacuum));
    }
    return sky;
}

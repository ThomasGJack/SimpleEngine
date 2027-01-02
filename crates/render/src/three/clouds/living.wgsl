// Phase 159 — nuages du ciel vivant. Concaténé derrière `nature/common.wgsl` et `data.wgsl`.
//
// La forme vient d'une carte vue de dessus (`se_sky::SkyMap`) rongée par un bruit 3D ; la
// quantité d'eau vient du refroidissement de l'air qui monte. Tout est en mètres et en
// extinction par mètre.

@group(CLOUDS) @binding(1) var near_tex: texture_2d<f32>;
@group(CLOUDS) @binding(2) var far_tex: texture_2d<f32>;
@group(CLOUDS) @binding(3) var noise_tex: texture_3d<f32>;
@group(CLOUDS) @binding(4) var wrap: sampler;
@group(CLOUDS) @binding(6) var<storage, read> phases: array<vec4<f32>>;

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
    let a = (p - cloud_data.near_map.xy) / (2.0 * cloud_data.near_map.z) + 0.5;
    let edge = max(abs(a.x - 0.5), abs(a.y - 0.5));
    if edge > 0.5 {
        let b = (p - cloud_data.far_map.xy) / (2.0 * cloud_data.far_map.z) + 0.5;
        return textureSampleLevel(far_tex, cloud_edge, b, 0.0);
    }
    let near = textureSampleLevel(near_tex, cloud_edge, a, 0.0);
    if edge < 0.44 {
        return near;
    }
    let b = (p - cloud_data.far_map.xy) / (2.0 * cloud_data.far_map.z) + 0.5;
    return mix(near, textureSampleLevel(far_tex, cloud_edge, b, 0.0), (edge - 0.44) / 0.06);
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

// Nuage au point `p`, sans la pluie. `fine` : avec les petits détails.
fn cloud_matter(p: vec3<f32>, m: vec4<f32>, fine: bool) -> Matter {
    var out = Matter(0.0, 0.0, 0.0);
    let base = cloud_data.near_map.w;
    let q = p - vec3<f32>(cloud_data.drift.x, 0.0, cloud_data.drift.y);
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
            let frozen = smoothstep(cloud_data.far_map.w + 1500.0, cloud_data.far_map.w + 4500.0, p.y);
            // La glace, en gros cristaux, est bien moins opaque.
            out.water += density * (1.0 - frozen);
            out.ice += density * frozen * 0.25;
        }
    }
    if m.w > 0.003 && p.y > cloud_data.cirrus.z && p.y < cloud_data.cirrus.w {
        let n = textureSampleLevel(noise_tex, wrap, q / NOISE_SIZE * vec3<f32>(0.6, 1.0, 0.6), 0.0);
        let h = (p.y - cloud_data.cirrus.z) / (cloud_data.cirrus.w - cloud_data.cirrus.z);
        let slab = smoothstep(0.0, 0.5, h) * smoothstep(1.0, 0.85, h);
        out.ice += remap(n.r, 1.0 - m.w * slab, 1.0) * 0.006;
    }
    if cloud_data.stratus.x > 0.003 && p.y > cloud_data.stratus.y && p.y < cloud_data.stratus.z {
        let n = textureSampleLevel(noise_tex, wrap, q / NOISE_SIZE * vec3<f32>(0.9, 1.4, 0.9), 0.0);
        let h = (p.y - cloud_data.stratus.y) / (cloud_data.stratus.z - cloud_data.stratus.y);
        let slab = smoothstep(0.0, 0.15, h) * smoothstep(1.0, 0.7, h);
        let d = remap(mix(n.r, 1.0, cloud_data.stratus.x * cloud_data.stratus.x), 1.0 - cloud_data.stratus.x * slab, 1.0);
        out.water += smoothstep(0.0, 0.4, d) * 0.25 * PER_GRAM;
    }
    return out;
}

// Tout ce qu'il y a au point `p`, pluie comprise.
fn matter(p: vec3<f32>, m: vec4<f32>, fine: bool) -> Matter {
    var out = cloud_matter(p, m, fine);
    let base = cloud_data.near_map.w;
    let q = p - vec3<f32>(cloud_data.drift.x, 0.0, cloud_data.drift.y);
    // Pluie sous les nuages : extinction mesurée des averses, 0,25 R^0,67 par km.
    var rain = m.z * step(p.y, base + 400.0);
    rain += cloud_data.stratus.w * step(p.y, cloud_data.stratus.y);
    if rain > 0.01 {
        // Des traînées penchées par le vent. Au bord de l'averse, il n'en reste que quelques-unes :
        // sans cela, le rideau serait un cylindre aux bords droits.
        let lean = cloud_data.drift.xy / (length(cloud_data.drift.xy) + 1.0) * 0.6 * p.y;
        let at = vec3<f32>(q.x + lean.x, 0.35 * p.y, q.z + lean.y) / NOISE_SIZE;
        let wide = textureSampleLevel(noise_tex, wrap, at * 1.3, 0.0).g;
        // Les traînées fines ne comptent pas dans l'ombre : une lecture de moins.
        var thin = wide;
        if fine {
            thin = textureSampleLevel(noise_tex, wrap, at * vec3<f32>(6.1, 1.0, 6.1), 0.0).g;
        }
        let shaft = remap(0.7 * wide + 0.3 * thin, 0.3, 0.7);
        let there = smoothstep(0.0, 1.0, rain / (12.0 + 0.55 * rain) - 1.9 * (1.0 - shaft));
        out.rain = 0.00025 * pow(rain, 0.67) * (0.4 + 1.2 * thin) * there;
    }
    return out;
}

// Épaisseur optique vers le soleil depuis `p`, en `count` tronçons de plus en plus longs. Trop
// peu de tronçons effacent le liseré brillant des nuages à contre-jour.
fn sun_depth(p: vec3<f32>, sun: vec3<f32>, count: f32) -> f32 {
    var tau = 0.0;
    var before = 0.0;
    var after = 240.0 / count;
    // Jusqu'au sommet du plus haut nuage : quand le soleil est bas, l'ombre d'un voisin vient de loin.
    let top = max(cloud_data.cirrus.w, cloud_data.stratus.z);
    let reach = clamp((top - p.y) / max(sun.y, 0.05), 600.0, 24000.0);
    let growth = pow(reach / after, 1.0 / (count - 1.0));
    for (var i = 0; i < i32(count); i++) {
        let q = p + sun * 0.5 * (before + after);
        let m = matter(q, cloud_map(q.xz), before < 500.0 && q.y > cloud_data.near_map.w - 60.0);
        tau += (m.water + m.ice + m.rain) * (after - before);
        before = after;
        after *= growth;
    }
    return tau;
}

// Pas vers le soleil quand le regard en fait `steps`.
fn sun_steps_of(steps: f32) -> f32 {
    return clamp(floor(steps / 5.0), 10.0, 16.0);
}

// Épaisseurs optiques qu'il reste au-dessus et au-dessous de `p`, d'après la carte.
fn depths(p: vec3<f32>, map: vec4<f32>) -> vec2<f32> {
    var out = vec2<f32>(0.0);
    let above = p.y - cloud_data.near_map.w;
    let left = map.x * 1000.0 - above;
    if map.y > 0.003 && left > 0.0 {
        out.x += left * min(0.12 + (above + 0.5 * left) * 0.00055, 2.5) * PER_GRAM * map.y;
        out.y += max(above, 0.0) * min(0.12 + above * 0.000275, 2.5) * PER_GRAM * map.y;
    }
    if cloud_data.stratus.x > 0.003 {
        let layer = 0.25 * PER_GRAM * cloud_data.stratus.x;
        let thick = cloud_data.stratus.z - cloud_data.stratus.y;
        out.x += layer * clamp(cloud_data.stratus.z - p.y, 0.0, thick);
        out.y += layer * clamp(p.y - cloud_data.stratus.y, 0.0, thick);
    }
    return out;
}

// Lumière qui a rebondi, réglée sur l'image de référence goutte à goutte (`reference.wgsl`,
// écarts dans `docs/lumiere.md`). Part encore dirigée vers l'avant : force, perte avec la
// profondeur, étroitesse.
const AHEAD: f32 = 0.984;
const AHEAD_FADE: f32 = 0.136;
const AHEAD_G: f32 = 0.575;
// Part qui va partout : force, manque près de la peau du nuage et profondeur où il se comble.
const SPREAD: f32 = 7.11;
const SPREAD_SKIN: f32 = 0.547;
const SPREAD_BUILD: f32 = 0.029;
// Part renvoyée vers le soleil par les premiers rebonds : force et perte avec la profondeur.
const BACK: f32 = 0.511;
const BACK_FADE: f32 = 0.221;
// Résistance d'un nuage à la diffusion par épaisseur optique.
const LEAK: f32 = 0.113;
// Poids du courant de lumière : un nuage gris est plus clair au zénith qu'à l'horizon.
const TILT: f32 = 0.831;

// Tronçons d'une sortie (`way_out`) : la pluie, loin sous le nuage, se contente de deux.
var<private> outs: i32 = 3;

// Facilité de sortir du nuage depuis `p` vers `dir` : 1 au bord, presque 0 au fond. Une lumière
// qui rebondit au hasard traverse une épaisseur optique `tau` en proportion de `1 / (1 + b tau)`.
fn way_out(p: vec3<f32>, dir: vec3<f32>) -> f32 {
    var tau = 0.0;
    var before = 0.0;
    var after = select(100.0, 200.0, outs < 3);
    for (var i = 0; i < outs; i++) {
        let q = p + dir * 0.5 * (before + after);
        let m = cloud_matter(q, cloud_map(q.xz), false);
        tau += (m.water + m.ice) * (after - before);
        before = after;
        after *= select(3.2, 5.12, outs < 3);
    }
    return 1.0 / (1.0 + LEAK * tau);
}

// Lumière renvoyée vers l'œil par une goutte à la profondeur `tau` du soleil. Trois parts :
// la première diffusion, exacte ; les suivantes, encore dirigées vers l'avant ; et la lumière
// qui a tant rebondi qu'elle va partout. Cette dernière suit l'équation de diffusion sans
// absorption : ce qui entre par une face arrive en `p` selon sa part parmi toutes les sorties
// (haut, bas, vers le soleil, à l'opposé, sur les côtés).
fn cloud_scatter(p: vec3<f32>, tau: f32, single: vec3<f32>, rd: vec3<f32>, sides: vec2<f32>) -> vec3<f32> {
    let mu = dot(rd, cloud_data.toward.xyz);
    let hg = (1.0 - AHEAD_G * AHEAD_G) / (4.0 * PI * pow(1.0 + AHEAD_G * AHEAD_G - 2.0 * AHEAD_G * mu, 1.5));
    let ahead = AHEAD * hg * exp(-tau * AHEAD_FADE);
    let sun = cloud_data.toward.xyz;
    let u = normalize(cross(sun, vec3<f32>(0.0, 1.0, 0.0)) + vec3<f32>(1e-4, 0.0, 0.0));
    let v = cross(u, sun);
    let lit = 1.0 / (1.0 + LEAK * tau);
    let away = way_out(p, -sun);
    let left = way_out(p, u);
    let right = way_out(p, -u);
    let above = way_out(p, v);
    let below = way_out(p, -v);
    let across = left + right + above + below;
    let all = lit + away + across;
    // Courant de lumière, du soleil vers les autres sorties : il éclaire surtout ce qu'il pousse.
    let flow = (u * (left - right) + v * (above - below) - sun * away) * lit / all;
    let skin = 1.0 - SPREAD_SKIN * exp(-tau * SPREAD_BUILD);
    let spread = SPREAD / (4.0 * PI) * skin * max(lit / all - TILT * dot(flow, rd), 0.0);
    let up = 1.0 / (1.0 + LEAK * sides.x);
    let down = 1.0 / (1.0 + LEAK * sides.y);
    let side = 0.5 * across;
    let share = up + down + 2.0 * side;
    let fall = TILT * rd.y * up * down;
    let around = (cloud_data.sky.rgb * max(up + side + fall, 0.0) + cloud_data.ground.rgb * max(down + side - fall, 0.0)) / share;
    return cloud_data.sun.rgb * (single * exp(-tau) + vec3<f32>(ahead + spread + BACK * max(-mu, 0.0) * exp(-tau * BACK_FADE) / (4.0 * PI))) + around;
}

// Couleur d'un éclair : air porté à 30 000 K environ.
const FLASH: vec3<f32> = vec3<f32>(0.72, 0.8, 1.0);

struct CloudLight {
    color: vec3<f32>,
    transmit: f32,
    // Distance moyenne de la matière vue (m).
    distance: f32,
    // Lumière des éclairs en cours, en plus de `color` : la Voûte ne la reprend pas d'une image à
    // l'autre.
    flash: vec3<f32>,
};

// Épaisseur optique d'un pas dans un nuage : plus longue, la lumière du fond compterait trop.
const OPAQUE_STEP: f32 = 0.6;

// Point du rayon à `far` mètres, la Terre étant ronde.
fn on_ray(ro: vec3<f32>, rd: vec3<f32>, far: f32) -> vec3<f32> {
    let p = ro + rd * far;
    return vec3<f32>(p.x, p.y + far * far * (1.0 - rd.y * rd.y) / (2.0 * EARTH_R), p.z);
}

// Pas dans la pluie qui se partagent un calcul de lumière. Sous un nuage, elle ne change que sur des
// centaines de mètres, et la chercher coûte plus de vingt lectures du ciel.
const RAIN_SHARE: u32 = 12u;
// Longueur d'un pas sous les nuages, en pas ordinaires. Un rideau vu de loin a un bord et des traînées,
// que des pas plus longs couvrent de grain.
const RAIN_STRIDE: f32 = 2.0;
// La même quand l'œil est sous l'averse : tout près, elle n'est qu'un voile sans bord.
const SOAKED_STRIDE: f32 = 3.0;
const SOAKED_REACH: f32 = 3000.0;

// Part encore visible sous laquelle le fond d'un nuage garde la lumière du dernier point calculé. Elle
// n'y change plus que lentement, et la chercher coûte une trentaine de lectures du ciel.
const DEEP: f32 = 0.25;
// Face au soleil, le bord d'un nuage brille par transparence et sa lumière change vite : presque tout
// y est calculé.
const DEEP_BACKLIT: f32 = 0.05;

// Marche dans les nuages depuis `ro` vers `rd`, jusqu'à `limit` mètres, avec `steps` pas.
fn march_clouds(ro: vec3<f32>, rd: vec3<f32>, limit: f32, jitter: f32, steps: f32) -> CloudLight {
    var out = CloudLight(vec3<f32>(0.0), 1.0, 0.0, vec3<f32>(0.0));
    // La Terre est ronde : au loin, les nuages descendent sous l'horizon.
    let top = max(cloud_data.cirrus.w, cloud_data.stratus.z);
    var t0 = 0.0;
    var t1 = min(limit, FARTHEST);
    if rd.y > 0.0 {
        t1 = min(t1, max(top - ro.y, 0.0) / max(rd.y, 1e-4));
    }
    let sun = cloud_data.toward.xyz;
    let mu = dot(rd, sun);
    let phase_water = phase(0u, mu);
    let phase_ice = phase(1u, mu);
    let phase_rain = phase(2u, mu);
    // Pas plus longs au loin, plus courts là où il y a un nuage à trouver. Le bord d'un nuage est
    // cherché par moitiés, puis les pas repartent courts et s'allongent : la surface vue ne dépend
    // presque plus du décalage de chaque pixel, donc pas de grain.
    let fineness = 72.0 / steps;
    let sun_steps = sun_steps_of(steps);
    // Sous cette hauteur, pas une goutte de nuage.
    let lowest = min(cloud_data.near_map.w - 60.0, select(1e6, cloud_data.stratus.y, cloud_data.stratus.x > 0.003));
    let dry = cloud_data.ground.w < 0.5;
    let deep = mix(DEEP, DEEP_BACKLIT, smoothstep(0.3, 0.7, mu));
    var t = t0;
    var weight = 0.0;
    var inside = false;
    var crowded = false;
    var soaked = false;
    var clear = 0.0;
    var stride = 0.0;
    var last = 1e-3;
    // Lumière de la pluie, et pas à faire avant de la recalculer.
    var rain_light = vec3<f32>(0.0);
    var rain_left = 0u;
    // Lumière du dernier point calculé dans ce nuage.
    var deep_light = vec3<f32>(0.0);
    var deep_known = false;
    for (var i = 0; i < i32(steps) * 2 && t < t1; i++) {
        let open = max(60.0, t * 0.05) * fineness;
        var dt = open * select(1.0, 0.5, crowded);
        if inside {
            dt = min(min(stride, open * 0.5), max(OPAQUE_STEP / last, 5.0));
        }
        // Là où il n'y a que de la pluie, aucun bord à trouver : des pas plus longs.
        let long = open * select(RAIN_STRIDE, SOAKED_STRIDE, soaked && t < SOAKED_REACH);
        let below = !inside && on_ray(ro, rd, t).y < lowest && on_ray(ro, rd, t + long).y < lowest;
        if below {
            dt = long;
        }
        // Le dernier pas s'arrête au décor : au-delà, la pluie ne cache rien.
        dt = min(dt, t1 - t);
        let here = t + dt * jitter;
        let p = on_ray(ro, rd, here);
        // Sous les nuages et sans pluie nulle part, il n'y a que de l'air : le rayon monte sans rien
        // lire. Le dernier de ces pas lit la carte, dont dépend la longueur du suivant.
        if below && dry && dt == long && p.y > -200.0 {
            let after = t + dt;
            let next = max(60.0, after * 0.05) * fineness * RAIN_STRIDE;
            if on_ray(ro, rd, after).y < lowest && on_ray(ro, rd, after + next).y < lowest {
                crowded = false;
                clear = here;
                t = after;
                continue;
            }
        }
        crowded = false;
        // Sous tout, et la Terre ne remonte pas d'ici la fin du rayon : plus rien à voir.
        if p.y < -200.0 && on_ray(ro, rd, t1).y < -200.0 {
            break;
        }
        if p.y > top || p.y < -200.0 {
            inside = false;
            clear = here;
            t += dt;
            continue;
        }
        let map = cloud_map(p.xz);
        crowded = map.y > 0.003;
        let fine = open < 800.0;
        // Tout près sous l'averse, les traînées fines ne se distinguent pas.
        var m = matter(p, map, fine && !(soaked && t < SOAKED_REACH && p.y < lowest));
        if i == 0 {
            soaked = p.y < lowest && map.z + cloud_data.stratus.w > 0.01;
        }
        // Loin de l'œil, le pied du rideau de pluie se perd dans la brume, au lieu de finir par un
        // trait droit là où le décor s'arrête.
        m.rain *= mix(1.0, smoothstep(-50.0, 500.0, p.y), smoothstep(5000.0, 12000.0, here));
        let sigma = m.water + m.ice + m.rain;
        let cloudy = m.water + m.ice > 1e-6;
        if cloudy && !inside {
            var edge = here;
            for (var k = 0; k < 5; k++) {
                let middle = 0.5 * (clear + edge);
                let q = on_ray(ro, rd, middle);
                let there = cloud_matter(q, cloud_map(q.xz), fine);
                if there.water + there.ice > 1e-6 {
                    edge = middle;
                } else {
                    clear = middle;
                }
            }
            t = edge;
            stride = max(20.0, edge * 0.002) * fineness;
            inside = true;
            deep_known = false;
            last = max(sigma, 1e-5);
            continue;
        }
        inside = cloudy;
        last = max(sigma, 1e-5);
        stride *= 1.5;
        t += dt;
        if !cloudy {
            clear = here;
        }
        if sigma < 1e-6 {
            continue;
        }
        var light = rain_light;
        if cloudy && deep_known && out.transmit < deep {
            light = deep_light;
        } else if cloudy || rain_left == 0u {
            // La pluie, diffuse, se contente d'une ombre grossière : sous une averse, elle remplit
            // l'écran. Elle est éclairée au milieu des pas qui partagent ce calcul.
            // L'œil sous l'averse n'en voit que le début : deux fois moins de calculs suffisent.
            let share = select(RAIN_SHARE, 2u * RAIN_SHARE, soaked);
            var q = p;
            var over = map;
            if !cloudy {
                q = on_ray(ro, rd, min(here + 0.5 * f32(share - 1u) * dt, t1));
                over = cloud_map(q.xz);
            }
            let tau = sun_depth(q, sun, select(4.0, sun_steps, cloudy));
            let single = (phase_water * m.water + phase_ice * m.ice + phase_rain * m.rain) / sigma;
            outs = select(2, 3, cloudy);
            light = cloud_scatter(q, tau, single, rd, depths(q, over));
            if cloudy {
                deep_light = light;
                deep_known = true;
            } else {
                rain_light = light;
                rain_left = share;
            }
        }
        if !cloudy {
            rain_left -= 1u;
        }
        var bright = 0.0;
        // L'éclair est dans le nuage : la pluie n'en reçoit que ce qui sort par sa base.
        let under = exp(min(p.y - cloud_data.near_map.w, 0.0) / 500.0);
        for (var k = 0; k < 4; k++) {
            let flash = cloud_data.flashes[k];
            if flash.w > 0.0 {
                let away = flash.xyz - p;
                let d2 = dot(away, away) + 90000.0;
                // La lumière diffuse dans le nuage : elle faiblit vite, mais l'éclaire en entier.
                bright += under * flash.w * exp(-sqrt(d2) / 1800.0) * 3e6 / d2;
            }
        }
        let kept = exp(-sigma * dt);
        let part = out.transmit * (1.0 - kept);
        out.color += part * light;
        out.flash += part * bright * FLASH * nature.tint.w;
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
    if cloud_data.cirrus.x <= 0.003 || rd.y < 0.015 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let t = max(cloud_data.cirrus.y - ro.y, 0.0) / rd.y;
    if t <= 0.0 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let p = (ro + rd * t).xz - cloud_data.drift.zw;
    // Filaments couchés d'ouest en est.
    let along = vec2<f32>(1.0, 0.0);
    let s = vec2<f32>(dot(p, along) * 0.22, dot(p, vec2<f32>(-along.y, along.x)));
    let bend = textureSampleLevel(noise_tex, wrap, vec3<f32>(p / 60000.0, 0.31), 0.0).rg - 0.5;
    let a = textureSampleLevel(noise_tex, wrap, vec3<f32>(s / 16000.0 + bend * 0.35, 0.13), 0.0);
    let b = textureSampleLevel(noise_tex, wrap, vec3<f32>(s / 5200.0 + bend, 0.67), 0.0);
    let patches = textureSampleLevel(noise_tex, wrap, vec3<f32>(p / 45000.0, 0.83), 0.0).r;
    let cover = cloud_data.cirrus.x;
    let strands = remap(a.g * 0.65 + b.b * 0.35, 0.62 - cover * 0.45, 0.95);
    let tau = strands * smoothstep(1.0 - cover * 1.2, 1.25 - cover * 0.8, patches + 0.25) * (0.3 + 0.7 * cover);
    let slant = min(tau / max(rd.y, 0.08), 3.0);
    let mu = dot(rd, cloud_data.toward.xyz);
    let lit = cloud_data.sun.rgb * (phase(1u, mu) + vec3<f32>(0.03)) + cloud_data.sky.rgb * 0.5;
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

// Trait des éclairs qui touchent le sol, vu dans la direction `rd` : une ligne brisée.
fn bolts(ro: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    var glow = 0.0;
    for (var k = 0; k < 4; k++) {
        let flash = cloud_data.flashes[k];
        let bolt = cloud_data.bolts[k];
        if flash.w <= 0.0 || bolt.w < 0.5 {
            continue;
        }
        var a = flash.xyz;
        var nearest = 1e9;
        for (var i = 1; i <= 14; i++) {
            let f = f32(i) / 14.0;
            let swing = (vec2<f32>(hash21(vec2<f32>(bolt.z, f * 31.0)), hash21(vec2<f32>(f * 57.0, bolt.z))) - 0.5)
                * 420.0 * (1.0 - f * f);
            let at = mix(flash.xz, bolt.xy, f) + swing;
            let b = vec3<f32>(at.x, flash.y * (1.0 - f), at.y);
            // Écart (en radians) entre le regard et ce segment.
            let along = b - a;
            let w = ro - a;
            let d = dot(rd, along);
            let e = dot(along, along);
            let s = clamp((dot(along, w) - d * dot(rd, w)) / max(e - d * d, 1.0), 0.0, 1.0);
            let q = a + along * s - ro;
            let t = dot(q, rd);
            if t > 0.0 {
                nearest = min(nearest, length(q - rd * t) / t);
            }
            a = b;
        }
        glow += flash.w * (40.0 * exp(-pow(nearest / 0.0012, 2.0)) + 0.6 * exp(-nearest / 0.012));
    }
    return FLASH * glow * nature.tint.w;
}

// Ciel sans nuage dans la direction `dir` : même physique que `atmosphere`, avec des tronçons serrés
// près de l'œil. À l'horizon, le trajet dépasse 800 km : en tronçons égaux, le premier serait déjà si
// long qu'il n'y resterait plus de bleu, et l'horizon deviendrait jaune en plein jour.
fn clear_air(dir: vec3<f32>, sun: vec3<f32>) -> vec3<f32> {
    return air_color(clear_air_light(dir, sun), dot(air_direction(dir), sun));
}

fn clear_air_light(dir: vec3<f32>, sun: vec3<f32>) -> AirLight {
    let rd = air_direction(dir);
    let ro = vec3<f32>(0.0, EARTH_R + 2.0, 0.0);
    let far = ray_sphere(ro, rd, ATMO_R).y;
    var sum_r = vec3<f32>(0.0);
    var sum_m = vec3<f32>(0.0);
    var crossed = vec2<f32>(0.0);
    var before = 0.0;
    let count = 16.0;
    for (var i = 1.0; i <= count; i += 1.0) {
        let after = far * i * i / (count * count);
        let seg = after - before;
        let p = ro + rd * 0.5 * (before + after);
        before = after;
        let h = length(p) - EARTH_R;
        let here = vec2<f32>(exp(-h / H_R), exp(-h / H_M)) * seg;
        // Le soleil est caché par la Terre.
        let low = dot(p, sun);
        if low < 0.0 && dot(p, p) - low * low < EARTH_R * EARTH_R {
            crossed += here;
            continue;
        }
        let to_sun = ray_sphere(p, sun, ATMO_R).y / 16.0;
        var above = vec2<f32>(0.0);
        for (var j = 0.0; j < 4.0; j += 1.0) {
            let up = length(p + sun * to_sun * (j * j + j + 0.5)) - EARTH_R;
            above += vec2<f32>(exp(-up / H_R), exp(-up / H_M)) * to_sun * (2.0 * j + 1.0);
        }
        let tau = crossed + 0.5 * here + above;
        let kept = exp(-(BETA_R * tau.x + vec3<f32>(BETA_M * 1.1 * tau.y)));
        sum_r += kept * here.x;
        sum_m += kept * here.y;
        crossed += here;
    }
    return AirLight(sum_r * BETA_R * SUN_POWER, sum_m * BETA_M * SUN_POWER);
}

// Ce qui est derrière les nuages : air, astres (`stars`, voir `heavens_light`), cirrus (`veil`),
// sol sous l'horizon et traits des éclairs.
fn behind_clouds(ro: vec3<f32>, rd: vec3<f32>, air: vec3<f32>, veil: vec4<f32>, stars: vec3<f32>) -> vec3<f32> {
    var sky = air + stars;
    sky = sky * veil.a + veil.rgb;
    // Sous l'horizon : sol sombre, en général caché par le terrain.
    if rd.y < 0.0 {
        sky = mix(sky, cloud_data.ground.rgb, clamp(-rd.y * 8.0, 0.0, 1.0));
    }
    return sky + bolts(ro, rd);
}

// Ciel vivant complet dans la direction `rd`. `stars` : lumière des astres.
fn living_sky(eye: vec3<f32>, rd: vec3<f32>, jitter: f32, stars: vec3<f32>, steps: f32) -> vec3<f32> {
    let ro = in_world(eye);
    let air = (clear_air(rd, nature.sun.xyz) + night_air()) * (1.0 - nature.origin.w);
    let sky = behind_clouds(ro, rd, air, cirrus_veil(ro, rd), stars);
    let c = march_clouds(ro, rd, FARTHEST, jitter, steps);
    if c.transmit >= 1.0 {
        return sky;
    }
    let clear = haze(c.distance, rd);
    return sky * c.transmit + (c.color + c.flash) * clear + air * (1.0 - clear) * (1.0 - c.transmit);
}

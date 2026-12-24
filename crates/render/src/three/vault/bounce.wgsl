// Phase 159 — rebonds : la lumière qui a traversé un nuage de goutte en goutte, mesurée au lieu
// d'être estimée. Concaténé derrière `vault.wgsl` et `clouds/paths.wgsl`.
//
// `cloud_scatter` estime cette lumière d'après six directions : juste en moyenne, trop faible au
// sommet des nuages et trop forte sur leurs flancs. Ici, quelques rayons par image rebondissent
// pour de vrai. L'écart entre leur lumière et celle du modèle est cumulé dans une carte de toutes
// les directions, vue depuis une ancre qui suit le vent ; la Voûte corrige chaque nuage du rapport
// qu'elle y lit.

struct Bounce {
    // xyz : place de l'ancre vue de la précédente ; w : 1 si elle a bougé.
    moved: vec4<f32>,
    // x : part gardée des images passées, y : rayons retenus au plus par point,
    // z : rayons de cette image par point, w : numéro d'image.
    count: vec4<f32>,
    // x : 1 si l'eau reflète aussi le ciel.
    show: vec4<f32>,
};

@group(3) @binding(0) var<uniform> bounce: Bounce;
// Par point : écart cumulé, lumière du modèle cumulée, nombre de rayons, distance du nuage (m).
@group(3) @binding(1) var kept_light: texture_2d<f32>;

// Rebonds suivis avant de laisser le modèle finir. Moins laisserait un nuage épais trop sombre.
const MOST_BOUNCES: i32 = 100;
// Rayons à partir desquels la mesure compte pour moitié : avant, le hasard se verrait.
const TRUST: f32 = 250.0;
// Distance supposée tant qu'aucun nuage n'a été rencontré (m).
const SOMEWHERE: f32 = 4000.0;

fn luminance_of(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

struct Drop {
    // Lumière du modèle renvoyée vers l'œil, et ce qui y a déjà rebondi.
    all: f32,
    bounced: f32,
    // Lumière directe du soleil renvoyée vers l'œil si rien ne lui faisait d'ombre.
    direct: f32,
};

// Ce que le modèle affiche pour une goutte en `p`.
fn modelled(p: vec3<f32>, m: Matter, rd: vec3<f32>) -> Drop {
    let sun = cloud_data.toward.xyz;
    let mu = dot(rd, sun);
    let single = (phase(0u, mu) * m.water + phase(1u, mu) * m.ice + phase(2u, mu) * m.rain) / max(m.water + m.ice + m.rain, 1e-9);
    let tau = sun_depth(p, sun, 12.0);
    let all = luminance_of(cloud_scatter(p, tau, single, rd, depths(p, cloud_map(p.xz))));
    let direct = luminance_of(cloud_data.sun.rgb * single);
    return Drop(all, all - direct * exp(-tau), direct);
}

// Goutte, cristal ou pluie : ligne de la table de phase, tirée selon ce qu'il y a.
fn kind(m: Matter) -> u32 {
    let pick = roll() * (m.water + m.ice + m.rain);
    return select(select(2u, 1u, pick < m.water + m.ice), 0u, pick < m.water);
}

// Première goutte vue depuis `ro`. Le vide sous les nuages est sauté, et le plafond est relu moins
// souvent au loin.
fn first_drop(ro: vec3<f32>, rd: vec3<f32>) -> Meeting {
    var out: Meeting;
    let low = floor_of_clouds();
    let top = max(cloud_data.cirrus.w, cloud_data.stratus.z);
    var t = 0.0;
    if ro.y < low {
        // Sous l'horizon, la rondeur de la Terre ne ramène un nuage qu'à des dizaines de kilomètres.
        if rd.y <= 0.002 {
            return out;
        }
        t = 0.9 * (low - ro.y) / rd.y;
    }
    for (var i = 0; i < 600 && t < FARTHEST; i++) {
        let p = on_ray(ro, rd, t);
        if p.y > top + 50.0 && rd.y >= 0.0 || p.y < 0.0 {
            break;
        }
        let most = ceiling_of(p.y, cloud_map(p.xz));
        let part = max(40.0, t * 0.01);
        let step = -log(max(1.0 - roll(), 1e-7)) / most;
        if step > part {
            t += part;
            continue;
        }
        t += step;
        let q = on_ray(ro, rd, t);
        let m = matter(q, cloud_map(q.xz), true);
        if roll() * most < m.water + m.ice + m.rain {
            out.found = true;
            out.at = q;
            out.distance = t;
            out.m = m;
            return out;
        }
    }
    return out;
}

// Lumière qui arrive à `first`, renvoyée vers l'œil, moins celle du modèle. L'ombre du soleil est
// mesurée aussi : près de lui, elle fait presque tout l'éclat d'un voile mince.
fn surplus(first: Meeting, eye: vec3<f32>, drop: Drop) -> f32 {
    let sun = cloud_data.toward.xyz;
    let sunlight = luminance_of(cloud_data.sun.rgb);
    var hit = first;
    var rd = eye;
    var sum = drop.direct * sunlit(first.at, sun) - drop.all;
    for (var b = 1; b <= MOST_BOUNCES; b++) {
        rd = scatter(rd, kind(hit.m));
        hit = meet(hit.at, rd, false);
        if !hit.found {
            return sum + luminance_of(select(cloud_data.ground.rgb, cloud_data.sky.rgb, rd.y > 0.0));
        }
        // Comme dans la référence : le pic étroit des gouttes, adouci après un rebond.
        let row = kind(hit.m);
        let soft = select(row, select(3u, 4u, b > 3), row == 0u);
        sum += sunlight * luminance_of(phase(soft, dot(rd, sun))) * exp(-sun_depth(hit.at, sun, 12.0));
    }
    return sum + modelled(hit.at, hit.m, rd).bounced;
}

fn in_view(toward: vec3<f32>) -> bool {
    let clip = vault.view_proj * vec4<f32>(vault.eye.xyz + toward, 1.0);
    return clip.w > 0.0 && all(abs(clip.xy) < vec2<f32>(1.1 * clip.w));
}

// Point de la carte gardée dans la direction `dir`, entre ses quatre voisins.
fn read_kept(dir: vec3<f32>) -> vec4<f32> {
    let side = i32(textureDimensions(kept_light).x);
    let at = sphere_to_square(dir) * f32(side) - 0.5;
    let i = vec2<i32>(floor(at));
    let f = at - floor(at);
    let last = vec2<i32>(side - 1);
    let zero = vec2<i32>(0);
    let a = textureLoad(kept_light, clamp(i, zero, last), 0);
    let b = textureLoad(kept_light, clamp(i + vec2<i32>(1, 0), zero, last), 0);
    let c = textureLoad(kept_light, clamp(i + vec2<i32>(0, 1), zero, last), 0);
    let d = textureLoad(kept_light, clamp(i + vec2<i32>(1, 1), zero, last), 0);
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

@fragment
fn fs_bounce(in: Full) -> @location(0) vec4<f32> {
    let texel = floor(in.clip.xy);
    let side = f32(textureDimensions(kept_light).x);
    let dir = square_to_sphere((texel + 0.5) / side);
    var kept = textureLoad(kept_light, vec2<i32>(texel), 0);
    if bounce.moved.w > 0.5 {
        let far = select(kept.w, SOMEWHERE, kept.w <= 0.0);
        kept = read_kept(normalize(dir * far + bounce.moved.xyz));
    }
    if kept.w <= 0.0 {
        kept.w = SOMEWHERE;
    }
    kept = vec4<f32>(kept.xyz * bounce.count.x, kept.w);
    let toward = dir * kept.w + vault.anchor.xyz;
    let shown = in_view(toward)
        || bounce.show.x > 0.5 && in_view(toward * vec3<f32>(1.0, -1.0, 1.0));
    if !shown {
        return kept;
    }
    let ro = in_world(vault.eye.xyz);
    dice = u32(texel.x) * 1973u + u32(texel.y) * 9277u + 26699u + u32(bounce.count.w) * 7919u;
    // Premiers tirages, trop liés d'un point à l'autre.
    dice = u32(roll() * 16777216.0) ^ dice;
    for (var s = 0; s < i32(bounce.count.z); s++) {
        let at = (texel + vec2<f32>(roll(), roll())) / side;
        let rd = normalize(square_to_sphere(at) * kept.w + vault.anchor.xyz);
        let first = first_drop(ro, rd);
        if first.found {
            let drop = modelled(first.at, first.m, rd);
            kept.w = mix(kept.w, first.distance, 1.0 / min(kept.z + 1.0, 200.0));
            kept += vec4<f32>(surplus(first, rd, drop), drop.all, 1.0, 0.0);
        }
    }
    // Au-delà, les plus anciens s'effacent : le nuage a changé.
    return vec4<f32>(kept.xyz * min(1.0, bounce.count.y / max(kept.z, 1.0)), kept.w);
}

// Rapport à appliquer aux nuages, lissé sur les points voisins.
@fragment
fn fs_ratio(in: Full) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.clip.xy);
    let last = vec2<i32>(textureDimensions(kept_light)) - 1;
    var sum = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let w = exp(-0.7 * f32(x * x + y * y));
            sum += w * textureLoad(kept_light, clamp(at + vec2<i32>(x, y), vec2<i32>(0), last), 0).xyz;
        }
    }
    let off = sum.x / max(sum.y, 1e-6) * sum.z / (sum.z + TRUST);
    return vec4<f32>(clamp(1.0 + off, 0.3, 3.0), 0.0, 0.0, 1.0);
}

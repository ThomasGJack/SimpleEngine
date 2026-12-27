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
    // z : carrés de la carte mesurés à cette image, sur 16, w : numéro d'image.
    count: vec4<f32>,
    // x : 1 si l'eau reflète aussi le ciel, 2 si seule une mer agitée le reflète, y : lectures du nuage par point mesuré.
    show: vec4<f32>,
};

@group(3) @binding(0) var<uniform> bounce: Bounce;
// Par point : écart cumulé, lumière du modèle cumulée, nombre de rayons, distance du nuage (m).
@group(3) @binding(1) var kept_light: texture_2d<f32>;
// Par point : trajet en cours (`Path`).
@group(3) @binding(2) var kept_path: texture_2d<u32>;

// Rebonds suivis avant de laisser le modèle finir. Moins laisserait un nuage épais trop sombre.
const MOST_BOUNCES: i32 = 100;
// Rayons à partir desquels la mesure compte pour moitié : avant, le hasard se verrait.
const TRUST: f32 = 250.0;
// Une ombre du soleil mesurée sur ce nombre.
const ONE_IN: f32 = 4.0;
// À moins de 12° du soleil, l'éclat change vite et le hasard est le plus fort : plus de rayons.
const AROUND_SUN: f32 = 0.978;
const MORE: f32 = 4.0;
// Trajet sans rencontre après lequel un rayon est tenu pour sorti des nuages (m).
const NEAR: f32 = 8000.0;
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
    let tau = sun_depth(p, sun, sun_steps_of(cloud_data.sun.w));
    let all = luminance_of(cloud_scatter(p, tau, single, rd, depths(p, cloud_map(p.xz))));
    let direct = luminance_of(cloud_data.sun.rgb * single);
    return Drop(all, all - direct * exp(-tau), direct);
}

// Goutte, cristal ou pluie : ligne de la table de phase, tirée selon ce qu'il y a.
fn kind(m: Matter) -> u32 {
    let pick = roll() * (m.water + m.ice + m.rain);
    return select(select(2u, 1u, pick < m.water + m.ice), 0u, pick < m.water);
}

// Vrai s'il n'y a rien sur toute la hauteur du ciel, là où `cloud_map` a lu `map`.
fn is_empty(map: vec4<f32>) -> bool {
    return map.y <= 0.003 && map.z <= 0.01 && map.w <= 0.003 && cloud_data.stratus.x <= 0.003;
}

// Trajet en cours d'un point de la carte. Il avance d'une image à l'autre : sans cela, toute la carte
// graphique attendrait le plus long.
struct Path {
    // 0 : aucun ; 1 : cherche sa première goutte ; 1 + n : a quitté sa n-ième goutte.
    code: u32,
    // Première goutte pas encore trouvée : distance parcourue depuis l'œil dans `x`. Ensuite, place.
    at: vec3<f32>,
    rd: vec3<f32>,
    // Chemin sans rencontre (m).
    clear: f32,
    // Écart avec le modèle et lumière du modèle, en parts de l'éclat du soleil.
    sum: f32,
    all: f32,
};

const NO_PATH: vec4<u32> = vec4<u32>(0u);

fn unpack_path(w: vec4<u32>, eye: vec3<f32>) -> Path {
    var out: Path;
    out.code = w.x >> 24u;
    let light = unpack2x16float(w.w);
    out.sum = light.x;
    out.all = light.y;
    out.clear = f32((w.x >> 17u) & 127u) * 100.0;
    out.rd = square_to_sphere(vec2<f32>(f32(w.y >> 17u), f32(w.z >> 16u)) / vec2<f32>(32767.0, 65535.0));
    let flat = vec2<f32>(f32(w.x & 131071u), f32(w.y & 131071u));
    if out.code == 1u {
        out.at = vec3<f32>(flat.x, 0.0, 0.0);
    } else {
        // Rangé au mètre, à 131 km près : le seul point possible près de l'œil.
        let near = flat - eye.xz;
        let xz = eye.xz + near - round(near / 131072.0) * 131072.0;
        out.at = vec3<f32>(xz.x, f32(w.z & 65535u) * 0.25, xz.y);
    }
    return out;
}

// Arrondi au hasard vers le haut ou le bas : juste en moyenne.
fn whole(x: f32) -> f32 {
    return floor(x + roll());
}

fn pack_path(p: Path) -> vec4<u32> {
    var flat = p.at.xz;
    if p.code > 1u {
        flat -= floor(flat / 131072.0) * 131072.0;
    }
    let x = u32(whole(flat.x)) & 131071u;
    let z = u32(whole(flat.y)) & 131071u;
    let y = u32(clamp(whole(p.at.y * 4.0), 0.0, 65535.0));
    let clear = u32(clamp(whole(p.clear / 100.0), 0.0, 127.0));
    let dir = sphere_to_square(p.rd);
    let u = u32(round(clamp(dir.x, 0.0, 1.0) * 32767.0));
    let v = u32(round(clamp(dir.y, 0.0, 1.0) * 65535.0));
    return vec4<u32>(
        x | (clear << 17u) | (p.code << 24u),
        z | (u << 17u),
        y | (v << 16u),
        pack2x16float(clamp(vec2<f32>(p.sum, p.all), vec2<f32>(-60000.0), vec2<f32>(60000.0))),
    );
}

// Point du trajet `t` mètres plus loin. Vers la première goutte, la rondeur de la Terre compte.
fn along(path: Path, eye: vec3<f32>, t: f32) -> vec3<f32> {
    if path.code == 1u {
        return on_ray(eye, path.rd, path.at.x + t);
    }
    return path.at + path.rd * t;
}

// Part du soleil qui parvient en `ro`, en `x`, et lectures du nuage qu'il a fallu, en `y`. Comme
// `sunlit`, mais les pas s'allongent avec la distance et un rayon presque éteint s'arrête au hasard :
// quelques dizaines de lectures au lieu de centaines, et la même moyenne. `sun_depth`, plus simple,
// laisse passer trop de lumière : près du soleil, ses quelques pas manquent un nuage sur le trajet.
fn shade(ro: vec3<f32>, rd: vec3<f32>) -> vec2<f32> {
    var kept = 1.0;
    var t = 0.0;
    var i = 0.0;
    for (; i < 160.0; i += 1.0) {
        let p = ro + rd * t;
        if outside(p, rd) {
            break;
        }
        let map = cloud_map(p.xz);
        if is_empty(map) {
            t += max(80.0, t * 0.05);
            continue;
        }
        let most = ceiling_of(p.y, map);
        let part = max(40.0, t * 0.02);
        let step = -log(max(1.0 - roll(), 1e-7)) / most;
        if step > part {
            t += part;
            continue;
        }
        t += step;
        let q = ro + rd * t;
        let m = matter(q, cloud_map(q.xz), true);
        kept *= max(1.0 - (m.water + m.ice + m.rain) / most, 0.0);
        if kept < 0.2 {
            if roll() * 0.2 >= kept {
                return vec2<f32>(0.0, i + 1.0);
            }
            kept = 0.2;
        }
    }
    return vec2<f32>(kept, i);
}

struct Walk {
    path: Path,
    // Ajouté à la carte : écart, lumière du modèle, 1 si le trajet est fini.
    done: vec3<f32>,
    // Distance de la première goutte si elle vient d'être trouvée, 0 sinon.
    first: f32,
};

// Fait avancer un trajet d'environ `budget` lectures du nuage. Seule compte la suite des pas, jamais
// l'image où ils sont faits : le tirage n'a pas de mémoire (Woodcock), le couper ne change rien.
fn walk(start: Path, eye: vec3<f32>, budget: f32) -> Walk {
    var out: Walk;
    var path = start;
    let sun = cloud_data.toward.xyz;
    let bright = max(luminance_of(cloud_data.sun.rgb), 1e-6);
    let low = floor_of_clouds();
    let top = max(cloud_data.cirrus.w, cloud_data.stratus.z);
    var spent = 0.0;
    while spent < budget {
        spent += 1.0;
        let first = path.code == 1u;
        let p = along(path, eye, 0.0);
        let rd = path.rd;
        if first {
            if p.y < low && path.at.x == 0.0 && rd.y > 0.002 {
                path.at.x = 0.9 * (low - p.y) / rd.y;
                continue;
            }
            // Sous l'horizon, la rondeur de la Terre ne ramène un nuage qu'à des dizaines de
            // kilomètres.
            if p.y < low && rd.y <= 0.002 || path.at.x > FARTHEST || p.y > top + 50.0 && rd.y >= 0.0 || p.y < 0.0 {
                path.code = 0u;
                break;
            }
        } else if outside(p, rd) || p.y < low && rd.y <= 0.0 || path.clear >= NEAR {
            let beyond = luminance_of(select(cloud_data.ground.rgb, cloud_data.sky.rgb, rd.y > 0.0));
            out.done = vec3<f32>((path.sum + beyond / bright) * bright, path.all * bright, 1.0);
            path.code = 0u;
            break;
        }
        let map = cloud_map(p.xz);
        var part = select(40.0, max(40.0, path.at.x * 0.01), first);
        var step = part + 1.0;
        var most = 0.0;
        if !first && p.y < low {
            part = (low - p.y) / rd.y + 1.0;
            step = part + 1.0;
        } else if is_empty(map) {
            part = select(80.0, max(80.0, path.at.x * 0.02), first);
            step = part + 1.0;
        } else {
            most = ceiling_of(p.y, map);
            step = -log(max(1.0 - roll(), 1e-7)) / most;
        }
        let far = min(step, part);
        let q = along(path, eye, far);
        if first {
            path.at.x += far;
        } else {
            path.at = q;
            path.clear += far;
        }
        if step > part {
            continue;
        }
        let m = matter(q, cloud_map(q.xz), true);
        if roll() * most >= m.water + m.ice + m.rain {
            continue;
        }
        path.clear = 0.0;
        if first {
            // Son ombre est mesurée elle aussi : près du soleil, elle fait presque tout l'éclat
            // d'un voile mince.
            let drop = modelled(q, m, rd);
            out.first = path.at.x;
            path.at = q;
            path.all = drop.all / bright;
            let shadow = shade(q, sun);
            path.sum = (drop.direct * shadow.x - drop.all) / bright;
            spent += 20.0 + shadow.y;
        } else {
            let b = i32(path.code) - 1;
            if b >= MOST_BOUNCES {
                out.done = vec3<f32>(path.sum * bright + modelled(q, m, rd).bounced, path.all * bright, 1.0);
                path.code = 0u;
                break;
            }
            // Comme dans la référence : le pic étroit des gouttes, adouci après un rebond.
            let row = kind(m);
            let soft = select(row, select(3u, 4u, b > 3), row == 0u);
            // Mesurer toutes les ombres coûterait plus que suivre le rayon : une sur `ONE_IN`,
            // comptée `ONE_IN` fois. La moyenne est la même.
            let share = select(1.0, ONE_IN, b > 2);
            if roll() * share < 1.0 {
                let shadow = shade(q, sun);
                path.sum += share * luminance_of(cloud_data.sun.rgb * phase(soft, dot(rd, sun))) / bright * shadow.x;
                spent += shadow.y;
            }
        }
        path.rd = scatter(rd, kind(m));
        path.code += 1u;
    }
    out.path = path;
    return out;
}

// Vrai si le carré de 8 × 8 points de `texel` est mesuré à cette image. Des carrés pleins : une carte
// graphique avance par groupes de points voisins, et attend le plus lent.
fn is_turn(texel: vec2<f32>, squares: u32) -> bool {
    let tile = vec2<u32>(texel) / 8u;
    // Multiplier par un nombre impair mélange les seize rangs : deux carrés voisins ne se suivent pas.
    let rank = ((tile.x & 3u) + 4u * (tile.y & 3u)) * 7u;
    let turn = (rank - u32(bounce.count.w) * squares) & 15u;
    return turn < squares;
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

struct Measured {
    @location(0) light: vec4<f32>,
    @location(1) path: vec4<u32>,
};

@fragment
fn fs_bounce(in: Full) -> Measured {
    let texel = floor(in.clip.xy);
    let side = f32(textureDimensions(kept_light).x);
    let dir = square_to_sphere((texel + 0.5) / side);
    var kept = textureLoad(kept_light, vec2<i32>(texel), 0);
    var packed = textureLoad(kept_path, vec2<i32>(texel), 0);
    if bounce.count.x <= 0.0 {
        packed = NO_PATH;
    }
    if bounce.moved.w > 0.5 {
        let far = select(kept.w, SOMEWHERE, kept.w <= 0.0);
        kept = read_kept(normalize(dir * far + bounce.moved.xyz));
    }
    if kept.w <= 0.0 {
        kept.w = SOMEWHERE;
    }
    kept = vec4<f32>(kept.xyz * bounce.count.x, kept.w);
    let toward = dir * kept.w + vault.anchor.xyz;
    let straight = in_view(toward);
    let shown = straight
        || bounce.show.x > 0.5 && in_view(toward * vec3<f32>(1.0, -1.0, 1.0));
    // Une mer agitée mélange les reflets de tout un pan de ciel : ce qu'elle est seule à montrer
    // est mesuré par petits bouts.
    let spare = !straight && bounce.show.x > 1.5;
    let near_sun = !spare && dot(normalize(toward), cloud_data.toward.xyz) > AROUND_SUN;
    if !shown || !is_turn(texel, select(u32(bounce.count.z), 1u, spare)) {
        return Measured(kept, packed);
    }
    let eye = in_world(vault.eye.xyz);
    dice = u32(texel.x) * 1973u + u32(texel.y) * 9277u + 26699u + u32(bounce.count.w) * 7919u;
    // Premiers tirages, trop liés d'un point à l'autre.
    dice = u32(roll() * 16777216.0) ^ dice;
    var path = unpack_path(packed, eye);
    if path.code == 0u {
        let at = (texel + vec2<f32>(roll(), roll())) / side;
        path.code = 1u;
        path.at = vec3<f32>(0.0);
        path.clear = 0.0;
        path.rd = normalize(square_to_sphere(at) * kept.w + vault.anchor.xyz);
    }
    let more = select(1.0, MORE, near_sun);
    let now = walk(path, eye, bounce.show.y * more);
    if now.first > 0.0 {
        kept.w = mix(kept.w, now.first, 1.0 / min(kept.z + 1.0, 200.0));
    }
    kept += vec4<f32>(now.done, 0.0);
    // Au-delà, les plus anciens s'effacent : le nuage a changé.
    let light = vec4<f32>(kept.xyz * min(1.0, more * bounce.count.y / max(kept.z, 1.0)), kept.w);
    return Measured(light, pack_path(now.path));
}

// Rapport à appliquer aux nuages, lissé sur les points voisins.
@fragment
fn fs_ratio(in: Full) -> @location(0) vec4<f32> {
    let at = vec2<i32>(in.clip.xy);
    let last = vec2<i32>(textureDimensions(kept_light)) - 1;
    var sum = vec3<f32>(0.0);
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let w = exp(-1.6 * f32(x * x + y * y));
            sum += w * textureLoad(kept_light, clamp(at + vec2<i32>(x, y), vec2<i32>(0), last), 0).xyz;
        }
    }
    let off = sum.x / max(sum.y, 1e-6) * sum.z / (sum.z + TRUST);
    return vec4<f32>(clamp(1.0 + off, 0.3, 3.0), 0.0, 0.0, 1.0);
}

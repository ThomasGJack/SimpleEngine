// Liquides réels (phase 153) : reflet exact de Fresnel, réfraction, couleur selon l'épaisseur
// traversée. Étendues à vagues de Gerstner, et cuves dont le contenu est parcouru par le rayon.
//
// Ce qui est vu à travers ou reflété vient de l'image déjà dessinée (`background`) : le rayon
// réfracté ou réfléchi y est suivi en espace écran, puis dans le ciel s'il n'y trouve rien.

const MAX_LAYERS: u32 = 8u;
const LUT_SIZE: i32 = 64;
const GLASS_IOR: f32 = 1.523;
// Un trajet sous-marin plus long que cela n'est pas suivi sur l'image.
const FAR_UNDER_WATER: f32 = 200.0;
const FAR_IN_AIR: f32 = 400.0;

struct Liquid {
    // xyz : centre de la surface (étendue) ou du fond (cuve) ; w : 1 pour une rivière,
    // 2 pour un liquide qui coule (phase 161).
    center: vec4<f32>,
    // xyz : taille (étendue : X, profondeur, Z) ; w : sommets par côté.
    size: vec4<f32>,
    // xy : courant (m/s) ; z : hauteur des vagues ; w : 1 si la cuve a des
    // parois de verre, ou épaisseur de glace d'une étendue (m).
    flow: vec4<f32>,
    // x : nombre de couches ; étendue : 1 si elle dessine la lumière dansante de son fond, 2 si des
    // photons l'apportent (phase 212). Étendue : y : nombre de sillages, zw : étendue de leur table (V²/g).
    // Liquide qui coule : y : retard de l'image (s), z : 1 s'il mousse.
    count: vec4<f32>,
    // Du fond vers la surface : haut (altitude), indice, 1 pour un métal, ligne de la table.
    // Étendue : une seule couche ; la deuxième porte son absorption par mètre et, dans w, 1 si
    // l'éclairage « ultra » a déjà suivi la lumière dans cette eau.
    layers: array<vec4<f32>, 8>,
    // Trois lignes par sillage : début, sens de marche ; courbure, vitesse, hauteur, couche ;
    // longueur formée, longueur et largeur de la coque, resserrement des couches rapides.
    wakes: array<vec4<f32>, 24>,
    // Cuve : hauteurs de la surface autour de son niveau, 16 par 16 (`count.y` : la plus grande).
    ripples: array<vec4<f32>, 64>,
};

@group(1) @binding(0) var<uniform> liquid: Liquid;

@group(2) @binding(0) var background: texture_2d<f32>;
@group(2) @binding(1) var background_depth: texture_2d<f32>;
@group(2) @binding(2) var linear_sampler: sampler;
// Trois lignes par liquide : épaisseur optique, lumière renvoyée (selon l'épaisseur, 1e-5 m ×
// 2^(i/2)), reflet d'un métal (selon le cosinus).
@group(2) @binding(3) var tables: texture_2d<f32>;
// Sillage de Kelvin : hauteur, pente vers l'arrière, pente de côté.
@group(2) @binding(4) var wake_table: texture_2d_array<f32>;
// Phase 106 : ciel reflété, préparé par la Voûte (`vault.eye.w` nul : pas préparé).
@group(2) @binding(5) var<uniform> vault: Vault;
// Table de l'air, ses deux parts en couches d'une même image : la mer n'a droit qu'à seize images.
@group(2) @binding(6) var air: texture_2d_array<f32>;
@group(2) @binding(8) var mirror_layer: texture_2d<f32>;
@group(2) @binding(9) var smooth_edge: sampler;
// Ce qui entoure l'eau, vu de la sonde de réflexion : objets seuls, l'alpha dit s'il y en a un.
@group(2) @binding(10) var surroundings_cube: texture_cube<f32>;
// Image précédente, complète ; noire s'il n'y en a pas.
@group(2) @binding(11) var last_image: texture_2d<f32>;

fn air_size() -> vec2<f32> {
    return vec2<f32>(textureDimensions(air));
}

fn air_part(uv: vec2<f32>, part: i32) -> vec3<f32> {
    return textureSampleLevel(air, smooth_edge, uv, part, 0.0).rgb;
}

// --- Lois ---------------------------------------------------------------------------------

// Part réfléchie, lumière non polarisée, entre deux milieux transparents ; 1 en réflexion totale.
fn fresnel(n1: f32, n2: f32, cosine: f32) -> f32 {
    let ci = clamp(cosine, 0.0, 1.0);
    let ratio = n1 / n2;
    let s2 = ratio * ratio * (1.0 - ci * ci);
    if s2 >= 1.0 {
        return 1.0;
    }
    let ct = sqrt(1.0 - s2);
    let rs = (n1 * ci - n2 * ct) / (n1 * ci + n2 * ct);
    let rp = (n1 * ct - n2 * ci) / (n1 * ct + n2 * ci);
    return 0.5 * (rs * rs + rp * rp);
}

fn table(row: i32, x: f32) -> vec3<f32> {
    let u = clamp(x, 0.0, f32(LUT_SIZE - 1));
    let i = min(i32(u), LUT_SIZE - 2);
    let a = textureLoad(tables, vec2<i32>(i, row), 0).rgb;
    let b = textureLoad(tables, vec2<i32>(i + 1, row), 0).rgb;
    return mix(a, b, u - f32(i));
}

// Entrée de la table des épaisseurs : entière sur les nœuds, linéaire en mètres entre eux.
fn thickness_entry(d: f32) -> f32 {
    let x = clamp(2.0 * log2(max(d, 1e-9) / 1e-5), 0.0, f32(LUT_SIZE - 1));
    let i = floor(x);
    let lo = 1e-5 * exp2(i * 0.5);
    return i + clamp((d - lo) / (lo * 0.41421356), 0.0, 1.0);
}

// Loi de Beer-Lambert, couleur par couleur.
fn transmission(layer: vec4<f32>, d: f32) -> vec3<f32> {
    let row = i32(layer.w);
    if d < 1e-5 {
        return exp(-table(row, 0.0) * d / 1e-5);
    }
    return exp(-table(row, thickness_entry(d)));
}

// La même loi pour un œil sous la surface d'une étendue : son absorption est celle que suit déjà la
// lumière venue du ciel et du soleil, sinon le fond change de teinte selon la façon de l'éclairer.
fn left_inside(d: f32) -> vec3<f32> {
    return exp(-liquid.layers[1].xyz * d);
}

// « Ultra » : la lumière du fond a déjà traversé l'eau, il ne reste que le chemin jusqu'à l'œil.
fn traced() -> bool {
    return liquid.center.w < 1.5 && liquid.layers[1].w > 0.5;
}

// Ce que l'œil reçoit d'une surface éclairée `deep` mètres sous l'eau, avant le chemin jusqu'à lui. La
// luminance d'un rayon est divisée par n² en quittant l'eau (Snell) : à éclairement égal, un objet
// mouillé paraît plus sombre, vu du bord comme à travers un masque de plongée.
fn lit_below(at: vec3<f32>, deep: f32) -> vec3<f32> {
    if traced() {
        return vec3<f32>(1.0);
    }
    return left_inside(deep) * dancing(at, deep) / (liquid.layers[0].y * liquid.layers[0].y);
}

// Chemin dans l'eau d'une lumière qui remonte `up` mètres jusqu'à l'œil depuis `deep` mètres de fond.
fn wet_path(up: f32, deep: f32) -> f32 {
    return up + select(deep, 0.0, traced());
}

// Part de lumière diffuse renvoyée par une épaisseur de liquide (Kubelka-Munk).
fn glow(layer: vec4<f32>, d: f32) -> vec3<f32> {
    return table(i32(layer.w) + 1, thickness_entry(d)) * min(d / 1e-5, 1.0);
}

fn reflectance(layer: vec4<f32>, cosine: f32) -> vec3<f32> {
    if layer.z > 0.5 {
        return table(i32(layer.w) + 2, clamp(cosine, 0.0, 1.0) * f32(LUT_SIZE - 1));
    }
    return vec3<f32>(fresnel(1.0, layer.y, cosine));
}

// Température du liquide (K), rangée avec son reflet ; 0 : trop froid pour luire.
fn kelvin_of(layer: vec4<f32>) -> f32 {
    return textureLoad(tables, vec2<i32>(0, i32(layer.w) + 2), 0).w;
}

// Lumière d'une surface à `kelvin` : même calcul que `heat_glow` dans material.rs.
fn heat_glow(kelvin: f32) -> vec3<f32> {
    if kelvin < 700.0 {
        return vec3<f32>(0.0);
    }
    let u = 1000.0 / min(kelvin, 3600.0);
    let red = min(exp(25.390794 + u * (-22.629852 + u * (-0.658117 + u * 0.356112))) * 0.0085, 400.0);
    let green = max(1.37245 + u * (-3.784332 + u * (3.838051 - u * 1.39537)), 0.0);
    let blue = max(2.279202 + u * (-12.830973 + u * (24.975487 - u * 16.80655)), 0.0) * step(1900.0, kelvin);
    return red * vec3<f32>(1.0, green, blue);
}

// Lumière diffusée par une surface blanche horizontale en `at`, comme pour les objets de la
// scène.
fn illumination(at: vec3<f32>) -> vec3<f32> {
    return illumination_under(at, cloud_shadow(at));
}

// `clouds` : ce que les nuages laissent passer du soleil en `at`.
fn illumination_under(at: vec3<f32>, clouds: f32) -> vec3<f32> {
    let sun = max(nature.sun.y, 0.0);
    return nature.sun_color.rgb * nature.sun_color.w * sun * (1.0 - fresnel(1.0, 1.333, sun)) / PI
        * clouds * (1.0 - sun_hidden(at))
        + nature.ambient.rgb;
}

// Un lac à l'ombre d'une montagne ne reçoit que le ciel. Trop petite pour la sonde de reflets,
// une cuve garde le plein soleil.
fn sun_hidden(at: vec3<f32>) -> f32 {
    if !probe_in_middle() {
        return 0.0;
    }
    let toward = from_probe(at, nature.sun.xyz);
    // Flou : le bord d'une ombre aussi lointaine s'étale sur des mètres.
    return clamp(textureSampleLevel(surroundings_cube, smooth_edge, toward, 2.0).a, 0.0, 1.0);
}

// --- Image déjà dessinée ------------------------------------------------------------------

struct Hit {
    found: bool,
    color: vec3<f32>,
    // Part de `color` qui n'est pas un reflet du ciel.
    matte: f32,
    // Alpha de l'image à cet endroit : `UNDER_WATER` si une autre eau le couvre.
    alpha: f32,
    distance: f32,
    // Raté : le rayon finit caché derrière un objet, dont `color` est la couleur.
    hidden: bool,
    // 1 loin du bord de l'image, 0 tout contre : au-delà, rien n'est dessiné.
    sure: f32,
};

// Vrai si l'étendue est assez grande pour que la sonde de reflets se tienne en son milieu.
fn probe_in_middle() -> bool {
    return liquid.center.w <= 1.5 && min(liquid.size.x, liquid.size.z) >= 22.3;
}

// Direction, vue de la sonde au milieu d'un lac (`above_water`, lights.rs), de la rive que le rayon
// rencontre : les arbres d'une rive proche montent plus haut que vus du milieu.
fn from_probe(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    if !probe_in_middle() {
        return dir;
    }
    // Au bord, la même direction que juste avant lui : aucune coupure dans l'eau.
    let half = liquid.size.xz * 0.45;
    var here = origin - liquid.center.xyz;
    here = vec3<f32>(clamp(here.x, -0.98 * half.x, 0.98 * half.x), here.y, clamp(here.z, -0.98 * half.y, 0.98 * half.y));
    let sides = select(vec2<f32>(-1.0), vec2<f32>(1.0), dir.xz >= vec2<f32>(0.0));
    let along = max(abs(dir.xz), vec2<f32>(1e-4));
    let reach = (half - here.xz * sides) / along;
    return here + dir * min(reach.x, reach.y) - vec3<f32>(0.0, 2.0, 0.0);
}

// Ce qu'un rayon trouve hors de l'image : les objets de la sonde de réflexion, puis le ciel.
fn surroundings(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let around = textureSampleLevel(surroundings_cube, smooth_edge, from_probe(origin, dir), 0.0);
    let gap = 1.0 - clamp(around.a, 0.0, 1.0);
    // La sonde est effacée à la couleur du brouillard : sa part est retirée des bords.
    let objects = max(around.rgb - nature.fog_color.rgb * gap, vec3<f32>(0.0));
    if gap <= 0.0 {
        return objects;
    }
    return environment(dir) * gap + objects;
}

// Profondeur d'eau là où le rayon `dir` quitte l'image ; `usual` si le fond n'y est pas dessiné.
fn depth_ahead(origin: vec3<f32>, dir: vec3<f32>, reach: f32, usual: f32) -> f32 {
    let start = nature.view_proj * vec4<f32>(origin, 1.0);
    let slope = nature.view_proj * vec4<f32>(dir, 0.0);
    let clip = start + slope * on_screen(start, slope, reach);
    if clip.w <= 1e-4 {
        return usual;
    }
    let uv = clamp(to_uv(clip), vec2<f32>(0.0), vec2<f32>(1.0));
    let depth = load_depth(uv);
    if depth >= 1.0 {
        return usual;
    }
    let below = origin.y - drawn_point(uv, depth).y;
    return select(usual, min(below, usual), below > 0.05);
}

fn sureness(uv: vec2<f32>) -> f32 {
    let border = min(uv, 1.0 - uv);
    return smoothstep(0.0, 0.015, min(border.x, border.y));
}

// Longueur de rayon encore dans l'image, au plus `reach` : tous les pas y sont utiles.
fn on_screen(start: vec4<f32>, slope: vec4<f32>, reach: f32) -> f32 {
    let from_edge = vec4<f32>(start.w - start.xy, start.w + start.xy);
    let closing = -vec4<f32>(slope.w - slope.xy, slope.w + slope.xy);
    let t = select(vec4<f32>(reach), from_edge / max(closing, vec4<f32>(1e-6)), closing > vec4<f32>(1e-6));
    return clamp(min(min(t.x, t.y), min(t.z, t.w)), 0.0, reach);
}

fn environment(dir: vec3<f32>) -> vec3<f32> {
    if nature.ambient.w < 0.5 {
        return nature.fog_color.rgb;
    }
    let ro = vec3<f32>(nature.camera.x, 0.0, nature.camera.z);
    let living = cloud_data.toward.w > 0.5;
    let stars = heavens_light(dir, SUN_DISK * nature.tint.w);
    let ranged = vault.eye.w > 2.5;
    let clip = vault.view_proj * vec4<f32>(dir, 0.0);
    // Une mer agitée se contente du bord de la couche pour les rares reflets qui en sortent.
    if vault.eye.w > 1.5 || (vault.eye.w > 0.5 && all(abs(clip.xy) < vec2<f32>(clip.w))) {
        // Nuages déjà calculés dans cette direction ; le reste du ciel l'est au pixel près.
        let at = vec4<f32>(clip.xyz, max(clip.w, 1e-3));
        let c = textureSampleLevel(mirror_layer, smooth_edge, select(to_uv(at), sphere_to_square(dir), ranged), 0.0);
        if vault.eye.w > 1.5 && !ranged {
            return c.rgb + stars * c.a;
        }
        let clouds = vec4<f32>(max(c.rgb, vec3<f32>(0.0)), clamp(c.a, 0.0, 1.0));
        if !living {
            return max(sky_over(dir, stars, table_air(dir), clouds), vec3<f32>(0.0));
        }
        let air = (table_air(dir) + night_air()) * (1.0 - nature.origin.w);
        let clear = vec4<f32>(0.0, 0.0, 0.0, 1.0);
        return max(behind_clouds(in_world(ro), dir, air, clear, stars) * clouds.a + clouds.rgb, vec3<f32>(0.0));
    }
    if living {
        // Les vaguelettes brouillent le reflet : moins de pas suffisent.
        return max(living_sky(ro, dir, 0.5, stars, 40.0), vec3<f32>(0.0));
    }
    return max(sky_with(dir, stars), vec3<f32>(0.0));
}

fn load_depth(uv: vec2<f32>) -> f32 {
    let size = vec2<f32>(textureDimensions(background_depth));
    return textureLoad(background_depth, vec2<i32>(clamp(uv * size, vec2<f32>(0.0), size - 1.0)), 0).r;
}

// Profondeur (m, le long de l'axe de vue) de ce qui est dessiné à cet endroit ; énorme sinon.
fn drawn_at(uv: vec2<f32>) -> f32 {
    let depth = load_depth(uv);
    if depth >= 1.0 {
        return 1e30;
    }
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    return 1.0 / (nature.inv_view_proj * vec4<f32>(ndc, depth, 1.0)).w;
}

fn drawn_point(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    let p = nature.inv_view_proj * vec4<f32>(ndc, depth, 1.0);
    return p.xyz / p.w;
}

fn to_uv(clip: vec4<f32>) -> vec2<f32> {
    return vec2<f32>(clip.x / clip.w * 0.5 + 0.5, 0.5 - clip.y / clip.w * 0.5);
}

// Vrai si rien de ce qui est dessiné entre deux points de l'image n'est plus proche que `reach`
// (m, le long de l'axe de vue).
fn nothing_near(a: vec2<f32>, b: vec2<f32>, reach: f32) -> bool {
    let size = vec2<f32>(textureDimensions(background_depth));
    let low = clamp(min(a, b) * size - 1.0, vec2<f32>(0.0), size - 1.0);
    let high = clamp(max(a, b) * size + 1.0, vec2<f32>(0.0), size - 1.0);
    let wide = high - low;
    // Des carrés assez grands pour que quatre suffisent.
    // Seul un niveau sur deux est calculé.
    let level = 2 * min(
        i32(ceil(0.5 * log2(max(max(wide.x, wide.y), 1.0)))),
        (i32(textureNumLevels(background_depth)) - 1) / 2,
    );
    let last = vec2<i32>(textureDimensions(background_depth, level)) - 1;
    let from_ = min(vec2<i32>(low) >> vec2<u32>(u32(level)), last);
    let to = min(vec2<i32>(high) >> vec2<u32>(u32(level)), last);
    let depth = min(
        min(textureLoad(background_depth, from_, level).r, textureLoad(background_depth, to, level).r),
        min(
            textureLoad(background_depth, vec2<i32>(from_.x, to.y), level).r,
            textureLoad(background_depth, vec2<i32>(to.x, from_.y), level).r,
        ),
    );
    if depth >= 1.0 {
        return true;
    }
    return 1.0 / (nature.inv_view_proj * vec4<f32>(0.0, 0.0, depth, 1.0)).w > 1.001 * reach;
}

// Suit un rayon jusqu'à ce qu'il passe derrière un objet dessiné.
fn trace(origin: vec3<f32>, dir: vec3<f32>, reach: f32, steps: i32) -> Hit {
    var miss: Hit;
    miss.found = false;
    miss.distance = reach;
    miss.hidden = false;
    miss.sure = 1.0;
    if steps <= 0 {
        return miss;
    }
    let start = nature.view_proj * vec4<f32>(origin, 1.0);
    let slope = nature.view_proj * vec4<f32>(dir, 0.0);
    let far = on_screen(start, slope, reach);
    let end = start + slope * far;
    if min(start.w, end.w) > 1e-3 && nothing_near(to_uv(start), to_uv(end), max(start.w, end.w)) {
        return miss;
    }
    var before = 0.0;
    for (var i = 1; i <= steps; i++) {
        let s = f32(i) / f32(steps);
        let t = far * s * s;
        let clip = start + slope * t;
        if clip.w <= 1e-4 {
            return miss;
        }
        let uv = to_uv(clip);
        if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
            return miss;
        }
        if clip.w > drawn_at(uv) {
            var lo = before;
            var hi = t;
            for (var k = 0; k < 10; k++) {
                let middle = 0.5 * (lo + hi);
                let c = start + slope * middle;
                if c.w > drawn_at(to_uv(c)) {
                    hi = middle;
                } else {
                    lo = middle;
                }
            }
            let c = start + slope * hi;
            let at = to_uv(c);
            // Le rayon passe derrière un objet sans le toucher : on continue.
            if c.w - drawn_at(at) < 0.02 + 0.01 * c.w {
                var hit: Hit;
                hit.found = true;
                let drawn = textureSampleLevel(background, linear_sampler, at, 0.0);
                hit.color = drawn.rgb;
                hit.matte = min(drawn.a, 1.0);
                hit.alpha = drawn.a;
                hit.distance = hi;
                hit.hidden = false;
                hit.sure = sureness(at);
                return hit;
            }
            if !miss.hidden && c.w - drawn_at(at) < 0.3 * c.w {
                miss.hidden = true;
                miss.distance = hi;
                miss.color = textureSampleLevel(background, linear_sampler, at, 0.0).rgb;
                miss.sure = sureness(at);
            }
        } else {
            miss.hidden = false;
        }
        before = t;
    }
    return miss;
}

// Rayon qui sort de l'image avant de toucher : ce que l'on voit là où il la quitte. Dans l'eau, les
// parois hors champ ressemblent à celles du bord.
fn at_the_edge(origin: vec3<f32>, dir: vec3<f32>) -> Hit {
    let start = nature.view_proj * vec4<f32>(origin, 1.0);
    let slope = nature.view_proj * vec4<f32>(dir, 0.0);
    let clip = start + slope * (0.99 * on_screen(start, slope, FAR_UNDER_WATER));
    let uv = clamp(to_uv(clip), vec2<f32>(0.002), vec2<f32>(0.998));
    var hit: Hit;
    hit.found = clip.w > 1e-4 && drawn_at(uv) < 1e29;
    if hit.found {
        hit.color = textureSampleLevel(background, linear_sampler, uv, 0.0).rgb;
        hit.distance = distance(origin, drawn_point(uv, load_depth(uv)));
        hit.sure = 0.0;
    }
    return hit;
}

// De combien un point sous l'eau, vu ailleurs dans l'image, est plus clair que `background` : les
// rebonds suivis pixel par pixel et les reflets ne s'ajoutent qu'après l'eau. L'image précédente, prise
// à travers la même eau, les a déjà.
fn missing_light(at: vec3<f32>, raw: vec3<f32>, layer: vec4<f32>) -> f32 {
    if traced() {
        return 1.0;
    }
    let uv = to_uv(nature.view_proj * vec4<f32>(at, 1.0));
    let path = distance(at, nature.camera.xyz);
    let veil = glow(layer, path) * illumination(nature.camera.xyz) / (layer.y * layer.y);
    let whole = textureSampleLevel(last_image, linear_sampler, uv, 0.0).rgb - veil;
    let known = raw * lit_below(at, max(liquid.center.y - at.y, 0.0)) * left_inside(path);
    let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
    if dot(whole, weights) <= 0.0 || dot(known, weights) <= 1e-6 {
        return 1.0;
    }
    return clamp(dot(whole, weights) / dot(known, weights), 0.6, 2.0);
}

fn seen(origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    return seen_in(origin, dir, 40);
}

// Ce que l'image montre dans cette direction, en `steps` pas ; aucun : seulement ce qui est loin.
// a : part à en garder, 0 si rien n'y est dessiné.
fn drawn_in(origin: vec3<f32>, dir: vec3<f32>, steps: i32) -> vec4<f32> {
    var hit = trace(origin, dir, FAR_IN_AIR, steps);
    if !hit.found && !hit.hidden {
        // Une montagne est plus loin que le rayon suivi : elle est vue dans sa direction même.
        let clip = nature.view_proj * vec4<f32>(dir, 0.0);
        let uv = to_uv(clip);
        if clip.w > 1e-4 && all(uv > vec2<f32>(0.0)) && all(uv < vec2<f32>(1.0)) {
            let there = drawn_at(uv);
            if there < 1e29 && there > 0.8 * FAR_IN_AIR * clip.w {
                hit.hidden = true;
                hit.distance = there / clip.w;
                hit.color = textureSampleLevel(background, linear_sampler, uv, 0.0).rgb;
                hit.sure = sureness(uv);
            }
        }
    }
    let sure = select(0.0, hit.sure, hit.found || hit.hidden);
    if sure <= 0.0 {
        return vec4<f32>(0.0);
    }
    // L'image relue n'a pas encore son air : sans lui, une montagne pâle s'y refléterait noire.
    let air = air_between(origin.y + nature.origin.y, dir.y * hit.distance, hit.distance, dir);
    return vec4<f32>(hit.color * (1.0 - air.hidden) + air.light, sure);
}

// Comme `seen`, en `steps` pas.
fn seen_in(origin: vec3<f32>, dir: vec3<f32>, steps: i32) -> vec3<f32> {
    let drawn = drawn_in(origin, dir, steps);
    if drawn.a >= 1.0 {
        return drawn.rgb;
    }
    return mix(surroundings(origin, dir), drawn.rgb, drawn.a);
}

// Ciel sans ses astres, lu dans la couche des reflets : le bord de la couche pour ce qui en sort.
fn blurred_sky(dir: vec3<f32>) -> vec3<f32> {
    let clip = vault.view_proj * vec4<f32>(dir, 0.0);
    let at = to_uv(vec4<f32>(clip.xyz, max(clip.w, 1e-3)));
    let c = textureSampleLevel(mirror_layer, smooth_edge, at, 0.0);
    if vault.eye.w > 1.5 {
        // Tout le ciel y est déjà (`fs_mirrored`).
        return c.rgb;
    }
    let clouds = vec4<f32>(max(c.rgb, vec3<f32>(0.0)), clamp(c.a, 0.0, 1.0));
    if cloud_data.toward.w <= 0.5 {
        return max(sky_over(dir, vec3<f32>(0.0), table_air(dir), clouds), vec3<f32>(0.0));
    }
    let air = (table_air(dir) + night_air()) * (1.0 - nature.origin.w);
    return max(air * clouds.a + clouds.rgb, vec3<f32>(0.0));
}

const SLOPES: i32 = 6;
// Pente moyenne de chaque tiers des facettes, des plus plates aux plus penchées, en écarts types :
// elles gardent la variance entière.
const LEANS: vec3<f32> = vec3<f32>(0.615, 1.193, 2.049);

// Ciel que renvoie une eau dont les vagues et les rides trop fines pour l'image ont `variance` de
// pentes : chaque facette compte selon ce que l'œil en voit, avec son propre reflet de Fresnel.
// Un seul miroir penché en moyenne montrerait les nuages nets, étirés en colonnes jusqu'à
// l'horizon. rgb : lumière renvoyée ; a : part réfléchie, en moyenne.
fn rough_sky(layer: vec4<f32>, n: vec3<f32>, v: vec3<f32>, variance: f32, noise: f32) -> vec4<f32> {
    // La moitié de la variance dans chaque direction.
    let spread = sqrt(0.5 * variance);
    var sum = vec4<f32>(0.0);
    var seen = 0.0;
    for (var i = 0; i < SLOPES; i++) {
        // Deux par deux, de part et d'autre de la normale : ce que l'une voit de trop clair, l'autre
        // le voit de trop sombre, et le tirage ne fait presque plus de grain.
        let ring = i / 2;
        let far = LEANS[ring] * (0.85 + 0.3 * noise) * spread;
        let angle = PI * (f32(ring) / 3.0 + f32(i % 2) + noise);
        let facet = normalize(n + vec3<f32>(cos(angle), 0.0, sin(angle)) * far * n.y);
        let facing = max(dot(facet, v), 0.0);
        // Un rayon renvoyé vers le bas retrouve l'eau, qui le renvoie à son tour vers le haut.
        var r = reflect(-v, facet);
        r.y = max(abs(r.y), 0.01);
        let f = fresnel(1.0, layer.y, facing);
        sum += facing * vec4<f32>(blurred_sky(normalize(r)) * f, f);
        seen += facing;
    }
    return sum / max(seen, 1e-4);
}

// Ce qui est dessiné juste à cet endroit : un objet collé contre une paroi, comme la table sous
// une cuve.
fn touching(p: vec3<f32>) -> Hit {
    var hit: Hit;
    hit.found = false;
    let clip = nature.view_proj * vec4<f32>(p, 1.0);
    let uv = to_uv(clip);
    if clip.w > 0.0 && all(uv >= vec2<f32>(0.0)) && all(uv <= vec2<f32>(1.0))
        && abs(clip.w - drawn_at(uv)) < 0.002 + 0.004 * clip.w {
        hit.found = true;
        hit.color = textureSampleLevel(background, linear_sampler, uv, 0.0).rgb;
    }
    return hit;
}

// Reflet du soleil sur les vaguelettes trop petites pour l'image : pentes gaussiennes selon le
// vent (Cox et Munk, 1954). Sur un liquide calme, le disque du soleil est dans le ciel reflété.
fn glitter(layer: vec4<f32>, n: vec3<f32>, v: vec3<f32>, roughness: f32) -> vec3<f32> {
    let sun = nature.sun.xyz;
    if roughness <= 0.0 || dot(n, sun) <= 0.0 {
        return vec3<f32>(0.0);
    }
    let h = normalize(v + sun);
    let variance = (0.003 + 0.00512 * length(nature.wind.xy)) * roughness;
    let c2 = max(dot(n, h) * dot(n, h), 1e-4);
    let slopes = exp(-(1.0 - c2) / (c2 * variance)) / (PI * variance * c2 * c2);
    let f = reflectance(layer, max(dot(h, v), 0.0));
    // Rien quand une montagne ou une maison cache le soleil.
    let hidden = clamp(textureSampleLevel(surroundings_cube, smooth_edge, sun, 0.0).a, 0.0, 1.0);
    return f * slopes / (4.0 * max(dot(n, v), 0.05)) * nature.sun_color.rgb * nature.sun_color.w * (1.0 - hidden);
}

struct LiquidOut {
    @location(0) color: vec4<f32>,
    // w = 2, au-delà de toute rugosité : le post-traitement n'ajoute ni reflet d'écran, ni
    // occlusion, ni ombre de contact à une surface qui ne fait que refléter et transmettre.
    @location(1) normal: vec4<f32>,
    // 0 : ni occlusion ni reflet ajoutés après coup.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

// --- Étendues -----------------------------------------------------------------------------

// Couleur d'un limon de rivière mouillé (réflectance diffuse).
const SILT: vec3<f32> = vec3<f32>(0.27, 0.19, 0.11);

struct WaterOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) crest: f32,
    // xy : courant ; z : épaisseur ; w : écume.
    @location(3) stream: vec4<f32>,
    // Lumière arrêtée par les grains en suspension (1/m).
    @location(4) murk: f32,
};

// Somme de 4 vagues de Gerstner orientées autour du vent ; renvoie le déplacement (xyz) et
// remplit la normale.
fn gerstner(p: vec2<f32>, time: f32, air: vec2<f32>, origin: vec2<f32>, height: f32, normal: ptr<function, vec3<f32>>) -> vec3<f32> {
    var wind = air;
    if dot(wind, wind) < 0.01 {
        wind = vec2<f32>(1.0, 0.0);
    }
    let base = atan2(wind.y, wind.x);
    let strength = clamp(length(air) / 6.0, 0.3, 2.0);
    var offset = vec3<f32>(0.0);
    var n = vec3<f32>(0.0, 1.0, 0.0);
    let angles = array<f32, 4>(0.0, 0.6, -0.45, 1.2);
    let lengths = array<f32, 4>(38.0, 21.0, 13.0, 7.0);
    for (var i = 0; i < 4; i++) {
        let a = base + angles[i];
        let d = vec2<f32>(cos(a), sin(a));
        let wavelength = lengths[i];
        let k = 2.0 * PI / wavelength;
        let speed = sqrt(9.81 / k);
        let amp = height * strength * wavelength / 38.0 * 0.5;
        let steep = 0.55 / (k * amp * 4.0 + 0.001);
        // Loin du centre du monde : place de l'origine de l'image dans la vague (phase 113).
        let far = fract(dot(d, origin) / wavelength) * wavelength;
        let phase = k * (dot(d, p) + far - speed * time);
        let c = cos(phase);
        let s = sin(phase);
        let q = min(steep, 1.0) * amp;
        offset += vec3<f32>(d.x * q * c, amp * s, d.y * q * c);
        n -= vec3<f32>(d.x * k * amp * c, 0.0, d.y * k * amp * c);
    }
    *normal = normalize(n);
    return offset;
}

// Rides d'une étendue : la normale de la vague `n`, penchée par un bruit qui suit le courant. Les
// photons des caustiques (phase 212) lisent la même.
fn rippled(n: vec3<f32>, at: vec2<f32>, time: f32, current: vec2<f32>, air: vec2<f32>, origin: vec3<f32>, calm: f32) -> vec3<f32> {
    let flow = current * time;
    let far = origin * 0.9;
    let base = floor(far);
    let q = vec3<f32>(at.x - flow.x, time * 0.6, at.y - flow.y) * 0.9 + (far - base);
    let e = 0.15;
    let h0 = fbm_from(q, base);
    let hx = fbm_from(q + vec3<f32>(e, 0.0, 0.0), base);
    let hz = fbm_from(q + vec3<f32>(0.0, 0.0, e), base);
    let ripple = 0.35 + 0.25 * clamp(length(air) / 8.0, 0.0, 1.0);
    return normalize(n + vec3<f32>(h0 - hx, 0.0, h0 - hz) * ripple * 1.3 * calm);
}

struct WakeAt {
    // Pente de l'eau selon X et Z.
    slope: vec2<f32>,
    foam: f32,
};

// Part de l'étendue couverte par une couche.
fn wake_part(layer: f32, zoom: f32) -> f32 {
    return min(1.0, zoom * exp2(-layer));
}

fn wake_texel(u: vec2<f32>, layer: f32, zoom: f32) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(wake_table));
    let low = i32(floor(layer));
    let high = min(low + 1, i32(textureNumLayers(wake_table)) - 1);
    let cell = u / liquid.count.zw * (size - 1.0);
    let at = (cell / wake_part(f32(low), zoom) + 0.5) / size;
    let next = (cell / wake_part(f32(high), zoom) + 0.5) / size;
    let a = textureSampleLevel(wake_table, linear_sampler, at, low, 0.0).xyz;
    let b = textureSampleLevel(wake_table, linear_sampler, next, high, 0.0).xyz;
    return mix(a, b, layer - f32(low));
}

// Sillages des bateaux au point `p` ; `pixel` : taille d'un pixel sur l'eau (m).
fn wakes_at(p: vec2<f32>, pixel: f32) -> WakeAt {
    var out: WakeAt;
    out.slope = vec2<f32>(0.0);
    out.foam = 0.0;
    for (var i = 0; i < i32(liquid.count.y); i++) {
        let place = liquid.wakes[i * 3];
        let wave = liquid.wakes[i * 3 + 1];
        let hull = liquid.wakes[i * 3 + 2];
        let ahead = place.zw;
        let d = p - place.xy;
        // Même repère que `Placement::local` : distance le long de la route, puis de côté.
        var behind = -dot(d, ahead);
        let across = vec2<f32>(ahead.y, -ahead.x);
        var side = dot(d, across);
        var back = -ahead;
        var out_side = across;
        if abs(wave.x) > 1e-4 {
            let radius = 1.0 / wave.x;
            let turn = sign(radius);
            let spoke = vec2<f32>(behind, (radius - side) * turn);
            let angle = atan2(spoke.x, spoke.y);
            behind = angle * abs(radius);
            side = radius - length(spoke) * turn;
            back = -ahead * cos(angle) + across * sin(angle) * turn;
            out_side = across * cos(angle) + ahead * sin(angle) * turn;
        }
        let reach = hull.x;
        if behind <= 0.0 || behind >= reach || abs(side) > behind + hull.z {
            continue;
        }
        let end = 1.0 - smoothstep(0.6 * reach, reach, behind);
        let speed = wave.y;
        let unit = speed * speed / 9.81;
        let u = vec2<f32>(behind, abs(side)) / unit;
        let part = wake_part(ceil(wave.w), hull.w);
        let extent = liquid.count.zw * part;
        if all(u < extent) {
            let edge = 1.0 - smoothstep(vec2<f32>(0.8), vec2<f32>(1.0), u / extent);
            // Des vagues plus petites que le pixel ne se voient plus une à une.
            let seen = 1.0 - smoothstep(0.7, 2.5, pixel / (unit * part));
            let start = smoothstep(0.0, 0.5 * hull.y, behind);
            let w = wake_texel(u, wave.w, hull.w);
            let s = w.yz * wave.z / unit * end * edge.x * edge.y * seen * start;
            out.slope += back * s.x + out_side * s.y * sign(side);
        }
        // Eau brassée par la coque et l'hélice : une bande qui s'élargit lentement, et dont
        // les bulles remontent en quelques secondes.
        let stern = behind - 0.8 * hull.y;
        let strip = max(0.5 * hull.z, 0.01) * pow(1.0 + max(stern, 0.0) / hull.y, 0.25);
        let inside = 1.0 - smoothstep(0.6 * strip, 1.1 * strip, abs(side));
        let age = max(stern, 0.0) / speed;
        // Une coque sous l'eau n'en brasse pas la surface.
        out.foam += inside * smoothstep(0.02, 0.2, hull.z / hull.y) * smoothstep(-0.2 * hull.y, 0.1 * hull.y, stern) * exp(-age / 5.0)
            * smoothstep(1.0, 6.0, speed) * end;
    }
    // Une vague ne dépasse pas la pente où elle déferle (Stokes, 0,44) : le surplus écume.
    let steep = length(out.slope);
    out.foam += smoothstep(0.44, 1.0, steep);
    out.slope /= sqrt(1.0 + (steep / 0.44) * (steep / 0.44));
    out.foam = min(out.foam, 1.0);
    return out;
}

@vertex
fn vs_water(@builtin(vertex_index) vi: u32) -> WaterOut {
    let n = u32(liquid.size.w);
    let quad = vi / 6u;
    let corner = array<vec2<u32>, 6>(
        vec2<u32>(0u, 0u), vec2<u32>(0u, 1u), vec2<u32>(1u, 0u),
        vec2<u32>(1u, 0u), vec2<u32>(0u, 1u), vec2<u32>(1u, 1u),
    )[vi % 6u];
    let cell = vec2<u32>(quad % n, quad / n) + corner;
    let uv = vec2<f32>(cell) / f32(n);
    let local = (uv - 0.5) * liquid.size.xz;
    var p = vec3<f32>(liquid.center.x + local.x, liquid.center.y, liquid.center.z + local.y);
    var normal = vec3<f32>(0.0, 1.0, 0.0);
    var crest = 0.0;
    if liquid.center.w < 0.5 && liquid.flow.z > 0.0 {
        let off = gerstner(p.xz, nature.camera.w, nature.wind.xy, nature.origin.xz, liquid.flow.z, &normal);
        p += off;
        crest = off.y / max(liquid.flow.z, 0.01);
    }
    var out: WaterOut;
    out.clip = nature.view_proj * vec4<f32>(p, 1.0);
    out.world = p;
    out.normal = normal;
    out.crest = crest;
    out.stream = vec4<f32>(liquid.flow.xy, liquid.size.y, 0.0);
    out.murk = 0.0;
    return out;
}

struct FlowIn {
    @location(0) position: vec3<f32>,
    @location(1) slope: vec2<f32>,
    @location(2) flow: vec2<f32>,
    // Épaisseur, vitesse de montée, écume, trouble.
    @location(3) state: vec4<f32>,
};

@vertex
fn vs_flow(in: FlowIn) -> WaterOut {
    var p = in.position;
    if liquid.center.w > 2.5 {
        // Gouttes : une surface fermée. Normale pliée sur un carré, vitesse entière.
        var n = vec3<f32>(in.slope.x, 1.0 - abs(in.slope.x) - abs(in.slope.y), in.slope.y);
        let fold = max(-n.y, 0.0);
        n.x -= sign(n.x) * fold;
        n.z -= sign(n.z) * fold;
        p -= vec3<f32>(in.flow.x, in.state.y, in.flow.y) * liquid.count.y;
        var bead: WaterOut;
        bead.clip = nature.view_proj * vec4<f32>(p, 1.0);
        bead.world = p;
        bead.normal = normalize(n);
        // Temps depuis que ce liquide est sorti (s) ; négatif dans un filet encore en l'air.
        bead.crest = in.state.z;
        bead.murk = 0.0;
        bead.stream = vec4<f32>(0.0, 0.0, in.state.x, 0.0);
        return bead;
    }
    // L'image montre un instant entre deux ticks.
    let step = in.state.y * liquid.count.y;
    p.y -= clamp(step, -in.state.x, in.state.x);
    var out: WaterOut;
    out.clip = nature.view_proj * vec4<f32>(p, 1.0);
    out.world = p;
    out.normal = normalize(vec3<f32>(-in.slope.x, 1.0, -in.slope.y));
    out.crest = 0.0;
    out.murk = in.state.w;
    out.stream = vec4<f32>(in.flow, in.state.x, in.state.z * liquid.count.z);
    return out;
}

// Rides portées par un courant qui change d'un endroit à l'autre : deux motifs se relaient, sinon
// le dessin s'étirerait sans fin.
fn drifting(p: vec2<f32>, flow: vec2<f32>, time: f32, scale: f32) -> f32 {
    let period = 2.0;
    let a = fract(time / period);
    let b = fract(time / period + 0.5);
    let pa = p - flow * (a - 0.5) * period;
    let pb = p - flow * (b - 0.5) * period + vec2<f32>(37.3, 11.9);
    // Le motif tient au monde, pas à l'origine de l'image (phase 113).
    let far = nature.origin.xyz * scale;
    let base = floor(far);
    let ha = fbm_from(vec3<f32>(pa.x, time * 0.6, pa.y) * scale + (far - base), base);
    let hb = fbm_from(vec3<f32>(pb.x, time * 0.6, pb.y) * scale + (far - base), base);
    return mix(ha, hb, abs(2.0 * a - 1.0));
}

// Température de surface d'une lave (K). Sa croûte refroidit avec le logarithme de son âge :
// T = 303 °C - 140 log10(heures), mesuré sur les coulées du Kilauea (Hon et al., 1994). Les
// plaques ont le temps que le courant leur laisse, les fentes entre elles viennent de s'ouvrir.
fn crust(p: vec2<f32>, flow: vec2<f32>, time: f32, kelvin: f32) -> f32 {
    let speed = length(flow);
    let plate = log2(clamp(3.0 / max(speed, 1e-4), 2.0, 3600.0)) * 0.30103;
    let grain = drifting(p, flow, time, 1.1);
    let torn = smoothstep(0.86, 1.0, 1.0 - abs(grain - 0.47) * mix(5.0, 2.0, clamp(speed, 0.0, 1.0)));
    let age = mix(plate, -2.5, torn);
    return min(303.0 + 273.15 - 140.0 * (age - 3.5563), kelvin);
}

// Un sol mouillé est plus sombre : une partie de la lumière qu'il renvoie reste prise sous l'eau et
// y est absorbée (Lekner et Dorf, 1988). 0,47 : part que la surface de l'eau renvoie vers le bas.
// La même loi sous une nappe et sous des gouttes : le passage de l'une à l'autre ne se voit pas.
// Un sol déjà vu à travers une autre eau (alpha `UNDER_WATER`) n'est pas assombri deux fois.
const UNDER_WATER: f32 = 2.0;
fn soaking(at: vec3<f32>, seen: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    let size = vec2<f32>(textureDimensions(background));
    let uv = to_uv(nature.view_proj * vec4<f32>(at, 1.0));
    let there = textureLoad(background, vec2<i32>(clamp(uv * size, vec2<f32>(0.0), size - 1.0)), 0);
    return wetted(there.a, seen, light);
}

// `alpha` : celui de l'image là où `seen` y a été lu.
fn wetted(alpha: f32, seen: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    let bare = clamp(seen / max(light, vec3<f32>(1e-4)), vec3<f32>(0.0), vec3<f32>(1.0));
    return mix(0.52 / (1.0 - 0.47 * bare), vec3<f32>(1.0), clamp(alpha - 1.0, 0.0, UNDER_WATER - 1.0));
}

// Le même assombrissement sous une étendue, sauf si la lumière y a déjà été suivie.
fn soaked_bed(at: vec3<f32>, seen: vec3<f32>, light: vec3<f32>) -> vec3<f32> {
    if traced() {
        return vec3<f32>(1.0);
    }
    return soaking(at, seen, light);
}

// --- Phase 212 : lumière au fond de l'eau, sans rayons --------------------------------------

// Agitation des rides, comme dans `vs_water` et les photons ; 0 : miroir, rien ne danse.
fn stirred() -> f32 {
    if liquid.center.w > 1.5 || liquid.flow.w > 0.0 || nature.sun.y < 0.03 {
        return 0.0;
    }
    return clamp(liquid.flow.z * 4.0 + length(liquid.flow.xy) * 0.3, 0.0, 1.0);
}

// Place de la surface d'où vient le soleil réfracté vu en `at`, dans le bruit des rides
// (`rippled`), et partie entière de l'origine.
fn above(at: vec3<f32>, deep: f32) -> vec3<f32> {
    let slant = nature.sun.xz / 1.333;
    let entry = at.xz + slant / sqrt(max(1.0 - dot(slant, slant), 0.1)) * deep;
    let flow = liquid.flow.xy * nature.camera.w;
    let far = nature.origin.xyz * 0.9;
    return vec3<f32>(entry.x - flow.x, nature.camera.w * 0.6, entry.y - flow.y) * 0.9 + far - floor(far);
}

// Lumière du soleil rassemblée ou écartée en `at` par les rides, `deep` mètres au-dessus : chaque
// morceau de surface penchée dévie la lumière d'un quart de sa pente (Snell), et l'éclairement est
// l'inverse de l'aire où elle retombe. Un seul pli est suivi, sans retour : les photons font mieux.
fn dancing(at: vec3<f32>, deep: f32) -> f32 {
    let calm = stirred();
    if liquid.count.x > 1.5 || calm <= 0.0 || deep <= 0.02 {
        return 1.0;
    }
    let q = above(at, deep);
    let base = floor(nature.origin.xyz * 0.9);
    // Un peu plus que l'écart de `rippled` : les rides les plus fines s'effacent sur la largeur du soleil.
    let e = 0.2;
    let x = vec3<f32>(e, 0.0, 0.0);
    let z = vec3<f32>(0.0, 0.0, e);
    let h = fbm_from(q, base);
    let hx = fbm_from(q + x, base);
    let hz = fbm_from(q + z, base);
    let xx = hx + fbm_from(q - x, base) - 2.0 * h;
    let zz = hz + fbm_from(q - z, base) - 2.0 * h;
    let xz = fbm_from(q + x + z, base) - hx - hz + h;
    let slope = (0.35 + 0.25 * clamp(length(nature.wind.xy) / 8.0, 0.0, 1.0)) * 1.3 * calm;
    let bend = 0.25 * min(deep, 8.0) * slope * 0.9 * 0.15 / (e * e);
    let area = abs((1.0 + bend * xx) * (1.0 + bend * zz) - bend * bend * xz * xz);
    let sun = dot(nature.sun_color.rgb, vec3<f32>(0.333)) * nature.sun_color.w * nature.sun.y / PI;
    let share = sun / max(sun + dot(nature.ambient.rgb, vec3<f32>(0.333)), 1e-6);
    // Loin sous la surface, le disque du soleil efface le dessin.
    return mix(1.0, clamp(1.0 / max(area, 0.3), 0.45, 3.0), share * exp(-deep * 0.06));
}

// Rayons visibles dans une eau trouble : la lumière diffusée vers l'œil, plus forte là où les rides
// la rassemblent. Huit lectures fixes des plus grosses rides : aucun grain, aucun parcours de plus.
fn shafts(eye: vec3<f32>, dir: vec3<f32>, path: f32, layer: vec4<f32>) -> f32 {
    let calm = stirred();
    if calm <= 0.0 {
        return 1.0;
    }
    // Grossi une fois et demie, comme le fait `fbm_from` d'une octave à l'autre.
    let next = floor(nature.origin.xyz * 0.9) * 1.5;
    let base = floor(next);
    let reach = min(path, 6.0);
    var sum = 0.0;
    var weight = 1e-4;
    for (var i = 0; i < 8; i++) {
        let t = reach * (f32(i) + 0.5) / 8.0;
        let at = eye + dir * t;
        let deep = max(liquid.center.y - at.y, 0.0);
        let w = dot(transmission(layer, t + deep), vec3<f32>(0.333));
        // Une bosse rassemble, un creux écarte.
        let bump = (noise3_from(above(at, deep) * 1.5 + next - base, base) - 0.5) * 5.0 * min(deep * 2.0, 1.0);
        sum += w * clamp(1.0 + bump, 0.15, 3.0);
        weight += w;
    }
    return mix(1.0, sum / weight, calm * (1.0 - nature.params.x * 0.8));
}

// Ce qui change d'une surface à l'autre avant de l'éclairer.
struct Skin {
    n: vec3<f32>,
    // L'épaisseur est connue point par point (`thick`).
    running: bool,
    beads: bool,
    thick: f32,
    // Éclat du soleil sur les rides, et force qu'elles donnent au reflet.
    calm: f32,
    restless: f32,
    churned: f32,
    // Variance des pentes trop fines pour l'image ; 0 : un miroir penché en moyenne suffit.
    slopes: f32,
    // Facettes tirées par ce pixel (0 à 1).
    noise: f32,
    // Pas des rayons suivis vers le haut et vers le bas.
    steps_up: i32,
    steps_down: i32,
};

// Couleur de ce point d'un liquide arrêté dans l'image gardée (`last_image`, caméra dans `wakes`).
// a : 0 s'il n'y était pas visible.
fn kept_light(at: vec3<f32>) -> vec4<f32> {
    let from_ = mat4x4<f32>(liquid.wakes[0], liquid.wakes[1], liquid.wakes[2], liquid.wakes[3]);
    let clip = from_ * vec4<f32>(at, 1.0);
    let size = vec2<f32>(textureDimensions(last_image));
    let p = to_uv(clip) * size;
    if clip.w <= 1e-4 || any(p < vec2<f32>(0.5)) || any(p > size - 0.5) {
        return vec4<f32>(0.0);
    }
    let corner = vec2<i32>(floor(p - 0.5));
    let share = p - 0.5 - vec2<f32>(corner);
    // Les voisins d'un autre objet ne comptent pas : ni halo, ni bord qui bave.
    var sum = vec4<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let step = vec2<i32>(i & 1, i >> 1u);
        let there = textureLoad(last_image, min(corner + step, vec2<i32>(size) - 1), 0);
        let part = mix(1.0 - share, share, vec2<f32>(step));
        sum += vec4<f32>(there.rgb, 1.0) * part.x * part.y * f32(there.a > 0.5 * (1.0 + UNDER_WATER));
    }
    // Au bord, la gigue de la caméra découvre un point : il prend la couleur du liquide à moins de
    // deux pixels.
    if sum.a < 0.05 {
        for (var i = 0; i < 16; i++) {
            let step = vec2<i32>(i & 3, i >> 2u) - 1;
            let there = textureLoad(last_image, clamp(corner + step, vec2<i32>(0), vec2<i32>(size) - 1), 0);
            sum += vec4<f32>(there.rgb, 1.0) * f32(there.a > 0.5 * (1.0 + UNDER_WATER));
        }
    }
    return select(vec4<f32>(0.0), vec4<f32>(sum.rgb / max(sum.a, 1e-4), 1.0), sum.a > 0.0);
}

// Liquide arrêté quand rien ne bouge : toute sa couleur vient de l'image gardée. Un point que la
// gigue découvre loin de tout liquide déjà vu attend la prochaine image complète.
@fragment
fn fs_kept(in: WaterOut) -> LiquidOut {
    let kept = kept_light(in.world);
    if kept.a < 0.5 {
        discard;
    }
    var same: LiquidOut;
    same.color = vec4<f32>(kept.rgb, UNDER_WATER);
    same.normal = vec4<f32>(normalize(in.normal), 2.0);
    return same;
}

@fragment
fn fs_water(in: WaterOut) -> LiquidOut {
    let pixel = length(fwidth(in.world.xz));
    var n = normalize(in.normal);
    if liquid.center.w > 1.5 && liquid.wakes[4].x > 0.5 {
        let kept = kept_light(in.world);
        if kept.a > 0.0 {
            var same: LiquidOut;
            same.color = vec4<f32>(kept.rgb, UNDER_WATER);
            same.normal = vec4<f32>(n, 2.0);
            return same;
        }
    }
    let time = nature.camera.w;
    // Rides : aucune sur un liquide calme, dont la surface est un miroir plan.
    let running = liquid.center.w > 1.5;
    let beads = liquid.center.w > 2.5;
    let thick = in.stream.z;
    let speed = length(in.stream.xy);
    var calm = clamp(liquid.flow.z * 4.0 + length(liquid.flow.xy) * 0.3, 0.0, 1.0);
    var restless = calm;
    if running {
        // Un film ou un liquide lent reste lisse.
        calm = clamp(speed * 0.35, 0.0, 1.0) * smoothstep(0.01, 0.15, thick);
        restless = clamp(speed, 0.0, 1.0);
        // Au loin, une ride est plus petite qu'un pixel.
        calm *= min(1.0, 40.0 / max(distance(nature.camera.xyz, in.world), 1.0));
        if calm > 0.0 {
            let e = 0.15;
            let p = in.world.xz;
            let h0 = drifting(p, in.stream.xy, time, 1.3);
            let hx = drifting(p + vec2<f32>(e, 0.0), in.stream.xy, time, 1.3);
            let hz = drifting(p + vec2<f32>(0.0, e), in.stream.xy, time, 1.3);
            n = normalize(n + vec3<f32>(h0 - hx, 0.0, h0 - hz) * 0.8 * calm);
        }
    } else if calm > 0.0 {
        n = rippled(n, in.world.xz, time, liquid.flow.xy, nature.wind.xy, nature.origin.xyz, calm);
    }
    var churned = 0.0;
    if !running && liquid.count.y > 0.5 {
        let wake = wakes_at(in.world.xz, pixel);
        n = normalize(n / max(n.y, 0.1) - vec3<f32>(wake.slope.x, 0.0, wake.slope.y));
        if wake.foam > 0.01 {
            let q = vec3<f32>(in.world.x, time * 0.3, in.world.z);
            let holes = 0.6 * fbm(q * 1.7) + 0.4 * fbm(q * 6.0);
            churned = (1.0 - smoothstep(0.25, 0.75, holes + 0.6 * (0.8 - wake.foam)))
                * min(wake.foam * 2.0, 1.0);
        }
    }
    var skin: Skin;
    skin.n = n;
    skin.running = running;
    skin.beads = beads;
    skin.thick = thick;
    skin.calm = calm;
    skin.restless = restless;
    skin.churned = churned;
    skin.slopes = 0.0;
    skin.noise = 0.5;
    skin.steps_up = 40;
    skin.steps_down = 40;
    return water_light(in, skin);
}

// Lumière qui vient d'une surface : reflet, fond vu à travers, écume, lave ou glace.
fn water_light(in: WaterOut, skin: Skin) -> LiquidOut {
    let layer = liquid.layers[0];
    let time = nature.camera.w;
    let running = skin.running;
    let beads = skin.beads;
    let thick = skin.thick;
    let calm = skin.calm;
    let restless = skin.restless;
    let churned = skin.churned;
    var n = skin.n;
    let to_camera = nature.camera.xyz - in.world;
    let v = normalize(to_camera);
    let clouds = cloud_shadow(in.world);
    let light = illumination_under(in.world, clouds);
    var out: LiquidOut;
    out.normal = vec4<f32>(n, 2.0);
    var color: vec3<f32>;

    if beads && dot(n, v) < 0.0 {
        discard;
    }
    if !beads && nature.camera.y < in.world.y && dot(in.normal, v) < 0.0 {
        // Vue de dessous : on voit l'air dans un cône, puis la réflexion totale.
        let down = -n;
        let cosine = max(dot(down, v), 0.0);
        let f = fresnel(layer.y, 1.0, cosine);
        let deep = glow(layer, 1e4) * light / (layer.y * layer.y);
        color = deep * f;
        var under = trace(in.world, reflect(-v, down), FAR_UNDER_WATER, 40);
        if !under.found {
            under = at_the_edge(in.world, reflect(-v, down));
        }
        if under.found {
            let below = max(-reflect(-v, down).y, 0.0) * under.distance;
            let at = in.world + reflect(-v, down) * under.distance;
            // Sorti de l'image, le point exact n'y est pas : rien à relire.
            let more = select(1.0, missing_light(at, under.color, layer), under.sure > 0.0);
            color = (under.color * more * lit_below(at, below) * left_inside(under.distance) + deep) * f;
        }
        if f < 1.0 {
            color += seen(in.world, refract(-v, down, layer.y)) * (1.0 - f);
        }
        let path = length(to_camera);
        color = color * left_inside(path)
            + glow(layer, path) * light / (layer.y * layer.y) * shafts(nature.camera.xyz, -v, path, layer);
        out.color = vec4<f32>(tonemap(color), UNDER_WATER);
        return out;
    }
    if dot(n, v) < 0.0 {
        n = normalize(n + v * (0.01 - dot(n, v)));
    }
    // Lave : une croûte se forme en quelques secondes et se fend là où la lave avance.
    let kelvin = kelvin_of(layer);
    var surface_kelvin = kelvin;
    var gloss = 1.0;
    if kelvin > 700.0 && layer.z < 0.5 {
        if beads {
            // Chaque goutte connaît son âge : la même loi, avec des fentes à sa taille.
            let far = nature.origin.xyz * 60.0;
            let base = floor(far);
            let grain = fbm_from(in.world * 60.0 + (far - base), base);
            let torn = smoothstep(0.8, 1.0, 1.0 - abs(grain - 0.47) * 6.0);
            let age = mix(log2(max(abs(in.crest), 0.003)) * 0.30103, -2.5, 0.7 * torn);
            surface_kelvin = min(303.0 + 273.15 - 140.0 * (age - 3.5563), kelvin);
        } else {
            surface_kelvin = crust(in.world.xz, in.stream.xy, time, kelvin);
        }
        gloss = mix(0.1, 1.0, smoothstep(900.0, 1300.0, surface_kelvin));
    }
    var f = reflectance(layer, dot(n, v)) * gloss;
    var r = reflect(-v, n);
    // Un reflet qui repart vers le bas retrouve l'eau, puis le ciel plus haut. Rides et vagues
    // trop fines pour l'image relèvent donc le reflet d'autant plus que l'eau est agitée.
    let rough = 0.15 * restless;
    if !beads {
        r = normalize(vec3<f32>(r.x, sqrt(r.y * r.y + rough * rough), r.z));
    }
    if skin.slopes > 0.0 && vault.eye.w > 0.5 && vault.eye.w < 2.5 && nature.ambient.w >= 0.5 {
        let sky = rough_sky(layer, n, v, skin.slopes, skin.noise);
        f = vec3<f32>(sky.a);
        // Objets de l'image, sinon ceux de la sonde, d'autant plus flous que l'eau est agitée.
        let drawn = drawn_in(in.world, r, skin.steps_up);
        let around = textureSampleLevel(surroundings_cube, smooth_edge, from_probe(in.world, r), 2.0);
        let gap = 1.0 - clamp(around.a, 0.0, 1.0);
        let objects = max(around.rgb - nature.fog_color.rgb * gap, vec3<f32>(0.0));
        color = mix(sky.rgb * gap + objects * f, drawn.rgb * f, drawn.a);
    } else {
        color = seen_in(in.world, r, skin.steps_up) * f;
    }
    color += glitter(layer, n, v, calm) * gloss * gloss * clouds;
    if layer.z < 0.5 {
        let down = refract(-v, n, 1.0 / layer.y);
        // Vers le large, la vraie profondeur de l'endroit ; ailleurs, celle de l'étendue.
        // Un peu plus loin que le fond : arrêté pile dessus, le rayon le toucherait un pixel sur deux.
        let below = select(liquid.size.y, thick, running) + 0.5;
        // Derrière une goutte, on voit au loin à travers elle.
        let bottom = select(below / max(-down.y, 0.05), 3.0, beads);
        // Un filet est une lentille en cylindre : le rayon ressort de l'autre côté, encore plus
        // dévié, et montre ce qui l'entoure à l'envers. Un seul rayon est suivi, filet ou non : un
        // de plus ici bloquait la carte sur le pilote NVIDIA 621.40.
        let lens = beads && in.crest < 0.0;
        var start = in.world;
        var ray = down;
        if lens {
            // Le long du filet, un cylindre ne dévie rien : seule la part du rayon en travers
            // compte. Traité comme une bille, il montrerait le ciel à qui le regarde d'en haut.
            let along = vec3<f32>(0.0, 1.0, 0.0) - n * n.y;
            let drawn_out = length(along);
            let axis = along / max(drawn_out, 1e-3);
            // Sur le dessus d'une goutte, il n'y a pas d'axe : elle redevient une bille.
            let slice = down - axis * dot(down, axis) * smoothstep(0.3, 0.7, drawn_out);
            let wide = max(length(slice), 0.1);
            let across = 2.0 * max(dot(-n, slice / wide), 0.0);
            let far_side = n + slice / wide * across;
            let leaves = refract(down, -far_side / max(length(far_side), 1e-4), layer.y);
            ray = select(down, leaves, dot(leaves, leaves) > 0.0);
            start += down * across / wide * thick / 1.6;
        }
        var hit = trace(start, ray, min(bottom, FAR_UNDER_WATER), skin.steps_down);
        let here = (nature.view_proj * vec4<f32>(in.world, 1.0)).w;
        if running && hit.found && !lens {
            // La grille connaît la vraie profondeur. Un rayon qui touche plus loin est passé derrière
            // une berge qui cache le fond, et une berge devant l'eau n'est pas le fond : dans les
            // deux cas, le fond est là où la grille le dit.
            let met = to_uv(nature.view_proj * vec4<f32>(in.world + down * hit.distance, 1.0));
            hit.found = drawn_at(met) >= here && hit.distance < 0.95 * thick / max(-down.y, 0.05);
        }
        var body = glow(layer, select(liquid.size.y, thick, running)) * light;
        if beads {
            let behind = textureSampleLevel(background, linear_sampler,
                clamp(to_uv(nature.view_proj * vec4<f32>(start + ray * select(2.0, 12.0, lens) * thick, 1.0)),
                    vec2<f32>(0.001), vec2<f32>(0.999)), 0.0);
            // Plus petite que quelques pixels, une goutte ne montre plus une image retournée.
            let near = textureSampleLevel(background, linear_sampler,
                clamp(to_uv(nature.view_proj * vec4<f32>(in.world, 1.0)), vec2<f32>(0.001), vec2<f32>(0.999)), 0.0);
            let sharp = smoothstep(0.003, 0.012, thick / max(length(to_camera), 0.01));
            let shown = mix(near, select(behind, vec4<f32>(hit.color, hit.alpha), hit.found), sharp);
            var through = shown.rgb;
            // Un filet ne mouille que ce qu'il touche en sortant : le bord d'où il tombe.
            var soaked = select(0.0, 1.0 - smoothstep(0.3 * thick, thick, hit.distance), hit.found);
            if !lens {
                let gap = drawn_at(to_uv(nature.view_proj * vec4<f32>(in.world, 1.0))) - here;
                let near_ground = 5.0 * thick + 0.02;
                soaked = 1.0 - smoothstep(near_ground, 2.0 * near_ground, gap);
            }
            // Mouillé d'après l'endroit que l'on voit, pas d'après celui qui est à ce pixel : au bord
            // d'une chute, l'un est encore sec et l'autre déjà sous la nappe.
            through *= mix(vec3<f32>(1.0), wetted(shown.a, through, light), soaked);
            body = through * transmission(layer, thick) + glow(layer, thick) * light;
        } else if !running || hit.found {
            // Hors de l'image ou derrière un objet, ce fond n'est dessiné nulle part : un fond de
            // terre moyen, à la profondeur du dernier endroit visible. Recopier un autre endroit de
            // l'image y montrerait les objets deux fois.
            var deep = liquid.size.y;
            if !running {
                deep = depth_ahead(in.world, down, bottom, deep);
            }
            let path = deep / max(-down.y, 0.05) + deep;
            var unseen = 0.25 * light * transmission(layer, path) + glow(layer, deep) * light;
            if !running {
                // Près d'une berge, le rayon passe derrière elle : ce qui est dessiné juste sous l'eau
                // à ce pixel, la berge noyée, est alors le vrai fond. Au large, il est trop loin.
                let straight = to_uv(nature.view_proj * vec4<f32>(in.world, 1.0));
                let gap = drawn_at(straight) - here;
                let bank = textureSampleLevel(background, linear_sampler, straight, 0.0);
                let drowned = max(gap, 0.0) * max(v.y, 0.05);
                // Comme le fond touché par le rayon : mouillé, sans son reflet du ciel. Sinon une bande
                // d'une autre couleur longe le quai qui cache le rayon.
                let bed = bank.rgb * min(bank.a, 1.0);
                let shallow = bed * soaked_bed(in.world, bed, light)
                    * transmission(layer, wet_path(max(gap, 0.0), drowned))
                    + glow(layer, drowned) * light;
                let reach = 2.0 * path;
                unseen = mix(shallow, unseen, max(smoothstep(0.5 * reach, reach, gap), step(gap, 0.0)));
            }
            if hit.found {
                // La lumière descend jusqu'à l'objet, puis remonte vers l'œil.
                let under = hit.distance * -down.y;
                // Mouillé, il ne reflète presque plus le ciel.
                let bed = hit.color * hit.matte;
                let ground = bed * select(vec3<f32>(1.0), soaked_bed(in.world, bed, light), running);
                body = ground * transmission(layer, wet_path(hit.distance, under)) * dancing(in.world + down * hit.distance, under)
                    + glow(layer, under) * light;
            }
            if !running {
                body = mix(unseen, body, select(0.0, hit.sure, hit.found));
            }
        } else {
            // Même chemin dans l'eau que si le rayon avait touché : sinon l'image se pointille.
            let path = wet_path(thick / max(-down.y, 0.05), thick);
            let through = transmission(layer, path);
            body = glow(layer, thick) * light;
            if max(through.r, max(through.g, through.b)) > 0.002 {
                // Le rayon a manqué un fond pourtant proche (bord d'un mur, bord de l'image) : le
                // fond à cet endroit, vu tout droit.
                let straight = to_uv(nature.view_proj * vec4<f32>(in.world, 1.0));
                let lower = nature.view_proj * vec4<f32>(in.world + down * thick / max(-down.y, 0.05), 1.0);
                let slant = clamp(to_uv(lower), vec2<f32>(0.001), vec2<f32>(0.999));
                // Un objet plus proche que l'eau n'est pas le fond.
                let inside = lower.w > 0.0 && drawn_at(slant) >= here;
                let shown = select(straight, slant, inside);
                let ground = textureSampleLevel(background, linear_sampler, shown, 0.0);
                // Au large, le fond n'est pas dessiné : un fond de terre moyen, pas le ciel derrière.
                let bed = select(ground.rgb * min(ground.a, 1.0), 0.25 * light, drawn_at(shown) > 1e29);
                body += bed * soaked_bed(in.world, bed, light) * through;
            }
        }
        // Les grains de limon renvoient la lumière bien avant le fond : aller et retour dans l'eau.
        let veil = 1.0 - exp(-in.murk * thick * (1.0 + 1.0 / max(-down.y, 0.3)));
        body = mix(body, SILT * light, veil);
        color += body * (1.0 - f);
        // Une crête ne blanchit que si la vague est assez haute pour déferler : un clapot de
        // quelques centimètres n'a pas de moutons.
        var foam = smoothstep(0.55, 0.95, in.crest) * 0.7 * smoothstep(0.1, 0.4, liquid.flow.z);
        if in.stream.w > 0.0 {
            // Bulles : des trous de plus en plus petits quand l'eau blanchit.
            let grain = drifting(in.world.xz, in.stream.xy, time, 4.0);
            foam = smoothstep(1.0 - in.stream.w, 1.35 - in.stream.w, grain + 0.2) * 0.75;
            // De l'écume est blanche et mate : elle suit le relief de l'eau.
            let sun = nature.sun_color.rgb * nature.sun_color.w * max(dot(n, nature.sun.xyz), 0.0) / PI;
            color = mix(color, (sun + nature.ambient.rgb) * (0.75 + 0.2 * grain), foam);
        } else {
            color = mix(color, light, max(foam, churned * 0.85));
        }
    }
    if kelvin > 700.0 {
        // Ce qu'une surface ne reflète pas, elle l'émet (Kirchhoff) ; 0,85 est déjà compté.
        color += heat_glow(surface_kelvin) * select(1.0, (1.0 - f.g) / 0.85, layer.z > 0.5);
    }
    let ice = liquid.flow.w;
    if ice > 0.0 {
        // Phase 162 : la glace prend par plaques, sombre et transparente quand elle est mince,
        // blanchie par ses bulles en épaississant, puis couverte par la neige.
        let at = vec3<f32>(in.world.x, 0.0, in.world.z);
        let patches = fbm(at * 0.23);
        let fine = fbm(at * 1.7);
        let taken = smoothstep(0.0, 0.008, ice - patches * 0.02);
        let cloudy = (1.0 - exp(-ice * 5.0)) * (0.6 + 0.5 * fine);
        let crack = smoothstep(0.03, 0.0, abs(patches - 0.5)) * 0.35 * smoothstep(0.02, 0.1, ice);
        var sheet = mix(color, vec3<f32>(0.42, 0.52, 0.58) * light, clamp(cloudy + crack, 0.0, 1.0));
        let snow = smoothstep(patches * 0.5, patches * 0.5 + 0.5, nature.params.w);
        // Même blanc que la neige du sol, à peine creusé par le vent ; rien ne se reflète
        // avant de l'éclairer, contrairement à l'eau.
        let sun = max(nature.sun.y, 0.0);
        let direct = nature.sun_color.rgb * nature.sun_color.w * sun / PI * clouds;
        let drift = 0.9 + 0.2 * fbm(at * vec3<f32>(0.35, 1.0, 0.9));
        let white = vec3<f32>(0.92, 0.94, 0.97) * (direct * drift + nature.ambient.rgb);
        sheet = mix(sheet, white, snow * smoothstep(0.02, 0.06, ice));
        color = mix(color, sheet, taken);
    }
    out.color = vec4<f32>(tonemap(color), UNDER_WATER);
    return out;
}

struct ScreenOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_screen(@builtin(vertex_index) vi: u32) -> ScreenOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: ScreenOut;
    out.clip = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    out.uv = uv;
    return out;
}

fn view_ray(uv: vec2<f32>) -> vec3<f32> {
    return normalize(drawn_point(uv, 1.0) - nature.camera.xyz);
}

// Distances d'entrée et de sortie d'une boîte ; raté si la sortie précède l'entrée.
fn ray_box(origin: vec3<f32>, dir: vec3<f32>, lo: vec3<f32>, hi: vec3<f32>) -> vec2<f32> {
    let safe = select(dir, vec3<f32>(1e-8), abs(dir) < vec3<f32>(1e-8));
    let a = (lo - origin) / safe;
    let b = (hi - origin) / safe;
    let near = min(a, b);
    let far = max(a, b);
    return vec2<f32>(max(near.x, max(near.y, near.z)), min(far.x, min(far.y, far.z)));
}

struct InsideOut {
    @location(0) color: vec4<f32>,
    // Ce que le liquide laisse de la lumière du fond : les rayons s'ajoutent après lui.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

// Caméra sous la surface : tout ce qui est vu l'est à travers le liquide.
@fragment
fn fs_inside(in: ScreenOut) -> InsideOut {
    let layer = liquid.layers[0];
    let eye = nature.camera.xyz;
    let dir = view_ray(in.uv);
    // Un peu plus large que l'eau : un fond ou une paroi pile à sa limite serait dedans un pixel sur deux.
    let edge = 0.03;
    let half = vec3<f32>(liquid.size.x * 0.5 + edge, 0.0, liquid.size.z * 0.5 + edge);
    let lo = liquid.center.xyz - half - vec3<f32>(0.0, liquid.size.y + edge, 0.0);
    let exit = ray_box(eye, dir, lo, liquid.center.xyz + half).y;
    let depth = load_depth(in.uv);
    var path = exit;
    var seen_color = textureSampleLevel(background, linear_sampler, in.uv, 0.0).rgb;
    var arrives = vec3<f32>(1.0);
    if depth < 1.0 {
        let p = drawn_point(in.uv, depth);
        let there = distance(p, eye);
        if there < exit {
            path = there;
            let deep = max(liquid.center.y - p.y, 0.0);
            arrives = lit_below(p, deep);
        }
        if p.y > liquid.center.y - 0.02 && p.y < liquid.center.y + 2.0 * liquid.flow.z && there < exit + 1.0 {
            // Une vague couvre ici un bord éclairé comme à l'air libre : il est vu comme juste dessous.
            let below = nature.view_proj * vec4<f32>(p.x, liquid.center.y - 0.04, p.z, 1.0);
            let uv = to_uv(below);
            if below.w > 0.0 && all(uv == clamp(uv, vec2<f32>(0.0), vec2<f32>(1.0))) {
                seen_color = textureSampleLevel(background, linear_sampler, uv, 0.0).rgb;
                arrives = lit_below(p, 0.04);
            }
        }
    } else if dir.y < 0.0 {
        arrives = vec3<f32>(0.0);
        path = 1e4;
    }
    let kept = arrives * left_inside(path);
    var haze = glow(layer, path) * illumination(eye) / (layer.y * layer.y);
    if max(haze.r, max(haze.g, haze.b)) > 1e-4 {
        haze *= shafts(eye, dir, path, layer);
    }
    var out: InsideOut;
    out.color = vec4<f32>(tonemap(seen_color * kept + haze), 1.0);
    let filtered = vec4<f32>(kept, dot(kept, vec3<f32>(1.0 / 3.0)));
    out.indirect = filtered;
    out.specular = filtered;
    return out;
}

// --- Cuves --------------------------------------------------------------------------------

struct TankOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
};

@vertex
fn vs_tank(@builtin(vertex_index) vi: u32) -> TankOut {
    // Une boîte : 6 faces de 2 triangles.
    let face = vi / 6u;
    let corner = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 0.0), vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0), vec2<f32>(1.0, 1.0), vec2<f32>(0.0, 1.0),
    )[vi % 6u];
    let side = f32(face & 1u);
    var unit: vec3<f32>;
    switch face / 2u {
        case 0u: { unit = vec3<f32>(side, select(corner.yx, corner.xy, side > 0.5)); }
        case 1u: {
            let c = select(corner.yx, corner.xy, side > 0.5);
            unit = vec3<f32>(c.y, side, c.x);
        }
        default: {
            let c = select(corner.yx, corner.xy, side > 0.5);
            unit = vec3<f32>(c.x, c.y, side);
        }
    }
    let p = liquid.center.xyz + (unit - vec3<f32>(0.5, 0.0, 0.5)) * liquid.size.xyz;
    var out: TankOut;
    out.clip = nature.view_proj * vec4<f32>(p, 1.0);
    out.world = p;
    return out;
}

// Couche à cette altitude ; le nombre de couches s'il n'y a que de l'air.
fn layer_at(y: f32) -> u32 {
    let count = u32(liquid.count.x);
    for (var i = 0u; i < count; i++) {
        if y < liquid.layers[i].x {
            return i;
        }
    }
    return count;
}

fn ior_of(index: u32) -> f32 {
    if index >= u32(liquid.count.x) {
        return 1.0;
    }
    return liquid.layers[index].y;
}

fn ripple(x: i32, z: i32) -> f32 {
    let i = u32(clamp(x, 0, 15) + 16 * clamp(z, 0, 15));
    // Sans indexer un vecteur par une variable : certains pilotes s'y bloquent.
    let four = liquid.ripples[i >> 2u];
    let two = select(four.xy, four.zw, (i & 2u) != 0u);
    return select(two.x, two.y, (i & 1u) != 0u);
}

fn ripple_row(x: i32, z: i32) -> vec4<f32> {
    return vec4<f32>(ripple(x - 1, z), ripple(x, z), ripple(x + 1, z), ripple(x + 2, z));
}

// Surface de la cuve en `p` : hauteur autour du niveau, puis pentes selon X et Z. Courbe de
// degré 3, lisse d'un point à l'autre.
fn ripple_at(p: vec3<f32>) -> vec3<f32> {
    if liquid.count.y <= 0.0 {
        return vec3<f32>(0.0);
    }
    let scale = 15.0 / liquid.size.xz;
    let q = clamp(((p.xz - liquid.center.xz) / liquid.size.xz + 0.5) * 15.0, vec2<f32>(0.0), vec2<f32>(15.0));
    let cell = floor(q);
    let t = q - cell;
    let u = 1.0 - t;
    let wx = vec4<f32>(u.x * u.x * u.x, 3.0 * t.x * t.x * t.x - 6.0 * t.x * t.x + 4.0,
        3.0 * u.x * u.x * u.x - 6.0 * u.x * u.x + 4.0, t.x * t.x * t.x) / 6.0;
    let wz = vec4<f32>(u.y * u.y * u.y, 3.0 * t.y * t.y * t.y - 6.0 * t.y * t.y + 4.0,
        3.0 * u.y * u.y * u.y - 6.0 * u.y * u.y + 4.0, t.y * t.y * t.y) / 6.0;
    let dx = vec4<f32>(-u.x * u.x, 3.0 * t.x * t.x - 4.0 * t.x, -3.0 * u.x * u.x + 4.0 * u.x, t.x * t.x) / 2.0;
    let dz = vec4<f32>(-u.y * u.y, 3.0 * t.y * t.y - 4.0 * t.y, -3.0 * u.y * u.y + 4.0 * u.y, t.y * t.y) / 2.0;
    let x = i32(cell.x);
    let z = i32(cell.y);
    let a = ripple_row(x, z - 1);
    let b = ripple_row(x, z);
    let c = ripple_row(x, z + 1);
    let d = ripple_row(x, z + 2);
    let along = vec4<f32>(dot(a, wx), dot(b, wx), dot(c, wx), dot(d, wx));
    let across = vec4<f32>(dot(a, dx), dot(b, dx), dot(c, dx), dot(d, dx));
    return vec3<f32>(dot(along, wz), dot(across, wz) * scale.x, dot(along, dz) * scale.y);
}

// Distance où le rayon traverse la surface ondulée (niveau `level`), au plus `reach`.
fn meet_surface(p: vec3<f32>, dir: vec3<f32>, level: f32, reach: f32) -> f32 {
    let tall = liquid.count.y;
    // Tranche où la surface peut se trouver.
    var lo = 0.0;
    var hi = reach;
    if abs(dir.y) > 1e-6 {
        let a = (level - tall - p.y) / dir.y;
        let b = (level + tall - p.y) / dir.y;
        lo = max(min(a, b), 0.0);
        hi = min(max(a, b), reach);
    } else if abs(p.y - level) > tall {
        return 1e30;
    }
    if lo >= hi {
        return 1e30;
    }
    // Juste après une traversée, le côté est celui où va le rayon.
    let skip = lo + (hi - lo) * 1e-3 + 1e-5;
    let start = p + dir * skip;
    let under = start.y - level - ripple_at(start).x < 0.0;
    // Vingt pas pour trouver où le rayon change de côté, puis sept moitiés pour s'en approcher :
    // une seule boucle, de longueur fixe.
    var near = skip;
    var far = hi;
    let step = (hi - skip) / 20.0;
    var found = false;
    for (var i = 0; i < 27; i++) {
        if !found && i >= 20 {
            break;
        }
        let to = select(min(near + step, hi), 0.5 * (near + far), found);
        let at = p + dir * to;
        if (at.y - level - ripple_at(at).x < 0.0) == under {
            near = to;
        } else {
            far = to;
            found = true;
        }
    }
    return select(1e30, far, found);
}

struct TankPixel {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_tank(in: TankOut) -> TankPixel {
    let eye = nature.camera.xyz;
    var dir = normalize(in.world - eye);
    let lo = liquid.center.xyz - vec3<f32>(liquid.size.x, 0.0, liquid.size.z) * 0.5;
    let hi = lo + liquid.size.xyz;
    let count = u32(liquid.count.x);
    let surface = select(lo.y, liquid.layers[max(count, 1u) - 1u].x, count > 0u);
    let light = illumination(in.world);
    let glass = liquid.flow.w > 0.5;
    // « Ultra » : la lumière a déjà traversé le liquide jusqu'à ce qu'elle éclaire.
    let down = select(1.0, 0.0, liquid.size.w > 0.5);

    let entry = max(ray_box(eye, dir, lo, hi).x, 0.0);
    var p = eye + dir * entry;
    var out: TankPixel;
    let clip = nature.view_proj * vec4<f32>(p, 1.0);
    out.depth = clamp(clip.z / clip.w, 0.0, 1.0);
    out.normal = vec4<f32>(-dir, 2.0);

    var color = vec3<f32>(0.0);
    var through = vec3<f32>(1.0);
    // Les ondes ne bougent que la surface libre, pas la limite entre deux liquides.
    let wavy = liquid.count.y > 1e-5 && count > 0u;
    var medium = layer_at(p.y);
    if wavy && medium + 1u >= count {
        medium = select(count, count - 1u, p.y < surface + ripple_at(p).x);
    }

    if entry > 0.0 {
        // Face d'entrée : la paroi de verre, puis ce qui est derrière.
        let d = min(abs(p - lo), abs(p - hi));
        var n = vec3<f32>(0.0);
        if d.x <= d.y && d.x <= d.z {
            n.x = -sign(dir.x);
        } else if d.y <= d.z {
            n.y = -sign(dir.y);
        } else {
            n.z = -sign(dir.z);
        }
        out.normal = vec4<f32>(n, 2.0);
        let open = n.y > 0.5;
        let cosine = max(dot(-dir, n), 0.0);
        var f = vec3<f32>(0.0);
        if glass && !open {
            let outer = fresnel(1.0, GLASS_IOR, cosine);
            let inside = sqrt(1.0 - (1.0 - cosine * cosine) / (GLASS_IOR * GLASS_IOR));
            var inner = vec3<f32>(outer);
            if medium < count {
                if liquid.layers[medium].z > 0.5 {
                    inner = reflectance(liquid.layers[medium], cosine);
                } else {
                    inner = vec3<f32>(fresnel(GLASS_IOR, ior_of(medium), inside));
                }
            }
            // Allers-retours entre les deux faces de la paroi.
            f = outer + (1.0 - outer) * (1.0 - outer) * inner / (1.0 - outer * inner);
        } else if medium < count {
            f = reflectance(liquid.layers[medium], cosine);
        }
        if max(f.x, max(f.y, f.z)) > 0.0 {
            color += seen(p, reflect(dir, n)) * f;
            through *= 1.0 - f;
        }
        if medium < count {
            if liquid.layers[medium].z > 0.5 {
                out.color = vec4<f32>(tonemap(color), 1.0);
                return out;
            }
            dir = refract(dir, n, 1.0 / ior_of(medium));
        }
    }

    var left = false;
    for (var bounce = 0; bounce < 8; bounce++) {
        // Prochaine paroi, et prochain changement de couche.
        let side = ray_box(p, dir, lo, hi).y;
        var plane = 1e30;
        var next = medium;
        if dir.y > 1e-6 && medium < count {
            plane = (liquid.layers[medium].x - p.y) / dir.y;
            next = medium + 1u;
        } else if dir.y < -1e-6 && medium > 0u && count > 0u {
            plane = (liquid.layers[medium - 1u].x - p.y) / dir.y;
            next = medium - 1u;
        }
        plane = max(plane, 0.0);
        var level_normal = vec3<f32>(0.0, 1.0, 0.0);
        if wavy && medium + 1u >= count {
            // Vers le bas depuis la couche du dessus, la limite suivante reste plate.
            let flat_plane = select(1e30, plane, medium < count && dir.y < 0.0);
            let flat_next = next;
            plane = meet_surface(p, dir, surface, min(side, flat_plane));
            next = select(count, count - 1u, medium >= count);
            if plane > flat_plane {
                plane = flat_plane;
                next = flat_next;
            } else if plane < side {
                let slope = ripple_at(p + dir * plane).yz;
                level_normal = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
            }
        }
        let segment = max(min(side, plane), 0.0);
        let hit = trace(p, dir, segment, 24);
        if hit.found {
            // Un objet plongé.
            let at = p + dir * hit.distance;
            var seen_color = hit.color;
            if medium < count {
                let layer = liquid.layers[medium];
                seen_color *= soaking(at, seen_color, light);
                seen_color = seen_color * transmission(layer, hit.distance + down * max(surface - at.y, 0.0))
                    + glow(layer, hit.distance) * light;
            }
            color += through * seen_color;
            left = false;
            through = vec3<f32>(0.0);
            break;
        }
        if medium < count {
            let layer = liquid.layers[medium];
            color += through * glow(layer, segment) * light;
            through *= transmission(layer, segment);
        }
        p += dir * segment;
        if max(through.x, max(through.y, through.z)) < 1e-3 {
            break;
        }
        if plane < side {
            // Surface libre, ou limite entre deux liquides.
            let n = level_normal * -sign(dot(dir, level_normal));
            let cosine = abs(dot(dir, level_normal));
            let from_air = medium >= count;
            var f = vec3<f32>(fresnel(ior_of(medium), ior_of(next), cosine));
            if from_air {
                f = reflectance(liquid.layers[next], cosine);
            }
            if f.x >= 1.0 && !from_air {
                dir = reflect(dir, n);
                continue;
            }
            if from_air {
                color += through * f * seen(p, reflect(dir, n));
                let kelvin = kelvin_of(liquid.layers[next]);
                if kelvin > 700.0 {
                    let hot = select(crust(p.xz, vec2<f32>(0.0), nature.camera.w, kelvin), kelvin, liquid.layers[next].z > 0.5);
                    color += through * heat_glow(hot) * (1.0 - f) / 0.85;
                }
                if liquid.layers[next].z > 0.5 {
                    through = vec3<f32>(0.0);
                    break;
                }
            }
            through *= 1.0 - f;
            dir = refract(dir, n, ior_of(medium) / ior_of(next));
            medium = next;
            p -= n * 1e-5;
        } else {
            // Paroi. Ce qui la touche est vu directement, sans réflexion totale.
            let contact = touching(p);
            if contact.found {
                var lit = vec3<f32>(1.0);
                if medium < count {
                    lit = transmission(liquid.layers[medium], down * max(surface - p.y, 0.0));
                    if !glass {
                        // Le liquide mouille ce qu'il touche ; sous une cuve de verre, il reste de l'air.
                        lit *= soaking(p, contact.color, light);
                    }
                }
                color += through * contact.color * lit;
                break;
            }
            // Le verre à faces parallèles ne change que la réflexion.
            let d = min(abs(p - lo), abs(p - hi));
            var n = vec3<f32>(0.0);
            if d.x <= d.y && d.x <= d.z {
                n.x = -sign(dir.x);
            } else if d.y <= d.z {
                n.y = -sign(dir.y);
            } else {
                n.z = -sign(dir.z);
            }
            let f = fresnel(ior_of(medium), 1.0, abs(dot(dir, n)));
            if f >= 1.0 {
                dir = reflect(dir, n);
                p += n * 1e-5;
                continue;
            }
            if medium < count {
                through *= 1.0 - f;
                dir = refract(dir, n, ior_of(medium));
            } else if glass && n.y > -0.5 {
                let one = fresnel(1.0, GLASS_IOR, abs(dot(dir, n)));
                through *= 1.0 - 2.0 * one / (1.0 + one);
            }
            left = true;
            break;
        }
    }
    if left {
        color += through * seen(p, dir);
    }
    out.color = vec4<f32>(tonemap(color), 1.0);
    return out;
}

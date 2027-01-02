// Phase 106 — Voûte : le même ciel, moins cher. Concaténé derrière `clouds/living.wgsl` et
// `air.wgsl`.
//
// Trois raccourcis, dont aucun ne change la formule du ciel :
// - la lumière de l'air vient d'une petite table, refaite quand le soleil bouge ;
// - les nuages sont calculés dans une image plus petite que l'écran, la couche ;
// - à chaque image, seule une part de la couche est recalculée ; le reste est repris de l'image
//   précédente, à l'endroit où ce nuage se trouvait.
//
// `LIVING` est remplacé à l'assemblage : ciel vivant (phase 159) ou ciel simple (phase 22).

const LIVES: bool = LIVING;
// Taille de la table de l'air.
const AIR_SIZE: vec2<u32> = vec2<u32>(AIR_WIDTH, AIR_HEIGHT);

@group(2) @binding(0) var<uniform> vault: Vault;
@group(2) @binding(1) var air_r: texture_2d<f32>;
@group(2) @binding(2) var air_m: texture_2d<f32>;
@group(2) @binding(3) var ray_color: texture_2d<f32>;
@group(2) @binding(4) var ray_far: texture_2d<f32>;
@group(2) @binding(5) var layer: texture_2d<f32>;
@group(2) @binding(6) var smooth_edge: sampler;
@group(2) @binding(7) var bounced: texture_2d<f32>;

fn air_size() -> vec2<f32> {
    return vec2<f32>(textureDimensions(air_r));
}

fn air_part(uv: vec2<f32>, part: i32) -> vec3<f32> {
    if part == 0 {
        return textureSampleLevel(air_r, smooth_edge, uv, 0.0).rgb;
    }
    return textureSampleLevel(air_m, smooth_edge, uv, 0.0).rgb;
}

struct Full {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

fn full_screen(vi: u32, depth: f32) -> Full {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    return Full(vec4<f32>(ndc, depth, 1.0), ndc);
}

@vertex
fn vs_vault(@builtin(vertex_index) vi: u32) -> Full {
    return full_screen(vi, 0.0);
}

// Au plan lointain, derrière le décor.
@vertex
fn vs_far(@builtin(vertex_index) vi: u32) -> Full {
    return full_screen(vi, 1.0);
}

fn view_ray(ndc: vec2<f32>) -> vec3<f32> {
    let far = vault.inv_view_proj * vec4<f32>(ndc, 1.0, 1.0);
    let near = vault.inv_view_proj * vec4<f32>(ndc, 0.0, 1.0);
    return normalize(far.xyz / far.w - near.xyz / near.w);
}

// --- Table de l'air -------------------------------------------------------------------------
// En largeur : angle horizontal avec le soleil, de 0 à 180°. En hauteur : racine de la hauteur
// du regard, pour des lignes serrées près de l'horizon, où l'air change le plus vite.

struct AirOut {
    @location(0) r: vec4<f32>,
    @location(1) m: vec4<f32>,
};

@fragment
fn fs_air(in: Full) -> AirOut {
    let size = vec2<f32>(AIR_SIZE);
    let at = floor(in.clip.xy) / (size - 1.0);
    let y = at.y * at.y;
    let flat_part = sqrt(max(1.0 - y * y, 0.0));
    let angle = at.x * PI;
    let h = toward_sun();
    let side = vec2<f32>(-h.y, h.x);
    let xz = flat_part * (cos(angle) * h + sin(angle) * side);
    let rd = vec3<f32>(xz.x, y, xz.y);
    var air: AirLight;
    if LIVES {
        air = clear_air_light(rd, nature.sun.xyz);
    } else {
        air = atmosphere_light(rd, nature.sun.xyz);
    }
    return AirOut(vec4<f32>(air.r, 1.0), vec4<f32>(air.m, 1.0));
}

// --- Rebonds --------------------------------------------------------------------------------
// Correction de la lumière d'un nuage vu à `distance` dans la direction `rd`, d'après les rayons
// qui y rebondissent pour de vrai (`bounce.wgsl`).
fn bounce_ratio(rd: vec3<f32>, distance: f32) -> f32 {
    if vault.anchor.w < 0.5 {
        return 1.0;
    }
    let dir = normalize(rd * distance - vault.anchor.xyz);
    return textureSampleLevel(bounced, smooth_edge, sphere_to_square(dir), 0.0).r;
}

// --- Rayons ---------------------------------------------------------------------------------

struct Ray {
    // Lumière ajoutée par les nuages (rgb), part de ce qui est derrière qui passe (a).
    @location(0) color: vec4<f32>,
    // Distance de ce qu'on y voit (km), puis lumière que les éclairs ajoutent à `color`.
    @location(1) far: vec4<f32>,
};

// Aucun nuage : tout ce qui est derrière passe.
const NOTHING: Ray = Ray(vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(45.0, 0.0, 0.0, 0.0));

// Rayon qui n'est pas lancé, et pixel que rien n'a encore rempli. Assez loin de toute part possible
// pour qu'un mélange avec un voisin se voie encore.
const UNKNOWN: vec4<f32> = vec4<f32>(0.0, 0.0, 0.0, -1000.0);

fn known(c: vec4<f32>) -> bool {
    return c.a > -0.01;
}

// Le rayon `at` est-il lancé ? Toujours s'il sert à un pixel visible : un pixel lit les rayons
// jusqu'à trois places de lui, et seize lectures lissées couvrent un carré de huit. Sinon le décor
// cache ce ciel : une image sur huit suffit à le garder prêt pour quand il se découvrira. Le tour
// passe par carrés de seize rayons : une carte graphique calcule des pixels voisins ensemble, et un
// seul rayon lancé retient tout son groupe. Ici,
// `ray_color` porte `hidden.wgsl`.
fn useful(at: vec2<f32>) -> bool {
    let tile = floor(at / 16.0);
    if vault.before_eye.w < 0.5 || (tile.x + 3.0 * tile.y + vault.before_eye.w) % 8.0 < 0.5 {
        return true;
    }
    var open = 0.0;
    if vault.eye.w > 0.5 {
        // Un reflet : l'eau vue au même endroit de l'écran le montre, ou celle d'à côté, dont les
        // vagues dévient le regard.
        let here = ((at + 0.5) / vault.sizes.zw - 0.5) * vault.water.y + 0.5;
        let step = 1.0 / vec2<f32>(textureDimensions(ray_color));
        for (var k = 0; k < 25; k++) {
            let off = vec2<f32>(f32(k % 5), f32(k / 5)) - 2.0;
            open += textureSampleLevel(ray_color, smooth_edge, here + off * step, 0.0).r;
        }
        return open > 0.0;
    }
    for (var k = 0; k < 16; k++) {
        let off = vec2<f32>(f32(k % 4), f32(k / 4)) * 2.0 - 2.0;
        open += textureSampleLevel(ray_color, smooth_edge, (at + off) / vault.sizes.zw, 0.0).r;
    }
    return open > 0.0;
}

// Nuages vus par le centre du pixel `at` de la couche.
fn trace(at: vec2<f32>) -> Ray {
    let uv = (at + 0.5) / vault.sizes.xy;
    return trace_toward(view_ray(vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0)), at, cloud_data.sky.w);
}

// Nuages dans la direction `rd` ; `shift` : décalage du grain de cette image.
fn trace_toward(rd: vec3<f32>, at: vec2<f32>, shift: f32) -> Ray {
    let ro = in_world(vault.eye.xyz);
    // L'eau ne reflète pas ce qui est sous l'horizon.
    if vault.eye.w > 0.5 && rd.y < -0.1 {
        return NOTHING;
    }
    // Phase 170 : dans l'espace, `fs_sky` ne montre plus les nuages.
    if nature.origin.w >= select(0.3, 0.85, LIVES) {
        return NOTHING;
    }
    if !LIVES {
        let c = clouds(ro, rd);
        // Milieu de la couche de nuages du ciel simple.
        let far = clamp((1800.0 - ro.y) / max(rd.y, 0.04), 0.0, 45000.0);
        return Ray(c, vec4<f32>(far * 0.001, 0.0, 0.0, 0.0));
    }
    // Bruit d'écran à répartition régulière (Jimenez, 2014).
    let pixel = at + 0.5 + 5.588238 * shift;
    let jitter = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let veil = cirrus_veil(ro, rd);
    let c = march_clouds(ro, rd, FARTHEST, jitter, cloud_data.sun.w);
    let covered = 1.0 - c.transmit;
    var color = veil.rgb * c.transmit;
    var flash = vec3<f32>(0.0);
    if covered > 0.0 {
        let clear = haze(c.distance, rd);
        let air = (table_air(rd) + night_air()) * (1.0 - nature.origin.w);
        color += c.color * bounce_ratio(rd, c.distance) * clear + air * (1.0 - clear) * covered;
        flash = c.flash * clear;
    }
    // Ce que l'œil suit : le nuage, ou les cirrus là où il n'y en a pas.
    let high = min(max(cloud_data.cirrus.y - ro.y, 0.0) / max(rd.y, 0.04), 45000.0);
    let far = mix(high, c.distance, covered);
    return Ray(vec4<f32>(color, veil.a * c.transmit), vec4<f32>(far * 0.001, flash));
}

// Nuages rangés par direction, pour les liquides versés (`dome.rs`). Le grain n'y bouge pas : chaque
// bande reste montrée une demi-seconde.
@fragment
fn fs_dome(in: Full) -> @location(0) vec4<f32> {
    let at = floor(in.clip.xy);
    let ray = trace_toward(square_to_sphere((at + 0.5) / vault.sizes.xy), at, 0.0);
    return vec4<f32>(ray.color.rgb + ray.far.yzw, ray.color.a);
}

@fragment
fn fs_rays(in: Full) -> Ray {
    // Les rayons d'un reflet peuvent être rangés sous ceux du ciel.
    let at = floor(in.clip.xy) - vec2<f32>(0.0, vault.travel.w);
    if !useful(at) {
        return Ray(UNKNOWN, vec4<f32>(0.0));
    }
    return trace(at * vault.block.z + vault.block.xy);
}

// Toute la couche d'un coup : première image, changement brusque. Reprise à l'image suivante, elle
// ne garde pas la lumière des éclairs : `fs_lit` l'ajoute.
@fragment
fn fs_whole(in: Full) -> @location(0) vec4<f32> {
    let ray = trace(floor(in.clip.xy));
    let flash = select(vec3<f32>(0.0), ray.far.yzw, vault.block.z < 1.5);
    return vec4<f32>(ray.color.rgb + flash, ray.color.a);
}

// La couche, plus la lumière des éclairs en cours. Un éclair ne dure que quelques images, mais sa
// lumière est douce : les rayons de cette image suffisent, étendus à la forme nette du nuage.
@fragment
fn fs_lit(in: Full) -> @location(0) vec4<f32> {
    let at = floor(in.clip.xy);
    let c = textureLoad(layer, vec2<i32>(at), 0);
    // Neuf rayons autour du pixel, pondérés en cloche : à quatre, le bord d'un nuage éclairé
    // montrait les blocs en escalier.
    let place = (at - vault.block.xy) / vault.block.z;
    let nearest = floor(place + 0.5);
    let last = vec2<i32>(vault.sizes.zw) - 1;
    var flash = vec3<f32>(0.0);
    var covered = 0.0;
    for (var k = 0; k < 9; k++) {
        let ray = nearest + vec2<f32>(f32(k % 3) - 1.0, f32(k / 3) - 1.0);
        let off = ray - place;
        let w = exp(-1.2 * dot(off, off));
        let here = clamp(vec2<i32>(ray), vec2<i32>(0), last);
        let clear = textureLoad(ray_color, here, 0);
        if known(clear) {
            flash += w * textureLoad(ray_far, here, 0).yzw;
            covered += w * (1.0 - clear.a);
        }
    }
    let light = flash / max(covered, 0.02);
    return vec4<f32>(c.rgb + light * clamp(1.0 - c.a, 0.0, 1.0), c.a);
}

// Ciel entier que reflète une mer agitée, sans ses astres : ses facettes le lisent plusieurs fois
// par pixel. a : part des astres qui passe.
@fragment
fn fs_mirrored(in: Full) -> @location(0) vec4<f32> {
    // Un pan de ciel de quelques degrés, moins que ce que les pentes mélangent : une facette tirée
    // au hasard ne tombe plus sur un bord de nuage net, qui ferait du grain.
    let size = vec2<f32>(textureDimensions(layer));
    var c = vec4<f32>(0.0);
    for (var k = 0; k < 9; k++) {
        let off = 2.0 * vec2<f32>(f32(k % 3) - 1.0, f32(k / 3) - 1.0);
        c += textureSampleLevel(layer, smooth_edge, (in.clip.xy + off) / size, 0.0) / 9.0;
    }
    let clouds = vec4<f32>(max(c.rgb, vec3<f32>(0.0)), clamp(c.a, 0.0, 1.0));
    // Un reflet ne descend jamais : sous l'horizon, le bord de la couche garde l'horizon.
    let aimed = view_ray(vec2<f32>(in.ndc.x, in.ndc.y));
    let rd = normalize(vec3<f32>(aimed.x, max(aimed.y, 0.005), aimed.z));
    var color: vec3<f32>;
    if LIVES {
        let air = (table_air(rd) + night_air()) * (1.0 - nature.origin.w);
        color = air * clouds.a + clouds.rgb;
    } else {
        color = sky_over(rd, vec3<f32>(0.0), table_air(rd), clouds);
    }
    return vec4<f32>(max(color, vec3<f32>(0.0)), clouds.a);
}

// --- Reprise de l'image précédente ----------------------------------------------------------

// Lecture bicubique (Catmull-Rom) en cinq prises : une lecture bilinéaire, répétée à chaque image
// d'un mouvement, flouterait la couche.
fn sharp_layer(uv: vec2<f32>) -> vec4<f32> {
    let size = vault.sizes.xy;
    let p = uv * size;
    let center = floor(p - 0.5) + 0.5;
    let f = p - center;
    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let w12 = w1 + w2;
    let t0 = (center - 1.0) / size;
    let t12 = (center + w2 / w12) / size;
    let t3 = (center + 2.0) / size;
    var sum = textureSampleLevel(layer, smooth_edge, t12, 0.0) * (w12.x * w12.y);
    let up = textureSampleLevel(layer, smooth_edge, vec2<f32>(t12.x, t0.y), 0.0);
    let left = textureSampleLevel(layer, smooth_edge, vec2<f32>(t0.x, t12.y), 0.0);
    let right = textureSampleLevel(layer, smooth_edge, vec2<f32>(t3.x, t12.y), 0.0);
    let down = textureSampleLevel(layer, smooth_edge, vec2<f32>(t12.x, t3.y), 0.0);
    sum += up * (w12.x * w0.y) + left * (w0.x * w12.y) + right * (w3.x * w12.y) + down * (w12.x * w3.y);
    let total = w12.x * w12.y + w12.x * w0.y + w0.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    // Sans dépassement : un bord net laisserait des points sombres autour de lui.
    let first = vec2<i32>(center - 0.5);
    let last = vec2<i32>(size) - 1;
    let a = textureLoad(layer, clamp(first, vec2<i32>(0), last), 0);
    let b = textureLoad(layer, clamp(first + vec2<i32>(1, 0), vec2<i32>(0), last), 0);
    let c = textureLoad(layer, clamp(first + vec2<i32>(0, 1), vec2<i32>(0), last), 0);
    let d = textureLoad(layer, clamp(first + vec2<i32>(1, 1), vec2<i32>(0), last), 0);
    // Du ciel caché à l'image d'avant : les seuls pixels connus autour du point, ou aucun.
    if !(known(up) && known(left) && known(right) && known(down)) {
        return textureSampleLevel(layer, smooth_edge, uv, 0.0);
    }
    return clamp(sum / total, min(min(a, b), min(c, d)), max(max(a, b), max(c, d)));
}

// Ce que disent les neuf rayons autour de chaque rayon, rassemblé une fois pour tous les pixels de
// son bloc : valeurs entre lesquelles un nuage repris reste crédible, et distance de ce qu'on y voit.
struct Around {
    @location(0) low: vec4<f32>,
    @location(1) high: vec4<f32>,
    @location(2) far: vec4<f32>,
};

@fragment
fn fs_around(in: Full) -> Around {
    let here = vec2<i32>(floor(in.clip.xy));
    let last = vec2<i32>(vault.sizes.zw) - 1;
    var low = vec4<f32>(1e9);
    var high = vec4<f32>(-1e9);
    var far = 0.0;
    var weight = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(here + vec2<i32>(x, y), vec2<i32>(0), last);
            let c = textureLoad(ray_color, q, 0);
            if !known(c) {
                continue;
            }
            low = min(low, c);
            high = max(high, c);
            let w = 1.001 - c.a;
            far += w * textureLoad(ray_far, q, 0).r;
            weight += w;
        }
    }
    // Ce qui a trop changé pour être le même nuage est ramené aux valeurs des rayons voisins.
    let slack = (high - low) * 0.5 + 0.02 * abs(high) + 0.002;
    if weight == 0.0 {
        // Aucun rayon lancé ici : la distance d'un nuage ordinaire, au loin.
        return Around(vec4<f32>(0.0), vec4<f32>(0.0), vec4<f32>(8.0, 0.0, 0.0, 0.0));
    }
    return Around(low - slack, high + slack, vec4<f32>(far / weight, 0.0, 0.0, 0.0));
}

// Pixel sans image d'avant. Une vague peut montrer un reflet que l'on croyait caché : sans rayon, il
// commence par un ciel sans nuage.
fn first(fresh: vec4<f32>, here: vec2<i32>) -> vec4<f32> {
    if known(fresh) || vault.eye.w < 0.5 {
        return fresh;
    }
    let own = textureLoad(ray_color, here, 0);
    return select(NOTHING.color, own, known(own));
}

// Ici, les liaisons 1, 2 et 4 (`air_r`, `air_m`, `ray_far`) portent les trois images de `Around` :
// la reprise ne lit pas la table de l'air.
@fragment
fn fs_blend(in: Full) -> @location(0) vec4<f32> {
    let at = floor(in.clip.xy);
    let block = vault.block.z;
    // Place de ce pixel dans l'image des rayons.
    let ray_at = (at - vault.block.xy) / block;
    let rays = vault.sizes.zw;
    let fresh = textureSampleLevel(ray_color, smooth_edge, (ray_at + 0.5) / rays, 0.0);
    let nearest = round(ray_at);
    let here = clamp(vec2<i32>(nearest), vec2<i32>(0), vec2<i32>(rays) - 1);
    let far = textureLoad(ray_far, here, 0).r;
    let uv = (at + 0.5) / vault.sizes.xy;
    let rd = view_ray(vec2<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0));
    let seen = vault.before_eye.xyz + rd * (far * 1000.0) + vault.travel.xyz;
    let clip = vault.before_view_proj * vec4<f32>(seen, 1.0);
    let old_uv = vec2<f32>(clip.x, -clip.y) / clip.w * 0.5 + 0.5;
    let margin = 0.5 / vault.sizes.xy;
    if clip.w <= 0.0 || any(old_uv < margin) || any(old_uv > 1.0 - margin) {
        return first(fresh, here);
    }
    let kept = sharp_layer(old_uv);
    if !known(kept) {
        return first(fresh, here);
    }
    let mine = all(abs(ray_at - nearest) < vec2<f32>(0.01));
    if !known(fresh) {
        // Ciel caché : repris tel quel, sauf là où son rayon vient d'être lancé.
        let own = textureLoad(ray_color, here, 0);
        return mix(kept, own, select(0.0, vault.block.w, mine && known(own)));
    }
    let old = clamp(kept, textureLoad(air_r, here, 0), textureLoad(air_m, here, 0));
    return mix(old, fresh, select(0.0, vault.block.w, mine));
}

// --- Ciel à l'écran -------------------------------------------------------------------------

@fragment
fn fs_sky(in: Full) -> @location(0) vec4<f32> {
    return sky_shown(in, true);
}

// Pour les mesures : la référence des nuages n'a pas le disque du soleil.
@fragment
fn fs_no_disk(in: Full) -> @location(0) vec4<f32> {
    return sky_shown(in, false);
}

// Ciel et nuages de la couche, avec ou sans le disque du soleil.
fn sky_shown(in: Full, disk: bool) -> vec4<f32> {
    let rd = view_ray(in.ndc);
    let c = textureSampleLevel(layer, smooth_edge, vec2<f32>(in.ndc.x, -in.ndc.y) * 0.5 + 0.5, 0.0);
    let clouds = vec4<f32>(max(c.rgb, vec3<f32>(0.0)), clamp(c.a, 0.0, 1.0));
    let stars = heavens_light(rd, SUN_DISK * nature.tint.w);
    var color: vec3<f32>;
    if LIVES {
        let air = (table_air(rd) + night_air()) * (1.0 - nature.origin.w);
        let behind = behind_clouds(in_world(nature.camera.xyz), rd, air, vec4<f32>(0.0, 0.0, 0.0, 1.0), select(vec3<f32>(0.0), stars, disk));
        color = behind * clouds.a + clouds.rgb;
        // Comme `fs_living` : un vaisseau qui monte laisse les nuages sous lui.
        if nature.origin.w > 0.3 {
            color = mix(color, sky_with(rd, stars), smoothstep(0.3, 0.85, nature.origin.w));
        }
    } else {
        color = sky_over(rd, stars, table_air(rd), clouds);
    }
    // Brouillard épais : le ciel disparaît aussi.
    let fog = 1.0 - exp(-nature.params.y * 400.0);
    color = mix(color, nature.fog_color.rgb, clamp(fog, 0.0, 1.0));
    return vec4<f32>(tonemap(color), 1.0);
}

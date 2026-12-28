// Dessin de la mer réelle (phase 196) : un éventail serré près de l'œil, large à l'horizon, posé
// sur les nappes de `sea_sheets.wgsl`.
//
// Ses triangles sont plus petits qu'un pixel au loin : éclairés un à un, chaque pixel le serait
// plusieurs fois. Une première passe (`fs_spot`) note donc seulement quel point de l'eau chaque
// pixel montre ; la seconde (`fs_shown`) l'éclaire, une fois. En MSAA, `fs_sea` fait les deux.

@group(1) @binding(1) var<uniform> sea: Sea;
@group(1) @binding(2) var sheets: texture_2d_array<f32>;
@group(1) @binding(3) var bed: texture_2d<f32>;
@group(1) @binding(4) var sheet_edge: sampler;
@group(1) @binding(5) var sheet_wrap: sampler;
@group(1) @binding(6) var lips: texture_2d_array<f32>;
@group(1) @binding(7) var ripple_tiles: texture_2d_array<f32>;
// Point de l'eau que montre chaque pixel : voir `fs_spot`.
@group(1) @binding(8) var spots: texture_2d<u32>;

struct SeaOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    // xy : place au repos ; z : avancée de la lèvre ; w : 1 sur le sable découvert.
    @location(1) rest: vec4<f32>,
};

// Nappe à lire pour un détail de `step_` mètres en `p` : assez large pour le contenir.
fn sheet_level(p: vec2<f32>, step_: f32) -> f32 {
    let first = sea.sheets[0].place.z;
    let away = abs(p - nature.camera.xz);
    let by_place = log2(max(max(away.x, away.y), 1e-3) / (0.42 * sea.white.z * first));
    let by_step = log2(max(step_, 1e-4) / first);
    return clamp(max(by_place, by_step), sea.look.y, f32(SEA_LEVELS) - 1.001);
}

fn sheet_uv(p: vec2<f32>, level: i32) -> vec2<f32> {
    let place = sea.sheets[level].place;
    return (p - place.xy) / (place.z * sea.white.z);
}

fn sheet_at(p: vec2<f32>, level: f32) -> vec4<f32> {
    let low = i32(floor(level));
    let a = textureSampleLevel(sheets, sheet_edge, sheet_uv(p, low), low, 0.0);
    let b = textureSampleLevel(sheets, sheet_edge, sheet_uv(p, low + 1), low + 1, 0.0);
    // Au-delà de la dernière nappe, la mer est plate.
    let edge = sheet_uv(p, SEA_LEVELS - 1);
    let inside = min(min(edge.x, edge.y), min(1.0 - edge.x, 1.0 - edge.y));
    return mix(a, b, level - f32(low)) * smoothstep(0.0, 0.05, inside);
}

fn lost_at(level: f32) -> f32 {
    let low = i32(floor(level));
    return mix(sea.sheets[low].lost.x, sea.sheets[low + 1].lost.x, level - f32(low));
}

// Profondeur d'eau calme et pente du fond.
fn bed_at(p: vec2<f32>) -> vec2<f32> {
    if sea.grids.x < 1.0 {
        return vec2<f32>(1e4, 0.0);
    }
    let uv = ((p - sea.coast.xy) / sea.coast.w + 0.5) / sea.grids.zw;
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) {
        return vec2<f32>(1e4, 0.0);
    }
    return textureSampleLevel(bed, sheet_edge, uv, 0.0).xy;
}

// Hauteur où deux vagues sur cent montent sur le sable : le reste de la plage est sec.
fn wet_line(slope: f32) -> f32 {
    let beach = run_up(slope, sea.state.y, sea.state.z);
    return 1.1 * (beach.x + 0.5 * beach.y);
}

@vertex
fn vs_sea(@builtin(vertex_index) vi: u32) -> SeaOut {
    let rays = u32(sea.mesh.x);
    let ray = f32(vi % (rays + 1u)) / f32(rays);
    let ring = f32(vi / (rays + 1u)) / sea.mesh.y;
    let angle = sea.fan.x + sea.fan.y * ray;
    let far = sea.fan.z * pow(sea.fan.w / sea.fan.z, ring);
    let reach = select(far, 0.0, vi < rays + 1u && sea.fan.y > 6.2);
    let aimed = nature.camera.xz + vec2<f32>(cos(angle), sin(angle)) * reach;
    let p = clamp(aimed, sea.extent.xy - sea.extent.zw, sea.extent.xy + sea.extent.zw);
    // Le même calcul que dans `sea.rs`, qui choisit les carreaux à préparer.
    let step_ = sea.mesh.z * max(distance(p, nature.camera.xz), sea.fan.z);
    let level = sheet_level(p, step_);
    let here = sheet_at(p, level);
    // Un rouleau ne se dessine que là où l'éventail est assez serré pour lui, et près d'une côte.
    var lip = vec4<f32>(0.0);
    if sea.grids.x >= 1.0 && step_ < 0.8 {
        let low = i32(floor(level));
        let a = textureSampleLevel(lips, sheet_edge, sheet_uv(p, low), low, 0.0);
        let b = textureSampleLevel(lips, sheet_edge, sheet_uv(p, low + 1), low + 1, 0.0);
        lip = mix(a, b, level - f32(low)) * (1.0 - smoothstep(0.35, 0.8, step_));
    }
    let ground = bed_at(p);
    var height = here.x + lip.z;
    var out: SeaOut;
    out.rest = vec4<f32>(p, length(lip.xy), 0.0);
    // Sable que la vague vient de quitter : un voile juste au-dessus, qui le montre mouillé.
    if ground.x < 0.6 && -ground.x < wet_line(ground.y) * 1.25 {
        height = max(height, 0.12 - ground.x);
        out.rest.w = 1.0;
    }
    let world = vec3<f32>(p.x + lip.x, sea.state.x + height, p.y + lip.y);
    out.clip = nature.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    return out;
}

// Ce qu'il faut savoir d'un point de l'eau pour l'éclairer.
struct Spot {
    clip: vec4<f32>,
    world: vec3<f32>,
    // Place au repos.
    p: vec2<f32>,
    // Normale du triangle, avancée de la lèvre.
    fold: vec3<f32>,
    lip: f32,
    wet: bool,
    // Profondeur d'eau calme et pente du fond.
    ground: vec2<f32>,
    // Taille d'un pixel sur l'eau (m).
    pixel: f32,
};

// Taille d'un pixel sur l'eau, d'après l'écart entre deux pixels voisins. De profil, une vague en
// couvrirait des dizaines de mètres : la nappe large qu'il faudrait lire effacerait les vagues.
fn pixel_size(p: vec2<f32>, spread: vec2<f32>, world: vec3<f32>) -> f32 {
    let away = distance(nature.camera.xyz, world);
    let high = max(abs(nature.camera.y - sea.state.x), 0.3);
    return min(max(spread.x, spread.y), 3.0 * away * max(away / high, 1.0) * sea.white.w);
}

@fragment
fn fs_sea(in: SeaOut) -> LiquidOut {
    let fold = cross(dpdy(in.world), dpdx(in.world));
    let pixel = pixel_size(in.rest.xy, fwidth(in.rest.xy), in.world);
    let flat = normalize(fold) * select(-1.0, 1.0, dot(fold, nature.camera.xyz - in.world) > 0.0);
    return shown(Spot(in.clip, in.world, in.rest.xy, flat, in.rest.z, in.rest.w > 0.0, bed_at(in.rest.xy), pixel));
}

// Une direction en 24 bits : un octaèdre déplié.
fn pack_direction(n: vec3<f32>) -> u32 {
    let p = n.xz / (abs(n.x) + abs(n.y) + abs(n.z));
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    let q = select((1.0 - abs(p.yx)) * side, p, n.y >= 0.0);
    let u = vec2<u32>(round((q * 0.5 + 0.5) * 4095.0));
    return u.x | (u.y << 12u);
}

fn unpack_direction(bits: u32) -> vec3<f32> {
    let p = vec2<f32>(f32(bits & 4095u), f32((bits >> 12u) & 4095u)) / 4095.0 * 2.0 - 1.0;
    let y = 1.0 - abs(p.x) - abs(p.y);
    let side = select(vec2<f32>(-1.0), vec2<f32>(1.0), p >= vec2<f32>(0.0));
    let q = select((1.0 - abs(p.yx)) * side, p, y >= 0.0);
    return normalize(vec3<f32>(q.x, y, q.y));
}

// Place au repos, distance et profondeur ; puis, sur le sable, la pente du fond, sinon la normale
// du triangle et l'avancée de la lèvre. Tout à zéro : pas de mer ici.
@fragment
fn fs_spot(in: SeaOut) -> @location(0) vec4<u32> {
    let fold = cross(dpdy(in.world), dpdx(in.world));
    let to_eye = nature.camera.xyz - in.world;
    let ground = bed_at(in.rest.xy);
    let far_and_deep = pack2x16float(vec2<f32>(max(length(to_eye), 1e-3), min(ground.x, 6e4)));
    var more: u32;
    if in.rest.w > 0.0 {
        more = 0x80000000u | (pack2x16float(vec2<f32>(ground.y, 0.0)) & 0xffffu);
    } else {
        let flat = normalize(fold) * select(-1.0, 1.0, dot(fold, to_eye) > 0.0);
        more = pack_direction(flat) | (u32(clamp(in.rest.z / 0.25, 0.0, 1.0) * 127.0) << 24u);
    }
    return vec4<u32>(bitcast<vec2<u32>>(in.rest.xy), far_and_deep, more);
}

struct Shown {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_shown(@builtin(vertex_index) vi: u32) -> Shown {
    let ndc = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u)) * 2.0 - 1.0;
    return Shown(vec4<f32>(ndc, 0.0, 1.0), ndc);
}

@fragment
fn fs_shown(in: Shown) -> LiquidOut {
    let spot = textureLoad(spots, vec2<i32>(in.clip.xy), 0);
    let p = bitcast<vec2<f32>>(spot.xy);
    let spread = fwidth(p);
    if spot.z == 0u {
        discard;
    }
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let ray = normalize(far.xyz / far.w - near.xyz / near.w);
    let parts = unpack2x16float(spot.z);
    let world = nature.camera.xyz + ray * parts.x;
    let wet = (spot.w >> 31u) == 1u;
    var ground = vec2<f32>(parts.y, 0.0);
    var fold = vec3<f32>(0.0, 1.0, 0.0);
    var lip = 0.0;
    if wet {
        ground.y = unpack2x16float(spot.w).x;
    } else {
        fold = unpack_direction(spot.w);
        lip = f32((spot.w >> 24u) & 127u) / 127.0 * 0.25;
    }
    return shown(Spot(in.clip, world, p, fold, lip, wet, ground, pixel_size(p, spread, world)));
}

// Eau trop mince pour se voir autrement qu'en sable mouillé, puis assez épaisse pour le cacher (m).
const FILM: f32 = 0.02;
const EDGE: f32 = 0.09;

fn shown(in: Spot) -> LiquidOut {
    let p = in.p;
    let pixel = in.pixel;
    let away = distance(nature.camera.xyz, in.world);
    let level = sheet_level(p, 0.6 * pixel);
    let here = sheet_at(p, level);
    var ground = in.ground;
    if ground.x > 9e3 {
        // Fond non relevé : la profondeur de l'étendue.
        ground.x = liquid.size.y;
    }
    let thick = here.x + ground.x;
    if in.wet && thick < FILM {
        return wet_sand(in.clip, in.world, ground);
    }
    // Rides : des motifs de tailles sans commun multiple, chacun effacé quand un pixel le couvre.
    var slope = here.yz;
    var rough = lost_at(level) + sea.mesh.w;
    // Une pellicule d'eau est lisse.
    let deep = smoothstep(0.02, 0.4, thick);
    for (var i = 0; i < TILES; i++) {
        let clear = 1.0 - smoothstep(1.0, 4.0, pixel / tile_blur(i));
        rough += sea.fine[i] * (1.0 - clear * clear);
        if clear > 0.0 {
            let shift = sea.tiles[i / 2];
            let q = (p + select(shift.zw, shift.xy, i % 2 == 0)) / tile_side(i);
            slope += textureSampleLevel(ripple_tiles, sheet_wrap, q, i, 0.0).xy * clear * deep;
        }
    }
    rough *= mix(0.15, 1.0, deep);
    var n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    // La lèvre d'un rouleau surplombe : la normale est celle du triangle.
    n = normalize(mix(n, in.fold, smoothstep(0.03, 0.25, in.lip)));
    let time = nature.camera.w;
    var churned = 0.0;
    if liquid.count.y > 0.5 {
        let wake = wakes_at(p, pixel);
        n = normalize(n / max(n.y, 0.1) - vec3<f32>(wake.slope.x, 0.0, wake.slope.y));
        churned = wake.foam;
    }
    // Écume : pleine quand la vague se brise, puis dentelle de bulles qui se troue.
    var foam = max(here.w, churned);
    if in.wet {
        // Le front de la nappe pousse un liseré de bulles sur le sable.
        let front = smoothstep(FILM, 0.05, thick) * (1.0 - smoothstep(0.07, 0.2, thick));
        foam = max(foam, 0.6 * front * (1.0 - smoothstep(-0.1, 0.5, ground.x)));
    }
    let settled = 1.0 - smoothstep(2.0, 12.0, pixel);
    let broad = 1.0 - smoothstep(12.0, 60.0, pixel);
    var relief = 1.0;
    if foam > 0.004 && broad > 0.0 {
        let q = vec3<f32>(p.x, time * 0.15, p.y) + vec3<f32>(fract(nature.origin.x / 64.0), 0.0, fract(nature.origin.z / 64.0)) * 64.0;
        // Au large, un mouton s'effiloche : des trouées de un à cinq mètres, puis sa dentelle. Un
        // rouleau, lui, est blanc d'un bout à l'autre.
        let open = smoothstep(1.0, 2.5, ground.x / max(sea.state.y, 0.1)) * broad;
        let holes = 0.5 * (fbm(q * vec3<f32>(0.21, 1.0, 0.21) + 7.3) + fbm(q * vec3<f32>(0.9, 1.0, 0.9) + 3.1));
        foam *= mix(1.0, 0.62 * smoothstep(0.38, 0.62, holes), open);
        let lace = 1.0 - abs(2.0 * fbm(q * 0.55) - 1.0);
        let bubbles = fbm(q * 2.6);
        // De près, les bulles et leurs filets.
        let fine = 1.0 - smoothstep(0.01, 0.06, pixel);
        var froth = 0.5;
        if fine > 0.0 {
            froth = mix(0.5, 1.0 - abs(2.0 * fbm(q * 11.0) - 1.0), fine);
        }
        let grain = 0.5 + 2.0 * (0.4 * lace + 0.3 * bubbles + 0.3 * froth - 0.5);
        let torn = smoothstep(1.0 - foam, 1.0 - foam + 0.4, grain + 0.08);
        foam = mix(foam, torn, settled);
        // Une mousse est bosselée : la lumière y accroche, ses creux laissent voir l'eau.
        relief = mix(1.0, min(0.5 + 0.5 * bubbles + 0.4 * froth, 1.0), settled);
        n = normalize(n + vec3<f32>(lace - 0.5, 0.0, bubbles - 0.5) * 0.7 * foam * settled);
    }
    var skin: Skin;
    skin.n = n;
    skin.running = true;
    skin.beads = false;
    skin.thick = max(thick, 0.0);
    skin.calm = rough / (0.003 + 0.00512 * length(nature.wind.xy));
    skin.restless = min(sqrt(rough) / 0.15, 2.0);
    skin.churned = foam * relief;
    skin.slopes = max(rough, 1e-5);
    // Sans anticrénelage temporel, rien ne lisserait un tirage par pixel.
    let shift = in.clip.xy + 5.588238 * sea.look.x;
    let drawn = fract(52.9829189 * fract(dot(shift, vec2<f32>(0.06711056, 0.00583715))));
    skin.noise = select(0.5, drawn, sea.look.x > 0.0);
    // Au large, un rayon suivi pas à pas ne trouverait que de l'eau.
    skin.steps_up = select(0, 24, away < 250.0);
    skin.steps_down = select(0, 40, thick < 30.0 && away < 250.0);
    var from_: WaterOut;
    from_.clip = in.clip;
    from_.world = in.world;
    from_.normal = n;
    from_.crest = 0.0;
    from_.stream = vec4<f32>(0.0, 0.0, max(thick, 0.0), 0.0);
    var out = water_light(from_, skin);
    if in.wet && thick < EDGE {
        // La nappe finit en pellicule : le sable mouillé y monte peu à peu au lieu d'être coupé net.
        let sand = wet_sand(in.clip, in.world, ground);
        out.color = vec4<f32>(mix(sand.color.rgb, out.color.rgb, smoothstep(FILM, EDGE, thick)), out.color.a);
    }
    return out;
}

// Le sable mouillé garde un miroir d'eau quelques secondes, puis reste sombre.
fn wet_sand(clip: vec4<f32>, world: vec3<f32>, ground: vec2<f32>) -> LiquidOut {
    let size = vec2<f32>(textureDimensions(background));
    let uv = clip.xy / size;
    let depth = load_depth(uv);
    let bare = textureLoad(background, vec2<i32>(clip.xy), 0);
    let at = drawn_point(uv, min(depth, 0.999999));
    let up = at.y - sea.state.x;
    let v = normalize(nature.camera.xyz - at);
    // Le voile est posé 12 cm au-dessus du sable : de loin, l'œil touche le sable bien plus loin.
    let slack = 1.5 + 0.24 / max(v.y, 0.005);
    let line = wet_line(ground.y) * (0.85 + 0.3 * fbm(vec3<f32>(at.x, 0.0, at.z) * 0.35));
    let wet = smoothstep(line, 0.75 * line, up) * step(depth, 0.99999) * step(length(at - world), slack);
    let light = illumination(at);
    let dark = mix(vec3<f32>(1.0), soaking(at, bare.rgb * min(bare.a, 1.0), light), wet);
    // Pellicule laissée par la dernière vague : le ciel s'y reflète près de l'eau.
    let film = wet * smoothstep(0.55 * line, 0.05 * line, up);
    let f = fresnel(1.0, 1.333, max(v.y, 0.0)) * film;
    let mirror = surroundings(at, reflect(-v, vec3<f32>(0.0, 1.0, 0.0)));
    var out: LiquidOut;
    out.normal = vec4<f32>(0.0, 1.0, 0.0, 2.0);
    out.color = vec4<f32>(tonemap(bare.rgb * dark * (1.0 - f) + mirror * f), bare.a);
    return out;
}

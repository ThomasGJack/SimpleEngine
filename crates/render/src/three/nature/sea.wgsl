// Dessin de la mer réelle (phase 196) : un éventail serré près de l'œil, large à l'horizon, posé
// sur les nappes de `sea_sheets.wgsl`.

@group(1) @binding(1) var<uniform> sea: Sea;
@group(1) @binding(2) var sheets: texture_2d_array<f32>;
@group(1) @binding(3) var bed: texture_2d<f32>;
@group(1) @binding(4) var sheet_edge: sampler;
@group(1) @binding(5) var sheet_wrap: sampler;
@group(1) @binding(6) var lips: texture_2d_array<f32>;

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
    return clamp(max(by_place, by_step), 0.0, f32(SEA_LEVELS) - 1.001);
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
    let level = sheet_level(p, sea.mesh.z * far);
    let here = sheet_at(p, level);
    let low = i32(floor(level));
    let a = textureSampleLevel(lips, sheet_edge, sheet_uv(p, low), low, 0.0);
    let b = textureSampleLevel(lips, sheet_edge, sheet_uv(p, low + 1), low + 1, 0.0);
    // Un rouleau ne se dessine que là où l'éventail est assez serré pour lui.
    let lip = mix(a, b, level - f32(low)) * (1.0 - smoothstep(0.35, 0.8, sea.mesh.z * far));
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

@fragment
fn fs_sea(in: SeaOut) -> LiquidOut {
    let fold = cross(dpdy(in.world), dpdx(in.world));
    let spread = fwidth(in.rest.xy);
    let p = in.rest.xy;
    let pixel = max(spread.x, spread.y);
    let away = distance(nature.camera.xyz, in.world);
    let level = sheet_level(p, 0.6 * pixel);
    let here = sheet_at(p, level);
    let ground = bed_at(p);
    let thick = here.x + ground.x;
    if in.rest.w > 0.0 && thick < 0.02 {
        return wet_sand(in, ground);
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
            slope += textureSampleLevel(sheets, sheet_wrap, q, SEA_LEVELS + i, 0.0).yz * clear * deep;
        }
    }
    rough *= mix(0.15, 1.0, deep);
    var n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
    if in.rest.z > 0.03 {
        // La lèvre d'un rouleau surplombe : la normale est celle du triangle.
        let flat = normalize(fold) * select(-1.0, 1.0, dot(fold, nature.camera.xyz - in.world) > 0.0);
        n = normalize(mix(n, flat, smoothstep(0.03, 0.25, in.rest.z)));
    }
    let time = nature.camera.w;
    var churned = 0.0;
    if liquid.count.y > 0.5 {
        let wake = wakes_at(p, pixel);
        n = normalize(n / max(n.y, 0.1) - vec3<f32>(wake.slope.x, 0.0, wake.slope.y));
        churned = wake.foam;
    }
    // Écume : pleine quand la vague se brise, puis dentelle de bulles qui se troue.
    var foam = max(here.w, churned);
    let settled = 1.0 - smoothstep(2.0, 12.0, pixel);
    var relief = 1.0;
    if foam > 0.004 && settled > 0.0 {
        let q = vec3<f32>(p.x, time * 0.15, p.y) + vec3<f32>(fract(nature.origin.x / 64.0), 0.0, fract(nature.origin.z / 64.0)) * 64.0;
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
    skin.running = thick < 12.0;
    skin.beads = false;
    skin.thick = max(thick, 0.0);
    skin.calm = rough / (0.003 + 0.00512 * length(nature.wind.xy));
    skin.restless = min(sqrt(rough) / 0.15, 2.0);
    skin.churned = foam * relief;
    // Au large, un rayon suivi pas à pas ne trouverait que de l'eau.
    skin.steps_up = select(0, 24, away < 250.0);
    skin.steps_down = select(0, 40, thick < 30.0 && away < 250.0);
    var from_: WaterOut;
    from_.clip = in.clip;
    from_.world = in.world;
    from_.normal = n;
    from_.crest = 0.0;
    from_.stream = vec4<f32>(0.0, 0.0, max(thick, 0.0), 0.0);
    return water_light(from_, skin);
}

// Le sable mouillé garde un miroir d'eau quelques secondes, puis reste sombre.
fn wet_sand(in: SeaOut, ground: vec2<f32>) -> LiquidOut {
    let size = vec2<f32>(textureDimensions(background));
    let uv = in.clip.xy / size;
    let depth = load_depth(uv);
    let bare = textureLoad(background, vec2<i32>(in.clip.xy), 0);
    let at = drawn_point(uv, min(depth, 0.999999));
    let up = at.y - sea.state.x;
    let line = wet_line(ground.y) * (0.85 + 0.3 * fbm(vec3<f32>(at.x, 0.0, at.z) * 0.35));
    let wet = smoothstep(line, 0.75 * line, up) * step(depth, 0.99999) * step(length(at - in.world), 1.5);
    let light = illumination(at);
    let v = normalize(nature.camera.xyz - at);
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

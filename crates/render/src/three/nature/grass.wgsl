// Herbe dense (phase 22) : brins générés autour de la caméra à partir de l'indice d'instance
// (aucune donnée par brin), courbés par le vent, teintés par la saison, poudrés de neige.

struct Patch {
    // xyz : centre de la zone ; w : rayon d'affichage.
    center: vec4<f32>,
    // xy : taille de la zone ; z : écart entre brins ; w : hauteur.
    size: vec4<f32>,
    // rgb : couleur d'été ; w : brins par côté de la grille.
    color: vec4<f32>,
    // Origine de l'image (phase 113) : xy, brins entiers ; zw, reste en mètres.
    origin: vec4<f32>,
    // Carte du sol : x, hauteur la plus basse ; y, dénivelé ; z, 1 si la zone en a une.
    relief: vec4<f32>,
};

@group(1) @binding(0) var<uniform> grass: Patch;
// Rouge et vert : hauteur sur 16 bits ; bleu : herbe.
@group(1) @binding(1) var ground_map: texture_2d<f32>;

// Sol sous `rel` (m, depuis le centre) : hauteur, et part d'herbe. Les quatre pixels sont lus un à
// un, car une hauteur coupée en deux octets ne se mélange pas toute seule.
fn ground_at(rel: vec2<f32>) -> vec2<f32> {
    if grass.relief.z < 0.5 {
        return vec2<f32>(0.0, 1.0);
    }
    let last = vec2<i32>(textureDimensions(ground_map)) - 1;
    let at = (rel / grass.size.xy + 0.5) * vec2<f32>(last + 1) - 0.5;
    let first = vec2<i32>(floor(at));
    let part = fract(at);
    var found = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let corner = vec2<i32>(i & 1, i >> 1u);
        let p = textureLoad(ground_map, clamp(first + corner, vec2<i32>(0), last), 0);
        let near = mix(1.0 - part, part, vec2<f32>(corner));
        found += vec2<f32>((p.r * 65280.0 + p.g * 255.0) / 65535.0, p.b) * near.x * near.y;
    }
    return vec2<f32>(grass.relief.x + found.x * grass.relief.y, found.y);
}

// Phase 20 : soleil et lampes, avec leurs ombres (`lights.wgsl`).
@group(3) @binding(0) var<uniform> lights: Lights;
@group(3) @binding(1) var shadow_map: texture_depth_2d_array;
@group(3) @binding(2) var point_shadow_map: texture_depth_2d_array;
@group(3) @binding(3) var shadow_sampler: sampler_comparison;

struct GrassOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) height: f32,
    // Soleil reçu, ombres comprises (celle des brins au-dessus aussi).
    @location(3) sun: vec3<f32>,
    // Éclairement des lampes.
    @location(4) lamps: vec3<f32>,
    @location(5) to_eye: vec3<f32>,
};

// Brins dessinés par place de la grille : ils poussent en touffe.
const BLADES: u32 = 3u;
// Carrés de la grille, dessinés ou non d'un bloc (`GrassPatch::visible_tiles`).
const TILE: u32 = 32u;

@vertex
fn vs_grass(@builtin(vertex_index) index: u32, @builtin(instance_index) ii: u32) -> GrassOut {
    var out: GrassOut;
    let blade = index / 15u;
    let vi = index % 15u;
    let side = u32(grass.color.w);
    let spacing = grass.size.z;
    let cam = nature.camera.xyz;
    // Grille fixe dans le monde (les brins ne glissent pas quand la caméra bouge).
    let origin = floor((cam.xz + grass.origin.zw) / spacing) - f32(side / 2u);
    let tiles = (side + TILE - 1u) / TILE;
    let tile = ii / (TILE * TILE);
    let within = ii % (TILE * TILE);
    let place = vec2<u32>(tile % tiles, tile / tiles) * TILE + vec2<u32>(within % TILE, within / TILE);
    let local = origin + vec2<f32>(place);
    // Numéro du brin dans le monde ; le motif recommence tous les 8192 brins, pour rester fin.
    let absolute = local + grass.origin.xy;
    let cell = absolute - 8192.0 * round(absolute / 8192.0) + vec2<f32>(0.0, 0.37) * f32(blade);
    let h = hash21(cell);
    let h2 = hash21(cell + 17.3);
    var base = (local + vec2<f32>(h, h2)) * spacing - grass.origin.zw;
    let rel = base - grass.center.xz;
    let dist = distance(base, cam.xz);
    // Hors zone ou trop loin : brin dégénéré (éliminé par le GPU). Moins dense au loin.
    let keep = clamp(1.6 - dist / grass.center.w * 1.6, 0.0, 1.0);
    if any(place >= vec2<u32>(side)) || abs(rel.x) > grass.size.x * 0.5 || abs(rel.y) > grass.size.y * 0.5
        || dist > grass.center.w || hash21(cell * 3.1) > keep {
        out.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    let ground = ground_at(rel);
    // Au bord d'une route ou d'un rocher : moins de brins, plus courts.
    if ground.y < 0.02 || hash21(cell * 2.3 + 5.1) > ground.y {
        out.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
        return out;
    }
    let floor_y = grass.center.y + ground.x;
    // Beaucoup de brins courts, quelques-uns qui dépassent.
    let tall = hash21(cell * 7.7);
    let height = grass.size.w * (0.4 + 0.6 * ground.y) * (0.45 + 0.6 * tall + 0.35 * tall * tall * tall);
    // Demi-largeur vraie d'un brin (4 à 7 mm), jamais plus fine qu'un demi-pixel (image de
    // mille lignes) : au loin, les
    // brins gardés s'élargissent pour couvrir autant de sol.
    let zoom = length(vec3<f32>(nature.view_proj[0].y, nature.view_proj[1].y, nature.view_proj[2].y));
    let width = max(0.004 + 0.003 * h, dist * 0.001 / max(zoom, 0.1)) / max(sqrt(keep), 0.3);
    let angle = hash21(cell * 5.3) * 6.2831;
    let dir = vec2<f32>(cos(angle), sin(angle));
    // 7 sommets : 3 segments + pointe (bande de triangles indexée à la main).
    let seg = array<vec2<f32>, 7>(
        vec2<f32>(-0.8, 0.0), vec2<f32>(0.8, 0.0),
        vec2<f32>(-1.0, 0.33), vec2<f32>(1.0, 0.33),
        vec2<f32>(-0.75, 0.7), vec2<f32>(0.75, 0.7),
        vec2<f32>(0.0, 1.0),
    );
    let tris = array<u32, 15>(0u, 1u, 2u, 2u, 1u, 3u, 2u, 3u, 4u, 4u, 3u, 5u, 4u, 5u, 6u);
    let v = seg[tris[vi]];
    let t = v.y;
    // Vent local, celui qui pousse aussi les objets : un brin plie selon la pression de l'air
    // (couché à 45° par 5 m/s) et tremble un peu ; sa longueur ne change pas.
    let wind = wind_near_ground(base, nature.wind.xy);
    let push = length(wind);
    let flutter = 1.0 + 0.12 * sin(nature.camera.w * (5.0 + 3.0 * h2) + h * 6.28);
    let lean = atan(push * push / 25.0 * flutter) * t;
    let along = wind / max(push, 1e-3);
    // Un brin retombe sous son propre poids, plus ou moins selon sa raideur.
    let droop = (0.15 + 0.55 * h2) * t;
    let bend = (along * sin(lean) + dir * droop * cos(lean)) * t * height;
    var p = vec3<f32>(base.x, floor_y, base.y);
    p += vec3<f32>(dir.y, 0.0, -dir.x) * v.x * width;
    p += vec3<f32>(bend.x, t * height * cos(lean) * (1.0 - 0.3 * droop * droop), bend.y);
    out.clip = nature.view_proj * vec4<f32>(p, 1.0);
    // Pied pâle et jauni, pointe verte ; un brin sur douze est sec.
    let variation = 0.75 + 0.5 * h2;
    let green = grass.color.rgb * nature.tint.rgb * variation;
    let luma = dot(green, vec3<f32>(0.3, 0.6, 0.1));
    let straw = luma * vec3<f32>(2.1, 1.55, 0.75);
    let dry = max(select(0.0, 0.75, hash21(cell + 41.7) < 0.083), 0.45 * (1.0 - t) * (1.0 - t));
    out.color = mix(green, straw, dry);
    // Face du brin, qui bascule quand il retombe.
    let slope = 2.0 * droop + 0.05;
    out.normal = normalize(vec3<f32>(dir.x, slope, dir.y));
    out.height = t;
    // Ombre des brins au-dessus, puis celle du décor et des nuages.
    let down = max(nature.sun.y, 0.15);
    let canopy = exp(-(1.0 - t) * 0.55 / down);
    out.sun = vec3<f32>(medium_sun(p + nature.sun.xyz * 0.02)) * canopy * cloud_shadow(vec3<f32>(base.x, floor_y, base.y));
    out.lamps = vec3<f32>(0.0);
    for (var i = 0; i < i32(lights.shadow.z); i++) {
        out.lamps += medium_point(i, p);
    }
    out.lamps *= 0.3 + 0.7 * t;
    out.to_eye = cam - p;
    return out;
}

// Surface sans occlusion ni reflet ajoutés après coup : les cibles 2 et 3 restent à 0.
struct FlatOut {
    @location(0) color: vec4<f32>,
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

fn flat_out(color: vec4<f32>) -> FlatOut {
    return FlatOut(color, vec4<f32>(0.0), vec4<f32>(0.0));
}

@fragment
fn fs_grass(in: GrassOut) -> FlatOut {
    let l = nature.sun.xyz;
    let v = normalize(in.to_eye);
    let snow = nature.params.w * smoothstep(0.2, 0.9, in.height);
    let albedo = mix(in.color, vec3<f32>(0.9, 0.92, 0.95), snow);
    let face = normalize(in.normal);
    let n = face * select(-1.0, 1.0, dot(face, v) >= 0.0);
    let sun = nature.sun_color.rgb * nature.sun_color.w * in.sun;
    // Une feuille mince : la face éclairée renvoie, l'autre laisse passer (`leaf.wgsl`).
    let direct = leaf_sun(albedo, n, v, l, 1.0 - snow) * sun;
    // Cuticule cireuse : un reflet large et faible.
    let h = normalize(v + l);
    let gloss = 0.04 * 3.0 * pow(max(dot(n, h), 0.0), 18.0) * max(dot(n, l), 0.0) * sun;
    // Le ciel n'entre dans l'herbe que par le haut. `nature.ambient` est une luminance moyenne :
    // vers le haut, le ciel en donne environ le double.
    let open = 1.7 * (0.3 + 0.7 * in.height);
    let ambient = nature.ambient.rgb * albedo * leaf_ambient(albedo, 1.0) * open;
    // Sa cuticule reflète aussi le ciel, sans le teinter.
    let sheen = nature.ambient.rgb * 0.04 * open;
    let lamps = in.lamps * albedo * 0.5 / PI;
    return flat_out(vec4<f32>(tonemap(direct + gloss + ambient + sheen + lamps), 1.0));
}

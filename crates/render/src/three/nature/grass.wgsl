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
};

@group(1) @binding(0) var<uniform> grass: Patch;

struct GrassOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) height: f32,
    @location(3) @interpolate(flat) sun: f32,
};

// Carrés de la grille, dessinés ou non d'un bloc (`GrassPatch::visible_tiles`).
const TILE: u32 = 32u;

@vertex
fn vs_grass(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> GrassOut {
    var out: GrassOut;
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
    let cell = absolute - 8192.0 * round(absolute / 8192.0);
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
    let height = grass.size.w * (0.6 + 0.8 * hash21(cell * 7.7)) * (1.0 + (1.0 - keep) * 0.5);
    let width = 0.035 + 0.02 * h;
    let angle = hash21(cell * 5.3) * 6.2831;
    let dir = vec2<f32>(cos(angle), sin(angle));
    // 7 sommets : 3 segments + pointe (bande de triangles indexée à la main).
    let seg = array<vec2<f32>, 7>(
        vec2<f32>(-1.0, 0.0), vec2<f32>(1.0, 0.0),
        vec2<f32>(-0.8, 0.33), vec2<f32>(0.8, 0.33),
        vec2<f32>(-0.5, 0.66), vec2<f32>(0.5, 0.66),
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
    let bend = (along * sin(lean) + dir * 0.15 * t * cos(lean)) * t * height;
    var p = vec3<f32>(base.x, grass.center.y, base.y);
    p += vec3<f32>(dir.y, 0.0, -dir.x) * v.x * width * (1.0 - t * 0.3);
    p += vec3<f32>(bend.x, t * height * cos(lean), bend.y);
    out.clip = nature.view_proj * vec4<f32>(p, 1.0);
    let tint = nature.tint.rgb;
    let variation = 0.8 + 0.4 * h2;
    out.color = grass.color.rgb * tint * variation;
    out.normal = normalize(vec3<f32>(dir.x * 0.3, 1.0, dir.y * 0.3));
    out.height = t;
    out.sun = cloud_shadow(vec3<f32>(base.x, grass.center.y, base.y));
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
    let n = in.normal;
    let l = nature.sun.xyz;
    let ao = 0.35 + 0.65 * in.height;
    let sun = nature.sun_color.rgb * nature.sun_color.w * in.sun;
    var albedo = in.color;
    albedo = mix(albedo, vec3<f32>(0.9, 0.92, 0.95), nature.params.w * smoothstep(0.2, 0.9, in.height));
    let direct = albedo / PI * sun * max(dot(n, l), 0.0);
    // Lumière qui traverse les brins (contre-jour).
    let translucent = albedo * sun * 0.08;
    let ambient = nature.ambient.rgb * albedo * 3.0;
    return flat_out(vec4<f32>(tonemap((direct + translucent + ambient) * ao), 1.0));
}

// Maille : dessin des clusters matériels (dessin indirect, 128 triangles par instance, les
// triangles en trop sont dégénérés) et résolution du tampon de visibilité logiciel (passe plein
// écran qui écrit couleur + profondeur dans la passe HDR, avec test de profondeur).
// Phase 73 : groupe 0 = scène du moteur (soleil + carte d'ombre, comme les foules).

struct Scene {
    view_proj: mat4x4<f32>,
    light_view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    light_color: vec4<f32>,
    ambient: vec4<f32>,
    shadow: vec4<f32>,
};

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(7) var shadow_map: texture_depth_2d_array;
@group(0) @binding(2) var shadow_sampler: sampler_comparison;

fn shadow_factor(world_pos: vec3<f32>, n_dot_l: f32) -> f32 {
    if scene.light_dir.w < 0.5 {
        return 1.0;
    }
    let p = scene.light_view_proj * vec4<f32>(world_pos, 1.0);
    let ndc = p.xyz / p.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
        return 1.0;
    }
    let bias = max(0.0025 * (1.0 - n_dot_l), 0.0006);
    let texel = scene.shadow.x;
    // Couche, et carré de la carte où commence la cascade (`shadow_pages`).
    let place = i32(scene.shadow.w);
    let last = place & 7;
    let turn = vec2<f32>(f32((place >> 3u) & 127), f32(place >> 10u)) * 64.0 * texel;
    var lit = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let offset = vec2<f32>(f32(x), f32(y)) * texel;
            let at = clamp(uv + offset, vec2<f32>(0.5 * texel), vec2<f32>(1.0 - 0.5 * texel)) + turn;
            lit += textureSampleCompareLevel(shadow_map, shadow_sampler, at, last, ndc.z - bias);
        }
    }
    return lit / 9.0;
}

// Soleil ombré + lumière indirecte ; un peu de lumière traverse les feuilles éclairées par derrière.
// Part de Lueur au point `p` : 1 dans ses volumes, fondu vers l'ambiante simple (celle des
// imposteurs) sur les 8 derniers voxels du plus grand.
fn lueur_share(p: vec3<f32>) -> f32 {
    let c = lueur_cascade_count() - 1;
    let v = (p - lueur.cascades[c].xyz) / lueur_voxel(c);
    let e = min(v, vec3<f32>(f32(FIELD_X), f32(FIELD_Y), f32(FIELD_Z)) - v);
    return clamp((min(e.x, min(e.y, e.z)) - PROBE_STEP) / 8.0, 0.0, 1.0);
}

// Lumière indirecte : Lueur (même lecture que le shader PBR), sinon ambiante simple.
fn indirect(n: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    if baked_on() {
        return baked_received(world, n).rgb / PI;
    }
    let flat_ambient = params.ambient.rgb * (0.75 + 0.25 * n.y);
    if (lueur.frame.y & 1u) == 0u {
        return flat_ambient;
    }
    let share = lueur_share(world);
    if share <= 0.0 {
        return flat_ambient;
    }
    var li = lueur_surface_irradiance(world, n);
    if li.a < 0.25 {
        let v = normalize(params.camera.xyz - world);
        let probes = lueur_irradiance(world, n, normalize(n * 0.6 + v * 0.4), -1.0);
        li = vec4<f32>(mix(probes.rgb, li.rgb, li.a * 4.0), probes.a);
    }
    if li.a <= 0.0 {
        return flat_ambient;
    }
    let lit = li.rgb * lueur.settings.w / PI + params.ambient.rgb * 0.05;
    return mix(flat_ambient, lit, share);
}

struct SurfaceOut {
    @location(0) color: vec4<f32>,
    // xyz : normale monde, w : rugosité.
    @location(1) normal: vec4<f32>,
    // Lumière indirecte comprise dans la couleur ; pas de reflet.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
};

fn shade_lit(dry: vec3<f32>, n: vec3<f32>, world: vec3<f32>) -> SurfaceOut {
    let albedo = wet_surface(world, n, dry, 0.9, 0.0, 1.0).base;
    let l = normalize(-params.light_dir.xyz);
    let n_dot_l = dot(n, l);
    let foliage = select(0.0, 0.35, albedo.g > albedo.r && albedo.g > albedo.b);
    let wrap = max(n_dot_l, 0.0) + foliage * max(-n_dot_l, 0.0);
    let sun = shadow_factor(world, max(n_dot_l, 0.0)) * cloud_shadow(world);
    let direct = albedo / PI * params.light_color.rgb * wrap * sun;
    let ambient = indirect(n, world) * albedo;
    return SurfaceOut(vec4<f32>(direct + ambient, 1.0), vec4<f32>(n, 1.0), vec4<f32>(ambient, 0.0), vec4<f32>(0.0));
}

@group(1) @binding(0) var<uniform> params: Params;
@group(1) @binding(1) var<storage, read> visible: array<vec2<u32>>;
@group(1) @binding(2) var<storage, read> clusters: array<Cluster>;
@group(1) @binding(3) var<storage, read> instances: array<Instance>;
@group(1) @binding(4) var<storage, read> vertices: array<u32>;
@group(1) @binding(5) var<storage, read> indices: array<u32>;
@group(1) @binding(6) var<storage, read> vis: array<u32>;

struct HwOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec3<f32>,
};

// Deux faces : la normale est tournée vers la caméra. On regarde la normale interpolée et non
// l'ordre des sommets : la simplification crée de minuscules triangles retournés. Une face
// seulement : la normale des sommets est gardée telle quelle (au bord de la silhouette elle
// s'écarte un peu de la caméra, la retourner ferait des points sombres).
fn facing(n: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    if params.flags.x != 0u && dot(n, params.camera.xyz - world) < 0.0 {
        return -n;
    }
    return n;
}

@vertex
fn vs_hw(@builtin(vertex_index) vi: u32, @builtin(instance_index) ii: u32) -> HwOut {
    var out: HwOut;
    let e = visible[ii];
    let c = clusters[e.y];
    if vi / 3u >= c.triangles {
        // Triangle dégénéré, hors de l'écran.
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        return out;
    }
    let m = instances[e.x].m;
    let v = indices[c.first_index + vi];
    let world = world_position(params, m, vertex_position(v));
    out.clip = params.view_proj * vec4<f32>(world, 1.0);
    out.world = world;
    out.normal = (m * vec4<f32>(vertex_normal(v), 0.0)).xyz;
    out.color = vertex_color(v);
    return out;
}

@fragment
fn fs_hw(in: HwOut) -> SurfaceOut {
    let n = facing(normalize(in.normal), in.world);
    return shade_lit(in.color.rgb, n, in.world);
}

struct ResolveOut {
    @builtin(position) clip: vec4<f32>,
};

@vertex
fn vs_resolve(@builtin(vertex_index) vi: u32) -> ResolveOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    var out: ResolveOut;
    out.clip = vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
    return out;
}

struct FragOut {
    @location(0) color: vec4<f32>,
    // xyz : normale monde, w : rugosité.
    @location(1) normal: vec4<f32>,
    // Lumière indirecte comprise dans la couleur ; pas de reflet.
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

fn edge2(a: vec2<f32>, b: vec2<f32>, c: vec2<f32>) -> f32 {
    return (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x);
}

@fragment
fn fs_resolve(in: ResolveOut) -> FragOut {
    let px = vec2<u32>(in.clip.xy);
    let pix = px.y * params.info2.z + px.x;
    let bits = vis[pix];
    if bits == 0u {
        discard;
    }
    let raw_id = vis[params.info2.y + pix];
    if raw_id == 0u {
        discard;
    }
    let id = raw_id - 1u;
    let wid = id >> 7u;
    let base = params.info2.w;
    if wid < base || wid >= base + params.info2.x {
        // Pixel d'un autre modèle Maille.
        discard;
    }
    let e = visible[params.info2.x + wid - base];
    let c = clusters[e.y];
    let t = id & 127u;
    let m = instances[e.x].m;
    var s: array<vec2<f32>, 3>;
    var w: array<vec3<f32>, 3>;
    var nrm: array<vec3<f32>, 3>;
    var col: array<vec3<f32>, 3>;
    for (var k = 0u; k < 3u; k++) {
        let v = indices[c.first_index + t * 3u + k];
        w[k] = world_position(params, m, vertex_position(v));
        let clip = params.view_proj * vec4<f32>(w[k], 1.0);
        let ndc = clip.xy / clip.w;
        s[k] = vec2<f32>((ndc.x * 0.5 + 0.5) * params.screen.x, (0.5 - ndc.y * 0.5) * params.screen.y);
        nrm[k] = (m * vec4<f32>(vertex_normal(v), 0.0)).xyz;
        col[k] = vertex_color(v).rgb;
    }
    let p = in.clip.xy;
    let area = edge2(s[0], s[1], s[2]);
    var b = vec3<f32>(1.0 / 3.0);
    if abs(area) > 1e-10 {
        b = clamp(vec3<f32>(edge2(s[1], s[2], p), edge2(s[2], s[0], p), edge2(s[0], s[1], p)) / area, vec3<f32>(0.0), vec3<f32>(1.0));
        b = b / max(b.x + b.y + b.z, 1e-6);
    }
    let pos = w[0] * b.x + w[1] * b.y + w[2] * b.z;
    let n = facing(normalize(nrm[0] * b.x + nrm[1] * b.y + nrm[2] * b.z), pos);
    let albedo = col[0] * b.x + col[1] * b.y + col[2] * b.z;
    var out: FragOut;
    let lit = shade_lit(albedo, n, pos);
    out.color = lit.color;
    out.normal = lit.normal;
    out.indirect = lit.indirect;
    out.specular = lit.specular;
    out.depth = 1.0 - bitcast<f32>(bits);
    return out;
}

// Phase 193 — peau, yeux et cheveux dans la scène tramée. Le matériau et les lois viennent de
// `living.wgsl`, communs avec l'image de référence.

var<private> living_at: u32;

// Reflet d'une peau sèche ou d'un cheveu vu de face : moins de 2 % de lumière, dont le rayon ne
// changerait qu'une fraction. Ses 48 pas coûtaient plus cher que tout le reste de la peau.
const DULL: f32 = 0.016;

fn living_row(row: u32) -> vec4<f32> {
    return overrides[living_at + row];
}

// Quatre épaisseurs (m) de matière entre `p` et le soleil, lues autour du point dans la carte
// d'ombre ; −1 : inconnues.
fn sun_depths(p: vec3<f32>, spread: f32, pixel: vec2<f32>) -> vec4<f32> {
    if lights.sun_dir.w < 0.5 {
        return vec4<f32>(-1.0);
    }
    let count = i32(lights.main_cam_pos.w);
    let dist = dot(p - lights.main_cam_pos.xyz, lights.main_cam_fwd.xyz);
    var index = count;
    for (var i = 0; i < count; i++) {
        if dist < lights.cascade_far[i] {
            index = i;
            break;
        }
    }
    if index >= count {
        return vec4<f32>(-1.0);
    }
    let m = lights.cascade_vp[index];
    let q = m * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    let size = vec2<f32>(textureDimensions(shadow_map));
    let range = 1.0 / max(length(vec3<f32>(m[0].z, m[1].z, m[2].z)), 1e-6);
    // Avec des ombres par rayons, les personnages animés ont leurs cartes après les cascades.
    let layer = index + select(0, count, rays_shade_sun() && lights.sun_dir.w > 1.5);
    let around = clamp(spread / lights.cascade_texel[index], 0.5, 3.0);
    let turn = interleaved(pixel) * 1.5707963;
    let c = vec2<f32>(cos(turn), sin(turn)) * around;
    var out = vec4<f32>(-1.0);
    let steps = array<vec2<f32>, 4>(c, vec2<f32>(-c.y, c.x), -c, vec2<f32>(c.y, -c.x));
    let wrap = i32(size.x);
    let corner = sun_map_turn(index, wrap);
    for (var k = 0; k < 4; k++) {
        let at = sun_map_texel(vec2<i32>(floor(uv * size + steps[k])), corner, wrap);
        // Dans une carte grossière, l'épaisseur n'est sûre qu'à un texel près : au loin, la lumière
        // qui traverse s'efface d'elle-même.
        out[k] = max((q.z - textureLoad(shadow_map, at, layer, 0)) * range, 0.0) + 1.5 * lights.cascade_texel[index];
    }
    return out;
}

fn interleaved(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(floor(pixel), vec2<f32>(0.06711056, 0.00583715))));
}

// La même chose pour une lampe à carte d'ombre.
fn lamp_depth(index: i32, p: vec3<f32>) -> f32 {
    let light = lights.points[index];
    let d = p - light.pos_range.xyz;
    let a = abs(d);
    var face = 0;
    if a.x >= a.y && a.x >= a.z {
        face = select(1, 0, d.x > 0.0);
    } else if a.y >= a.z {
        face = select(3, 2, d.y > 0.0);
    } else {
        face = select(5, 4, d.z > 0.0);
    }
    let layer = i32(light.color_shadow.w) * 6 + face;
    let m = lights.point_vp[layer];
    let q = m * vec4<f32>(p, 1.0);
    let uv = vec2<f32>(q.x / q.w * 0.5 + 0.5, 0.5 - q.y / q.w * 0.5);
    let size = vec2<f32>(textureDimensions(point_shadow_map));
    let at = clamp(vec2<i32>(uv * size), vec2<i32>(0), vec2<i32>(size) - 1);
    let seen = textureLoad(point_shadow_map, at, layer, 0);
    // z = k + b / w : la profondeur dans l'axe revient de la matrice elle-même.
    let forward = vec3<f32>(m[0].w, m[1].w, m[2].w);
    let k = dot(vec3<f32>(m[0].z, m[1].z, m[2].z), forward) / max(dot(forward, forward), 1e-9);
    let b = m[3].z - k * m[3].w;
    let depth = b / min(seen - k, -1e-9);
    // Comme pour le soleil : sûr à un texel près (une face couvre 90°).
    return max((q.w - depth) * length(d) / max(q.w, 1e-4), 0.0) + 3.0 * q.w / size.x;
}

// L'épaisseur est mesurée depuis un point enfoncé d'autant sous la peau (m), puis complétée : juste
// après la limite de l'ombre, une facette du maillage encore tournée vers la lumière donnait une
// épaisseur nulle, et une bande claire en dents de scie.
// Face à une lumière franche, ce n'est plus nécessaire.
fn skin_inset(behind: f32) -> f32 {
    return mix(0.002, 0.0002, smoothstep(0.05, 0.4, behind));
}

// Lumière qui traverse la peau depuis l'autre côté, prête à multiplier par la part renvoyée.
fn skin_through(p: vec3<f32>, n: vec3<f32>, color: vec3<f32>, pixel: vec2<f32>) -> vec3<f32> {
    let spread = living_row(0u).rgb;
    let l = normalize(-scene.light_dir.xyz);
    var sum = vec3<f32>(0.0);
    let behind = -dot(n, l);
    if behind > 0.0 {
        let inset = skin_inset(behind);
        let t = sun_depths(p - n * inset, spread.r, pixel);
        // Au-delà de 25 mm, plus rien ne passe.
        if t.x >= 0.0 && min(min(t.x, t.y), min(t.z, t.w)) * behind < 0.025 {
            let free = living_free_path(living_single_albedo(color));
            // Épaisseur de face, et non le long du rayon : c'est elle qui compte dans une lame.
            let d = t * behind + inset;
            let through = living_through(d.x, spread, color, free) + living_through(d.y, spread, color, free)
                + living_through(d.z, spread, color, free) + living_through(d.w, spread, color, free);
            sum += through * (0.25 * behind) * scene.light_color.rgb * cloud_shadow(p);
        }
    }
    for (var i = 0; i < i32(lights.shadow.z); i++) {
        let light = lights.points[i];
        if light.color_shadow.w < 0.0 {
            continue;
        }
        let to = light.pos_range.xyz - p;
        let d2 = dot(to, to);
        let facing = -dot(n, to) / sqrt(max(d2, 1e-8));
        if facing <= 0.0 || d2 >= light.pos_range.w * light.pos_range.w {
            continue;
        }
        let inset = skin_inset(facing);
        let depth = lamp_depth(i, p - n * inset) * facing + inset;
        if depth < 0.025 {
            let free = living_free_path(living_single_albedo(color));
            sum += living_through(depth, spread, color, free) * light.color_shadow.rgb * (facing * light_falloff(d2, light.pos_range.w));
        }
    }
    return sum;
}

// Étendue des courbures gardées dans l'opacité des sommets (`maps.rs`).
const BEND_RANGE: f32 = 400.0;

fn skin_bent(in: DetailOut, color: vec3<f32>) -> vec3<f32> {
    return living_bent((sqrt(in.color.a) - 0.5) * BEND_RANGE, living_row(0u).rgb, color);
}

struct LivingPoint {
    s: Living,
    nature: u32,
    // Normale du maillage, du côté de l'œil.
    n: vec3<f32>,
};

// Surface vivante sous le pixel. À appeler en flot de contrôle uniforme (dérivées).
fn living_point(in: DetailOut, front: bool, v: vec3<f32>) -> LivingPoint {
    let wx = dpdx(in.world_pos);
    let wy = dpdy(in.world_pos);
    let lx = dpdx(in.local_pos);
    let ly = dpdy(in.local_pos);
    let fine = max(length(lx), length(ly));
    let eye_fine = max(length(dpdx(in.uv)), length(dpdy(in.uv)));
    living_at = 7u * (in.material_index + 1u);
    ray_start = 0.05;
    var out: LivingPoint;
    out.nature = u32(0.5 - material.params.w);
    out.n = normalize(in.normal) * select(-1.0, 1.0, front);
    let tint = in.tint.rgb * material.base_color.rgb;
    switch out.nature {
        case LIVING_EYE: {
            out.s = living_eye(in.uv, in.uv1.x > 0.5, in.uv1.y, out.n, in.tangent.xyz, v, eye_fine);
        }
        case LIVING_TEETH: {
            out.s = living_teeth(in.local_pos, in.uv.x, fine);
            out.s.normal = out.n;
            out.s.inner = out.n;
        }
        default: {
            var slope = vec3<f32>(0.0);
            out.s = living_skin(tint, vec4<f32>(in.uv, in.uv1), in.local_pos, fine, &slope);
            out.s.normal = living_bump(out.n, slope, wx, wy, lx, ly);
            out.s.inner = out.n;
            if !front {
                // Envers de la peau, vu entre les lèvres ou par une narine : l'intérieur de la tête,
                // où le ciel n'entre pas.
                out.s.open *= 0.03;
                out.s.deep = 0.0;
            }
        }
    }
    let facing = dot(out.s.normal, v);
    if facing < 1e-3 {
        out.s.normal = normalize(out.s.normal + v * (1e-3 - facing));
    }
    return out;
}

// Éclairement direct reçu et diffusé par `n` (soleil, lampes), par unité de couleur ; sert à la
// scène et à l'étalement.
fn living_received(in: DetailOut, n: vec3<f32>, v: vec3<f32>, roughness: f32, shadow: vec3<f32>, myriade_on: bool) -> vec3<f32> {
    var m = living_view(vec3<f32>(1.0), 0.0, roughness, 1.0);
    m.diffuse = vec3<f32>(1.0);
    m.diffuse_albedo = vec3<f32>(1.0);
    m.diffuse_scale = 1.0 / BRDF_PI;
    let l = normalize(-scene.light_dir.xyz);
    living_parts = vec2<f32>(1.0, 0.0);
    var sum = brdf_eval(m, n, v, l).diffuse * shadow * scene.light_color.rgb;
    sum += mapped_point_lights(in.world_pos, n, v, m, myriade_on, sum);
    if myriade_on {
        sum += myriade_shade(in.clip.xy, in.world_pos, n, v, m);
    }
    living_parts = vec2<f32>(1.0);
    return sum;
}

// Ce que `living_shade` laisse à l'étalement sous la peau.
var<private> skin_light: SkinLight;

fn living_shade(in: DetailOut, front: bool) -> FragmentOut {
    let footprint = mat2x3<f32>(dpdx(in.world_pos), dpdy(in.world_pos));
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let l = normalize(-scene.light_dir.xyz);
    let myriade_on = myriade_active();
    let at = living_point(in, front, v);
    // Lue dans le matériau et non dans `at` : un navigateur refuse les dérivées de la suite après une
    // branche dont il ne sait pas qu'elle est la même pour tous les pixels.
    let nature = u32(0.5 - material.params.w);
    if nature == LIVING_HAIR {
        return living_hair(in, at.n, v, l);
    }
    let s = at.s;
    let n_dot_l = max(dot(at.n, l), dot(s.inner, l));
    var shadow = vec3<f32>(0.0);
    if n_dot_l > 0.0 {
        shadow = sun_shadow_over(in.world_pos, at.n, max(n_dot_l, 0.0), in.clip.xy, footprint) * cloud_shadow(in.world_pos);
    }
    let m = living_view(s.color, s.f0, s.roughness, max(dot(s.normal, v), 1e-4));
    // Diffus : la lumière reçue, puis la part que la surface laisse ressortir vers l'œil.
    let out_share = s.color * (m.diffuse_scale * BRDF_PI);
    var received = living_received(in, s.inner, v, s.roughness, shadow, myriade_on);
    if at.nature == LIVING_SKIN && s.deep > 0.0 {
        received *= skin_bent(in, s.color);
        received += skin_through(in.world_pos, at.n, s.color, in.clip.xy) / BRDF_PI * s.deep;
        if s.deep >= 0.5 {
            skin_light = skin_kept(s, received, m, v);
        }
    }
    let diffuse = received * out_share;
    // Reflet du soleil et des lampes.
    var bare = m;
    bare.diffuse = vec3<f32>(0.0);
    bare.diffuse_albedo = vec3<f32>(0.0);
    living_parts = vec2<f32>(0.0, 1.0);
    let sun_shine = brdf_eval(bare, s.normal, v, l).specular * shadow * scene.light_color.rgb;
    var shine = sun_shine + mapped_point_lights(in.world_pos, s.normal, v, bare, myriade_on, diffuse);
    if myriade_on {
        shine += myriade_shade(in.clip.xy, in.world_pos, s.normal, v, bare);
    }
    mirror_least = select(0.0, DULL, at.nature == LIVING_SKIN && s.film <= 0.0);
    mirror_shown = s.film > 0.0;
    var indirect = indirect_light(in.world_pos, s.normal, v, m, s.color, 0.0, s.roughness);
    indirect.diffuse *= s.open;
    // Une bouche fermée ou le coin d'une paupière ne reflète pas le ciel.
    indirect.env *= s.open;
    var direct = diffuse + shine;
    let sunlight = min(brdf_eval(m, at.n, v, l).diffuse * shadow * scene.light_color.rgb + sun_shine, direct);
    // Le film de salive entre les lèvres ne voit pas le ciel non plus.
    let wet_part = s.film * select(1.0, s.open, at.nature == LIVING_SKIN);
    if wet_part > 0.0 {
        let film = max(s.film_roughness, 0.04);
        living_parts = vec2<f32>(0.0, 1.0);
        let vertex = plain_vertex(in);
        let wet = varnished(vertex, s.normal, v, l, 1.0, wet_part, film, shadow, direct, sunlight, s.normal, m, indirect);
        living_parts = vec2<f32>(1.0);
        return wet;
    }
    living_parts = vec2<f32>(1.0);
    return scene_out_lit(direct, sunlight, 1.0, s.normal, m, indirect, 1.0);
}

// --- Cheveux ------------------------------------------------------------------------------------

// Couleur d'une chevelure vue dans son ensemble : les reflets blancs de chaque cheveu la pâlissent.
// La couleur baisse comme la racine de l'absorption (`living_fiber`).
fn hair_pale(dark: f32) -> vec3<f32> {
    let color = pow(max(living_row(6u).rgb, vec3<f32>(1e-4)), vec3<f32>(sqrt(1.0 + 3.0 * dark)));
    return mix(color, vec3<f32>(dot(color, LUMA)), 0.3);
}

// Lumière d'une direction `l` sur la mèche, à travers les `depth` mètres de chevelure devant elle.
// `lobes` : `fiber_eval` pour `l`, le même à toutes les profondeurs.
fn hair_from(f: Fiber, color: vec3<f32>, lobes: vec3<f32>, x: vec3<f32>, l: vec3<f32>, depth: f32) -> vec3<f32> {
    // Les mèches traversées : la lumière qui les passe prend leur couleur et s'étale.
    let crossed = max(depth, 0.0) * living_row(11u).z;
    let kept = exp(-crossed);
    let one = 0.05 + 0.92 * exp(-1.57 * f.absorption);
    let forward = max(exp(-crossed * (1.0 - one)) - kept, vec3<f32>(0.0));
    // Lumière renvoyée de cheveu en cheveu : plus elle vient de cheveux clairs, plus elle compte.
    let sin_l = dot(l, x);
    let around = sqrt(max(1.0 - sin_l * sin_l, 0.0)) / (LIVING_PI * LIVING_PI);
    let bounced = color * around * (kept + forward);
    return lobes * (kept + forward) + bounced * 2.4;
}

// Part de lumière qui atteint une mèche sans traverser le crâne. La carte d'ombre donne la distance
// du premier obstacle, pas sa matière : derrière une tête, il est à plus de quelques centimètres et
// la lumière vient du côté opposé à la racine.
fn hair_past_head(n: vec3<f32>, l: vec3<f32>, depth: f32) -> f32 {
    return 1.0 - smoothstep(0.04, 0.09, depth) * smoothstep(0.05, 0.45, -dot(n, l));
}

fn living_hair(in: DetailOut, n: vec3<f32>, v: vec3<f32>, l: vec3<f32>) -> FragmentOut {
    let dark = clamp(in.uv1.y, 0.0, 1.0);
    let f = living_fiber(dark);
    let x = normalize(in.tangent.xyz);
    let h = clamp(in.uv.x, -0.98, 0.98);
    // Repère en travers : la place sur le ruban donne la place sur le cheveu, vue de l'œil.
    var y = v - x * dot(v, x);
    y = normalize(select(n, y, dot(y, y) > 1e-6));
    let z = cross(x, y);
    var sum = vec3<f32>(0.0);
    let color = hair_pale(dark);
    let sun_lobes = fiber_eval(f, x, y, z, h, v, l);
    let t = sun_depths(in.world_pos, 0.002, in.clip.xy);
    let clouds = cloud_shadow(in.world_pos);
    if t.x >= 0.0 {
        for (var k = 0; k < 4; k++) {
            sum += hair_from(f, color, sun_lobes, x, l, t[k] - 0.0015) * 0.25 * hair_past_head(n, l, t[k]);
        }
    } else {
        sum = hair_from(f, color, sun_lobes, x, l, 0.0) * sun_shadow_over(in.world_pos, n, 0.5, in.clip.xy, mat2x3<f32>());
    }
    let sunlight = sum * scene.light_color.rgb * clouds;
    sum = sunlight;
    for (var i = 0; i < i32(lights.shadow.z); i++) {
        let light = lights.points[i];
        let to = light.pos_range.xyz - in.world_pos;
        let d2 = dot(to, to);
        if d2 >= light.pos_range.w * light.pos_range.w {
            continue;
        }
        var depth = 0.0;
        if light.color_shadow.w >= 0.0 {
            depth = lamp_depth(i, in.world_pos) - 0.0015;
        }
        let toward = to / sqrt(max(d2, 1e-8));
        sum += hair_from(f, color, fiber_eval(f, x, y, z, h, v, toward), x, toward, depth) * hair_past_head(n, toward, depth) * light.color_shadow.rgb * light_falloff(d2, light.pos_range.w);
    }
    // Lumière de partout : la chevelure renvoie sa couleur, par une normale entre la tête et l'œil.
    let turned = normalize(n + y);
    let m = living_view(color, 0.046, 0.45, max(dot(turned, v), 1e-3));
    mirror_least = DULL;
    var indirect = indirect_light(in.world_pos, turned, v, m, color, 0.0, 0.45);
    indirect.env *= 0.8;
    let shown = clamp(in.uv.y, 0.0, 1.0);
    indirect.diffuse *= 0.9 + 0.4 * shown;
    return scene_out_lit(sum, min(sunlight, sum), 1.0, turned, m, indirect, 1.0);
}

// --- Mèches éclairées une fois par pixel -----------------------------------------------------------
//
// Une mèche est plus fine qu'un carré de quatre pixels : dessinée directement, chacune fait éclairer
// le carré entier, et le même pixel est calculé plusieurs fois. `fs_strands` range seulement ce que
// la lumière demande ; `fs_strands_light` éclaire ensuite chaque pixel, lu à la place des images du
// matériau (la passe a déjà toutes les textures permises).

struct StrandsOut {
    // Direction de la mèche, puis normale, en octaèdre.
    @location(0) ways: vec4<f32>,
    // Place en travers, part du ciel vue, matière (1 + reste de la division par 1024), puis
    // 4 × quotient + 2 × teinte foncée.
    @location(1) place: vec4<f32>,
    // Distance devant l'œil, en deux morceaux : un seul nombre de 16 bits serait trop grossier.
    @location(2) ahead: vec2<f32>,
};

fn octa_fold(v: vec2<f32>) -> vec2<f32> {
    return (1.0 - abs(v.yx)) * select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0));
}

fn octa_pack(d: vec3<f32>) -> vec2<f32> {
    let v = d / (abs(d.x) + abs(d.y) + abs(d.z));
    return select(octa_fold(v.xy), v.xy, v.z >= 0.0);
}

fn octa_unpack(e: vec2<f32>) -> vec3<f32> {
    let z = 1.0 - abs(e.x) - abs(e.y);
    return normalize(vec3<f32>(select(octa_fold(e), e, z >= 0.0), z));
}

@fragment
fn fs_strands(in: DetailOut, @builtin(front_facing) front: bool) -> StrandsOut {
    let n = normalize(in.normal) * select(-1.0, 1.0, front);
    let ahead = 1.0 / in.clip.w;
    // Arrondi à 10 bits de précision : tient exactement dans un nombre de 16 bits.
    let step = exp2(floor(log2(ahead)) - 9.0);
    let coarse = floor(ahead / step) * step;
    let dark = floor(clamp(in.uv1.y, 0.0, 1.0) * 2.0 + 0.5);
    return StrandsOut(
        vec4<f32>(octa_pack(normalize(in.tangent.xyz)), octa_pack(n)),
        vec4<f32>(in.uv, f32(1u + in.material_index % 1024u), f32(4u * (in.material_index / 1024u)) + dark),
        vec2<f32>(coarse, ahead - coarse),
    );
}

@vertex
fn vs_strands_light(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

struct StrandsLit {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
    @builtin(frag_depth) depth: f32,
};

@fragment
fn fs_strands_light(@builtin(position) at: vec4<f32>) -> StrandsLit {
    let pixel = vec2<i32>(at.xy);
    let place = textureLoad(normal_texture, pixel, 0);
    if place.z < 0.5 {
        discard;
    }
    let ways = textureLoad(base_texture, pixel, 0);
    let split = textureLoad(surface_texture, pixel, 0).xy;
    let ahead = split.x + split.y;
    // Rayon du pixel : les deux plans de la projection qui passent par lui se coupent dessus.
    let ndc = (at.xy / vec2<f32>(textureDimensions(normal_texture)) * 2.0 - 1.0) * vec2<f32>(1.0, -1.0);
    let rows = transpose(scene.view_proj);
    let ray = cross(rows[0].xyz - ndc.x * rows[3].xyz, rows[1].xyz - ndc.y * rows[3].xyz);
    let world = scene.camera_pos.xyz + ray * (ahead / dot(ray, rows[3].xyz));
    let high = u32(place.w + 0.5);
    let index = u32(place.z + 0.5) - 1u + 1024u * (high / 4u);
    living_at = 7u * (index + 1u);
    ray_start = 0.05;
    let v = normalize(scene.camera_pos.xyz - world);
    let clip = vec4<f32>(at.xy, 0.0, 1.0 / ahead);
    let in = DetailOut(
        clip, world, vec3<f32>(0.0), place.xy, vec4<f32>(1.0), vec3<f32>(0.0), index,
        vec4<f32>(octa_unpack(ways.xy), 1.0), vec4<f32>(1.0), vec2<f32>(0.0, f32(high % 4u) * 0.5), 1u,
    );
    let lit = living_hair(in, octa_unpack(ways.zw), v, normalize(-scene.light_dir.xyz));
    // Un rien plus près que la mèche rangée : l'arrondi ne la fait pas passer derrière elle-même.
    let depth = dot(rows[2], vec4<f32>(world, 1.0)) / ahead - 2e-6;
    return StrandsLit(lit.color, lit.normal, lit.indirect, lit.specular, clamp(depth, 0.0, 1.0));
}

// --- Étalement sous la peau -----------------------------------------------------------------------

struct SkinLight {
    // Lumière diffuse entrée dans la peau ; w : 1 sur la peau.
    @location(0) light: vec4<f32>,
    // Couleur × part qui ressort vers l'œil ; w : 1.
    @location(1) share: vec4<f32>,
};

// `under` : part de la lumière qui repasse le film gras ou la sueur.
fn skin_kept(s: Living, received: vec3<f32>, m: BrdfView, v: vec3<f32>) -> SkinLight {
    var under = 1.0;
    if s.film > 0.0 {
        under -= living_view(vec3<f32>(0.0), BRDF_DIELECTRIC_F0, s.film_roughness, max(dot(s.normal, v), 1e-4)).specular_albedo.x * s.film * s.open;
    }
    return SkinLight(vec4<f32>(received, 1.0), vec4<f32>(s.color * (m.diffuse_scale * BRDF_PI * under), 1.0));
}

struct SkinOut {
    @location(0) color: vec4<f32>,
    @location(1) normal: vec4<f32>,
    @location(2) indirect: vec4<f32>,
    @location(3) specular: vec4<f32>,
    @location(4) light: vec4<f32>,
    @location(5) share: vec4<f32>,
};

// Peau proche : la surface, comme dans la passe de scène, et la lumière à étaler, en un seul dessin.
@fragment
fn fs_skin(in: DetailOut, @builtin(front_facing) front: bool) -> SkinOut {
    let lit = living_shade(in, front);
    return SkinOut(lit.color, lit.normal, lit.indirect, lit.specular, skin_light.light, skin_light.share);
}

// La lumière à étaler seule, quand la carte graphique n'écrit pas six cibles à la fois ou que la
// profondeur n'est pas dessinée d'abord.
@fragment
fn fs_skin_light(in: DetailOut, @builtin(front_facing) front: bool) -> SkinLight {
    let footprint = mat2x3<f32>(dpdx(in.world_pos), dpdy(in.world_pos));
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let l = normalize(-scene.light_dir.xyz);
    let at = living_point(in, front, v);
    let myriade_on = myriade_active();
    let n_dot_l = dot(at.n, l);
    var shadow = vec3<f32>(0.0);
    if n_dot_l > 0.0 {
        shadow = sun_shadow_over(in.world_pos, at.n, n_dot_l, in.clip.xy, footprint) * cloud_shadow(in.world_pos);
    }
    var received = living_received(in, at.s.inner, v, at.s.roughness, shadow, myriade_on);
    if at.nature != LIVING_SKIN || at.s.deep < 0.5 {
        discard;
    }
    received *= skin_bent(in, at.s.color);
    received += skin_through(in.world_pos, at.n, at.s.color, in.clip.xy) / BRDF_PI * at.s.deep;
    let m = living_view(at.s.color, at.s.f0, at.s.roughness, max(dot(at.s.normal, v), 1e-4));
    return skin_kept(at.s, received, m, v);
}

// Éclairage en espace écran appliqué à l'image HDR : occlusion ambiante (aux1) et reflets (SSR).
// Phase 121 : l'occlusion n'agit que sur la lumière indirecte, et un reflet est multiplié par la
// part réfléchie par la surface (teinte du métal, Fresnel, rugosité).
// Phase 104 : avec le ray tracing, aux1 = AO tracée, aux2 = reflets tracés (prémultipliés par
// la part touchée), aux3 = profondeur de vue des pixels tracés (remontée bilatérale depuis la
// mi-résolution). Drapeaux dans post.extra.w : 1 reflets, 2 AO, 4 mi-résolution,
// 8 reflets des surfaces lisses à part, à pleine résolution, 16 lumière des rebonds.

fn rt_flag(bit: u32) -> bool {
    return (u32(post.extra.w) & bit) != 0u;
}

// Un effet à mi-résolution ne vaut que pour les pixels de même orientation : à l'arête d'un
// immeuble, les deux façades ont la même profondeur, et mélanger leurs valeurs dessinait des
// dents de scie d'un pixel sur deux (phase 105).
fn same_side(n: vec3<f32>, uv: vec2<f32>) -> f32 {
    let d = max(dot(n, normalize(normal_at(uv).xyz)), 0.0);
    let d4 = d * d * d * d;
    return d4 * d4 + 1e-3;
}

// Lecture d'une texture ray tracée ; à mi-résolution, les 4 texels voisins sont pondérés par
// la ressemblance de leur profondeur et de leur normale avec celles du pixel (pas de halo aux
// bords des objets). `traced` : un texel sans reflet (surface lisse, tracée à part) ne compte pas.
fn rt_fetch(tex: texture_2d<f32>, uv: vec2<f32>, z: f32, n: vec3<f32>, traced: bool) -> vec4<f32> {
    if !rt_flag(4u) {
        return textureSampleLevel(tex, lin_sampler, uv, 0.0);
    }
    let dims = vec2<f32>(textureDimensions(tex));
    // Le texel q a été tracé au pixel 2q du G-buffer : son centre est en (q + 0,25) / dims.
    let st = uv * dims - vec2<f32>(0.25);
    let base = floor(st);
    let f = st - base;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1), f32(k >> 1));
        let q = vec2<i32>(clamp(base + o, vec2<f32>(0.0), dims - vec2<f32>(1.0)));
        let bw = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
        let zq = textureLoad(aux3_tex, q, 0).x;
        let side = same_side(n, (vec2<f32>(q) + 0.25) / dims);
        let c = textureLoad(tex, q, 0);
        let w = select(1.0, 0.0, traced && c.a <= 0.0)
            * (bw * side * exp(-abs(zq - z) / (0.02 * z + 0.02)) + 1e-6 * bw);
        sum += c * w;
        total += w;
    }
    return sum / max(total, 1e-9);
}

//#smooth
//#bounce_max

// Reflet ray tracé du pixel.
fn rt_reflection(pixel: vec2<i32>, uv: vec2<f32>, z: f32, n: vec3<f32>, roughness: f32) -> vec3<f32> {
    if rt_flag(8u) && shows_detail(n, roughness) {
        return textureLoad(smooth_tex, pixel, 0).rgb;
    }
    return rt_fetch(aux2_tex, uv, z, n, true).rgb;
}

fn ssr(uv: vec2<f32>, depth: f32, n_world: vec3<f32>, roughness: f32) -> vec4<f32> {
    // Pierre, terre, crépi : la force du reflet est nulle au bout, inutile de le chercher.
    if roughness >= 0.7 {
        return vec4<f32>(0.0);
    }
    let p = view_pos(uv, depth);
    let n = normalize((post.view * vec4<f32>(n_world, 0.0)).xyz);
    let v = normalize(p);
    let r = reflect(v, n);
    // Rayons vers la caméra : invisibles à l'écran, on s'arrête.
    if r.z > 0.6 {
        return vec4<f32>(0.0);
    }
    let steps = i32(post.ssr.z);
    let step_len = post.ssr.y / f32(steps);
    let jitter = ign(uv * post.size.xy);
    var hit = vec4<f32>(0.0);
    var prev_t = 0.0;
    for (var i = 1; i <= steps; i++) {
        let t = (f32(i) - 1.0 + jitter) * step_len * (1.0 + f32(i) / f32(steps));
        let q = p + r * t;
        if q.z > -0.05 {
            break;
        }
        let proj = project_view(q);
        if any(proj.xy < vec2<f32>(0.0)) || any(proj.xy > vec2<f32>(1.0)) {
            break;
        }
        let scene_depth = depth_at(proj.xy);
        if scene_depth >= 1.0 {
            prev_t = t;
            continue;
        }
        let scene_z = view_z(proj.xy, scene_depth);
        let thickness = max(step_len * 1.5, 0.2);
        if scene_z > q.z && scene_z - q.z < thickness {
            // Affinage binaire entre le pas précédent et celui-ci.
            var lo = prev_t;
            var hi = t;
            for (var k = 0; k < 4; k++) {
                let mid = (lo + hi) * 0.5;
                let m = p + r * mid;
                let mp = project_view(m);
                let mz = view_z(mp.xy, depth_at(mp.xy));
                if mz > m.z {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            let final_uv = project_view(p + r * hi).xy;
            let color = textureSampleLevel(src_tex, lin_sampler, final_uv, 0.0).rgb;
            // Atténuations : bords de l'écran, distance, rugosité.
            let edge = smoothstep(0.0, 0.1, min(min(final_uv.x, 1.0 - final_uv.x), min(final_uv.y, 1.0 - final_uv.y)));
            let fade = 1.0 - hi / post.ssr.y;
            let rough = 1.0 - smoothstep(0.3, 0.7, roughness);
            hit = vec4<f32>(color, edge * fade * rough);
            break;
        }
        prev_t = t;
    }
    return hit;
}

// Ombres de contact : petit rayon en espace écran vers la lumière (détails que la carte
// d'ombre rate : pieds, objets posés). Renvoie la part cachée (0 = éclairé, 1 = occulté).
// Chaque pas compte plus ou moins selon son enfoncement derrière la surface vue, sans seuil
// net : deux pixels voisins, décalés par le bruit, donnent presque le même résultat.
fn contact_shadow(uv: vec2<f32>, depth: f32, n: vec3<f32>) -> f32 {
    let p = view_pos(uv, depth);
    let reach = post.extra.x;
    // Rayon de quelques pixels seulement : il ne lirait que des bords d'objets.
    let pixels = reach * post.proj[1][1] * 0.5 * post.size.y / max(-p.z, 0.05);
    let near = smoothstep(2.0, 6.0, pixels);
    if near <= 0.0 {
        return 0.0;
    }
    let to_light = -normalize(post.light.xyz);
    let steps = 16;
    let jitter = ign(uv * post.size.xy);
    // Écart ignoré : précision de la profondeur, qui baisse avec la distance.
    let bias = 0.005 - 0.001 * p.z;
    var hidden = 0.0;
    for (var i = 0; i < steps; i++) {
        let t = (f32(i) + 0.5 + jitter) / f32(steps);
        let q = p + to_light * reach * t;
        if q.z > -0.05 {
            break;
        }
        let proj = project_view(q);
        if any(proj.xy < vec2<f32>(0.0)) || any(proj.xy > vec2<f32>(1.0)) {
            break;
        }
        let scene_depth = depth_at(proj.xy);
        if scene_depth >= 1.0 {
            continue;
        }
        // Enfoncement derrière la surface vue ; au-delà de l'épaisseur supposée d'un objet,
        // le rayon passe derrière lui sans le toucher.
        let behind = view_z(proj.xy, scene_depth) - q.z;
        // Rien devant, ou moins caché que déjà vu : la suite ne changerait pas le résultat.
        let inside = smoothstep(bias, 4.0 * bias, behind) * (1.0 - smoothstep(0.1, 0.25, behind))
            * (1.0 - smoothstep(0.5, 1.0, t));
        if inside <= hidden {
            continue;
        }
        // Un point du plan éclairé lui-même (sol vu de biais, pixel voisin) ne cache rien.
        let center = (floor(proj.xy * post.size.xy) + 0.5) / post.size.xy;
        let above = dot(n, view_pos(center, scene_depth) - p);
        if above < 2.0 * bias {
            continue;
        }
        hidden = inside;
    }
    return hidden * near;
}

// Phase 96 : AO en demi-résolution ramenée à pleine résolution. Les 4 texels voisins sont
// pondérés par leur distance (bilinéaire) et par l'écart de profondeur avec le pixel, pour
// ne pas baver d'un objet sur le fond.
fn ao_upsample(uv: vec2<f32>, depth: f32, n: vec3<f32>) -> f32 {
    let dims = vec2<f32>(textureDimensions(aux1_tex));
    let p = uv * dims - 0.5;
    let base = floor(p);
    let f = p - base;
    let z = view_z(uv, depth);
    // AO (r) et Z caméra (g) des 4 texels voisins en deux lectures groupées ; ordre de
    // textureGather : (0,1), (1,1), (1,0), (0,0).
    let guv = (base + 1.0) / dims;
    let ao = textureGather(0, aux1_tex, lin_sampler, guv);
    let tz = textureGather(1, aux1_tex, lin_sampler, guv);
    let bw = vec4<f32>((1.0 - f.x) * f.y, f.x * f.y, f.x * (1.0 - f.y), (1.0 - f.x) * (1.0 - f.y));
    let side = vec4<f32>(
        same_side(n, (base + vec2<f32>(0.5, 1.5)) / dims),
        same_side(n, (base + vec2<f32>(1.5, 1.5)) / dims),
        same_side(n, (base + vec2<f32>(1.5, 0.5)) / dims),
        same_side(n, (base + vec2<f32>(0.5, 0.5)) / dims),
    );
    let w = (bw + 1e-3) * side / (1.0 + abs(tz - z) * 16.0 / max(abs(z), 1.0));
    return dot(ao, w) / max(dot(w, vec4<f32>(1.0)), 1e-7);
}

// Reflets de l'écran en demi-résolution : bilinéaire entre texels de même orientation.
fn ssr_upsample(uv: vec2<f32>, n: vec3<f32>) -> vec4<f32> {
    let dims = vec2<f32>(textureDimensions(aux2_tex));
    let p = uv * dims - 0.5;
    let base = floor(p);
    let f = p - base;
    var sum = vec4<f32>(0.0);
    var total = 0.0;
    for (var k = 0; k < 4; k++) {
        let o = vec2<f32>(f32(k & 1), f32(k >> 1));
        let q = clamp(base + o, vec2<f32>(0.0), dims - vec2<f32>(1.0));
        let bw = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
        let w = bw * same_side(n, (q + 0.5) / dims);
        sum += textureLoad(aux2_tex, vec2<i32>(q), 0) * w;
        total += w;
    }
    return sum / max(total, 1e-7);
}

// Phase 96 : SSR seul, en demi-résolution (couleur réfléchie + force), relu par fs_lighting.
@fragment
fn fs_ssr(in: FsIn) -> @location(0) vec4<f32> {
    let depth = depth_at(in.uv);
    if depth >= 1.0 {
        return vec4<f32>(0.0);
    }
    let nr = normal_at(in.uv);
    if nr.w > WATER {
        return vec4<f32>(0.0);
    }
    return ssr(in.uv, depth, nr.xyz, nr.w);
}

@fragment
fn fs_lighting(in: FsIn) -> @location(0) vec4<f32> {
    let base = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    var color = base.rgb;
    let depth = depth_at(in.uv);
    if depth >= 1.0 {
        return base;
    }
    let nr = normal_at(in.uv);
    if nr.w > WATER {
        return base;
    }
    let z = -view_z(in.uv, depth);
    let n_world = normalize(nr.xyz);
    let pixel = vec2<i32>(in.pos.xy);
    // Lumière indirecte et reflet compris dans l'image : seules parts que ces effets touchent.
    // Le soleil et les lampes ont leurs propres ombres.
    let indirect = textureLoad(indirect_tex, pixel, 0);
    if indirect.a < 0.0 {
        // Éclairage complet par rayons (ultra) : rien à ajouter.
        return base;
    }
    let specular = textureLoad(specular_tex, pixel, 0).rgb;
    let n = normalize((post.view * vec4<f32>(nr.xyz, 0.0)).xyz);
    let n_dot_v = clamp(dot(-normalize(view_pos(in.uv, depth)), n), 0.0, 1.0);
    var ao = 1.0;
    // Liquides (liquid.wgsl) : une occlusion assombrit la lumière diffuse, pas un reflet.
    let shaded = nr.w < 1.5;
    if !shaded {
        // Rien à assombrir.
    } else if rt_flag(2u) {
        ao = rt_fetch(aux1_tex, in.uv, z, n_world, false).r;
    } else if post.ssao.w > 0.5 {
        if post.exposure2.z > 0.5 {
            ao = ao_upsample(in.uv, depth, n_world);
        } else {
            ao = textureSampleLevel(aux1_tex, lin_sampler, in.uv, 0.0).r;
        }
    }
    var open = 1.0;
    if shaded {
        // Occlusion du reflet déduite de l'ambiante (Lagarde et de Rousiers, 2014).
        open = clamp(pow(n_dot_v + ao, exp2(-16.0 * nr.w - 1.0)) - 1.0 + ao, 0.0, 1.0);
        // Rebonds calculés pour ce pixel : ils remplacent ceux des sondes, ombres comprises.
        var kept = vec3<f32>(ao);
        if rt_flag(16u) {
            let bounce = rt_fetch(bounce_tex, in.uv, z, n_world, true);
            if bounce.a > 0.5 {
                // Les deux remontent de la mi-résolution avec les mêmes poids : dans un coin, où
                // la lumière des sondes change vite, le rapport de leurs moyennes reste juste.
                let probes = rt_fetch(probes_tex, in.uv, z, n_world, true);
                kept = min(bounce.rgb / max(probes.rgb, vec3<f32>(1e-5)), vec3<f32>(BOUNCE_MAX));
            }
        }
        color += indirect.rgb * (kept - 1.0) - specular * indirect.a * (1.0 - open);
    }
    if shaded && post.light.w > 0.5 {
        // Part du soleil dans la couleur de la surface, rangée dans la longueur de la normale :
        // une surface déjà à l'ombre ou tournée à l'opposé n'a plus rien à perdre. L'occlusion
        // ambiante a pu assombrir le reste depuis : la part est ramenée à la couleur actuelle.
        let weights = vec3<f32>(0.2126, 0.7152, 0.0722);
        let sunlight = clamp(length(nr.xyz) - 1.0, 0.0, 1.0) * dot(base.rgb, weights);
        let share = min(sunlight / max(dot(color, weights), 1e-5), 1.0);
        if share > 0.004 {
            color *= 1.0 - post.extra.z * share * contact_shadow(in.uv, depth, n);
        }
    }
    if rt_flag(1u) {
        // Le shader de la surface a laissé ce reflet aux rayons.
        color += specular * rt_reflection(pixel, in.uv, z, n_world, nr.w) * post.ssr.x;
    } else if post.ssr.w > 0.5 {
        var hit: vec4<f32>;
        if post.exposure2.y > 0.5 {
            hit = ssr_upsample(in.uv, n_world);
        } else {
            hit = ssr(in.uv, depth, nr.xyz, nr.w);
        }
        // Le point vu à l'écran remplace le reflet de la sonde.
        let k = clamp(post.ssr.x * hit.a, 0.0, 1.0);
        color += specular * (hit.rgb - vec3<f32>(indirect.a * open)) * k;
    }
    return vec4<f32>(max(color, vec3<f32>(0.0)), base.a);
}

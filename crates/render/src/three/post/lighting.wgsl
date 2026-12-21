// Éclairage en espace écran appliqué à l'image HDR : occlusion ambiante (aux1) et reflets (SSR).

fn ssr(uv: vec2<f32>, depth: f32, n_world: vec3<f32>, roughness: f32) -> vec4<f32> {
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
        let scene_z = view_pos(proj.xy, scene_depth).z;
        let thickness = max(step_len * 1.5, 0.2);
        if scene_z > q.z && scene_z - q.z < thickness {
            // Affinage binaire entre le pas précédent et celui-ci.
            var lo = prev_t;
            var hi = t;
            for (var k = 0; k < 4; k++) {
                let mid = (lo + hi) * 0.5;
                let m = p + r * mid;
                let mp = project_view(m);
                let mz = view_pos(mp.xy, depth_at(mp.xy)).z;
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
// d'ombre rate : pieds, objets posés). Renvoie 1 si éclairé, 0 si occulté.
fn contact_shadow(uv: vec2<f32>, depth: f32) -> f32 {
    let p = view_pos(uv, depth);
    let to_light = -normalize(post.light.xyz);
    let steps = 12;
    let step_len = post.extra.x / f32(steps);
    let jitter = ign(uv * post.size.xy);
    // Départ légèrement décollé de la surface (pas d'auto-ombrage).
    let start = p + to_light * step_len * 0.5;
    for (var i = 0; i < steps; i++) {
        let q = start + to_light * step_len * (f32(i) + jitter);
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
        let scene_z = view_pos(proj.xy, scene_depth).z;
        // Occulté si la surface est devant le rayon, sur une épaisseur limitée.
        let delta = scene_z - q.z;
        if delta > 0.02 && delta < 0.4 {
            return 1.0 - smoothstep(0.6, 1.0, f32(i) / f32(steps));
        }
    }
    return 1.0;
}

// Phase 96 : AO en demi-résolution ramenée à pleine résolution. Les 4 texels voisins sont
// pondérés par leur distance (bilinéaire) et par l'écart de profondeur avec le pixel, pour
// ne pas baver d'un objet sur le fond.
fn ao_upsample(uv: vec2<f32>, depth: f32) -> f32 {
    let dims = vec2<f32>(textureDimensions(aux1_tex));
    let p = uv * dims - 0.5;
    let base = floor(p);
    let f = p - base;
    let z = view_pos(uv, depth).z;
    var sum = 0.0;
    var weight = 0.0;
    for (var i = 0; i < 4; i++) {
        let o = vec2<f32>(f32(i & 1), f32(i >> 1u));
        let texel = clamp(base + o, vec2<f32>(0.0), dims - 1.0);
        let tuv = (texel + 0.5) / dims;
        let tz = view_pos(tuv, depth_at(tuv)).z;
        let bw = mix(1.0 - f.x, f.x, o.x) * mix(1.0 - f.y, f.y, o.y);
        let w = (bw + 1e-3) / (1.0 + abs(tz - z) * 16.0 / max(abs(z), 1.0));
        sum += textureLoad(aux1_tex, vec2<i32>(texel), 0).r * w;
        weight += w;
    }
    return sum / max(weight, 1e-4);
}

// Phase 96 : SSR seul, en demi-résolution (couleur réfléchie + force), relu par fs_lighting.
@fragment
fn fs_ssr(in: FsIn) -> @location(0) vec4<f32> {
    let depth = depth_at(in.uv);
    if depth >= 1.0 {
        return vec4<f32>(0.0);
    }
    let nr = normal_at(in.uv);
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
    if post.ssao.w > 0.5 {
        if post.exposure2.z > 0.5 {
            color *= ao_upsample(in.uv, depth);
        } else {
            color *= textureSampleLevel(aux1_tex, lin_sampler, in.uv, 0.0).r;
        }
    }
    if post.light.w > 0.5 {
        let nr = normal_at(in.uv);
        let n = normalize((post.view * vec4<f32>(nr.xyz, 0.0)).xyz);
        // Seulement les surfaces tournées vers la lumière (les autres sont déjà dans l'ombre).
        let facing = clamp(dot(n, -normalize(post.light.xyz)) * 4.0, 0.0, 1.0);
        let lit = contact_shadow(in.uv, depth);
        color *= 1.0 - post.extra.z * (1.0 - lit) * facing;
    }
    if post.ssr.w > 0.5 {
        let nr = normal_at(in.uv);
        var hit: vec4<f32>;
        if post.exposure2.y > 0.5 {
            hit = textureSampleLevel(aux2_tex, lin_sampler, in.uv, 0.0);
        } else {
            hit = ssr(in.uv, depth, nr.xyz, nr.w);
        }
        if hit.a > 0.0 {
            let p = view_pos(in.uv, depth);
            let n = normalize((post.view * vec4<f32>(nr.xyz, 0.0)).xyz);
            let cos_v = clamp(dot(-normalize(p), n), 0.0, 1.0);
            let fresnel = 0.04 + 0.96 * pow(1.0 - cos_v, 5.0);
            let k = clamp(post.ssr.x * hit.a * mix(fresnel, 1.0, 0.25), 0.0, 1.0);
            color = mix(color, hit.rgb, k);
        }
    }
    return vec4<f32>(color, base.a);
}

// Occlusion ambiante en espace écran (hémisphère orienté par la normale) + flou.

@fragment
fn fs_ssao(in: FsIn) -> @location(0) vec4<f32> {
    let depth = depth_at(in.uv);
    if depth >= 1.0 {
        return vec4<f32>(1.0);
    }
    let p = view_pos(in.uv, depth);
    let n_world = normal_at(in.uv).xyz;
    let n = normalize((post.view * vec4<f32>(n_world, 0.0)).xyz);
    let radius = post.ssao.x;
    let count = i32(post.ssao.z);
    let noise = ign(in.pos.xy) * 2.0 * PI;
    // Base tangente tournée aléatoirement par pixel.
    var t = normalize(cross(n, vec3<f32>(0.0, 1.0, 0.0)));
    if abs(n.y) > 0.99 {
        t = normalize(cross(n, vec3<f32>(1.0, 0.0, 0.0)));
    }
    let b = cross(n, t);
    let tr = t * cos(noise) + b * sin(noise);
    let br = cross(n, tr);
    var occlusion = 0.0;
    for (var i = 0; i < count; i++) {
        let fi = f32(i);
        // Points répartis dans l'hémisphère (spirale), plus denses près du centre.
        let r = (fi + 0.5) / f32(count);
        let angle = fi * 2.39996323;
        let h = sqrt(1.0 - r);
        let dir = tr * (cos(angle) * sqrt(r)) + br * (sin(angle) * sqrt(r)) + n * h;
        let scale = mix(0.15, 1.0, r * r);
        let s = p + dir * radius * scale;
        let proj = project_view(s);
        if any(proj.xy < vec2<f32>(0.0)) || any(proj.xy > vec2<f32>(1.0)) {
            continue;
        }
        let scene_z = view_z(proj.xy, depth_at(proj.xy));
        let range = smoothstep(0.0, 1.0, radius / max(abs(p.z - scene_z), 1e-4));
        if scene_z >= s.z + 0.02 * radius {
            occlusion += range;
        }
    }
    let ao = 1.0 - occlusion / f32(max(count, 1));
    let strength = post.ssao.y;
    return vec4<f32>(pow(clamp(ao, 0.0, 1.0), strength));
}

// Flou 4×4 qui respecte les bords (poids selon l'écart de profondeur).
@fragment
fn fs_ssao_blur(in: FsIn) -> @location(0) vec4<f32> {
    // Taille de l'AO (demi-résolution possible, phase 96).
    let texel = 1.0 / vec2<f32>(textureDimensions(src_tex));
    let center_z = view_z(in.uv, depth_at(in.uv));
    var sum = 0.0;
    var weight = 0.0;
    for (var y = -2; y < 2; y++) {
        for (var x = -2; x < 2; x++) {
            let uv = in.uv + (vec2<f32>(f32(x), f32(y)) + 0.5) * texel;
            let z = view_z(uv, depth_at(uv));
            let w = 1.0 / (1.0 + abs(z - center_z) * 8.0);
            sum += textureSampleLevel(src_tex, point_sampler, uv, 0.0).r * w;
            weight += w;
        }
    }
    // Phase 96 : g = Z caméra du texel, relu par le retour à pleine résolution (une seule
    // lecture groupée au lieu de quatre lectures de profondeur).
    return vec4<f32>(sum / max(weight, 1e-4), center_z, 0.0, 1.0);
}

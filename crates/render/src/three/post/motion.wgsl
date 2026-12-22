// Flou de mouvement : caméra (reprojection) et objets (phase 124, vitesse dans aux2).
//
// Reconstruction par carrés (McGuire et al., « A Reconstruction Filter for Plausible Motion
// Blur », 2012) : chaque pixel est flouté le long de la plus grande vitesse des carrés voisins,
// donc une voiture déborde aussi sur le décor autour d'elle ; la profondeur décide de ce qui
// passe devant.

// Plus long flou, en part de la largeur de l'image (deux carrés de `MOTION_TILES`).
const MAX_BLUR: f32 = 0.04;

fn limited(v: vec2<f32>) -> vec2<f32> {
    let len = length(v);
    if len > MAX_BLUR {
        return v * (MAX_BLUR / len);
    }
    return v;
}

// Déplacement (UV) pendant l'ouverture de l'obturateur, au point `uv`.
fn velocity_at(uv: vec2<f32>) -> vec2<f32> {
    let dims = vec2<i32>(textureDimensions(aux2_tex));
    let texel = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let own = textureLoad(aux2_tex, texel, 0).xy;
    return limited((uv - previous_uv(uv, depth_at(uv)) + own) * post.motion.x);
}

// Plus grande vitesse d'un carré de l'image.
@fragment
fn fs_tiles(in: FsIn) -> @location(0) vec4<f32> {
    let tile = vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y));
    let corner = in.uv - 0.5 * tile;
    var best = vec2<f32>(0.0);
    var longest = -1.0;
    for (var y = 0; y < 16; y++) {
        for (var x = 0; x < 16; x++) {
            let v = velocity_at(corner + tile * (vec2<f32>(f32(x), f32(y)) + 0.5) / 16.0);
            let len = length(v * post.size.xy);
            if len > longest {
                longest = len;
                best = v;
            }
        }
    }
    return vec4<f32>(best, 0.0, 0.0);
}

// Éloignement de la caméra (m).
fn far_at(uv: vec2<f32>) -> f32 {
    return -view_z(uv, depth_at(uv));
}

// 1 si `a` est devant `b` ou à la même distance, 0 s'il est nettement derrière.
fn in_front(a: f32, b: f32) -> f32 {
    return clamp(1.0 - (a - b) / (0.05 + 0.02 * min(a, b)), 0.0, 1.0);
}

fn cone(d: f32, reach: f32) -> f32 {
    return clamp(1.0 - d / max(reach, 1e-3), 0.0, 1.0);
}

fn cylinder(d: f32, reach: f32) -> f32 {
    return 1.0 - smoothstep(0.95 * reach, 1.05 * reach + 1e-3, d);
}

@fragment
fn fs_motion(in: FsIn) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    if post.frame.w > 0.5 {
        return center;
    }
    let tiles = vec2<i32>(textureDimensions(aux1_tex));
    let here = vec2<i32>(in.uv * vec2<f32>(tiles));
    var velocity = vec2<f32>(0.0);
    var longest = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let t = clamp(here + vec2<i32>(x, y), vec2<i32>(0), tiles - vec2<i32>(1));
            let v = textureLoad(aux1_tex, t, 0).xy;
            let len = length(v * post.size.xy);
            if len > longest {
                longest = len;
                velocity = v;
            }
        }
    }
    if longest < 0.5 {
        return center;
    }
    let z = far_at(in.uv);
    // Demi-longueurs : le flou s'étend de part et d'autre du pixel.
    let reach = 0.5 * length(velocity_at(in.uv) * post.size.xy);
    let count = i32(post.motion.y);
    let offset = ign(in.pos.xy) - 0.5;
    var total = 1.0 / max(reach, 1.0);
    var sum = center.rgb * total;
    for (var i = 0; i < count; i++) {
        let t = (f32(i) + 0.5 + offset) / f32(count) - 0.5;
        let uv = in.uv + velocity * t;
        let d = abs(t) * longest;
        let z_there = far_at(uv);
        let reach_there = 0.5 * length(velocity_at(uv) * post.size.xy);
        let w = in_front(z_there, z) * cone(d, reach_there)
            + in_front(z, z_there) * cone(d, reach)
            + 2.0 * cylinder(d, reach_there) * cylinder(d, reach);
        total += w;
        sum += textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb * w;
    }
    return vec4<f32>(sum / total, center.a);
}

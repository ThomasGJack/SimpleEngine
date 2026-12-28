// Flou de mouvement : caméra (reprojection) et objets (phase 124, vitesse dans aux2).
//
// Recherche par carrés (McGuire et al., « A Reconstruction Filter for Plausible Motion Blur »,
// 2012) : chaque pixel est flouté le long de la plus grande vitesse des carrés voisins, donc une
// voiture déborde aussi sur le décor autour d'elle ; la profondeur décide de ce qui passe devant.

// Le plus long flou (`post.motion.w`) vaut deux carrés.
fn limited(v: vec2<f32>) -> vec2<f32> {
    let len = length(v);
    if len > post.motion.w {
        return v * (post.motion.w / len);
    }
    return v;
}

// Part du déplacement entre deux images vue par la pose. Phase 210 : temps de pose réel sur durée
// de l'image.
fn open_part() -> f32 {
    if camera_on() && post.camera3.y > 0.5 {
        return exp2(-camera_settings().y) / max(post.frame.y, 1e-4);
    }
    return post.motion.x;
}

// Déplacement (UV) pendant l'ouverture de l'obturateur, au point `uv`.
// `depth` : sa profondeur ; `open` : `open_part()`, lu une seule fois par pixel.
fn velocity_at(uv: vec2<f32>, depth: f32, open: f32) -> vec2<f32> {
    let dims = vec2<i32>(textureDimensions(aux2_tex));
    let texel = clamp(vec2<i32>(uv * vec2<f32>(dims)), vec2<i32>(0), dims - vec2<i32>(1));
    let own = textureLoad(aux2_tex, texel, 0).xy;
    return limited((uv - previous_uv(uv, depth) + own) * open);
}

// Plus grande vitesse d'un carré de l'image.
@fragment
fn fs_tiles(in: FsIn) -> @location(0) vec4<f32> {
    let tile = vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y));
    let corner = in.uv - 0.5 * tile;
    let open = open_part();
    var best = vec2<f32>(0.0);
    var longest = -1.0;
    for (var y = 0; y < 16; y++) {
        for (var x = 0; x < 16; x++) {
            let at = corner + tile * (vec2<f32>(f32(x), f32(y)) + 0.5) / 16.0;
            let v = velocity_at(at, depth_at(at), open);
            let len = length(v * post.size.xy);
            if len > longest {
                longest = len;
                best = v;
            }
        }
    }
    return vec4<f32>(best, 0.0, 0.0);
}

// Plus grande vitesse du carré et de ses huit voisins, cherchée une fois par carré et non par pixel.
@fragment
fn fs_spread(in: FsIn) -> @location(0) vec4<f32> {
    let tiles = vec2<i32>(textureDimensions(aux1_tex));
    let here = vec2<i32>(in.pos.xy);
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
    return vec4<f32>(velocity, 0.0, 0.0);
}

// Éloignement de la caméra (m).
fn far_at(uv: vec2<f32>) -> f32 {
    return -view_z(uv, depth_at(uv));
}

// 1 si `a` est devant `b` ou à la même distance, 0 s'il est nettement derrière.
fn in_front(a: f32, b: f32) -> f32 {
    return clamp(1.0 - (a - b) / (0.05 + 0.02 * min(a, b)), 0.0, 1.0);
}

fn cylinder(d: f32, reach: f32) -> f32 {
    return 1.0 - smoothstep(reach, 1.1 * reach + 1e-3, d);
}

// Demi-longueur du flou en `uv` (pixels).
fn reach_at(uv: vec2<f32>, depth: f32, open: f32) -> f32 {
    return 0.5 * length(velocity_at(uv, depth, open) * post.size.xy);
}

struct Own {
    color: vec3<f32>,
    reach: f32,
};

// Couleur et flou propres d'un point qui semble immobile près d'un objet qui bouge. Le bord de
// l'objet est lissé, sa vitesse ne l'est pas. Sans correction, une ligne nette resterait à sa place
// au milieu du flou :
// - un pixel du bord peut avoir la profondeur de l'objet sans sa vitesse : il prend celle du voisin ;
// - un pixel du décor contient déjà un peu de l'objet : sa couleur est prise un peu plus loin.
fn own_at(uv: vec2<f32>, color: vec3<f32>, z: f32, reach: f32, open: f32) -> Own {
    let px = post.size.zw;
    var own = Own(color, reach);
    var away = vec2<f32>(0.0);
    for (var i = 0; i < 4; i++) {
        let sign = f32(i % 2) * 2.0 - 1.0;
        let side = select(vec2<f32>(0.0, sign), vec2<f32>(sign, 0.0), i < 2) * px;
        let depth = depth_at(uv + side);
        let there = -view_z(uv + side, depth);
        if in_front(z, there) < 0.5 {
            // Deux pixels plus loin : le voisin direct peut être un de ces bords sans vitesse.
            let beyond = uv + side * 2.0;
            if reach_at(beyond, depth_at(beyond), open) > reach + 0.5 {
                away -= side;
            }
        } else if in_front(there, z) > 0.5 {
            own.reach = max(own.reach, reach_at(uv + side, depth, open));
        }
    }
    if any(away != vec2<f32>(0.0)) {
        let at = uv + away * 1.5;
        // Sauf si un autre objet se trouve de ce côté.
        if in_front(z, far_at(at)) > 0.5 {
            own.color = textureSampleLevel(src_tex, point_sampler, at, 0.0).rgb;
        }
    }
    return own;
}

@fragment
fn fs_motion(in: FsIn) -> @location(0) vec4<f32> {
    let center = textureSampleLevel(src_tex, point_sampler, in.uv, 0.0);
    if post.frame.w > 0.5 {
        return center;
    }
    let tiles = vec2<i32>(textureDimensions(aux1_tex));
    let here = clamp(vec2<i32>(in.uv * vec2<f32>(tiles)), vec2<i32>(0), tiles - vec2<i32>(1));
    let velocity = textureLoad(aux1_tex, here, 0).xy;
    let longest = length(velocity * post.size.xy);
    if longest < 0.5 {
        return center;
    }
    let open = open_part();
    let depth = depth_at(in.uv);
    let z = -view_z(in.uv, depth);
    // Demi-longueurs : le flou s'étend de part et d'autre du pixel.
    var own = Own(center.rgb, reach_at(in.uv, depth, open));
    if own.reach + 0.5 < 0.5 * longest {
        own = own_at(in.uv, own.color, z, own.reach, open);
    }
    let count = i32(post.motion.y);
    let offset = ign(in.pos.xy) - 0.5;
    // Chaque instant de la pose compte autant. À cet instant, ce pixel montre soit ce qui passe
    // devant lui, soit, s'il bouge lui-même, ce qui est à sa place, soit sa propre couleur : les
    // bords d'un objet deviennent des rampes droites, de la longueur exacte du déplacement.
    var sum = vec3<f32>(0.0);
    for (var i = 0; i < count; i++) {
        let t = (f32(i) + 0.5 + offset) / f32(count) - 0.5;
        let uv = in.uv + velocity * t;
        let d = abs(t) * longest;
        let depth_there = depth_at(uv);
        let z_there = -view_z(uv, depth_there);
        let reach_there = reach_at(uv, depth_there, open);
        let passing = in_front(z_there, z) * cylinder(d, reach_there);
        let leaving = in_front(z, z_there) * cylinder(d, own.reach);
        let part = max(passing, leaving);
        var there = own.color;
        if part > 0.0 {
            there = textureSampleLevel(src_tex, lin_sampler, uv, 0.0).rgb;
        }
        sum += mix(own.color, there, part);
    }
    return vec4<f32>(sum / f32(count), center.a);
}

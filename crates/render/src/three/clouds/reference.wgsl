// Phase 159 — image de référence des nuages : chaque rayon rebondit de goutte en goutte jusqu'à
// sortir du nuage (Woodcock, 1965), sans aucune simplification de la lumière. Lent : sert à
// régler et à vérifier `march_clouds`. Concaténé derrière `living.wgsl`.

struct RefOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_reference(@builtin(vertex_index) vi: u32) -> RefOut {
    let uv = vec2<f32>(f32((vi << 1u) & 2u), f32(vi & 2u));
    let ndc = uv * 2.0 - 1.0;
    return RefOut(vec4<f32>(ndc, 1.0, 1.0), ndc);
}

var<private> dice: u32;

fn roll() -> f32 {
    dice = dice * 747796405u + 2891336453u;
    let w = ((dice >> ((dice >> 28u) + 4u)) ^ dice) * 277803737u;
    return f32(((w >> 22u) ^ w) >> 8u) / 16777216.0;
}

struct Meeting {
    found: bool,
    at: vec3<f32>,
    distance: f32,
    m: Matter,
};

// Extinction la plus forte possible près de `y`.
fn ceiling_of(y: f32, map: vec4<f32>) -> f32 {
    var most = 0.0;
    let above = y + 30.0 - cloud_data.near_map.w;
    if map.y > 0.0 && above > -90.0 && above - 60.0 < map.x * 1050.0 {
        most += min(0.12 + max(above, 0.0) * 0.00055, 2.5) * PER_GRAM;
    }
    if map.w > 0.0 {
        most += 0.006;
    }
    if cloud_data.stratus.x > 0.003 && y > cloud_data.stratus.y - 30.0 && y < cloud_data.stratus.z + 30.0 {
        most += 0.25 * PER_GRAM;
    }
    return most + 0.002;
}

fn outside(p: vec3<f32>, rd: vec3<f32>) -> bool {
    return p.y > max(cloud_data.cirrus.w, cloud_data.stratus.z) + 50.0 && rd.y >= 0.0 || p.y < 0.0;
}

// Première goutte rencontrée depuis `ro`. `round` : trajet assez long pour que la rondeur de la
// Terre compte.
fn meet(ro: vec3<f32>, rd: vec3<f32>, round: bool) -> Meeting {
    var out: Meeting;
    var t = 0.0;
    for (var i = 0; i < 4000 && t < FARTHEST; i++) {
        let p = select(ro + rd * t, on_ray(ro, rd, t), round);
        if outside(p, rd) {
            break;
        }
        // Le long d'un tronçon de 40 m, le plafond ne change guère.
        let most = ceiling_of(p.y, cloud_map(p.xz));
        let step = -log(max(1.0 - roll(), 1e-7)) / most;
        if step > 40.0 {
            t += 40.0;
            continue;
        }
        t += step;
        let q = select(ro + rd * t, on_ray(ro, rd, t), round);
        let m = matter(q, cloud_map(q.xz), true);
        if roll() * most < m.water + m.ice + m.rain {
            out.found = true;
            out.at = q;
            out.distance = t;
            out.m = m;
            return out;
        }
    }
    return out;
}

// Part du soleil qui parvient en `ro`.
fn sunlit(ro: vec3<f32>, rd: vec3<f32>) -> f32 {
    var kept = 1.0;
    var t = 0.0;
    for (var i = 0; i < 2000; i++) {
        let p = ro + rd * t;
        if outside(p, rd) || kept < 1e-3 {
            break;
        }
        let most = ceiling_of(p.y, cloud_map(p.xz));
        let step = -log(max(1.0 - roll(), 1e-7)) / most;
        if step > 40.0 {
            t += 40.0;
            continue;
        }
        t += step;
        let q = ro + rd * t;
        let m = matter(q, cloud_map(q.xz), true);
        kept *= max(1.0 - (m.water + m.ice + m.rain) / most, 0.0);
    }
    return kept;
}

// Nouvelle direction tirée selon la fonction de phase de la ligne `row`.
fn scatter(rd: vec3<f32>, row: u32) -> vec3<f32> {
    let u = roll();
    let first = row * u32(PHASE_ANGLES);
    var low = 0u;
    var high = u32(PHASE_ANGLES) - 1u;
    while low < high {
        let mid = (low + high) / 2u;
        if phases[first + mid].a < u {
            low = mid + 1u;
        } else {
            high = mid;
        }
    }
    let angle = (f32(low) + roll()) / PHASE_ANGLES * PI;
    let turn = 2.0 * PI * roll();
    let side = normalize(select(cross(rd, vec3<f32>(0.0, 1.0, 0.0)), vec3<f32>(1.0, 0.0, 0.0), abs(rd.y) > 0.999));
    let up = cross(side, rd);
    return normalize(rd * cos(angle) + (side * cos(turn) + up * sin(turn)) * sin(angle));
}

@fragment
fn fs_reference(in: RefOut) -> @location(0) vec4<f32> {
    let far = nature.inv_view_proj * vec4<f32>(in.ndc, 1.0, 1.0);
    let near = nature.inv_view_proj * vec4<f32>(in.ndc, 0.0, 1.0);
    let eye = normalize(far.xyz / far.w - near.xyz / near.w);
    let sun = cloud_data.toward.xyz;
    dice = u32(in.clip.x) * 1973u + u32(in.clip.y) * 9277u + 26699u
        + u32(cloud_data.sky.w) * 7919u;
    var sum = vec3<f32>(0.0);
    var hits = 0.0;
    var reach = 0.0;
    let samples = i32(cloud_data.sun.w);
    for (var s = 0; s < samples; s++) {
        var ro = in_world(nature.camera.xyz);
        var rd = eye;
        var weight = vec3<f32>(1.0);
        for (var bounce = 0; bounce < 400; bounce++) {
            let hit = meet(ro, rd, bounce == 0);
            if !hit.found {
                if bounce > 0 {
                    sum += weight * select(cloud_data.ground.rgb, cloud_data.sky.rgb, rd.y > 0.0);
                }
                break;
            }
            if bounce == 0 {
                hits += 1.0;
                reach += hit.distance;
            }
            let pick = roll() * (hit.m.water + hit.m.ice + hit.m.rain);
            let row = select(select(2u, 1u, pick < hit.m.water + hit.m.ice), 0u, pick < hit.m.water);
            // Après un rebond, les directions sont déjà étalées : le pic très étroit des gouttes,
            // adouci, donne la même image sans points brillants isolés.
            let soft = select(3u, 4u, bounce > 3);
            let shown = select(row, soft, row == 0u && bounce > 0);
            sum += weight * cloud_data.sun.rgb * phase(shown, dot(rd, sun)) * sunlit(hit.at, sun);
            rd = scatter(rd, row);
            ro = hit.at;
        }
    }
    let covered = hits / f32(samples);
    let clear = haze(reach / max(hits, 1.0), eye);
    let air = clear_air(eye, nature.sun.xyz);
    var sky = air;
    let veil = cirrus_veil(in_world(nature.camera.xyz), eye);
    sky = sky * veil.a + veil.rgb;
    if eye.y < 0.0 {
        sky = mix(sky, cloud_data.ground.rgb, clamp(-eye.y * 8.0, 0.0, 1.0));
    }
    return vec4<f32>(
        sky * (1.0 - covered) + sum / f32(samples) * clear + air * (1.0 - clear) * covered,
        1.0,
    );
}

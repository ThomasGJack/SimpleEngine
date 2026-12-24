// Trajets de la lumière dans les nuages, de goutte en goutte (Woodcock, 1965), sans simplification.
// Communs à l'image de référence (`reference.wgsl`) et aux rebonds de la Voûte
// (`vault/bounce.wgsl`). Concaténé derrière `living.wgsl`.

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
    if map.z > 0.01 && y < cloud_data.near_map.w + 430.0 {
        most += 0.0005 * pow(map.z, 0.67);
    }
    return most + 0.002;
}

fn outside(p: vec3<f32>, rd: vec3<f32>) -> bool {
    return p.y > max(cloud_data.cirrus.w, cloud_data.stratus.z) + 50.0 && rd.y >= 0.0 || p.y < 0.0;
}

// Hauteur sous laquelle il n'y a ni nuage ni pluie.
fn floor_of_clouds() -> f32 {
    if cloud_data.ground.w > 0.5 {
        return 0.0;
    }
    let low = cloud_data.near_map.w;
    return max(select(low, min(low, cloud_data.stratus.y), cloud_data.stratus.x > 0.003) - 100.0, 0.0);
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

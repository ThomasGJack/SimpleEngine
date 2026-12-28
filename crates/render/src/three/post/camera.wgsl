// Phase 210 : cellule et automatismes de l'appareil photo réel. Écrit deux texels
// (`camera_state.wgsl`).
//
// EV à 100 ISO : log2(N² / t) pour un réglage, log2(L · 100 / 12,5) pour une lumière L (cd/m²)
// mesurée par une cellule de constante K = 12,5 (ISO 2720).

// La cellule : 24 cases sur 16 (`METER_SIZE` dans `mod.rs`).
const ROWS: i32 = 16;
// Poids du ciel dans la mesure.
const SKY_WEIGHT: f32 = 0.2;

fn eye_key(l: f32) -> f32 {
    let key = 1.03 - 2.0 / (2.0 + log2(l + 1.0) * 0.30103);
    return EXPOSURE_KEY * key / 0.679;
}

// Lumière (log2) et poids de chaque case de la cellule. Une petite passe à part : la carte lit les
// cases en même temps, alors que les additionner toutes dans un seul pixel les lit une à une.
@fragment
fn fs_meter(in: FsIn) -> @location(0) vec4<f32> {
    var w = 1.0 - 0.6 * length(in.uv - 0.5);
    if post.camera0.w > 0.5 && depth_at(in.uv) >= 1.0 {
        // Un ciel gris clair ferait poser trop court : la cellule expose pour le sol, comme
        // une mesure matricielle.
        w *= SKY_WEIGHT;
    }
    let l = max(luma(textureSampleLevel(src_tex, lin_sampler, in.uv, 0.0).rgb), 1e-6);
    return vec4<f32>(log2(l), w, 0.0, 0.0);
}

// Huit cases voisines d'une rangée. Des lectures écrites côte à côte partent ensemble.
struct Cells {
    light: mat2x4<f32>,
    weight: mat2x4<f32>,
};

fn cells(x: i32, y: i32) -> Cells {
    let a = textureLoad(src_tex, vec2<i32>(x, y), 0).xy;
    let b = textureLoad(src_tex, vec2<i32>(x + 1, y), 0).xy;
    let c = textureLoad(src_tex, vec2<i32>(x + 2, y), 0).xy;
    let d = textureLoad(src_tex, vec2<i32>(x + 3, y), 0).xy;
    let e = textureLoad(src_tex, vec2<i32>(x + 4, y), 0).xy;
    let f = textureLoad(src_tex, vec2<i32>(x + 5, y), 0).xy;
    let g = textureLoad(src_tex, vec2<i32>(x + 6, y), 0).xy;
    let h = textureLoad(src_tex, vec2<i32>(x + 7, y), 0).xy;
    return Cells(
        mat2x4<f32>(vec4<f32>(a.x, b.x, c.x, d.x), vec4<f32>(e.x, f.x, g.x, h.x)),
        mat2x4<f32>(vec4<f32>(a.y, b.y, c.y, d.y), vec4<f32>(e.y, f.y, g.y, h.y)),
    );
}

// Somme des lumières (log2) et des poids.
fn logs(c: Cells) -> vec2<f32> {
    return vec2<f32>(
        dot(c.light[0], c.weight[0]) + dot(c.light[1], c.weight[1]),
        dot(c.weight[0] + c.weight[1], vec4<f32>(1.0)),
    );
}

// Somme des lumières, chacune limitée à `most`.
fn lights(c: Cells, most: f32) -> f32 {
    let top = vec4<f32>(most);
    return dot(min(exp2(c.light[0]), top), c.weight[0]) + dot(min(exp2(c.light[1]), top), c.weight[1]);
}

// Lumière moyenne de l'image, en EV.
fn metered_ev() -> f32 {
    var total = vec2<f32>(0.0);
    for (var y = 0; y < ROWS; y++) {
        total += logs(cells(0, y)) + logs(cells(8, y)) + logs(cells(16, y));
    }
    var mean = exp2(total.x / total.y);
    if post.camera0.w > 0.5 {
        // Une cellule fait la moyenne des lumières, pas de leurs logarithmes ; ce qui dépasse
        // largement le reste (soleil, ampoule nue) est ignoré, comme en mesure matricielle.
        let most = 4.0 * mean;
        var sum = 0.0;
        for (var y = 0; y < ROWS; y++) {
            sum += lights(cells(0, y), most) + lights(cells(8, y), most) + lights(cells(16, y), most);
        }
        mean = sum / total.y;
    }
    return clamp(log2(mean * post.camera2.w * 8.0), -8.0, 24.0);
}

// Ouverture, pose, sensibilité et filtre gris pour une exposition `ev`.
fn program(ev: f32) -> vec4<f32> {
    let auto_n = post.camera1.x <= 0.0;
    let auto_t = post.camera1.y <= 0.0;
    let auto_s = post.camera1.z <= 0.0;
    // Tout est compté en crans : 2·log2(N) + (−log2 t) − log2(ISO/100) + filtre = EV.
    var a = select(2.0 * log2(max(post.camera1.x, 0.1)), 4.0, auto_n);
    var s = select(log2(max(post.camera1.z, 1.0) / 100.0), 0.0, auto_s);
    var t = -log2(max(post.camera1.y, 1e-6));
    if auto_t {
        // De 1/8000 s à l'inverse de la focale (équivalent 24 × 36), au moins 1/60 s.
        let steady = max(log2(60.0), log2(post.camera0.z * 1000.0 * 0.036 / post.camera0.y));
        t = clamp(ev - a + s, min(steady, 12.0), 12.9658);
    }
    var left = ev - (a + t - s);
    if left > 0.0 {
        if auto_n {
            let d = min(left, max(8.0 - a, 0.0));
            a += d;
            left -= d;
        }
    } else {
        if auto_n {
            let d = min(-left, a - 1.6959);
            a -= d;
            left += d;
        }
        if auto_s {
            // L'œil voit encore là où un capteur s'arrête à 12 800 ISO.
            let d = min(-left, select(17.0, 7.0, post.camera0.w > 0.5));
            s += d;
            left += d;
        }
        if auto_t {
            let d = min(-left, max(t - 3.0, 0.0));
            t -= d;
            left += d;
        }
    }
    return vec4<f32>(a * 0.5, t, s, max(left, 0.0));
}

// Inverse de la distance de ce que vise l'autofocus : le plus proche d'un petit carré.
fn aimed_focus() -> f32 {
    var nearest = 0.0;
    for (var i = 0; i < 9; i++) {
        let at = post.camera2.yz + vec2<f32>(f32(i % 3 - 1), f32(i / 3 - 1)) * vec2<f32>(0.012, 0.02);
        let uv = clamp(at, vec2<f32>(0.0), vec2<f32>(1.0));
        let d = depth_at(uv);
        if d < 1.0 {
            nearest = max(nearest, 1.0 / max(-view_z(uv, d), 0.05));
        }
    }
    return nearest;
}

fn split(v: f32, step: f32) -> vec2<f32> {
    let coarse = floor(v / step) * step;
    return vec2<f32>(coarse, v - coarse);
}

@fragment
fn fs_camera(in: FsIn) -> @location(0) vec4<f32> {
    let metered = post.camera0.w > 0.5;
    var aim = metered_ev();
    if !metered && post.exposure2.x < 0.0 {
        let l = exp2(aim) / 8.0;
        aim += log2(EXPOSURE_KEY / eye_key(l));
    }
    var focus = aimed_focus();
    var ev = aim;
    var moving = 0.0;
    // Temps figé (capture affinée en plusieurs images) : la dernière mesure est la bonne.
    if post.frame.w < 0.5 && post.frame.y > 0.0 {
        let past = textureLoad(aux1_tex, vec2<i32>(0, 0), 0);
        let was_moving = past.y > 0.5;
        let before = past.x + past.y - select(0.0, 1.0, was_moving);
        let gap = abs(aim - before);
        // Zone morte : l'exposition part à un quart de cran d'écart et va alors jusqu'au bout.
        // Une image qui scintille autour d'une valeur ne la fait pas pomper.
        if gap > select(0.25, 0.03, was_moving) {
            moving = 1.0;
            let slower = select(1.0, 0.3, !metered && aim < before);
            let speed = abs(post.exposure2.x) * slower;
            ev = mix(before, aim, 1.0 - exp(-post.frame.y * speed));
        } else {
            ev = before;
        }
        let sharp = past.z + past.w;
        focus = mix(sharp, focus, 1.0 - exp(-post.frame.y * 6.0));
    }
    if in.pos.x < 1.0 {
        let e = split(ev, 0.125);
        return vec4<f32>(e.x, e.y + moving, split(focus, 0.00390625));
    }
    return program(ev - post.camera1.w);
}

// Lumière d'ensemble de chaque zone de l'image (log2), pour éclaircir les zones sombres.
@fragment
fn fs_zones(in: FsIn) -> @location(0) vec4<f32> {
    let texel = vec2<f32>(dpdx(in.uv.x), dpdy(in.uv.y));
    var sum = 0.0;
    for (var i = 0; i < 16; i++) {
        let at = in.uv + texel * ((vec2<f32>(f32(i % 4), f32(i / 4)) + 0.5) / 4.0 - 0.5);
        sum += log2(max(luma(textureSampleLevel(src_tex, lin_sampler, at, 0.0).rgb), 1e-6));
    }
    return vec4<f32>(sum / 16.0, 0.0, 0.0, 1.0);
}

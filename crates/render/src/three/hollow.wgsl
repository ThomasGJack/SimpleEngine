/// Relief creusé : la hauteur est dans l'alpha de l'image de surface. À `false`, ce code
/// disparaît du shader.
override RELIEF: bool = false;

// Où le regard touche le fond. Le maillage est le haut du relief : tout se creuse dessous.
struct Hollow {
    // Décalage du point vu, en pixels d'écran le long de x et de y : la surface étant plate à
    // cette échelle, il vaut pour toutes les images de la matière, quelle que soit leur pose.
    shift: vec2<f32>,
    // Part du soleil qui atteint ce point.
    sun: f32,
};

fn no_hollow() -> Hollow {
    return Hollow(vec2<f32>(0.0), 1.0);
}

// Image `map` de la matière, lue au fond du relief.
fn read_map(image: texture_2d<f32>, in: DetailOut, map: u32, hollow: Hollow) -> vec4<f32> {
    let uv = place_uv(in, map);
    if RELIEF {
        // Dérivées de la surface : au bord d'une brique, celles du point décalé sautent.
        let dx = dpdx(uv);
        let dy = dpdy(uv);
        return textureSampleGrad(image, base_sampler, uv + dx * hollow.shift.x + dy * hollow.shift.y, dx, dy);
    }
    return textureSample(image, base_sampler, uv);
}

// Profondeur du relief (0 en haut, 1 au fond).
fn relief_depth(uv: vec2<f32>, level: f32) -> f32 {
    return 1.0 - textureSampleLevel(surface_texture, base_sampler, uv, level).a;
}

// Combien de pixels d'écran, le long de x et de y, font le déplacement `d` sur la surface.
fn relief_pixels(d: vec3<f32>, px: vec3<f32>, py: vec3<f32>) -> vec2<f32> {
    let xx = dot(px, px);
    let xy = dot(px, py);
    let yy = dot(py, py);
    let along = vec2<f32>(dot(d, px), dot(d, py));
    return vec2<f32>(yy * along.x - xy * along.y, xx * along.y - xy * along.x) / max(xx * yy - xy * xy, 1e-30);
}

// Descend le long du regard jusqu'au relief, puis remonte vers le soleil.
// Appelé en flot de contrôle uniforme (dérivées).
fn relief_hollow(in: DetailOut, front: bool) -> Hollow {
    var out = no_hollow();
    if !RELIEF {
        return out;
    }
    let px = dpdx(in.world_pos);
    let py = dpdy(in.world_pos);
    let uv = place_uv(in, 2u);
    let ux = dpdx(uv);
    let uy = dpdy(uv);
    let most = abs(lights.sun_color.w);
    if most < 1.0 || scene.camera_pos.w > 0.5 || !front {
        return out;
    }
    let ground = length(cross(px, py));
    let image = abs(ux.x * uy.y - ux.y * uy.x);
    if ground < 1e-20 || image < 1e-20 {
        return out;
    }
    // Profondeur en mètres : le relief garde ses proportions quand l'objet ou l'image grandit.
    let deep = material.emissive.w * sqrt(ground / image);
    // La même en pixels, vue de face : sous un pixel, elle ne se voit plus.
    let tall = deep / min(length(px), length(py));
    if tall < 0.5 {
        return out;
    }
    let size = vec2<f32>(textureDimensions(surface_texture));
    let level = max(0.5 * log2(image * size.x * size.y), 0.0);
    let n = normalize(in.normal);
    let v = normalize(scene.camera_pos.xyz - in.world_pos);
    let up = max(dot(n, v), 0.05);
    let view = relief_pixels((n * dot(n, v) - v) * (deep / up), px, py);
    let reach = length(view);
    let path = ux * view.x + uy * view.y;

    var low = relief_depth(uv, level);
    var t = low;
    if reach > 0.5 {
        // Un pas par pixel parcouru suffit : plus fin, rien ne se verrait.
        let steps = clamp(ceil(reach), 4.0, most);
        var before = 0.0;
        var gap = low;
        t = 1.0;
        for (var i = 1.0; i <= steps; i += 1.0) {
            let at = i / steps;
            let here = relief_depth(uv + path * at, level) - at;
            if here <= 0.0 {
                // Entre les deux derniers points : fausse position, trois fois.
                var after = at;
                var under = here;
                for (var k = 0; k < 3; k++) {
                    t = before + (after - before) * gap / max(gap - under, 1e-6);
                    let found = relief_depth(uv + path * t, level) - t;
                    if found > 0.0 {
                        before = t;
                        gap = found;
                    } else {
                        after = t;
                        under = found;
                    }
                }
                t = before + (after - before) * gap / max(gap - under, 1e-6);
                break;
            }
            before = at;
            gap = here;
        }
        out.shift = view * t;
    }

    let l = normalize(-scene.light_dir.xyz);
    let rise = dot(n, l);
    if lights.sun_color.w > 0.0 && rise > 0.0 && t > 0.0 && lights.sun_dir.w > 0.5 {
        // Vers le soleil, du fond jusqu'au ras du maillage.
        let start = uv + path * t;
        let sun = relief_pixels((l - n * rise) * (deep * t / max(rise, 0.05)), px, py);
        let to_sun = ux * sun.x + uy * sun.y;
        let steps = clamp(ceil(length(sun)), 1.0, most * 0.5);
        var covered = 0.0;
        for (var i = 1.0; i < steps + 0.5; i += 1.0) {
            // Milieu de chaque pas : le départ et l'arrivée ne se font pas d'ombre.
            let s = (i - 0.5) / steps;
            let above = t * (1.0 - s) - relief_depth(start + to_sun * s, level);
            // Bord adouci sur un pixel, plus la largeur du soleil (un quart de degré).
            covered = max(covered, above / (1.0 / tall + 0.0093 * t * s / max(rise, 0.05)));
        }
        out.sun = 1.0 - clamp(covered, 0.0, 1.0);
    }
    return out;
}

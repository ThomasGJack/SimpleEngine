// Phase 123 — lumières de la scène reçues par un point d'un milieu (fumée, particules).
// Précédé des structures `PointLightRaw` et `Lights` de pbr.wgsl ; `lights`, `shadow_map`,
// `point_shadow_map` et `shadow_sampler` sont déclarés par l'appelant. Suit falloff.wgsl.

// Part du soleil qui atteint `p` (une lecture filtrée de la cascade du point).
fn medium_sun(p: vec3<f32>) -> f32 {
    if lights.sun_dir.w < 0.5 {
        return 1.0;
    }
    let count = i32(lights.main_cam_pos.w);
    let dist = dot(p - lights.main_cam_pos.xyz, lights.main_cam_fwd.xyz);
    for (var i = 0; i < count; i++) {
        if dist >= lights.cascade_far[i] {
            continue;
        }
        let q = lights.cascade_vp[i] * vec4<f32>(p, 1.0);
        let ndc = q.xyz / q.w;
        let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
        if any(uv < vec2<f32>(0.0)) || any(uv > vec2<f32>(1.0)) || ndc.z > 1.0 {
            return 1.0;
        }
        return textureSampleCompareLevel(shadow_map, shadow_sampler, sun_map_uv(uv, i), i, ndc.z - 0.0005);
    }
    return 1.0;
}

fn medium_point_shadow(slot: i32, light_pos: vec3<f32>, p: vec3<f32>) -> f32 {
    let d = p - light_pos;
    let a = abs(d);
    var face = 0;
    if a.x >= a.y && a.x >= a.z {
        face = select(1, 0, d.x > 0.0);
    } else if a.y >= a.z {
        face = select(3, 2, d.y > 0.0);
    } else {
        face = select(5, 4, d.z > 0.0);
    }
    let layer = slot * 6 + face;
    let q = lights.point_vp[layer] * vec4<f32>(p, 1.0);
    let ndc = q.xyz / q.w;
    let uv = vec2<f32>(ndc.x * 0.5 + 0.5, 0.5 - ndc.y * 0.5);
    let edge = vec2<f32>(0.5 * lights.shadow.w);
    let at = clamp(uv, edge, 1.0 - edge);
    return textureSampleCompareLevel(point_shadow_map, shadow_sampler, at, layer, ndc.z - 0.0005);
}

// Éclairement (perpendiculaire aux rayons) d'une lumière ponctuelle au point `p`.
fn medium_point(i: i32, p: vec3<f32>) -> vec3<f32> {
    let light = lights.points[i];
    let to = light.pos_range.xyz - p;
    let d2 = dot(to, to);
    let range = light.pos_range.w;
    if d2 >= range * range {
        return vec3<f32>(0.0);
    }
    var visible = 1.0;
    if light.color_shadow.w >= 0.0 {
        visible = medium_point_shadow(i32(light.color_shadow.w), light.pos_range.xyz, p);
    }
    return light.color_shadow.rgb * light_falloff(d2, range) * visible;
}

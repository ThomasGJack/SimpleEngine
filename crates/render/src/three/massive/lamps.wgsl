// Lampes de la scène reçues par une plante ou un décor massif, surface mate. Mêmes lumières,
// mêmes grappes et mêmes cartes d'ombre que les objets ; les lampes ombrées par rayons
// éclairent ici sans ombre.

@group(0) @binding(2) var shadow_sampler: sampler_comparison;
@group(0) @binding(6) var<uniform> lights: Lights;
// Déclarée pour `lights.wgsl` ; jamais lue ici.
@group(0) @binding(7) var shadow_map: texture_depth_2d_array;
@group(0) @binding(8) var point_shadow_map: texture_depth_2d_array;

// Éclairement d'une face de normale `n`, dont la part `through` traverse depuis l'autre côté.
fn lamp_through(shape: u32, pos_range: vec4<f32>, p: vec3<f32>, n: vec3<f32>, through: f32) -> f32 {
    var e = lamp_irradiance(shape, pos_range, p, n);
    if through > 0.0 {
        e += through * lamp_irradiance(shape, pos_range, p, -n);
    }
    return e;
}

// Éclairement du point `p` par toutes les lampes. `frag` : pixel dessiné.
fn lamps_received(frag: vec2<f32>, p: vec3<f32>, n: vec3<f32>, through: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    let clustered = (myriade.grid.w & 1u) != 0u;
    let cluster = select(-1, myriade_cluster(frag, p), clustered);
    if cluster >= 0 {
        let head = MYRIADE_LIGHT_WORDS + u32(cluster) * 2u;
        let start = myriade_data[head];
        let count = myriade_data[head + 1u];
        for (var k = 0u; k < count; k++) {
            let light = myriade_light(myriade_data[start + k]);
            let shape = u32(light.color_shadow.w + 0.5) >> 1u;
            sum += light.color_shadow.rgb * lamp_through(shape, light.pos_range, p, n, through);
        }
    }
    let count = i32(lights.shadow.z);
    for (var i = 0; i < count; i++) {
        let light = lights.points[i];
        let mapped = light.color_shadow.w >= 0.0;
        // Sans carte d'ombre, elle est déjà dans la grappe.
        if clustered && !mapped {
            continue;
        }
        let e = lamp_through(u32(light.shape.x + 0.5), light.pos_range, p, n, through);
        if e <= 0.0 {
            continue;
        }
        var visible = 1.0;
        if mapped {
            let lifted = p + n * 0.03 * max(distance(p, light.pos_range.xyz), 1.0);
            visible = medium_point_shadow(i32(light.color_shadow.w), light.pos_range.xyz, lifted);
        }
        sum += light.color_shadow.rgb * (e * visible);
    }
    return sum;
}

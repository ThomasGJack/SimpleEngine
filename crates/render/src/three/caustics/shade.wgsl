// Phase 212 — part d'une lumière qui passe tout droit à travers l'eau et les cuves jusqu'en `p` : 0 là
// où des photons l'apportent, 1 sans eau. Demande `water_row(i) -> vec4<f32>` : carré d'où partent les
// photons (centre x et z, demi-côté) et nombre d'étendues ; puis, pour chacune, centre de la surface et
// 1 si c'est une cuve, taille.
fn water_lets(p: vec3<f32>, dir: vec3<f32>, reach: f32) -> f32 {
    let area = water_row(0u);
    var left = 1.0;
    for (var i = 0u; i < u32(area.w); i++) {
        let center = water_row(1u + 2u * i);
        let size = water_row(2u + 2u * i).xyz;
        if center.w > 0.5 {
            let half = size * 0.5;
            let from_middle = p - (center.xyz - vec3<f32>(0.0, half.y, 0.0));
            let slope = 1.0 / select(dir, vec3<f32>(1e-9), abs(dir) < vec3<f32>(1e-9));
            let a = (-half - from_middle) * slope;
            let b = (half - from_middle) * slope;
            let near = min(a, b);
            let far = max(a, b);
            let enters = max(near.x, max(near.y, near.z));
            let leaves = min(far.x, min(far.y, far.z));
            if enters < leaves && leaves > 1e-4 && enters < reach {
                return 0.0;
            }
            continue;
        }
        let t = (center.y - p.y) / select(dir.y, 1e-9, abs(dir.y) < 1e-9);
        let at = p.xz + dir.xz * t;
        if t > 0.0 && t < reach && all(abs(at - center.xz) <= size.xz * 0.5) && p.y > center.y - size.y - 0.5 {
            let d = abs(at - area.xy) / area.z;
            left *= smoothstep(0.75, 1.0, max(d.x, d.y));
        }
    }
    return left;
}

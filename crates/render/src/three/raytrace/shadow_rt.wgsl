// Phase 24 : ombre du soleil par requête de rayon (TLAS de la scène, groupe 0 :
// liaison 12 pour le décor immobile, 31 pour ce qui bouge).
// Phase 104 : ombres douces — rayons tirés dans le cône du disque solaire (liaison 30 :
// x = tangente du demi-angle, y = rayons par pixel, z = numéro d'image), le TAA et le
// temps lissent la pénombre.
@group(0) @binding(12) var tlas: acceleration_structure;
@group(0) @binding(31) var tlas_moving: acceleration_structure;
@group(0) @binding(30) var<uniform> rt_shadow_params: vec4<f32>;

// Un rayon d'ombre : 1 si la lumière passe (fonction à part : la requête de rayon reste
// hors de la boucle, ce que certains pilotes exigent).
fn rt_shadow_ray(origin: vec3<f32>, d: vec3<f32>) -> f32 {
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, tlas, RayDesc(4u, 0xFFu, 0.001, 2000.0, origin, d));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return 0.0;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(4u, 0xFFu, 0.001, 2000.0, origin, d));
    rayQueryProceed(&moving);
    let hit = rayQueryGetCommittedIntersection(&moving);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

fn rt_shadow(p: vec3<f32>, n_dot_l: f32, pixel: vec2<f32>) -> f32 {
    let dir = -normalize(scene.light_dir.xyz);
    // Départ décollé de la surface (plus sur les faces rasantes) : pas d'auto-ombrage.
    let origin = p + dir * (0.02 + 0.08 * (1.0 - clamp(n_dot_l, 0.0, 1.0)));
    let cone = rt_shadow_params.x;
    let count = max(u32(rt_shadow_params.y), 1u);
    let t = select(vec3<f32>(1.0, 0.0, 0.0), vec3<f32>(0.0, 1.0, 0.0), abs(dir.x) > 0.9);
    let b1 = normalize(cross(dir, t));
    let b2 = cross(dir, b1);
    // Bruit entrelacé par pixel, tourné à chaque image (golden ratio).
    let noise = fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
    let spin = fract(noise + rt_shadow_params.z * 0.618034);
    // Départs répartis dans la surface vue par le pixel : d'un seul point par pixel, l'ombre d'un
    // objet plus fin que lui (poteau, câble) sortait en tirets. Bornés pour les vues rasantes.
    let dx = dpdx(p);
    let dy = dpdy(p);
    let across = dx * min(1.0, 0.5 / max(length(dx), 1e-6));
    let along = dy * min(1.0, 0.5 / max(length(dy), 1e-6));
    var lit = 0.0;
    for (var i = 0u; i < count; i++) {
        // Suite R2 : bien répartie quel que soit le nombre de rayons, décalée à chaque image.
        let s = fract(vec2<f32>(noise, fract(noise * 7.13)) + (f32(i) + rt_shadow_params.z * f32(count)) * vec2<f32>(0.7548777, 0.5698403)) - 0.5;
        let start = origin + across * s.x + along * s.y;
        var d = dir;
        if cone > 0.0 {
            // Disque de Vogel : échantillons bien répartis dans le cône.
            let k = (f32(i) + 0.5) / f32(count);
            let r = sqrt(fract(k + noise * 0.37)) * cone;
            let a = 6.2831853 * fract(f32(i) * 0.618034 + spin);
            d = normalize(dir + (b1 * cos(a) + b2 * sin(a)) * r);
        }
        lit += rt_shadow_ray(start, d);
    }
    return lit / f32(count);
}

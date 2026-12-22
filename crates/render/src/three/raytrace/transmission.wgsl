// Phase 121 : part de chaque couleur laissée par les objets transparents entre un point et une
// lampe : le verre teinte la lumière. Demande `mask_blocked(origin, dir, t_max, mask) -> bool`,
// `tlas`, `tlas_moving` et `materials`.
fn light_through(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    if !mask_blocked(origin, dir, t_max, 0x02u) {
        return vec3<f32>(1.0);
    }
    var through = vec3<f32>(1.0);
    // 2 = toutes les faces sont proposées une à une, sans en retenir aucune.
    var rq: ray_query;
    rayQueryInitialize(&rq, tlas, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && rayQueryProceed(&rq); i++) {
        through *= materials[rayQueryGetCandidateIntersection(&rq).instance_custom_data].through;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && rayQueryProceed(&moving); i++) {
        through *= materials[rayQueryGetCandidateIntersection(&moving).instance_custom_data].through;
    }
    return through;
}

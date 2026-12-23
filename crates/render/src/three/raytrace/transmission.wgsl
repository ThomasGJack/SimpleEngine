// Phase 121 : part de chaque couleur laissée par les objets transparents entre un point et une
// lampe : le verre teinte la lumière. Demande `mask_blocked(origin, dir, t_max, mask) -> bool`,
// `tlas`, `tlas_moving` et `materials`.
//
// Ici, un objet transparent est déjà connu sur le chemin. Le parcours s'arrête quand il ne reste
// plus un millième de la lumière.
fn light_filtered(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    var through = vec3<f32>(1.0);
    // 2 = toutes les faces sont proposées une à une, sans en retenir aucune.
    var rq: ray_query;
    rayQueryInitialize(&rq, tlas, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&rq); i++) {
        through *= materials[rayQueryGetCandidateIntersection(&rq).instance_custom_data].through;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&moving); i++) {
        through *= materials[rayQueryGetCandidateIntersection(&moving).instance_custom_data].through;
    }
    return through;
}

// Comme `mask_blocked` pour les objets opaques puis `light_filtered`, en un seul parcours quand
// rien ne gêne, le cas de presque toute surface au soleil : opaques et transparents sont cherchés
// ensemble, et le premier obstacle trouvé dit s'il arrête tout.
fn light_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    var any: ray_query;
    // 1 opaque | 4 arrêt au premier obstacle.
    rayQueryInitialize(&any, tlas, RayDesc(5u, 0x03u, 0.001, t_max, origin, dir));
    rayQueryProceed(&any);
    let hit = rayQueryGetCommittedIntersection(&any);
    var found = hit.kind != RAY_QUERY_INTERSECTION_NONE;
    if found && all(materials[hit.instance_custom_data].through <= vec3<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    if !found {
        var moving: ray_query;
        rayQueryInitialize(&moving, tlas_moving, RayDesc(5u, 0x03u, 0.001, t_max, origin, dir));
        rayQueryProceed(&moving);
        let other = rayQueryGetCommittedIntersection(&moving);
        found = other.kind != RAY_QUERY_INTERSECTION_NONE;
        if found && all(materials[other.instance_custom_data].through <= vec3<f32>(0.0)) {
            return vec3<f32>(0.0);
        }
    }
    if !found {
        return vec3<f32>(1.0);
    }
    if mask_blocked(origin, dir, t_max, 0x01u) {
        return vec3<f32>(0.0);
    }
    return light_filtered(origin, dir, t_max);
}

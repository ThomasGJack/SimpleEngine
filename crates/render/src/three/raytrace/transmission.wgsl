// Phase 121 : part de chaque couleur laissée par les objets transparents entre un point et une
// lampe : le verre teinte la lumière. Demande `mask_blocked(origin, dir, t_max, mask) -> bool`,
// `tlas`, `tlas_moving` et `materials`.

// Rang du matériau touché : les maillages opaques d'un modèle partagent une instance.
fn material_of(hit: RayIntersection) -> u32 {
    return hit.instance_custom_data + hit.geometry_index;
}

//
// Ici, un objet transparent est déjà connu sur le chemin. Le parcours s'arrête quand il ne reste
// plus un millième de la lumière.
fn light_filtered(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    var through = vec3<f32>(1.0);
    // 2 = toutes les faces sont proposées une à une, sans en retenir aucune.
    var rq: ray_query;
    rayQueryInitialize(&rq, tlas, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&rq); i++) {
        through *= materials[material_of(rayQueryGetCandidateIntersection(&rq))].through;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(2u, 0x02u, 0.001, t_max, origin, dir));
    for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&moving); i++) {
        through *= materials[material_of(rayQueryGetCandidateIntersection(&moving))].through;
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
    if found && all(materials[material_of(hit)].through <= vec3<f32>(0.0)) {
        return vec3<f32>(0.0);
    }
    if !found {
        var moving: ray_query;
        rayQueryInitialize(&moving, tlas_moving, RayDesc(5u, 0x03u, 0.001, t_max, origin, dir));
        rayQueryProceed(&moving);
        let other = rayQueryGetCommittedIntersection(&moving);
        found = other.kind != RAY_QUERY_INTERSECTION_NONE;
        if found && all(materials[material_of(other)].through <= vec3<f32>(0.0)) {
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

// Une lampe posée dans son ampoule, un globe ou un phare fermé : sa lumière en sort. Au-delà de cette
// distance (m), l'objet qui l'entoure est une pièce ou un meuble, et il l'arrête.
const LAMP_CASE: f32 = 0.3;

// Comme `light_past` jusqu'à une lampe, sans l'objet fermé qui la contient : vu d'elle, il montre
// d'abord l'envers d'une face. Même règle que les cartes d'ombre, qui ne dessinent pas l'envers.
fn lamp_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    let light = light_past(origin, dir, t_max);
    if any(light > vec3<f32>(0.0)) {
        return light;
    }
    let lamp = origin + dir * t_max;
    let reach = min(LAMP_CASE, t_max);
    // 1 opaque.
    var still: ray_query;
    rayQueryInitialize(&still, tlas, RayDesc(1u, 0x01u, 0.0, reach, lamp, -dir));
    rayQueryProceed(&still);
    var hit = rayQueryGetCommittedIntersection(&still);
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(1u, 0x01u, 0.0, reach, lamp, -dir));
    rayQueryProceed(&moving);
    let other = rayQueryGetCommittedIntersection(&moving);
    let none = hit.kind == RAY_QUERY_INTERSECTION_NONE;
    if other.kind != RAY_QUERY_INTERSECTION_NONE && (none || other.t < hit.t) {
        hit = other;
    }
    if hit.kind == RAY_QUERY_INTERSECTION_NONE || hit.front_face {
        return light;
    }
    return light_past(origin, dir, max(t_max - hit.t * 1.001 - 1e-3, 0.002));
}

// ESSAI : l'objet qui contient la lampe d'abord, puis un seul long trajet.
fn lamp_past_avant(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    let lamp = origin + dir * t_max;
    let reach = min(LAMP_CASE, t_max);
    var still: ray_query;
    rayQueryInitialize(&still, tlas, RayDesc(1u, 0x01u, 0.0, reach, lamp, -dir));
    rayQueryProceed(&still);
    var hit = rayQueryGetCommittedIntersection(&still);
    var moving: ray_query;
    rayQueryInitialize(&moving, tlas_moving, RayDesc(1u, 0x01u, 0.0, reach, lamp, -dir));
    rayQueryProceed(&moving);
    let other = rayQueryGetCommittedIntersection(&moving);
    let none = hit.kind == RAY_QUERY_INTERSECTION_NONE;
    if other.kind != RAY_QUERY_INTERSECTION_NONE && (none || other.t < hit.t) {
        hit = other;
    }
    if hit.kind == RAY_QUERY_INTERSECTION_NONE || hit.front_face {
        return light_past(origin, dir, t_max);
    }
    return light_past(origin, dir, max(t_max - hit.t * 1.001 - 1e-3, 0.002));
}

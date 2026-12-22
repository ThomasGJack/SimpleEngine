// Phase 70 — Lueur : rayons par RT matériel (TLAS de la phase 24), triangles exacts.
// Deux TLAS : le décor immobile et ce qui bouge ; le point touché est le plus proche des deux.

@group(0) @binding(18) var lueur_tlas: acceleration_structure;
@group(0) @binding(19) var lueur_tlas_moving: acceleration_structure;

fn lueur_trace(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(0u, 0xFFu, 0.001, max_t, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    let found = hit.kind != RAY_QUERY_INTERSECTION_NONE;
    let reach = select(max_t, hit.t, found);
    var moving: ray_query;
    rayQueryInitialize(&moving, lueur_tlas_moving, RayDesc(0u, 0xFFu, 0.001, max(reach, 0.002), origin, dir));
    rayQueryProceed(&moving);
    let near = rayQueryGetCommittedIntersection(&moving);
    if near.kind != RAY_QUERY_INTERSECTION_NONE && near.t < reach {
        return near.t;
    }
    return select(-1.0, hit.t, found);
}

fn lueur_shadow(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(4u, 0xFFu, 0.001, max(max_t, 0.002), origin, dir));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return 0.0;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, lueur_tlas_moving, RayDesc(4u, 0xFFu, 0.001, max(max_t, 0.002), origin, dir));
    rayQueryProceed(&moving);
    let hit = rayQueryGetCommittedIntersection(&moving);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

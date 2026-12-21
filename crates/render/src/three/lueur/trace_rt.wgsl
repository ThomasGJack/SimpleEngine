// Phase 70 — Lueur : rayons par RT matériel (TLAS de la phase 24), triangles exacts.

@group(0) @binding(18) var lueur_tlas: acceleration_structure;

fn lueur_trace(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(0u, 0xFFu, 0.001, max_t, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        return -1.0;
    }
    return hit.t;
}

fn lueur_shadow(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(4u, 0xFFu, 0.001, max(max_t, 0.002), origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

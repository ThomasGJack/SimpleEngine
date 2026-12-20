// Phase 24 : ombre du soleil par requête de rayon (TLAS de la scène, groupe 0, liaison 12).
@group(0) @binding(12) var tlas: acceleration_structure;

fn rt_shadow(p: vec3<f32>, n_dot_l: f32) -> f32 {
    let dir = -normalize(scene.light_dir.xyz);
    // Départ décollé de la surface (plus sur les faces rasantes) : pas d'auto-ombrage.
    let origin = p + dir * (0.02 + 0.08 * (1.0 - clamp(n_dot_l, 0.0, 1.0)));
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, tlas, RayDesc(4u, 0xFFu, 0.001, 2000.0, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

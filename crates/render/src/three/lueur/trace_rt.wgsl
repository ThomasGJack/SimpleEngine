// Phase 70 — Lueur : rayons par RT matériel (TLAS de la phase 24), triangles exacts.

@group(0) @binding(18) var lueur_tlas: acceleration_structure;
struct HitMaterial {
    color: vec3<f32>,
    metallic: f32,
    emission: vec3<f32>,
    roughness: f32,
};
@group(0) @binding(21) var<storage, read> hit_materials: array<HitMaterial>;

// Où lire le cache monde après un rayon : au point touché exactement (en voxels). Plus loin, le
// voxel serait au cœur d'un mur épais, sans lumière.
const HIT_DEPTH: f32 = 0.0;

// Départ et fin (en voxels) d'un rayon d'ombre entre une surface et une lampe.
const LAMP_RAY_START: f32 = 0.25;
const LAMP_RAY_END: f32 = 0.0;

// L'émission vient de l'objet touché, pas des voxels : un panneau de quelques centimètres garde
// sa taille exacte.
const EMISSION_IN_CACHE: f32 = 0.0;
// Lumière émise par l'objet touché par le dernier rayon.
var<private> hit_emission: vec3<f32>;

fn lueur_trace(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(0u, 0x01u, 0.001, max_t, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        hit_emission = vec3<f32>(0.0);
        return -1.0;
    }
    hit_emission = hit_materials[hit.instance_custom_data].emission;
    return hit.t;
}

// Comme `lueur_trace`, mais −2 si le rayon touche l'envers d'un triangle : le départ est dans la
// matière (mur plus mince qu'un voxel), ce qu'il voit ne dit rien de la face éclairée.
fn lueur_trace_outside(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(0u, 0x01u, 0.001, max_t, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    if hit.kind == RAY_QUERY_INTERSECTION_NONE {
        hit_emission = vec3<f32>(0.0);
        return -1.0;
    }
    hit_emission = hit_materials[hit.instance_custom_data].emission;
    return select(-2.0, hit.t, hit.front_face);
}

fn lueur_shadow(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(4u, 0x01u, 0.001, max(max_t, 0.002), origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

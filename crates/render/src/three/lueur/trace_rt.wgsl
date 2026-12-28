// Phase 70 — Lueur : rayons par RT matériel (TLAS de la phase 24), triangles exacts.
// Deux TLAS : le décor immobile et ce qui bouge ; le point touché est le plus proche des deux.

@group(0) @binding(18) var lueur_tlas: acceleration_structure;
struct HitMaterial {
    color: vec3<f32>,
    metallic: f32,
    emission: vec3<f32>,
    roughness: f32,
    // Part de lumière laissée par chaque face (transparents).
    through: vec3<f32>,
};
@group(0) @binding(21) var<storage, read> hit_materials: array<HitMaterial>;

// Où lire le cache monde après un rayon : juste devant le point touché (en voxels). Plus loin, le
// voxel serait au cœur d'un mur épais, sans lumière. Pile dessus, un sol ou un mur aux cotes rondes
// tombe entre deux voxels, et l'arrondi de la carte graphique choisirait lequel répond.
const HIT_DEPTH: f32 = -0.05;

// Départ et fin (en voxels) d'un rayon d'ombre entre une surface et une lampe.
const LAMP_RAY_START: f32 = 0.25;
const LAMP_RAY_END: f32 = 0.0;

// L'émission vient de l'objet touché, pas des voxels : un panneau de quelques centimètres garde
// sa taille exacte.
const EMISSION_IN_CACHE: f32 = 0.0;
// Lumière émise par l'objet touché par le dernier rayon.
var<private> hit_emission: vec3<f32>;
// Ce rayon a touché l'endroit d'un triangle.
var<private> hit_front: bool;
@group(0) @binding(22) var lueur_tlas_moving: acceleration_structure;

fn lueur_trace(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(0u, 0x01u, 0.001, max_t, origin, dir));
    rayQueryProceed(&rq);
    let hit = rayQueryGetCommittedIntersection(&rq);
    let found = hit.kind != RAY_QUERY_INTERSECTION_NONE;
    let reach = select(max_t, hit.t, found);
    var moving: ray_query;
    rayQueryInitialize(&moving, lueur_tlas_moving, RayDesc(0u, 0x01u, 0.001, max(reach, 0.002), origin, dir));
    rayQueryProceed(&moving);
    let near = rayQueryGetCommittedIntersection(&moving);
    if near.kind != RAY_QUERY_INTERSECTION_NONE && near.t < reach {
        hit_emission = hit_materials[near.instance_custom_data + near.geometry_index].emission;
        hit_front = near.front_face;
        return near.t;
    }
    if !found {
        hit_emission = vec3<f32>(0.0);
        return -1.0;
    }
    hit_emission = hit_materials[hit.instance_custom_data + hit.geometry_index].emission;
    hit_front = hit.front_face;
    return hit.t;
}

// Comme `lueur_trace`, mais −2 si le rayon touche l'envers d'un triangle : le départ est dans la
// matière (mur plus mince qu'un voxel), ce qu'il voit ne dit rien de la face éclairée.
fn lueur_trace_outside(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    let t = lueur_trace(origin, dir, max_t, steps);
    return select(t, -2.0, t >= 0.0 && !hit_front);
}

fn lueur_shadow(origin: vec3<f32>, dir: vec3<f32>, max_t: f32, steps: i32) -> f32 {
    var rq: ray_query;
    // 4 = s'arrêter au premier obstacle trouvé.
    rayQueryInitialize(&rq, lueur_tlas, RayDesc(4u, 0x01u, 0.001, max(max_t, 0.002), origin, dir));
    rayQueryProceed(&rq);
    if rayQueryGetCommittedIntersection(&rq).kind != RAY_QUERY_INTERSECTION_NONE {
        return 0.0;
    }
    var moving: ray_query;
    rayQueryInitialize(&moving, lueur_tlas_moving, RayDesc(4u, 0x01u, 0.001, max(max_t, 0.002), origin, dir));
    rayQueryProceed(&moving);
    let hit = rayQueryGetCommittedIntersection(&moving);
    return select(1.0, 0.0, hit.kind != RAY_QUERY_INTERSECTION_NONE);
}

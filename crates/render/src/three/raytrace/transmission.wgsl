// Rang du matériau touché : les maillages opaques d'un modèle partagent une instance.
fn material_of(hit: RayIntersection) -> u32 {
    return hit.instance_custom_data + hit.geometry_index;
}

// Phase 121 : part de chaque couleur laissée par les objets transparents entre un point et une
// lampe : le verre teinte la lumière. Demande `meets_moving(origin, dir, t_max) -> bool` (le rayon peut
// toucher `tlas_moving`), `tlas`, `tlas_moving` et `materials`.
// Demande aussi `still_clear() -> bool` (le décor immobile laisse passer ce rayon, c'est déjà connu) et
// `mover_stops()`, appelée quand ce qui bouge arrête le rayon.
// Demande aussi `let_by(i) -> vec3<f32>`, part laissée par chaque face du matériau `i` vue droit devant.
//
// Part de chaque couleur laissée par la face touchée. `through` compte le reflet d'une face vue droit
// devant ; en biais, le verre plat renvoie plus et laisse moins (Fresnel). Lot 33 : `flags`, écrit par
// `MeshData::flat_glass`, dit comment ses faces sont tournées.
fn face_lets(hit: RayIntersection, origin: vec3<f32>, dir: vec3<f32>) -> vec3<f32> {
    let i = material_of(hit);
    let through = let_by(i);
    let flags = materials[i].flags;
    if (flags & 12u) == 0u {
        return through;
    }
    let to_object = hit.world_to_object;
    // Normale dans l'objet : écrite dans `flags`, ou celle du cube au point touché.
    var n = unpack_flat(flags >> 12u);
    if (flags & 8u) != 0u {
        let at = abs(to_object * vec4<f32>(origin + dir * hit.t, 1.0));
        n = select(vec3<f32>(0.0), vec3<f32>(1.0), at >= vec3<f32>(max(at.x, max(at.y, at.z))));
    }
    let turned = n * mat3x3<f32>(to_object[0], to_object[1], to_object[2]);
    let c = min(abs(dot(turned, dir)) / max(length(turned), 1e-20), 1.0);
    let ior = 1.0 + f32((flags >> 4u) & 255u) / 128.0;
    let inside = sqrt(max(1.0 - (1.0 - c * c) / (ior * ior), 0.0));
    let s = (c - ior * inside) / (c + ior * inside);
    let p = (ior * c - inside) / (ior * c + inside);
    let r = (ior - 1.0) / (ior + 1.0);
    return through * (1.0 - 0.5 * (s * s + p * p)) / (1.0 - r * r);
}

// Direction rangée en deux fois 10 bits (octaèdre).
fn unpack_flat(bits: u32) -> vec3<f32> {
    let e = vec2<f32>(f32(bits & 1023u), f32((bits >> 10u) & 1023u)) / 511.0 - 1.0;
    let n = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    let back = max(-n.z, 0.0);
    return vec3<f32>(n.xy - select(vec2<f32>(-back), vec2<f32>(back), n.xy >= vec2<f32>(0.0)), n.z);
}

// Lumière qui passe d'un point à un autre, couleur par couleur. Trois recherches au plus, chacune dans
// le décor immobile puis dans ce qui bouge : opaques et transparents ensemble, et le premier obstacle
// trouvé dit s'il arrête tout, le cas de presque toute surface au soleil ; sinon les opaques seuls ;
// enfin chaque face transparente, jusqu'à ce qu'il ne reste plus un millième de la lumière.
// Les feuilles découpées à leur forme (masque 8, `cutout.rs`) comptent parmi les opaques.
// Une seule requête dans une boucle : le compilateur recopie chaque recherche écrite à part, et la
// taille du programme ralentit tous les rayons.
fn light_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    // Drapeaux et masque de chaque recherche : 1 opaque, 2 faces proposées une à une, 4 arrêt au
    // premier obstacle.
    var asked = array<vec2<u32>, 3>(vec2<u32>(5u, 0x0Bu), vec2<u32>(5u, 0x09u), vec2<u32>(2u, 0x02u));
    let moves = meets_moving(origin, dir, t_max);
    var through = vec3<f32>(1.0);
    var rq: ray_query;
    var turn = 0u;
    if still_clear() {
        if !moves {
            return through;
        }
        turn = 1u;
    }
    while turn < 6u {
        let ask = asked[turn >> 1u];
        if (turn & 1u) == 0u {
            rayQueryInitialize(&rq, tlas, RayDesc(ask.x, ask.y, 0.001, t_max, origin, dir));
        } else {
            rayQueryInitialize(&rq, tlas_moving, RayDesc(ask.x, ask.y, 0.001, t_max, origin, dir));
        }
        for (var i = 0u; i < 32u && any(through > vec3<f32>(0.001)) && rayQueryProceed(&rq); i++) {
            through *= face_lets(rayQueryGetCandidateIntersection(&rq), origin, dir);
        }
        if turn < 4u {
            let hit = rayQueryGetCommittedIntersection(&rq);
            if hit.kind != RAY_QUERY_INTERSECTION_NONE {
                if turn >= 2u || all(let_by(material_of(hit)) <= vec3<f32>(0.0)) {
                    if (turn & 1u) == 1u {
                        mover_stops();
                    }
                    return vec3<f32>(0.0);
                }
                // Un objet transparent : les opaques, puis lui.
                turn = 2u;
                continue;
            }
        }
        turn += select(2u, 1u, moves || (turn & 1u) == 1u);
        if turn == 2u {
            break;
        }
    }
    return through;
}

// Une lampe posée dans son ampoule, un globe ou un phare fermé : sa lumière en sort. Au-delà de cette
// distance (m), l'objet qui l'entoure est une pièce ou un meuble, et il l'arrête.
const LAMP_CASE: f32 = 0.3;

// Distance à fouiller vers une lampe, sans l'objet fermé qui la contient : vu d'elle, il montre
// d'abord l'envers d'une face. Même règle que les cartes d'ombre, qui ne dessinent pas l'envers.
// Il est cherché en premier, sur un trajet très court : presque toute lampe a son globe, et le long
// trajet n'est alors parcouru qu'une fois.
fn lamp_reach(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> f32 {
    let lamp = origin + dir * t_max;
    var near = min(LAMP_CASE, t_max);
    var inside = false;
    var rq: ray_query;
    for (var k = 0u; k < 2u; k++) {
        // 1 opaque.
        if k == 0u {
            rayQueryInitialize(&rq, tlas, RayDesc(1u, 0x01u, 0.0, near, lamp, -dir));
        } else {
            rayQueryInitialize(&rq, tlas_moving, RayDesc(1u, 0x01u, 0.0, near, lamp, -dir));
        }
        rayQueryProceed(&rq);
        let hit = rayQueryGetCommittedIntersection(&rq);
        if hit.kind != RAY_QUERY_INTERSECTION_NONE {
            near = hit.t;
            inside = !hit.front_face;
        }
        if k == 1u || !meets_moving(lamp, -dir, near) {
            break;
        }
    }
    if !inside {
        return t_max;
    }
    return max(t_max - near * 1.001 - 1e-3, 0.002);
}

// Comme `light_past` jusqu'à une lampe, sans l'objet fermé qui la contient.
fn lamp_past(origin: vec3<f32>, dir: vec3<f32>, t_max: f32) -> vec3<f32> {
    return light_past(origin, dir, lamp_reach(origin, dir, t_max));
}

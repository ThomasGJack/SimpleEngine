//! La boîte et la masse qu'un collisionneur garde (Rapier modifié) sont celles de sa forme, à sa
//! place du moment.

#![allow(clippy::unwrap_used)]

use se_physics::rapier3d::prelude::*;

fn wedge(size: Real) -> SharedShape {
    let points = [
        Vector::new(0.0, 0.0, 0.0),
        Vector::new(size, 0.0, 0.1),
        Vector::new(0.2, size, 0.0),
        Vector::new(0.1, 0.3, 1.5 * size),
        Vector::new(size, size, size),
    ];
    SharedShape::convex_hull(&points).unwrap()
}

fn check(co: &Collider, when: &str) {
    let fresh = co.shape().compute_aabb(co.position());
    assert_eq!(co.compute_aabb(), fresh, "{when} : boîte");
    let mut mass = co.shape().mass_properties(1.0);
    mass.set_mass(3.0, true);
    assert_eq!(co.mass_properties(), mass, "{when} : masse");
}

#[test]
fn a_kept_box_and_mass_follow_the_shape_and_its_place() {
    let mut world = PhysicsWorld::new();
    let shape = wedge(0.8);
    let unit = shape.mass_properties(1.0);
    let floor = ColliderBuilder::cuboid(20.0, 0.5, 20.0).translation(Vector::new(0.0, -0.5, 0.0));
    world.insert_collider(floor, None);
    let mut parts = Vec::new();
    for i in 0..6 {
        let body = RigidBodyBuilder::dynamic()
            .translation(Vector::new(
                0.3 * Real::from(i),
                1.0 + 0.9 * Real::from(i),
                0.0,
            ))
            .angvel(Vector::new(1.0, 2.0, 0.5))
            .soft_ccd_prediction(0.3);
        let part = ColliderBuilder::new(shape.clone()).mass(3.0);
        // La masse unité donnée d'avance, ou calculée par le collisionneur.
        let part = if i % 2 == 0 {
            part.unit_mass(unit)
        } else {
            part
        };
        parts.push(world.insert(body, part));
    }
    for step in 0..120 {
        world.step();
        for (_, co) in &parts {
            check(&world.colliders[*co], &format!("pas {step}"));
        }
    }
    // Déplacé et changé de forme par le jeu.
    let (body, co) = parts[0];
    world.bodies[body].set_translation(Vector::new(5.0, 3.0, 1.0), true);
    world.colliders[co].set_shape(wedge(0.4));
    check(&world.colliders[co], "autre forme");
    for step in 0..5 {
        world.step();
        check(&world.colliders[co], &format!("autre forme, pas {step}"));
    }
}

/// Une surface qui se déforme (objet mou) garde les normales de la même surface faite d'un coup, même
/// retournée entre-temps et avec un triangle écrasé.
#[test]
fn a_moved_surface_has_the_normals_of_a_new_one() {
    const SIDE: u32 = 6;
    let at = |step: Real| -> Vec<Vector> {
        let mut points: Vec<Vector> = (0..SIDE * SIDE)
            .map(|i| {
                let (x, z) = (Real::from(i % SIDE), Real::from(i / SIDE));
                let height = (x * 1.3 + step).sin() * (z * 0.7 - step).cos();
                Vector::new(x, height, z)
            })
            .collect();
        // Aligné avec ses deux voisins, le premier coin ne laisse plus de normale à son triangle.
        if step > 1.0 {
            points[1].y = 0.0;
            points[0] = (points[1] + points[SIDE as usize]) * 0.5;
        }
        points
    };
    let mut triangles = Vec::new();
    for i in (0..SIDE * (SIDE - 1)).filter(|i| i % SIDE != SIDE - 1) {
        triangles.push([i, i + SIDE, i + 1]);
        triangles.push([i + 1, i + SIDE, i + SIDE + 1]);
    }
    // Sans fusion des sommets, qui les renumérote.
    let flags = TriMeshFlags::ORIENTED;
    let mut moved = TriMesh::with_flags(at(0.0), triangles, flags).unwrap();
    for step in 1..5 {
        if step == 3 {
            moved.reverse();
        }
        let points = at(Real::from(step));
        moved.set_vertices(&points);
        let fresh = TriMesh::with_flags(points, moved.indices().to_vec(), flags).unwrap();
        let (a, b) = (
            moved.pseudo_normals().unwrap(),
            fresh.pseudo_normals().unwrap(),
        );
        if step > 1 {
            assert_eq!(a.vertices_pseudo_normal[0], Vector::ZERO);
        }
        assert_eq!(a.vertices_pseudo_normal, b.vertices_pseudo_normal, "{step}");
        assert_eq!(a.edges_pseudo_normal, b.edges_pseudo_normal, "{step}");
    }
}

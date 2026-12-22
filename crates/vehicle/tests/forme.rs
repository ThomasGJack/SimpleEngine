//! La forme de collision d'un véhicule colle à son modèle 3D : écart mesuré sur la surface, et
//! chocs avant, arrière, côté et toit au centimètre près.

use bevy_ecs::prelude::*;
use glam::{Quat, Vec2, Vec3};
use se_command::EntityId;
use se_ecs::Transform3d;
use se_net::MoveInput;
use se_physics::{
    Collider3d, ColliderShape3d, CollisionLayer, Physics3d, QueryFilter3d, RayQuery3d, nearest_in,
    ray_shape,
};
use se_vehicle::hull::body_triangles;
use se_vehicle::real::RealCarParams;
use se_vehicle::{Vehicle, VehicleHull, VehicleParams, VehicleState, WorldGround, step_hull};

/// Modèles essayés : ceux du moteur, et ceux de `SE_MODELES` (dossier de `.glb`).
fn cars() -> Vec<(String, Vec<u8>, VehicleParams)> {
    let mut out: Vec<_> = ["berline", "citadine", "camion"]
        .into_iter()
        .map(|name| {
            let p = RealCarParams::preset(name).unwrap();
            let glb = se_vehicle::models::real_car_glb(name, &p);
            (name.to_owned(), glb, VehicleParams::RealCar(p))
        })
        .collect();
    let Ok(folder) = std::env::var("SE_MODELES") else {
        return out;
    };
    for file in std::fs::read_dir(folder).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if path.extension().is_some_and(|e| e == "glb") && !name.ends_with("_roue") {
            let p = RealCarParams::preset("berline").unwrap();
            let glb = std::fs::read(&path).unwrap();
            out.push((name, glb, VehicleParams::RealCar(p)));
        }
    }
    out
}

fn hull_of(name: &str, glb: &[u8], params: &VehicleParams) -> (VehicleHull, Vec<[Vec3; 3]>) {
    let body = body_triangles(glb, false).unwrap();
    let low = VehicleHull::of_params(params).span().0;
    (VehicleHull::of_triangles(name, &body, low).unwrap(), body)
}

/// Distance du premier triangle sur un rayon.
fn ray_body(body: &[[Vec3; 3]], from: Vec3, dir: Vec3) -> Option<f32> {
    body.iter()
        .filter_map(|[a, b, c]| {
            let (e1, e2) = (b - a, c - a);
            let p = dir.cross(e2);
            let det = e1.dot(p);
            if det.abs() < 1e-9 {
                return None;
            }
            let t = from - a;
            let u = t.dot(p) / det;
            let q = t.cross(e1);
            let v = dir.dot(q) / det;
            let far = e2.dot(q) / det;
            (u >= 0.0 && v >= 0.0 && u + v <= 1.0 && far > 0.0).then_some(far)
        })
        .reduce(f32::min)
}

/// Écarts (m) entre la forme et la tôle, vus de six côtés : positif, la forme dépasse.
fn gaps(hull: &VehicleHull, body: &[[Vec3; 3]]) -> Vec<(&'static str, Vec<f32>)> {
    let shape = hull.collider().shape;
    let (low, high) = hull.bounds();
    let (middle, half) = ((low + high) * 0.5, (high - low) * 0.5);
    let sides = [
        ("avant", Vec3::Z),
        ("arrière", Vec3::NEG_Z),
        ("gauche", Vec3::X),
        ("droite", Vec3::NEG_X),
        ("toit", Vec3::NEG_Y),
    ];
    sides
        .into_iter()
        .map(|(name, dir)| {
            let (u, v) = (dir.any_orthogonal_vector(), dir);
            let w = v.cross(u);
            let mut out = Vec::new();
            for i in -11..=11 {
                for j in -11..=11 {
                    let on = u * (u.abs().dot(half) * i as f32 / 12.0)
                        + w * (w.abs().dot(half) * j as f32 / 12.0);
                    let from = middle + on - dir * 20.0;
                    let query = RayQuery3d {
                        origin: from,
                        dir,
                        max_distance: 40.0,
                    };
                    let ours = ray_shape(&query, &shape, Vec3::ZERO, Quat::IDENTITY);
                    if let (Some(a), Some(b)) = (ours, ray_body(body, from, dir)) {
                        out.push(b - a);
                    }
                }
            }
            (name, out)
        })
        .collect()
}

#[test]
fn the_shape_hugs_the_model() {
    for (name, glb, params) in cars() {
        let start = std::time::Instant::now();
        let (hull, body) = hull_of(&name, &glb, &params);
        let took = start.elapsed();
        let (low, high) = hull.bounds();
        let mut line = format!(
            "{name} : {} contours en {took:?}, {low:.2} à {high:.2}",
            hull.rings().len()
        );
        for (side, mut gap) in gaps(&hull, &body) {
            gap.sort_by(f32::total_cmp);
            let at = |share: f32| gap[((gap.len() - 1) as f32 * share) as usize] * 100.0;
            line += &format!(
                " | {side} {:.1} / {:.1} / {:.1} cm",
                at(0.05),
                at(0.5),
                at(0.95)
            );
            assert!(at(0.5).abs() < 4.0, "{line}");
        }
        // Le point de tôle le plus loin hors de la forme, au plus court.
        let mut world = World::new();
        world.spawn((Transform3d::default(), hull.collider()));
        let mut physics = Physics3d::default();
        physics.mirror(&mut world);
        let out = body
            .iter()
            .flatten()
            .filter(|p| p.y > low.y)
            .filter_map(|p| {
                let on = nearest_in(physics.rapier(), *p, 1.0, &QueryFilter3d::default())?;
                Some((on.distance(*p), *p))
            })
            .fold((0.0, Vec3::ZERO), |a, b| if b.0 > a.0 { b } else { a });
        line += &format!(" | dépasse de {:.1} cm en {:.2}", out.0 * 100.0, out.1);
        println!("{line}");
        assert!(out.0 < 0.06, "{line}");
        // Les extrémités, là où une voiture touche en premier.
        let ends = body
            .iter()
            .flatten()
            .filter(|p| p.y > low.y)
            .fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(*p), h.max(*p)));
        for (ours, real) in [(low, ends.0), (high, ends.1)] {
            let gap = (ours - real).abs();
            assert!(
                gap.x < 0.03 && gap.z < 0.03,
                "{name} : {ours} pour {real}"
            );
        }
    }
}

/// Voiture lancée contre un bloc : distance entre le bloc et sa tôle la plus proche à l'arrêt.
fn crash(
    hull: &VehicleHull,
    params: &VehicleParams,
    way: Vec2,
    block: (Vec3, Vec3),
) -> (VehicleState, Vec<se_vehicle::damage::Crash>) {
    let mut world = World::new();
    let (at, half) = block;
    world.spawn((
        Transform3d::at(at.as_dvec3()),
        Collider3d {
            layer: CollisionLayer::Building,
            ..Collider3d::new(ColliderShape3d::Box { half_extents: half })
        },
    ));
    let mut physics = Physics3d::default();
    physics.mirror(&mut world);
    world.insert_resource(physics);
    let log = se_vehicle::damage::CrashLog::default();
    let mut state = VehicleState {
        // Le bas de caisse à 25 cm du sol, comme sur ses roues.
        position: Vec3::Y * (0.25 - hull.span().0),
        velocity: Vec3::new(way.x, 0.0, way.y),
        speed: -way.y,
        ..VehicleState::default()
    };
    for _ in 0..12 {
        let ground = WorldGround::new(&world, None).noting(&log);
        state = step_hull(params, hull, &state, MoveInput::default(), &ground, 0.05);
        if std::env::var("SE_VOIR").is_ok() {
            println!(
                "{} v {} yaw {} {}",
                state.position, state.velocity, state.yaw, state.yaw_rate
            );
        }
    }
    (state, log.into_inner())
}

#[test]
fn front_rear_and_side_hits_stop_at_the_metal() {
    for (name, glb, mut params) in cars() {
        // Sans dégâts : la tôle garde sa forme, l'écart se lit directement.
        if let VehicleParams::RealCar(p) = &mut params {
            p.damage_rate = 0.0;
        }
        let (hull, _) = hull_of(&name, &glb, &params);
        let (low, high) = hull.bounds();
        // Mur bas (70 cm) et mince (10 cm) à 1,5 m de la tôle, à 50 km/h.
        let wide = Vec3::new(8.0, 0.35, 0.05);
        let deep = Vec3::new(0.05, 0.35, 8.0);
        for (side, way, center, half) in [
            (
                "avant",
                Vec2::NEG_Y,
                Vec3::new(0.0, 0.35, low.z - 1.55),
                wide,
            ),
            (
                "arrière",
                Vec2::Y,
                Vec3::new(0.0, 0.35, high.z + 1.55),
                wide,
            ),
            (
                "gauche",
                Vec2::NEG_X,
                Vec3::new(low.x - 1.0, 0.35, 0.0),
                deep,
            ),
            ("droite", Vec2::X, Vec3::new(high.x + 1.0, 0.35, 0.0), deep),
        ] {
            let (s, crashes) = crash(&hull, &params, way * 14.0, (center, half));
            let hit = crashes
                .first()
                .unwrap_or_else(|| panic!("{name}, {side} : aucun choc"));
            let face = Vec3::new(way.x, 0.0, way.y);
            let edge = if face.x + face.z < 0.0 { low } else { high };
            let gap = (hit.at - edge).dot(face).abs();
            assert!(
                gap < 0.03,
                "{name}, {side} : touchée à {gap} m de sa tôle ({hit:?})"
            );
            assert!(hit.push.dot(-face) > 0.98, "{name}, {side} : {hit:?}");
            let gone = Vec2::new(s.position.x, s.position.z).dot(way);
            assert!(gone < 1.6, "{name}, {side} : passée au travers ({gone} m)");
        }
        // Un poteau de 10 cm, loin du milieu : la voiture d'avant le laissait entrer.
        let x = high.x - 0.25;
        let post = (Vec3::new(x, 1.0, low.z - 1.0), Vec3::new(0.05, 1.0, 0.05));
        let (_, crashes) = crash(&hull, &params, Vec2::NEG_Y * 14.0, post);
        let hit = crashes.first().unwrap();
        assert!((hit.at.x - x).abs() < 0.08, "{name}, poteau : {hit:?}");
        // Le même le long de la portière : la voiture passe sans le toucher.
        let post = (Vec3::new(high.x + 0.12, 1.0, -3.0), post.1);
        let (_, crashes) = crash(&hull, &params, Vec2::NEG_Y * 14.0, post);
        assert!(crashes.is_empty(), "{name} touche le vide : {crashes:?}");
    }
}

#[test]
fn cars_touch_where_they_are_drawn() {
    for (name, glb, params) in cars() {
        let (hull, _) = hull_of(&name, &glb, &params);
        let (low, high) = hull.bounds();
        let long = high.z - low.z;
        let wide = high.x - low.x;
        let half_turn = std::f32::consts::PI;
        let front = 2.0 * low.z;
        // Place et lacet de la seconde voiture, et si elles se touchent. Nez contre nez et flanc
        // contre flanc : les mêmes hauteurs se font face.
        for (at, yaw, touches) in [
            (Vec3::new(0.0, 0.5, front - 0.03), half_turn, false),
            (Vec3::new(0.0, 0.5, front + 0.03), half_turn, true),
            (Vec3::new(0.0, 0.5, 2.0 * high.z + 0.03), half_turn, false),
            (Vec3::new(0.0, 0.5, 2.0 * high.z - 0.03), half_turn, true),
            (Vec3::new(wide + 0.03, 0.5, 0.0), 0.0, false),
            (Vec3::new(wide - 0.03, 0.5, 0.0), 0.0, true),
            // Coin contre coin : les ailes sont arrondies.
            (
                Vec3::new(wide - 0.02, 0.5, long - 0.02),
                0.0,
                name == "camion",
            ),
        ] {
            if name == "camion" && at.x != 0.0 && at.z != 0.0 {
                continue;
            }
            let mut world = World::new();
            for (id, position, yaw) in [(1, Vec3::new(0.0, 0.5, 0.0), 0.0), (2, at, yaw)] {
                world.spawn((
                    EntityId(id),
                    Vehicle {
                        type_name: String::new(),
                        params: params.clone(),
                        seats: 0,
                    },
                    VehicleState {
                        position,
                        yaw,
                        velocity: (Vec3::new(0.0, 0.5, 0.0) - position).with_y(0.0) * 0.5,
                        ..VehicleState::default()
                    },
                    hull.clone(),
                    Transform3d::default(),
                ));
            }
            se_vehicle::vehicle_collisions(&mut world, 1e-4);
            let hit = !world.resource::<se_vehicle::VehicleHits>().0.is_empty();
            assert_eq!(hit, touches, "{name}, seconde voiture en {at}");
        }
        assert!(low.y < high.y);
    }
}

/// Un objet posé sur le toit s'arrête sur la tôle, pas au-dessus du capot.
#[test]
fn roof_and_hood_are_where_they_look() {
    for (name, glb, params) in cars() {
        let (hull, body) = hull_of(&name, &glb, &params);
        let mut world = World::new();
        world.spawn((Transform3d::default(), hull.collider()));
        let mut physics = Physics3d::default();
        physics.mirror(&mut world);
        let (low, high) = hull.bounds();
        for share in [0.12, 0.5, 0.9] {
            let z = low.z + (high.z - low.z) * share;
            let from = Vec3::new(0.1, 6.0, z);
            let hit = physics.ground_below(from, 10.0, &QueryFilter3d::default());
            let real = 6.0 - ray_body(&body, from, Vec3::NEG_Y).unwrap();
            let gap = hit.unwrap().point.y - real;
            assert!(gap.abs() < 0.1, "{name} à {share} : écart de {gap} m");
        }
    }
}

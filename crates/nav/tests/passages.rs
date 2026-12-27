//! Phase 137 : échelles, sauts, portes, obstacles d'étage, solides déplacés.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Gesture, GestureKind, Transform3d};
use se_nav::{
    CrowdSettings, FlatGround, LinkMask, NavAbilities, NavAgent, NavConfig, NavDoor,
    NavGroundSource, NavLink, NavLinkKind, NavObstacle, NavState, NavSurface, NavWorld,
    ObstacleShape, build_nav_world, install_nav,
};
use se_physics::{Climbable, Collider3d, ColliderShape3d};

fn config() -> NavConfig {
    NavConfig {
        cell_size: 0.25,
        agent_radius: 0.3,
        min: [-10.0, -10.0],
        max: [10.0, 10.0],
        ..NavConfig::default()
    }
}

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_nav(&mut engine).unwrap();
    engine
}

fn surface(engine: &mut Engine, id: u64, center: Vec3, half: Vec3) {
    engine.world.spawn((
        EntityId(id),
        Transform3d::from_xyz(center.x, center.y, center.z),
        NavSurface { half_extents: half },
    ));
}

fn walker(engine: &mut Engine, at: Vec3, to: Vec3) {
    engine.world.spawn((
        EntityId(1),
        Transform3d::from_xyz(at.x, at.y, at.z),
        NavAgent {
            destination: Some(to),
            arrive_radius: 0.3,
            ..NavAgent::default()
        },
    ));
}

fn read(engine: &mut Engine) -> (Vec3, NavAgent) {
    let mut q = engine.world.query::<(&Transform3d, &NavAgent)>();
    let (t, a) = q.iter(&engine.world).next().unwrap();
    (t.translation, a.clone())
}

/// Avance jusqu'à l'arrivée ; renvoie les états rencontrés et la trajectoire.
fn travel(engine: &mut Engine, max: usize) -> (Vec<NavState>, Vec<Vec3>) {
    let (mut states, mut track) = (Vec::new(), Vec::new());
    for _ in 0..max {
        engine.tick();
        let (p, a) = read(engine);
        if !states.contains(&a.state) {
            states.push(a.state);
        }
        track.push(p);
        if a.arrivals > 0 {
            return (states, track);
        }
    }
    panic!("jamais arrivé : {:?}", read(engine));
}

#[test]
fn ladder_up_and_down_a_platform() {
    let mut e = engine();
    surface(
        &mut e,
        10,
        Vec3::new(5.0, 1.5, 0.0),
        Vec3::new(2.0, 1.5, 2.0),
    );
    e.world.spawn((
        EntityId(11),
        Transform3d::from_xyz(2.5, 0.0, 0.0),
        NavLink {
            to: Vec3::new(1.2, 3.0, 0.0),
            ..NavLink::default()
        },
    ));
    build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
    let top = Vec3::new(5.5, 3.0, 0.5);
    let nav = e.world.resource::<NavWorld>();
    assert_eq!(nav.mesh.floors(Vec2::new(5.0, 0.0)), vec![3.0]);
    assert!(
        nav.mesh
            .find_path_3d(Vec3::ZERO, top, LinkMask::NONE)
            .is_err()
    );
    walker(&mut e, Vec3::new(-3.0, 0.0, 0.0), top);
    let (states, track) = travel(&mut e, 600);
    assert!(states.contains(&NavState::Climbing), "{states:?}");
    assert!((track.last().unwrap().y - 3.0).abs() < 0.05);
    for w in track.windows(2) {
        assert!(w[0].distance(w[1]) < 0.15, "{} → {}", w[0], w[1]);
        // On ne traverse pas la plateforme : en l'air, on est devant elle ou au-dessus.
        assert!(w[1].y > 2.9 || w[1].x < 3.0, "{}", w[1]);
    }
    // Un agent qui ne sait pas grimper reste en bas.
    let mut q = e.world.query::<(&mut NavAgent, &mut Transform3d)>();
    for (mut a, mut t) in q.iter_mut(&mut e.world) {
        t.translation = Vec3::new(-3.0, 0.0, 0.0);
        a.destination = Some(top);
        a.abilities = NavAbilities {
            ladders: false,
            ..NavAbilities::default()
        };
    }
    e.run_ticks(3);
    assert_eq!(read(&mut e).1.state, NavState::Unreachable);
}

/// Fait marcher l'agent jusqu'au but ; renvoie les gestes montrés et le trajet.
fn acted(e: &mut Engine) -> (Vec<GestureKind>, Vec<Vec3>) {
    let (mut kinds, mut track) = (Vec::new(), Vec::new());
    for _ in 0..1600 {
        e.tick();
        let (p, a) = read(e);
        track.push(p);
        let mut q = e.world.query::<&Gesture>();
        if let Some(g) = q.iter(&e.world).next()
            && !kinds.contains(&g.kind)
        {
            kinds.push(g.kind);
        }
        if a.arrivals > 0 {
            assert_eq!(e.world.query::<&Gesture>().iter(&e.world).count(), 0);
            return (kinds, track);
        }
    }
    panic!("jamais arrivé : {:?}", read(e));
}

#[test]
fn a_climbable_fence_is_crossed_and_a_plain_wall_is_not() {
    for climbable in [true, false] {
        let mut e = engine();
        // Une clôture qui coupe tout le terrain.
        let fence = e
            .world
            .spawn((
                EntityId(10),
                Transform3d::from_xyz(0.0, 1.0, 0.0),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::new(0.05, 1.0, 10.0),
                }),
            ))
            .id();
        if climbable {
            e.world.entity_mut(fence).insert(Climbable::default());
        }
        build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
        walker(&mut e, Vec3::new(-3.0, 0.0, 0.5), Vec3::new(3.0, 0.0, 0.5));
        if !climbable {
            e.run_ticks(3);
            assert_eq!(read(&mut e).1.state, NavState::Unreachable);
            continue;
        }
        let (kinds, track) = acted(&mut e);
        assert_eq!(kinds, [GestureKind::ClimbWall]);
        // Il passe par-dessus, jamais au travers.
        assert!(track.iter().all(|p| p.x.abs() > 0.4 || p.y > 1.95));
        assert!(track.last().unwrap().y < 0.05);
    }
}

#[test]
fn a_river_is_swum_only_by_who_can_swim() {
    let mut e = engine();
    e.world
        .insert_resource(NavGroundSource(Arc::new(FlatGround {
            height: 0.0,
            blocked: vec![[-3.0, -10.0, 3.0, 10.0]],
        })));
    e.world.spawn((
        EntityId(11),
        Transform3d::from_xyz(-3.4, 0.0, 0.0),
        NavLink {
            kind: NavLinkKind::Swim,
            to: Vec3::new(6.8, 0.0, 0.0),
            speed: 1.0,
            ..NavLink::default()
        },
    ));
    build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
    let far = Vec3::new(6.0, 0.0, 0.0);
    walker(&mut e, Vec3::new(-6.0, 0.0, 0.0), far);
    let (kinds, track) = acted(&mut e);
    assert_eq!(kinds, [GestureKind::Crawl]);
    // Au milieu, les pieds sont sous la berge ; rien ne saute d'un tick à l'autre.
    let deepest = track.iter().map(|p| p.y).fold(0.0, f32::min);
    assert!((-1.7..-1.5).contains(&deepest), "{deepest}");
    assert!(track.windows(2).all(|w| w[0].distance(w[1]) < 0.2));
    let mut q = e.world.query::<(&mut NavAgent, &mut Transform3d)>();
    for (mut a, mut t) in q.iter_mut(&mut e.world) {
        t.translation = Vec3::new(-6.0, 0.0, 0.0);
        a.destination = Some(far);
        a.abilities.swims = false;
    }
    e.run_ticks(3);
    assert_eq!(read(&mut e).1.state, NavState::Unreachable);
}

#[test]
fn jump_over_water_follows_gravity() {
    let mut e = engine();
    e.world
        .insert_resource(NavGroundSource(Arc::new(FlatGround {
            height: 0.0,
            blocked: vec![[-1.0, -10.0, 1.0, 10.0]],
        })));
    e.world.spawn((
        EntityId(11),
        Transform3d::from_xyz(-1.3, 0.0, 2.0),
        NavLink {
            kind: NavLinkKind::Jump,
            to: Vec3::new(2.6, 0.0, 0.0),
            ..NavLink::default()
        },
    ));
    build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
    walker(&mut e, Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0));
    let (states, track) = travel(&mut e, 600);
    assert!(states.contains(&NavState::Jumping), "{states:?}");
    let air: Vec<&Vec3> = track.iter().filter(|p| p.y > 1e-3).collect();
    assert!(air.len() > 5, "{}", air.len());
    for w in air.windows(3) {
        let g = (w[2].y - 2.0 * w[1].y + w[0].y) / (0.05 * 0.05);
        assert!((g + 9.81).abs() < 0.2, "accélération {g}");
    }
    assert!(track.iter().all(|p| p.x.abs() > 1.0 || p.y > 1e-3));
}

#[test]
fn closed_door_is_opened_then_closes_behind() {
    let mut e = engine();
    // Deux murs et une porte de 1 m au milieu.
    surface(
        &mut e,
        10,
        Vec3::new(0.0, 1.5, -5.4),
        Vec3::new(0.1, 1.5, 4.9),
    );
    surface(
        &mut e,
        11,
        Vec3::new(0.0, 1.5, 5.4),
        Vec3::new(0.1, 1.5, 4.9),
    );
    e.world.spawn((
        EntityId(12),
        Transform3d {
            translation: Vec3::new(0.0, 1.05, 0.0),
            rotation: Vec3::new(0.0, 90.0, 0.0),
            ..Transform3d::IDENTITY
        },
        NavDoor {
            open_seconds: 2.0,
            ..NavDoor::default()
        },
    ));
    build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
    walker(&mut e, Vec3::new(-6.0, 0.0, 1.0), Vec3::new(6.0, 0.0, 1.0));
    let mut waited = false;
    for _ in 0..400 {
        e.tick();
        let (p, a) = read(&mut e);
        waited |= a.state == NavState::Opening;
        let door = *e.world.query::<&NavDoor>().single(&e.world).unwrap();
        if p.x.abs() < 0.2 {
            assert!(door.open > 0.75, "passe à {p} avec {}", door.open);
        }
    }
    let door = *e.world.query::<&NavDoor>().single(&e.world).unwrap();
    assert!(waited);
    assert_eq!(read(&mut e).1.arrivals, 1);
    assert_eq!(door.open, 0.0);
}

#[test]
fn obstacle_and_solid_changes_touch_only_their_floor() {
    let mut e = engine();
    // Un pont à 3 m au-dessus du sol.
    surface(
        &mut e,
        10,
        Vec3::new(0.0, 2.9, 0.0),
        Vec3::new(4.0, 0.1, 2.0),
    );
    build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
    let p = Vec2::new(0.0, 0.0);
    let floors = |e: &Engine| e.world.resource::<NavWorld>().mesh.floors(p);
    assert_eq!(floors(&e), vec![0.0, 3.0]);
    // Caisse posée sur le pont : dessous, on passe toujours.
    let crate_ = e
        .world
        .spawn((
            EntityId(20),
            Transform3d::from_xyz(0.0, 3.0, 0.0),
            NavObstacle {
                shape: ObstacleShape::Box {
                    half_extents: [0.5, 0.5],
                },
                height: 1.0,
            },
        ))
        .id();
    e.tick();
    assert_eq!(floors(&e), vec![0.0]);
    e.world.despawn(crate_);
    e.tick();
    assert_eq!(floors(&e), vec![0.0, 3.0]);
    // Le pont descend à 1 m : plus personne ne passe dessous.
    let mut q = e.world.query::<(&NavSurface, &mut Transform3d)>();
    for (_, mut t) in q.iter_mut(&mut e.world) {
        t.translation.y = 0.9;
    }
    e.tick();
    assert_eq!(floors(&e), vec![1.0]);
    // Retiré : la carte est celle d'origine.
    let bridge = e
        .world
        .query_filtered::<se_ecs::entity::Entity, se_ecs::query::With<NavSurface>>()
        .single(&e.world)
        .unwrap();
    e.world.despawn(bridge);
    e.tick();
    assert_eq!(floors(&e), vec![0.0]);
    assert!(!e.world.resource::<NavWorld>().mesh.has_levels());
}

#[test]
fn ramp_is_walked_and_steep_ramp_is_a_wall() {
    for (angle, ok) in [(25.0_f32, true), (55.0, false)] {
        let mut e = engine();
        surface(
            &mut e,
            10,
            Vec3::new(6.0, 0.9, 0.0),
            Vec3::new(2.0, 1.1, 3.0),
        );
        // Rampe dont le haut touche la plateforme (dessus à 2 m) au bord x = 4.
        let (s, c) = angle.to_radians().sin_cos();
        let length = 2.0 / s;
        let mid = Vec3::new(4.0 - length * c * 0.5, 1.0, 0.0);
        let normal = Vec3::new(-s, c, 0.0);
        e.world.spawn((
            EntityId(11),
            Transform3d {
                translation: mid - normal * 0.1,
                rotation: Vec3::new(0.0, 0.0, angle),
                ..Transform3d::IDENTITY
            },
            NavSurface {
                half_extents: Vec3::new(length * 0.5, 0.1, 1.0),
            },
        ));
        build_nav_world(&mut e.world, config(), CrowdSettings::default()).unwrap();
        let nav = e.world.resource::<NavWorld>();
        let route = nav.mesh.find_path_3d(
            Vec3::new(-6.0, 0.0, 0.0),
            Vec3::new(6.0, 2.0, 0.0),
            LinkMask::ALL,
        );
        assert_eq!(route.is_ok(), ok, "{angle}° : {route:?}");
    }
}

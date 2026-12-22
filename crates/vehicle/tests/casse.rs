//! Voitures qui se cassent, du choc à la pièce sur la route, dans une vraie partie.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use bevy_ecs::change_detection::DetectChanges;
use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::{Model3d, Transform3d};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, CollisionLayer, RigidBody3d};
use se_vehicle::damage::parts::usual_place;
use se_vehicle::damage::tools::{CrashWish, DAMAGE_MESSAGE, crash_command};
use se_vehicle::damage::{Role, step::body_box};
use se_vehicle::{
    EngineTrouble, RealCarParams, Vehicle, VehicleControls, VehicleDamage, VehicleDebris,
    VehicleKind, VehicleParams, VehicleShell, VehicleState,
};

/// En-tête de `.glb` qui nomme toutes les pièces d'une berline : la casse n'en lit pas plus.
fn named_car() -> String {
    static MADE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    MADE.get_or_init(write_car).clone()
}

fn write_car() -> String {
    let params = VehicleParams::RealCar(RealCarParams::preset("berline").unwrap());
    let (low, high) = body_box(&params);
    let (mut nodes, mut meshes, mut accessors) = (Vec::new(), Vec::new(), Vec::new());
    for role in Role::ALL {
        let place = usual_place(role, low, high);
        let half = (place.high - place.low) * 0.5;
        nodes.push(serde_json::json!({
            "name": role.name(), "mesh": meshes.len(),
            "translation": place.center().to_array()
        }));
        meshes.push(serde_json::json!({
            "primitives": [{ "attributes": { "POSITION": accessors.len() } }]
        }));
        accessors.push(serde_json::json!({ "min": (-half).to_array(), "max": half.to_array() }));
    }
    let list: Vec<usize> = (0..nodes.len()).collect();
    let doc = serde_json::json!({
        "scene": 0, "scenes": [{ "nodes": list }],
        "nodes": nodes, "meshes": meshes, "accessors": accessors
    });
    let text = doc.to_string().into_bytes();
    let mut glb = b"glTF".to_vec();
    for n in [2, 20 + text.len() as u32, text.len() as u32, 0x4E4F_534A] {
        glb.extend(n.to_le_bytes());
    }
    glb.extend(text);
    let dir = std::env::temp_dir().join(format!("se_casse_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = "berline.glb".to_owned();
    std::fs::write(dir.join(&file), glb).unwrap();
    se_core::register_asset_root(dir);
    file
}

fn game() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut e).unwrap();
    e
}

fn wall(e: &mut Engine, at: Vec3, half: Vec3) {
    e.world.spawn((
        Transform3d {
            translation: at,
            ..Transform3d::IDENTITY
        },
        Collider3d::new(ColliderShape3d::Box { half_extents: half })
            .in_layer(CollisionLayer::Building),
        RigidBody3d::new(BodyKind::Fixed),
    ));
}

/// Berline lancée à `kmh`, moteur coupé.
fn car(e: &mut Engine, id: u64, at: Vec2, yaw: f32, kmh: f32) -> Entity {
    let model = named_car();
    let params = VehicleParams::RealCar(RealCarParams::preset("berline").unwrap());
    let v = kmh / 3.6;
    let state = VehicleState {
        position: Vec3::new(at.x, 0.5, at.y),
        yaw,
        velocity: Vec3::new(-yaw.sin(), 0.0, -yaw.cos()) * v,
        speed: v,
        ..VehicleState::default()
    };
    e.world
        .spawn((
            EntityId(id),
            Vehicle {
                params,
                ..Vehicle::new(VehicleKind::Car)
            },
            Model3d::new(model),
            state.transform(&Transform3d::IDENTITY),
            state,
        ))
        .id()
}

fn run(e: &mut Engine, ticks: u32) {
    e.run_ticks(u64::from(ticks));
}

fn debris(e: &mut Engine) -> Vec<(Role, Vec3)> {
    e.world
        .query::<(&VehicleDebris, &Transform3d)>()
        .iter(&e.world)
        .map(|(d, t)| (d.part, t.translation))
        .collect()
}

#[test]
fn a_wall_ruins_the_front_and_the_nose_stays_against_it() {
    let mut e = game();
    // Le sol des pièces tombées.
    wall(
        &mut e,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(80.0, 0.5, 80.0),
    );
    wall(&mut e, Vec3::new(0.0, 1.5, -11.0), Vec3::new(6.0, 1.5, 1.0));
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 60.0);
    run(&mut e, 6);
    // Juste après le choc.
    let mut nearest = f32::MAX;
    for _ in 0..14 {
        run(&mut e, 1);
        nearest = nearest.min(e.world.get::<VehicleState>(c).unwrap().position.z);
    }
    let d = e.world.get::<VehicleDamage>(c).expect("des dégâts").clone();
    let state = *e.world.get::<VehicleState>(c).unwrap();
    assert!(state.car.damage[0] > 0.6, "{:?}", state.car.damage);
    let deep = d.dents.iter().map(|d| d.depth).fold(0.0, f32::max);
    assert!((0.45..0.95).contains(&deep), "{d:?}");
    // Le mur est à z = −10 : l'avant plié y touche, à peu de chose près.
    let params = &e.world.get::<Vehicle>(c).unwrap().params;
    let nose = nearest - params.length() * 0.5 + deep;
    assert!((nose + 10.0).abs() < 0.25, "avant à {nose}");
    assert!(
        d.is_gone(Role::BumperFront) && d.broken.has(Role::HeadlightL),
        "{d:?}"
    );
    assert_ne!(d.engine, EngineTrouble::None);
    let fallen = debris(&mut e);
    assert!(
        fallen.iter().any(|(r, _)| *r == Role::BumperFront),
        "{fallen:?}"
    );
    run(&mut e, 40);
    for (role, at) in debris(&mut e) {
        assert!(
            at.is_finite() && at.y > -0.5 && at.y < 3.0,
            "{role:?} en {at}"
        );
    }
}

#[test]
fn a_pole_bends_only_where_it_hits() {
    let mut e = game();
    wall(
        &mut e,
        Vec3::new(0.5, 1.5, -10.0),
        Vec3::new(0.12, 1.5, 0.12),
    );
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 50.0);
    run(&mut e, 30);
    let d = e.world.get::<VehicleDamage>(c).expect("des dégâts").clone();
    let dent = d.dents[0];
    assert!(dent.width < 0.35, "{dent:?}");
    assert!((dent.at.x - 0.5).abs() < 0.3, "{dent:?}");
    assert!(d.broken.has(Role::HeadlightR) || dent.at.x < 0.5, "{d:?}");
}

#[test]
fn two_cars_share_the_shock_and_the_armoured_one_bends_less() {
    let mut e = game();
    let a = car(&mut e, 1, Vec2::new(0.0, 12.0), 0.0, 60.0);
    let b = car(&mut e, 2, Vec2::new(0.0, -12.0), std::f32::consts::PI, 60.0);
    e.world.entity_mut(b).insert(VehicleShell {
        stiffness: 3.0,
        ..VehicleShell::default()
    });
    run(&mut e, 40);
    let deep = |e: &Engine, c: Entity| {
        e.world
            .get::<VehicleDamage>(c)
            .map_or(0.0, |d| d.dents.iter().map(|d| d.depth).fold(0.0, f32::max))
    };
    let (da, db) = (deep(&e, a), deep(&e, b));
    assert!(da > 0.5 && db > 0.05 && db < 0.5 * da, "{da} {db}");
}

#[test]
fn the_same_crash_gives_the_same_wreck() {
    let wreck = || {
        let mut e = game();
        wall(&mut e, Vec3::new(1.0, 1.5, -11.0), Vec3::new(2.0, 1.5, 1.0));
        let a = car(&mut e, 1, Vec2::ZERO, 0.2, 80.0);
        car(&mut e, 2, Vec2::new(0.5, 9.0), 0.0, 90.0);
        run(&mut e, 60);
        let d = e.world.get::<VehicleDamage>(a).cloned();
        (d, debris(&mut e))
    };
    assert_eq!(wreck(), wreck());
}

#[test]
fn a_lost_wheel_drops_the_corner_and_a_repair_puts_it_back() {
    let mut e = game();
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 0.0);
    run(&mut e, 40);
    let level = *e.world.get::<VehicleState>(c).unwrap();
    e.world
        .get_mut::<VehicleState>(c)
        .unwrap()
        .car
        .lose_wheel(0);
    e.world.entity_mut(c).insert(VehicleControls::default());
    run(&mut e, 60);
    let fallen = *e.world.get::<VehicleState>(c).unwrap();
    let corner = |s: &VehicleState| (s.position + s.rotation() * Vec3::new(-0.8, -0.3, -1.35)).y;
    let (low, high) = (corner(&fallen), corner(&level));
    assert!(low < high - 0.05, "{low} {high}");
    assert!(low > -0.2 && fallen.position.is_finite(), "{low}");
    let mut state = fallen;
    let mut d = VehicleDamage::default();
    d.gone.add(Role::WheelFl);
    se_vehicle::damage::step::mend(&mut d, &mut state, None);
    assert!(d.is_none() && state.car.burst == 0);
}

#[test]
fn a_repaired_car_is_smooth_again_and_a_fire_ends() {
    let mut e = game();
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 0.0);
    e.world.entity_mut(c).insert((
        VehicleDamage {
            engine: EngineTrouble::Fire,
            ..VehicleDamage::default()
        },
        VehicleShell {
            fire_seconds: 1.0,
            ..VehicleShell::default()
        },
    ));
    run(&mut e, 30);
    let d = e.world.get::<VehicleDamage>(c).unwrap();
    assert_eq!(d.engine, EngineTrouble::Burnt);
    assert!(d.broken.has(Role::Windshield));
    e.world.get_mut::<VehicleState>(c).unwrap().car.damage = [0.5, 0.0, 0.0, 0.0];
    run(&mut e, 2);
    e.world.get_mut::<VehicleState>(c).unwrap().car.damage = [0.0; 4];
    run(&mut e, 2);
    assert!(e.world.get::<VehicleDamage>(c).is_none());
}

#[test]
fn pieces_on_the_road_are_counted_and_go_away() {
    let mut e = game();
    for i in 0..12 {
        let x = i as f32 * 8.0;
        wall(&mut e, Vec3::new(x, 1.5, -9.0), Vec3::new(3.0, 1.5, 1.0));
        let c = car(&mut e, i + 1, Vec2::new(x, 0.0), 0.0, 130.0);
        e.world.entity_mut(c).insert(VehicleShell {
            debris_seconds: 3.0,
            hold: 0.3,
            ..VehicleShell::default()
        });
    }
    run(&mut e, 20);
    let count = debris(&mut e).len();
    assert!((12..=80).contains(&count), "{count}");
    run(&mut e, 60);
    assert!(debris(&mut e).is_empty());
}

#[test]
fn a_car_without_damage_stays_whole() {
    let mut e = game();
    wall(&mut e, Vec3::new(0.0, 1.5, -11.0), Vec3::new(6.0, 1.5, 1.0));
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 90.0);
    e.world.entity_mut(c).insert(VehicleShell {
        enabled: false,
        ..VehicleShell::default()
    });
    run(&mut e, 30);
    assert!(e.world.get::<VehicleDamage>(c).is_none());
}

/// Le rapport de gaz montre une explosion longtemps après son souffle : elle ne frappe qu'une
/// fois, et la suivante compte aussi.
#[test]
fn a_blast_strikes_once() {
    let mut e = game();
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 0.0);
    run(&mut e, 5);
    let blast = |x: f32, hit: bool| se_gas::BlastReport {
        id: EntityId(50),
        kind: "explosion",
        position: [x, 0.5, 0.0],
        energy: 1e7,
        pressure: 0.0,
        hits: hit
            .then_some(se_gas::BlastHit {
                id: EntityId(1),
                distance: x.abs(),
                pressure: 120_000.0,
                speed: 0.0,
                sheltered: false,
            })
            .into_iter()
            .collect(),
    };
    let mut show = |list: Vec<se_gas::BlastReport>| {
        for _ in 0..3 {
            e.world.insert_resource(se_gas::GasReport {
                blasts: list.clone(),
                ..se_gas::GasReport::default()
            });
            se_vehicle::damage_system(&mut e.world);
        }
        let d = e.world.get::<VehicleDamage>(c);
        d.map_or(0.0, |d| d.dents.iter().map(|d| d.depth).sum::<f32>())
    };
    // L'onde n'a pas encore atteint la voiture.
    assert_eq!(show(vec![blast(6.0, false)]), 0.0);
    let once = show(vec![blast(6.0, true)]);
    assert!(once > 0.02, "{once}");
    assert_eq!(show(vec![blast(6.0, true)]), once);
    let twice = show(vec![blast(6.0, true), blast(-6.0, true)]);
    assert!(twice > 1.5 * once, "{once} {twice}");
    // La première est oubliée du rapport.
    assert_eq!(show(vec![blast(-6.0, true)]), twice);
}

/// Le réseau et les sauvegardes relisent ce qui est marqué écrit : une épave garée ne l'est
/// jamais, même quand une pièce pend ou que le moteur brûle.
#[test]
fn a_parked_wreck_is_never_written() {
    let mut e = game();
    let c = car(&mut e, 1, Vec2::ZERO, 0.0, 0.0);
    let mut d = VehicleDamage {
        engine: EngineTrouble::Fire,
        ..VehicleDamage::default()
    };
    d.loose.add(Role::Hood);
    e.world.entity_mut(c).insert(d);
    run(&mut e, 5);
    let written = |e: &Engine| {
        let car = e.world.entity(c);
        car.get_ref::<VehicleDamage>().unwrap().last_changed()
    };
    let before = written(&e);
    run(&mut e, 100);
    assert_eq!(written(&e), before);
}

/// Une pièce qui se balance sans fin coûterait du débit à tous les joueurs.
#[test]
fn every_piece_comes_to_rest() {
    let mut e = game();
    wall(
        &mut e,
        Vec3::new(50.0, -0.5, 0.0),
        Vec3::new(200.0, 0.5, 80.0),
    );
    for i in 0..12 {
        let x = i as f32 * 9.0;
        wall(&mut e, Vec3::new(x, 1.5, -11.0), Vec3::new(3.5, 1.5, 1.0));
        car(&mut e, i + 1, Vec2::new(x, 0.0), 0.0, 50.0 + i as f32 * 8.0);
    }
    run(&mut e, 400);
    let mut pieces = e.world.query::<(&VehicleDebris, &RigidBody3d)>();
    let awake: Vec<_> = pieces
        .iter(&e.world)
        .filter(|(_, b)| b.velocity != Vec3::ZERO)
        .map(|(d, b)| (d.part, b.velocity))
        .collect();
    assert!(pieces.iter(&e.world).count() > 40);
    assert!(awake.is_empty(), "{awake:?}");
}

/// Le choc d'essai des outils casse autant que le même mur pris en roulant.
#[test]
fn a_test_crash_matches_the_real_one() {
    let mut e = game();
    wall(&mut e, Vec3::new(0.0, 1.5, -11.0), Vec3::new(6.0, 1.5, 1.0));
    let real = car(&mut e, 1, Vec2::ZERO, 0.0, 60.0);
    let still = car(&mut e, 2, Vec2::new(40.0, 0.0), 0.7, 0.0);
    run(&mut e, 20);
    let wish = CrashWish {
        speed_kmh: Some(60.0),
        ..CrashWish::default()
    };
    let (command, report) = crash_command(&mut e.world, EntityId(2), &wish).unwrap();
    command.apply(&mut e.world, &e.registry).unwrap();
    let deep = |c: Entity| {
        let d = e.world.get::<VehicleDamage>(c).unwrap();
        d.dents.iter().map(|d| d.depth).fold(0.0, f32::max)
    };
    let (a, b) = (deep(real), deep(still));
    assert!((a / b - 1.0).abs() < 0.12, "{a} {b} {report:?}");
    let front = |c: Entity| e.world.get::<VehicleState>(c).unwrap().car.damage[0];
    assert!((front(real) - front(still)).abs() < 0.12, "{report:?}");
}

/// Un vrai choc prévient les scripts, avec le véhicule comme expéditeur.
#[test]
fn a_crash_is_told_to_scripts() {
    let mut e = game();
    wall(&mut e, Vec3::new(0.0, 1.5, -11.0), Vec3::new(6.0, 1.5, 1.0));
    car(&mut e, 7, Vec2::ZERO, 0.0, 60.0);
    run(&mut e, 20);
    let signals = e.world.resource::<se_command::Signals>();
    let told: Vec<_> = signals
        .since(0)
        .0
        .filter_map(|s| match s {
            se_command::Signal::Message {
                name, data, from, ..
            } if name == DAMAGE_MESSAGE => Some((data.clone(), *from)),
            _ => None,
        })
        .collect();
    let (data, from) = told.first().expect("un message");
    assert_eq!(*from, Some(EntityId(7)));
    let fallen = data["fallen"].as_array().unwrap();
    assert!(fallen.contains(&"bumper_front".into()), "{data}");
    assert!(data["jolt_kmh"].as_f64().unwrap() > 40.0, "{data}");
}

//! Phase 182 : la berline de référence tient les valeurs de la vidéo, au plus fin comme avec les
//! pas variables ; les voitures lointaines suivent les mêmes lois ; les voitures garées dorment.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::Transform3d;
use se_net::MoveInput;
use se_physics::{Collider3d, ColliderShape3d};
use se_vehicle::controls::BUTTON_AIDS;
use se_vehicle::equipment::VehicleEquipment;
use se_vehicle::real::reference::compare;
use se_vehicle::real::sim::{current_mass, step, step_exact};
use se_vehicle::{
    FLAG_AIDS_OFF, GroundResource, RealCarParams, SimpleGround, Surface, Vehicle, VehicleControls,
    VehicleParams, VehicleState, initial_state,
};

const DT: f32 = 0.05;

fn sedan() -> RealCarParams {
    RealCarParams::preset("propulsion").unwrap()
}

fn go(x: i8, y: i8) -> MoveInput {
    MoveInput {
        x,
        y,
        ..MoveInput::default()
    }
}

#[test]
fn the_sedan_holds_every_line_of_the_table() {
    let (p, mut wrong) = (sedan(), Vec::new());
    let (fast, fine) = (compare(&p, false), compare(&p, true));
    for (line, exact) in fast.lines.iter().zip(&fine.lines) {
        if !line.ok {
            wrong.push(format!("{line:?}"));
        }
        let gap = (line.measured - exact.measured).abs();
        if gap > 0.01 * exact.measured.abs().max(0.1) {
            wrong.push(format!(
                "pas variables : {line:?}, au plus fin {}",
                exact.measured
            ));
        }
    }
    assert!(fast.ok && wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn the_wheels_carry_exactly_the_weight() {
    let p = sedan();
    let params = VehicleParams::RealCar(p);
    let ground = SimpleGround::flat();
    let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.3);
    for _ in 0..100 {
        s = step(&p, &s, MoveInput::default(), &ground, DT);
    }
    let loads: f32 = se_vehicle::real::corner::readings(&p, &s, &ground, DT)
        .iter()
        .map(|w| w.load)
        .sum();
    let weight = current_mass(&p, &s.car) * 9.81;
    assert!(
        (loads / weight - 1.0).abs() < 1e-3,
        "{loads} N pour {weight} N"
    );
}

/// Une voiture lointaine rattrape jusqu'à quatre ticks d'un coup : ses sous-pas plus longs
/// n'ajoutent pas 1 % du trajet à l'écart que ce rattrapage donne déjà au calcul le plus fin.
#[test]
fn a_far_car_follows_the_same_road() {
    let p = sedan();
    let params = VehicleParams::RealCar(p);
    let ground = SimpleGround::flat().with_hills(3.0, 120.0);
    let run = |ticks: u32, exact: bool| {
        let mut s = initial_state(&params, &ground, Vec2::ZERO, None, 0.0);
        for k in 0..(240 / ticks) {
            let input = go(i8::from(k * ticks >= 120), i8::from(k * ticks < 160));
            let dt = DT * ticks as f32;
            s = if exact {
                step_exact(&p, &s, input, &ground, dt)
            } else {
                step(&p, &s, input, &ground, dt)
            };
        }
        s
    };
    let near = run(1, true);
    let away = |s: &VehicleState| s.position.distance(near.position);
    let close = run(1, false);
    assert!(away(&close) < 2.0, "{} m sur 250 m", away(&close));
    for ticks in [2, 4] {
        let (far, fine) = (run(ticks, false), run(ticks, true));
        let (a, b) = (away(&far), away(&fine));
        assert!(
            a < b + 2.5,
            "{ticks} ticks : {a} m d'écart, {b} m au plus fin"
        );
        assert!((far.pitch - fine.pitch).abs() < 0.02 && (far.roll - fine.roll).abs() < 0.02);
    }
}

fn park(ground: SimpleGround) -> (Engine, se_ecs::entity::Entity) {
    let mut engine = Engine::new(20.0).unwrap();
    se_vehicle::install(&mut engine).unwrap();
    let mut vehicle = Vehicle::new(se_vehicle::VehicleKind::Car);
    vehicle.params = VehicleParams::RealCar(sedan());
    let state = initial_state(&vehicle.params, &ground, Vec2::ZERO, None, 0.0);
    engine.world.insert_resource(GroundResource::new(ground));
    let car = (EntityId(1), vehicle, state, Transform3d::IDENTITY);
    let car = engine.world.spawn(car).id();
    (engine, car)
}

fn asleep(engine: &Engine) -> usize {
    engine
        .world
        .get_resource::<se_vehicle::parked::Parked>()
        .map_or(0, se_vehicle::parked::Parked::asleep)
}

#[test]
fn a_parked_car_sleeps_and_wakes_at_once() {
    let (mut engine, car) = park(SimpleGround::flat());
    engine.run_ticks(100);
    assert_eq!(asleep(&engine), 1);
    let before = *engine.world.get::<VehicleState>(car).unwrap();
    engine.world.entity_mut(car).insert(VehicleControls {
        throttle: 1,
        ..VehicleControls::default()
    });
    engine.run_ticks(20);
    let now = engine.world.get::<VehicleState>(car).unwrap();
    assert!(
        now.speed > 1.0 && before.speed.abs() < 0.01,
        "{}",
        now.speed
    );
    assert_eq!(asleep(&engine), 0);
}

#[test]
fn a_sleeping_car_falls_when_the_ground_leaves_and_moves_when_pushed() {
    let (mut engine, car) = park(SimpleGround::flat());
    engine.run_ticks(100);
    let mut state = *engine.world.get::<VehicleState>(car).unwrap();
    state.velocity.x = 3.0;
    engine.world.entity_mut(car).insert(state);
    engine.run_ticks(4);
    let pushed = engine.world.get::<VehicleState>(car).unwrap().position.x;
    assert!(pushed > 0.05, "{pushed}");

    engine.run_ticks(200);
    assert_eq!(asleep(&engine), 1);
    let y = engine.world.get::<VehicleState>(car).unwrap().position.y;
    let mut lower = SimpleGround::flat();
    lower.base = -10.0;
    engine.world.insert_resource(GroundResource::new(lower));
    engine.run_ticks(30);
    assert!(engine.world.get::<VehicleState>(car).unwrap().position.y < y - 1.0);
}

/// Garée sur un pont : elle dort longtemps, mais tombe dans la demi-seconde s'il disparaît.
#[test]
fn a_sleeping_car_falls_when_its_bridge_is_removed() {
    let mut ground = SimpleGround::flat();
    ground.base = -20.0;
    let (mut engine, car) = park(ground);
    let deck = Collider3d::new(ColliderShape3d::Box {
        half_extents: Vec3::new(10.0, 0.5, 10.0),
    });
    let place = Transform3d::from_xyz(0.0, -0.5, 0.0);
    let bridge = engine.world.spawn((EntityId(2), place, deck)).id();
    let mut state = *engine.world.get::<VehicleState>(car).unwrap();
    state.position.y = sedan().ride_height;
    engine.world.entity_mut(car).insert(state);
    engine.run_ticks(200);
    assert_eq!(asleep(&engine), 1);
    let y = engine.world.get::<VehicleState>(car).unwrap().position.y;
    assert!(y > 0.0, "posée sur le pont : {y}");
    engine.world.despawn(bridge);
    engine.run_ticks(20);
    assert!(engine.world.get::<VehicleState>(car).unwrap().position.y < y - 0.5);
}

/// Les freins d'une voiture endormie refroidissent comme ceux d'une voiture calculée.
#[test]
fn brakes_cool_while_it_sleeps() {
    let (mut engine, car) = park(SimpleGround::flat());
    engine.run_ticks(60);
    let mut state = *engine.world.get::<VehicleState>(car).unwrap();
    state.car.brake_temp = [300.0; 4];
    engine.world.entity_mut(car).insert(state);
    engine.run_ticks(600);
    assert_eq!(asleep(&engine), 1);
    let ground = SimpleGround::flat();
    let p = sedan();
    for _ in 0..600 {
        state = step(&p, &state, MoveInput::default(), &ground, DT);
    }
    let now = engine.world.get::<VehicleState>(car).unwrap().car;
    let gap = (now.brake_temp[0] - state.car.brake_temp[0]).abs();
    assert!(
        gap < 1.0 && now.brake_temp[0] < 295.0,
        "{gap} {}",
        now.brake_temp[0]
    );
    // Au plus deux secondes de ralenti (0,8 L/h) restent à rattraper au prochain pas.
    assert!((now.fuel_used - state.car.fuel_used).abs() < 0.8 / 3600.0 * 2.1);
}

/// Plus grande dérive de la caisse (rad) pour un débutant au clavier : pied au plancher tout du
/// long, coup de volant à gauche puis à droite.
fn worst_slide(aids: bool, surface: Surface) -> f32 {
    let (mut engine, car) = park(SimpleGround {
        surface,
        ..SimpleGround::flat()
    });
    engine.world.entity_mut(car).insert(VehicleEquipment {
        aids,
        ..VehicleEquipment::default()
    });
    let mut worst = 0.0f32;
    for k in 0..260 {
        let steer = match k {
            60..85 => 1,
            85..120 => -1,
            _ => 0,
        };
        engine.world.entity_mut(car).insert(VehicleControls {
            throttle: 1,
            steer,
            ..VehicleControls::default()
        });
        engine.tick();
        let s = engine.world.get::<VehicleState>(car).unwrap();
        if s.velocity.length() > 4.0 {
            let local = s.rotation().inverse() * s.velocity;
            worst = worst.max(local.x.atan2(-local.z).abs());
        }
    }
    worst
}

#[test]
fn aids_keep_a_beginner_straight_and_one_button_cuts_them() {
    for surface in [Surface::Asphalt, Surface::Gravel] {
        let (kept, cut) = (worst_slide(true, surface), worst_slide(false, surface));
        assert!(kept < 0.3, "{surface:?}, aides en marche : {kept} rad");
        assert!(
            cut > 1.5,
            "{surface:?}, aides coupées : pas de tête-à-queue, {cut} rad"
        );
    }

    let (mut engine, car) = park(SimpleGround::flat());
    let off = |engine: &Engine| {
        engine
            .world
            .get::<VehicleState>(car)
            .unwrap()
            .has(FLAG_AIDS_OFF)
    };
    for (press, want) in [(true, true), (true, true), (false, true), (true, false)] {
        engine.world.entity_mut(car).insert(VehicleControls {
            buttons: if press { BUTTON_AIDS } else { 0 },
            ..VehicleControls::default()
        });
        engine.run_ticks(3);
        assert_eq!(off(&engine), want);
    }
}

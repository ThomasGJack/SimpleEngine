//! Machines dans de vraies scènes : cordes, vérins, grue qui bascule.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::Vec3;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{
    EntityId, LinkKind, MachineMotion, MachinePart, MachineTurn, Parent, PartKind, Pulley, Rope,
    RopeKind, Transform3d,
};
use se_machine::{Machines, install_machines};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Joint3d, JointKind, Joints3d, Physics3dConfig,
    RigidBody3d,
};
use se_rope::{Ropes, install_ropes};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::install_physics3d(&mut e, Physics3dConfig::default()).unwrap();
    install_ropes(&mut e);
    install_machines(&mut e);
    e
}

fn thing(e: &mut Engine, id: u64, at: Vec3, half: Vec3, mass: Option<f32>) -> Entity {
    let mut collider = Collider3d::new(ColliderShape3d::Box { half_extents: half });
    let body = mass.map(|m| {
        collider.density = m / (8.0 * half.x * half.y * half.z);
        RigidBody3d::new(BodyKind::Dynamic)
    });
    let mut entity = e
        .world
        .spawn((EntityId(id), Transform3d::at(at.as_dvec3()), collider));
    if let Some(body) = body {
        entity.insert(body);
    }
    entity.id()
}

fn part(e: &mut Engine, id: u64, at: Vec3, spec: MachinePart) -> Entity {
    e.world
        .spawn((EntityId(id), Transform3d::at(at.as_dvec3()), spec))
        .id()
}

fn at(e: &Engine, entity: Entity) -> Vec3 {
    e.world.get::<Transform3d>(entity).unwrap().translation
}

fn run(e: &mut Engine, seconds: f32) {
    for _ in 0..(seconds * 20.0) as usize {
        e.tick();
        if let Some((_, text)) = e.world.resource::<Ropes>().problems().next() {
            panic!("{text}");
        }
        let faults = e.world.resource::<Machines>().faults();
        assert!(faults.is_empty(), "{faults:?}");
    }
}

fn motor(watts: f32, rpm: f32, on: f32) -> PartKind {
    PartKind::Motor { watts, rpm, on }
}

/// Moteur (10), tambour (11) et câble (12) vers `via`, attaché à la fin à `to`.
fn winch(e: &mut Engine, place: Vec3, on: f32, via: &[u64], to: (u64, Vec3)) -> [Entity; 2] {
    let motor = part(
        e,
        10,
        place + Vec3::Z * 0.5,
        MachinePart::new(motor(3000.0, 40.0, on)),
    );
    let drum = PartKind::Drum {
        radius: 0.15,
        width: 0.5,
        rope: Some(EntityId(12)),
        lines: 1,
        sheaves: 0,
        sheave_loss: 0.05,
    };
    let drum = part(
        e,
        11,
        place,
        MachinePart::new(drum).linked(EntityId(10), LinkKind::Shaft),
    );
    e.world.spawn((
        EntityId(12),
        Transform3d::at(place.as_dvec3()),
        Rope {
            kind: RopeKind::SteelCable,
            from: Some(EntityId(11)),
            from_anchor: Vec3::Y * 0.15,
            to: Some(EntityId(to.0)),
            to_anchor: to.1,
            via: via.iter().map(|i| EntityId(*i)).collect(),
            winch_min: 0.5,
            ..Rope::default()
        },
    ));
    [motor, drum]
}

fn sheave(e: &mut Engine, id: u64, place: Vec3, parent: Option<u64>) {
    let mut p = e.world.spawn((
        EntityId(id),
        Transform3d::at(place.as_dvec3()),
        Pulley::default(),
    ));
    if let Some(parent) = parent {
        p.insert(Parent::new(EntityId(parent)));
    }
}

/// Une tonne sur quatre brins : le treuil tire un quart du poids, plus les pertes des poulies.
#[test]
fn a_ton_on_four_falls_pulls_a_quarter_and_its_losses() {
    let mut e = engine();
    thing(
        &mut e,
        1,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(20.0, 0.5, 20.0),
        None,
    );
    let load = thing(
        &mut e,
        2,
        Vec3::new(5.0, 1.0, 0.0),
        Vec3::splat(0.5),
        Some(1000.0),
    );
    thing(
        &mut e,
        3,
        Vec3::new(5.0, 9.0, 0.0),
        Vec3::new(1.0, 0.1, 0.5),
        None,
    );
    sheave(&mut e, 20, Vec3::new(4.7, 8.6, 0.0), None);
    sheave(&mut e, 21, Vec3::new(4.85, 2.2, 0.0), Some(2));
    sheave(&mut e, 22, Vec3::new(5.0, 8.6, 0.0), None);
    sheave(&mut e, 23, Vec3::new(5.15, 2.2, 0.0), Some(2));
    let [_, drum] = winch(
        &mut e,
        Vec3::new(0.0, 1.0, 0.0),
        1.0,
        &[20, 21, 22, 23],
        (3, Vec3::new(0.3, -0.1, 0.0)),
    );
    run(&mut e, 12.0);
    let before = at(&e, load).y;
    run(&mut e, 4.0);
    let rise = (at(&e, load).y - before) / 4.0;
    let machines = e.world.resource::<Machines>();
    let (m, i) = machines.of(drum).unwrap();
    let pull = m.fed(i).load;
    // Chaque poulie garde 4 % : le treuil tire W / (0,96 + 0,96² + 0,96³ + 0,96⁴).
    let sum: f64 = (1..=4).map(|k| 0.96_f64.powi(k)).sum();
    let expected = 9810.0 / sum;
    println!("treuil {pull:.0} N, attendu {expected:.0} N, montée {rise:.3} m/s");
    assert!((pull / expected - 1.0).abs() < 0.02, "{pull} {expected}");
    // Quatre brins : la charge va quatre fois moins vite que le câble.
    let rope = m.speed(i) * 0.15;
    assert!(
        (f64::from(rise) * 4.0 / rope - 1.0).abs() < 0.02,
        "{rise} {rope}"
    );
}

/// Coupé, le moteur laisse filer la charge ; un rochet la retient.
#[test]
fn a_ratchet_keeps_the_load_up() {
    let mut e = engine();
    let load = thing(
        &mut e,
        2,
        Vec3::new(0.15, 1.0, 0.0),
        Vec3::splat(0.4),
        Some(300.0),
    );
    let [motor_, _] = winch(
        &mut e,
        Vec3::new(0.0, 6.0, 0.0),
        1.0,
        &[],
        (2, Vec3::Y * 0.4),
    );
    part(
        &mut e,
        13,
        Vec3::new(0.0, 6.0, -0.4),
        MachinePart::new(PartKind::Ratchet {
            teeth: 24,
            radius: 0.12,
            lifted: false,
        })
        .linked(EntityId(11), LinkKind::Shaft),
    );
    run(&mut e, 3.0);
    let up = at(&e, load).y;
    assert!(up > 1.5, "{up}");
    e.world.get_mut::<MachinePart>(motor_).unwrap().part = motor(3000.0, 40.0, 0.0);
    run(&mut e, 5.0);
    let kept = at(&e, load).y;
    assert!((kept - up).abs() < 0.05, "{up} {kept}");
    e.world.get_mut::<MachinePart>(motor_).unwrap().part = motor(3000.0, 40.0, -1.0);
    let ratchet = se_ecs::find_entity(&mut e.world, EntityId(13)).unwrap();
    if let PartKind::Ratchet { lifted, .. } =
        &mut e.world.get_mut::<MachinePart>(ratchet).unwrap().part
    {
        *lifted = true;
    }
    run(&mut e, 2.0);
    assert!(at(&e, load).y < kept - 0.5);
}

/// Un vérin de 50 mm lève un plateau guidé ; trop lourd, il ne le lève pas.
#[test]
fn a_jack_lifts_a_platform_and_stalls_when_it_is_too_heavy() {
    let lift = |mass: f32| {
        let mut e = engine();
        let table = thing(&mut e, 2, Vec3::Y, Vec3::new(1.0, 0.1, 1.0), Some(mass));
        let mut slider = Joint3d::new(JointKind::Slider, None);
        slider.axis = Vec3::Y;
        slider.limits = Some([0.0, 1.0]);
        e.world.entity_mut(table).insert(Joints3d::from(slider));
        part(
            &mut e,
            10,
            Vec3::X * 3.0,
            MachinePart::new(motor(4000.0, 1500.0, 1.0)),
        );
        let pump = PartKind::Pump {
            displacement: 10.0,
            max_bar: 100.0,
        };
        part(
            &mut e,
            11,
            Vec3::new(3.0, 0.0, 0.3),
            MachinePart::new(pump).linked(EntityId(10), LinkKind::Shaft),
        );
        let valve = PartKind::Valve {
            open: 1.0,
            check: true,
        };
        part(
            &mut e,
            12,
            Vec3::X * 2.0,
            MachinePart::new(valve).linked(EntityId(11), LinkKind::Hose),
        );
        let mut jack = MachinePart::new(PartKind::Cylinder {
            bore: 0.05,
            rod: 0.028,
            stroke: 0.5,
            leak: 0.0,
        })
        .linked(EntityId(12), LinkKind::Hose);
        jack.moves = Some(EntityId(2));
        let mut stand = Transform3d::at(glam::DVec3::ZERO);
        stand.rotation = Vec3::Z * 90.0;
        let jack = e.world.spawn((EntityId(13), stand, jack)).id();
        run(&mut e, 8.0);
        let m = e.world.resource::<Machines>();
        let (m, i) = m.of(jack).unwrap();
        println!(
            "{mass} kg : plateau à {}, vérin à {:.3} m, {:.0} N, {:?}",
            at(&e, table),
            m.place(i),
            m.thrust(i),
            m.oil(i)
        );
        (at(&e, table).y - 1.0, m.thrust(i))
    };
    let (up, force) = lift(1500.0);
    assert!((up - 0.5).abs() < 0.01, "{up}");
    assert!(force > 0.0);
    let (up, force) = lift(2100.0);
    assert!(up.abs() < 0.01, "{up}");
    assert!((force / 19_635.0 - 1.0).abs() < 0.02, "{force}");
}

/// Une grue bascule quand le moment de la charge dépasse celui de son poids.
#[test]
fn a_crane_tips_where_its_balance_says() {
    // Moments autour de l'arête avant : 6 000 kg × 1,5 m = m × (5 − 1,5 m).
    let limit = 6000.0 * 1.5 / 3.5;
    // Châssis de 3 m de côté, câble qui tombe à 5 m de son centre, frein serré.
    let tilt = |load: f32| {
        let mut e = engine();
        let floor = Vec3::new(20.0, 0.5, 20.0);
        thing(&mut e, 1, Vec3::Y * -0.5, floor, None);
        let half = Vec3::new(1.5, 0.4, 1.5);
        let base = thing(&mut e, 2, Vec3::Y * 0.4, half, Some(6000.0));
        let place = Vec3::new(5.0, 2.5, 0.0);
        let hung = thing(&mut e, 3, place, Vec3::splat(0.4), Some(load));
        // L'air freine le rebond du câble : la charge doit être immobile pour peser son poids.
        e.world.get_mut::<RigidBody3d>(hung).unwrap().linear_damping = 5.0;
        sheave(&mut e, 20, Vec3::new(4.85, 6.0, 0.0), Some(2));
        let foot = Vec3::Y * 1.2;
        let mut parts = winch(&mut e, foot, 0.0, &[20], (3, Vec3::Y * 0.4)).to_vec();
        let brake = PartKind::Brake {
            radius: 0.2,
            torque: 1e5,
            on: 1.0,
        };
        parts.push(part(
            &mut e,
            14,
            foot - Vec3::Z * 0.4,
            MachinePart::new(brake).linked(EntityId(11), LinkKind::Shaft),
        ));
        for p in parts {
            e.world.entity_mut(p).insert(Parent::new(EntityId(2)));
        }
        run(&mut e, 8.0);
        let t = e.world.get::<Transform3d>(base).unwrap();
        (t.quat() * Vec3::Y).y.acos().to_degrees()
    };
    let (under, over) = (tilt(limit * 0.97), tilt(limit * 1.03));
    println!("prévu {limit:.0} kg : 3 % dessous {under:.2}°, 3 % dessus {over:.2}°");
    assert!(under < 0.3, "elle bascule trop tôt : {under}");
    assert!(over > 3.0, "elle tient trop : {over}");
}

/// Ce que reçoit un joueur suffit à retrouver l'angle du serveur.
#[test]
fn motion_is_sent_once_and_predicts_the_angle() {
    let mut e = engine();
    let first = part(
        &mut e,
        10,
        Vec3::ZERO,
        MachinePart::new(motor(1000.0, 60.0, 1.0)),
    );
    let gear = |teeth| PartKind::Gear {
        teeth,
        module: 0.01,
        width: 0.05,
        bevel: 0.0,
        ring: false,
    };
    part(
        &mut e,
        11,
        Vec3::Z * 0.2,
        MachinePart::new(gear(20)).linked(EntityId(10), LinkKind::Shaft),
    );
    let big = part(
        &mut e,
        12,
        Vec3::new(0.3, 0.0, 0.2),
        MachinePart::new(gear(40)),
    );
    run(&mut e, 5.0);
    let sent = e.world.get::<MachineMotion>(first).unwrap().clone();
    run(&mut e, 60.0);
    let later = e.world.get::<MachineMotion>(first).unwrap().clone();
    let turn = *e.world.get::<MachineTurn>(big).unwrap();
    let now = e.world.resource::<se_core::Tick>().0;
    let shown = turn.place(later.angle(turn.group as usize, now as f64, 0.05));
    let (m, i) = e.world.resource::<Machines>().of(big).unwrap();
    println!("envoi {} puis {}", sent.tick, later.tick);
    assert!((shown - m.place(i)).abs() < 0.01, "{shown} {}", m.place(i));
    assert!(m.speed(i) < -3.0);
    // Vitesse constante : plus rien à envoyer.
    assert!(later.tick < 300, "{}", later.tick);
}

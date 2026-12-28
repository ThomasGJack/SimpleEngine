use std::f64::consts::TAU;

use se_audio::{EngineLayout, EngineSound};

use super::plan::{ball_ratio, cage_ratio, sized};
use super::*;
use crate::equipment::VehicleEquipment;
use crate::mechanics::place;
use crate::mechanism::names::part;
use crate::mechanism::{Around, Drive, Mechanism};
use crate::real::RealCarParams;
use crate::real::params::PRESETS;

fn sound(cylinders: u32, layout: EngineLayout) -> EngineSound {
    EngineSound {
        cylinders,
        layout,
        ..EngineSound::default()
    }
}

fn built(p: &RealCarParams, cylinders: u32, layout: EngineLayout) -> Works {
    let engine = EnginePlan::of_sound(&sized(&sound(cylinders, layout), p));
    Works::build(
        engine.as_ref(),
        &GearPlan::of(p),
        &place(p, [None; 4], None),
    )
}

fn reference() -> (RealCarParams, Works) {
    let p = RealCarParams::preset("propulsion").unwrap();
    let works = built(&p, 4, EngineLayout::EnLigne);
    (p, works)
}

fn drive(rpm: f32, gear: i8, rolled: [f32; 4]) -> Drive {
    Drive {
        running: true,
        rpm,
        gear,
        rolled,
        ..Drive::default()
    }
}

/// Tour de la pièce `name` entre deux poses, autour de son axe (rad, −π à π).
fn turn(works: &Works, from: &Mechanism, to: &Mechanism, name: &str) -> f32 {
    let i = index(works, name);
    let item = &works.rig.items[i];
    let around = Around::default();
    // Le bloc qui bascule ne compte pas.
    let own = |m: &Mechanism| {
        let pose = m.pose(&works.rig, i, &around);
        if item.rocks {
            m.rocked(&works.rig).inverse() * pose
        } else {
            pose
        }
    };
    let side = item.axis.any_orthonormal_vector();
    let (a, b) = (
        own(from).transform_vector3(side),
        own(to).transform_vector3(side),
    );
    a.cross(b).dot(item.axis).atan2(a.dot(b))
}

fn index(works: &Works, name: &str) -> usize {
    let items = &works.rig.items;
    items
        .iter()
        .position(|i| i.name == name)
        .unwrap_or_else(|| panic!("{name} absent : {:?}", works.names()))
}

/// Deux instants séparés de `rolled` (tour des roues) avec la première engagée.
fn step(
    works: &Works,
    p: &RealCarParams,
    gear: i8,
    rpm_turn: f32,
    rolled: [f32; 4],
) -> (Mechanism, Mechanism) {
    let mut m = Mechanism::default();
    let equipment = VehicleEquipment::default();
    m.advance(
        &works.rig,
        &equipment,
        Some(p),
        &drive(0.0, gear, [0.0; 4]),
        0.0,
    );
    let before = m.clone();
    let dt = 0.001;
    let rpm = rpm_turn / dt * 60.0 / std::f32::consts::TAU;
    m.advance(
        &works.rig,
        &equipment,
        Some(p),
        &drive(rpm, gear, rolled),
        dt,
    );
    (before, m)
}

#[test]
fn every_engine_and_every_car_builds_named_parts_inside_the_body() {
    let mut cases = Vec::new();
    for (name, _) in PRESETS {
        cases.push((
            RealCarParams::preset(name).unwrap(),
            4,
            EngineLayout::EnLigne,
        ));
    }
    let p = RealCarParams::default();
    for n in 13..=16 {
        cases.push((p, n, EngineLayout::V));
        cases.push((p, n, EngineLayout::APlat));
    }
    for n in 1..=12 {
        cases.push((p, n, EngineLayout::EnLigne));
        cases.push((p, n, EngineLayout::V));
        cases.push((p, n, EngineLayout::APlat));
    }
    cases.push((p, 0, EngineLayout::Electrique));
    for (p, n, layout) in cases {
        let works = built(&p, n, layout);
        let what = format!("{n} {layout:?}");
        assert_eq!(works.rig.items.len(), works.pieces.len());
        let around = Around::default();
        let m = Mechanism::default();
        for (i, (item, piece)) in works.rig.items.iter().zip(&works.pieces).enumerate() {
            // Un objet du modèle qui porte ce nom est reconnu : il peut la remplacer.
            assert!(part(&item.name).is_some(), "{what} {}", item.name);
            assert!(
                (item.axis.length() - 1.0).abs() < 1e-3,
                "{what} {}",
                item.name
            );
            assert!(
                m.pose(&works.rig, i, &around).is_finite(),
                "{what} {}",
                item.name
            );
            for (mesh, _) in &works.models[piece.shape].sharp.groups {
                for v in &mesh.positions {
                    let at = piece.rest.transform_point3(Vec3::from(*v));
                    let half = Vec3::new(p.width * 0.62, 1.6, p.length * 0.56);
                    assert!(
                        at.abs().cmple(half).all(),
                        "{what} : {} sort de la voiture en {at}",
                        item.name
                    );
                }
            }
        }
        let t = works.triangles();
        assert!(t < 260_000, "{what} : {t} triangles");
        assert_eq!(
            works
                .names()
                .iter()
                .filter(|x| x.starts_with("engine.piston"))
                .count(),
            n as usize
        );
    }
}

#[test]
fn cams_turn_at_half_the_crank_and_the_teeth_give_the_ratios() {
    let (p, works) = reference();
    let crank = 0.8_f32;
    let (a, b) = step(&works, &p, 0, crank, [0.0; 4]);
    let shown = turn(&works, &a, &b, "engine.crankshaft").abs();
    assert!((shown - crank).abs() < 1e-3, "vilebrequin {shown}");
    let cam = turn(&works, &a, &b, "engine.camshaft_in")
        .abs()
        .to_degrees();
    assert!(
        (cam - (crank * 0.5).to_degrees()).abs() < 0.1,
        "arbre à cames {cam}°"
    );
    let g = GearPlan::of(&p);
    for (gear, wanted) in [(1, 3.50), (2, 2.00), (3, 1.37), (4, 1.00), (5, 0.82)] {
        let ratio = g.ratio(gear).unwrap();
        assert!((ratio / wanted - 1.0).abs() < 0.01, "{gear} : {ratio}");
        // Embrayé, les roues font le tour du vilebrequin divisé par la démultiplication.
        let total = ratio * g.last_ratio();
        let wheel = (f64::from(crank) / total) as f32;
        let (a, b) = step(&works, &p, gear, crank, [wheel; 4]);
        let crank_shown = turn(&works, &a, &b, "engine.crankshaft").abs();
        let out = turn(&works, &a, &b, "engine.shaft_out").abs();
        let crown = turn(&works, &a, &b, "chassis.differential").abs();
        assert!((f64::from(crank_shown / crown) / total - 1.0).abs() < 0.01);
        assert!((f64::from(crank_shown / out) / ratio - 1.0).abs() < 0.01);
    }
}

#[test]
fn meshed_teeth_pass_at_the_same_speed() {
    let (p, works) = reference();
    let g = GearPlan::of(&p);
    let (a, b) = step(&works, &p, 1, 0.5, [0.036; 4]);
    let counter = turn(&works, &a, &b, "engine.shaft_counter");
    for (i, pair) in g.gears.iter().enumerate() {
        let Some(pair) = pair else { continue };
        let own = turn(&works, &a, &b, &format!("engine.gear_{}", i + 1));
        let gap = own * pair.high as f32 + counter * pair.low as f32;
        assert!(gap.abs() < 0.02, "rapport {} : {gap} dents", i + 1);
    }
    let idler = turn(&works, &a, &b, "engine.idler");
    let back = turn(&works, &a, &b, "engine.gear_r");
    assert!((idler * g.idler as f32 + counter * g.reverse.low as f32).abs() < 0.02);
    assert!((back * g.reverse.high as f32 + idler * g.idler as f32).abs() < 0.02);
}

#[test]
fn the_differential_shares_and_the_bearings_roll() {
    let (p, works) = reference();
    let (a, b) = step(&works, &p, 0, 0.0, [0.3, 0.3, 0.2, 0.4]);
    let names = works.names();
    let own = |wheel: &str| {
        let found = names.iter().find(|n| n.ends_with(wheel)).unwrap();
        turn(&works, &a, &b, found)
    };
    let crown = own(".differential");
    let (left, right) = (own(".side_gear_l"), own(".side_gear_r"));
    assert!(
        (crown.abs() - (left.abs() + right.abs()) * 0.5).abs() < 1e-3,
        "{left} {right} {crown}"
    );
    // En ligne droite, les satellites ne tournent pas sur leur axe : ils suivent la couronne.
    let (a, b) = step(&works, &p, 0, 0.0, [0.3; 4]);
    let i = index(
        &works,
        names.iter().find(|n| n.contains("satellite_1")).unwrap(),
    );
    let d = index(
        &works,
        names.iter().find(|n| n.ends_with(".differential")).unwrap(),
    );
    let around = Around::default();
    let moved =
        |m: &Mechanism| m.pose(&works.rig, d, &around).inverse() * m.pose(&works.rig, i, &around);
    assert!(moved(&a).abs_diff_eq(moved(&b), 1e-3));
    let hub = turn(&works, &a, &b, "chassis.bearing_inner_rl");
    let cage = turn(&works, &a, &b, "chassis.bearing_cage_rl");
    assert!((cage / hub - 0.41).abs() < 0.01, "cage {}", cage / hub);
    assert!((cage_ratio() - 0.41).abs() < 0.01 && (ball_ratio() - 2.75).abs() < 0.02);
}

#[test]
fn pistons_ride_the_crank_pins_and_the_chain_keeps_its_links() {
    let around = Around::default();
    for (n, layout) in [
        (4, EngineLayout::EnLigne),
        (8, EngineLayout::V),
        (6, EngineLayout::APlat),
    ] {
        let works = built(&RealCarParams::default(), n, layout);
        let e = works.rig.engine.clone().unwrap();
        let equipment = VehicleEquipment::default();
        let mut m = Mechanism::default();
        m.advance(&works.rig, &equipment, None, &drive(0.0, 0, [0.0; 4]), 0.0);
        let first: Vec<Mat4> = (0..works.pieces.len())
            .map(|i| m.pose(&works.rig, i, &around))
            .collect();
        for _ in 0..40 {
            m.advance(
                &works.rig,
                &equipment,
                None,
                &drive(1000.0, 0, [0.0; 4]),
                0.0031,
            );
            let level = m.rocked(&works.rig).inverse();
            for (c, cylinder) in e.cylinders.iter().enumerate() {
                let i = index(&works, &format!("engine.piston_{}", c + 1));
                let pose = level * m.pose(&works.rig, i, &around);
                let went = pose.transform_point3(works.rig.items[i].pivot)
                    - first[i].transform_point3(works.rig.items[i].pivot);
                let at = |degrees: f64| e.piston_height(degrees - f64::from(cylinder.fire));
                let wanted = at(m.crank_angle().to_degrees()) - at(0.0);
                assert!(
                    (went.length() - wanted.abs()).abs() < 4e-4,
                    "{n} {layout:?}, piston {} : {} au lieu de {wanted}",
                    c + 1,
                    went.length()
                );
            }
        }
    }
    let (_, works) = reference();
    for chain in &works.rig.chains {
        let links = 44.0;
        let at = |k: f64| {
            chain
                .link(f64::from(chain.length) * k / links, Vec3::ZERO)
                .w_axis
                .truncate()
        };
        for k in 0..44 {
            let gap = at(f64::from(k)).distance(at(f64::from(k + 1)));
            assert!(
                (gap * 44.0 / chain.length - 1.0).abs() < 0.12,
                "maillon {k} : {gap}"
            );
        }
    }
    assert!(!works.rig.chains.is_empty());
}

#[test]
fn one_puff_leaves_per_combustion_in_the_firing_order() {
    let (_, works) = reference();
    let e = works.rig.engine.clone().unwrap();
    let at = |crank: f64, dead: &dyn Fn(usize) -> bool| works.gas.puffs(&e, crank, 1.0, dead);
    let crank = TAU * 11.3;
    let puffs = at(crank, &|_| false);
    assert!(!puffs.is_empty());
    for p in &puffs {
        assert!(p.at.is_finite() && p.radius > 0.0);
    }
    let mut hot: Vec<_> = puffs.iter().collect();
    hot.sort_by(|a, b| a.travelled.total_cmp(&b.travelled));
    for w in hot.windows(2) {
        assert!(
            w[0].heat >= w[1].heat - 60.0,
            "les gaz refroidissent en s'éloignant"
        );
    }
    let fewer = at(crank, &|c| c == 1);
    assert!(fewer.len() < puffs.len() && fewer.iter().all(|p| p.cylinder != 1));
}

/// Plus forte bascule du bloc (degrés) entre `from` et `to` secondes, le moteur débrayé suivant
/// la pédale `gas(t)`, et temps au-delà duquel elle reste sous 0,3°.
fn rocking(faults: &crate::mechanics::Faults, gas: impl Fn(f32) -> f32) -> [f32; 3] {
    let (p, works) = reference();
    let mut car = crate::CarState {
        gear: 0,
        ..Default::default()
    };
    let mut m = Mechanism::default();
    let own = VehicleEquipment::default();
    let dt = 1.0 / 60.0;
    let (mut idle, mut blip, mut calm) = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in 0..600_u16 {
        let t = f32::from(i) * dt;
        car.gas = gas(t);
        crate::real::corner::rev(&p, &mut car, true, dt);
        let state = Drive {
            gas: car.gas,
            faults: faults.clone(),
            inertia: p.engine_inertia,
            ..drive(car.rpm, 0, [0.0; 4])
        };
        m.advance(&works.rig, &own, Some(&p), &state, dt);
        let lean = m.rocked(&works.rig).to_scale_rotation_translation().1;
        let lean = lean.to_axis_angle().1.to_degrees();
        if (3.0..5.0).contains(&t) {
            idle = idle.max(lean);
        } else if t >= 5.0 {
            blip = blip.max(lean);
            if lean > 0.3 {
                calm = t;
            }
        }
    }
    [idle, blip, calm]
}

#[test]
fn the_block_trembles_at_idle_and_leans_on_a_blip() {
    let foot = |t: f32| f32::from(u8::from((5.0..5.6).contains(&t)));
    let [idle, blip, calm] = rocking(&crate::mechanics::Faults::default(), foot);
    println!("ralenti {idle}°, coup de gaz {blip}°, calme {calm} s");
    assert!(idle > 0.03 && idle < 0.3, "ralenti {idle}°");
    assert!((2.5..=3.0).contains(&blip), "coup de gaz {blip}°");
    let loose = crate::mechanics::Faults {
        mount: true,
        ..Default::default()
    };
    let [shaken, thrown, _] = rocking(&loose, foot);
    assert!(shaken > idle && thrown > 1.4 * blip, "{shaken}° {thrown}°");
}

#[test]
fn pieces_taken_apart_stay_above_the_ground() {
    for (name, _) in PRESETS {
        let p = RealCarParams::preset(name).unwrap();
        let works = built(&p, 6, EngineLayout::V);
        let floor = place(&p, [None; 4], None).floor;
        for (item, piece) in works.rig.items.iter().zip(&works.pieces) {
            for (mesh, _) in &works.models[piece.shape].sharp.groups {
                for v in &mesh.positions {
                    let y = piece.rest.transform_point3(Vec3::from(*v)).y + piece.apart.y;
                    assert!(y > floor, "{name} : {} à {y} sous {floor}", item.name);
                }
            }
        }
    }
}

#[test]
fn each_part_of_the_engine_shows() {
    use se_audio::Exhaust;
    let p = RealCarParams::default();
    let base = EngineSound {
        cylinders: 8,
        layout: EngineLayout::V,
        displacement: 6.2,
        exhaust: Some(Exhaust {
            outlets: 2,
            muffler_l: 12.0,
            catalyst_l: 2.0,
            resonator_l: 0.0,
            ..Exhaust::default()
        }),
        ..EngineSound::default()
    };
    let make = |s: &EngineSound| {
        let plan = EnginePlan::of_sound(&sized(s, &p)).unwrap();
        let works = Works::build(Some(&plan), &GearPlan::of(&p), &place(&p, [None; 4], None));
        (plan, works)
    };
    let (plan, works) = make(&base);
    // La cylindrée demandée, pas celle du couple de la voiture.
    assert!((plan.displacement() - 6.2).abs() < 0.05);
    let has = |w: &Works, name: &str| w.names().contains(&name);
    // Deux lignes, sans la pièce absente ni compresseur.
    assert!(has(&works, "chassis.silencer") && has(&works, "chassis.silencer_2"));
    assert!(!has(&works, "chassis.resonator") && !has(&works, "engine.supercharger"));
    assert_eq!(works.gas.mains.len(), 2);
    let ends: Vec<f32> = (works.gas.mains.iter())
        .map(|m| m.last().unwrap().x)
        .collect();
    assert!((ends[0] - ends[1]).abs() > 0.4, "{ends:?}");

    let blown = EngineSound {
        supercharger: 0.8,
        ..base.clone()
    };
    let (_, blown) = make(&blown);
    assert!(has(&blown, "engine.supercharger") && has(&blown, "engine.pulley_blower"));

    // Le V s'ouvre, un silencieux plus gros est plus gros, un ordre choisi garde ses numéros.
    let wide = EngineSound {
        bank_angle: 120.0,
        firing_order: vec![1, 5, 2, 6, 3, 7, 4, 8],
        ..base.clone()
    };
    let (wide, _) = make(&wide);
    assert!((wide.banks[1] - plan.banks[1]).to_degrees() > 14.0);
    assert_eq!(wide.firing_order(), [1, 5, 2, 6, 3, 7, 4, 8]);
    let radius = |w: &Works| w.rig.items[index(w, "chassis.silencer")].radius;
    let mut quiet = base.clone();
    if let Some(e) = &mut quiet.exhaust {
        e.muffler_l = 20.0;
    }
    assert!(radius(&make(&quiet).1) > radius(&works) * 1.1);
}

//! Bateaux et sous-marins (phase 168) : les critères de la feuille de route, mesurés dans la
//! même physique qu'en jeu.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bevy_ecs::prelude::World;
use glam::{EulerRot, Quat, Vec2, Vec3};
use se_ecs::{EntityId, Transform3d};
use se_vehicle::controls::{BUTTON_THROTTLE_DOWN, drive_input};
use se_vehicle::machine::{Core, breach_of};
use se_vehicle::physics::{initial_state, step};
use se_vehicle::workshop::{Design, Part, PartKind, describe, example};
use se_vehicle::{Built, Ground, Vehicle, VehicleKind, VehicleParams, VehicleState};

/// Eau sans fin de profondeur donnée, avec vent, courant et houle.
#[derive(Clone, Copy)]
struct Sea {
    depth: f32,
    wind: Vec3,
    current: Vec3,
    /// Creux et longueur d'une houle qui court le long de X.
    swell: (f32, f32),
}

const CALM: Sea = Sea {
    depth: 400.0,
    wind: Vec3::ZERO,
    current: Vec3::ZERO,
    swell: (0.0, 1.0),
};

impl Ground for Sea {
    fn height(&self, _: f32, _: f32) -> f32 {
        -self.depth
    }

    fn normal(&self, _: f32, _: f32) -> Vec3 {
        Vec3::Y
    }

    fn water_level(&self, x: f32, _: f32) -> Option<f32> {
        let (height, length) = self.swell;
        Some(0.5 * height * (x * std::f32::consts::TAU / length).sin())
    }

    fn wind(&self, _: Vec3) -> Vec3 {
        self.wind
    }

    fn current(&self, _: Vec3) -> Vec3 {
        self.current
    }
}

struct Trial {
    params: VehicleParams,
    sea: Sea,
    s: VehicleState,
}

impl Trial {
    fn new(design: &Design, sea: Sea) -> Self {
        let params = VehicleParams::Built(Arc::new(design.assemble().unwrap()));
        let s = initial_state(&params, &sea, Vec2::ZERO, None, 0.0);
        Self { params, sea, s }
    }

    fn built(&self) -> &Built {
        self.params.built().unwrap()
    }

    fn machine(&self) -> &se_vehicle::machine::Machine {
        match &self.built().core {
            Core::Machine(m) => m,
            Core::Car(_) => panic!("une coque attendue"),
        }
    }

    fn run(&mut self, seconds: f32, keys: (i8, i8, u8)) {
        for _ in 0..(seconds * 20.0) as u32 {
            let input = drive_input(keys.0, keys.1, keys.2);
            self.s = step(&self.params, &self.s, input, &self.sea, 0.05);
        }
    }

    /// Gîte (degrés), 180 la quille en l'air.
    fn heel(&self) -> f32 {
        (self.s.rotation() * Vec3::Y)
            .y
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees()
    }
}

/// Coque nue, chargée d'un poids au centre.
fn hull(size: [f32; 3], sections: serde_json::Value, mass: f32, weight_at: f32) -> Design {
    let mut design = Design::new(
        VehicleKind::Boat,
        vec![
            Part::new("coque", PartKind::Hull, [0.0; 3], size).weighing(mass * 0.2),
            Part::new(
                "charge",
                PartKind::Load,
                [0.0, weight_at, 0.0],
                [0.5, 0.2, 1.0],
            )
            .weighing(mass * 0.8),
        ],
    );
    design
        .edit("coque", &serde_json::json!({ "sections": sections }))
        .unwrap();
    design
}

#[test]
fn the_draft_of_simple_hulls_follows_archimedes_within_2_percent() {
    // Barge : m / (ρ L l). Coin (fond en V) : l'aire immergée est d² l / h. Cylindre : la
    // moitié du volume est sous l'eau quand il pèse la moitié de son volume d'eau.
    let (l, w, h) = (8.0f32, 3.0f32, 2.0f32);
    let barge = serde_json::json!([[-1, 1, -1, 1, 60], [1, 1, -1, 1, 60]]);
    let wedge = serde_json::json!([[-1, 1, -1, 1, 1], [1, 1, -1, 1, 1]]);
    let tube = serde_json::json!([[-1, 1, -1, 1, 2], [1, 1, -1, 1, 2]]);
    let disc = std::f32::consts::FRAC_PI_4 * h * h * l * 1000.0;
    for (name, size, form, mass, draft) in [
        ("barge", [w, h, l], &barge, 24_000.0, 1.0),
        ("barge légère", [w, h, l], &barge, 9_600.0, 0.4),
        ("coin", [w, h, l], &wedge, 6_000.0, (6.0 / l * h / w).sqrt()),
        ("cylindre", [h, h, l], &tube, 0.5 * disc, 1.0),
    ] {
        let mut t = Trial::new(&hull(size, form.clone(), mass, -0.8), CALM);
        t.run(20.0, (0, 0, 0));
        assert!(t.heel() < 0.5, "{name} : gîte de {}", t.heel());
        let measured = 0.5 * h - t.s.position.y;
        println!("{name} : {measured:.4} m pour {draft:.4}");
        assert!(
            (measured / draft - 1.0).abs() < 0.02,
            "{name} : {measured} m au lieu de {draft}"
        );
    }
}

#[test]
fn a_boat_loaded_too_high_capsizes() {
    let pushed = |weight: f32, height: f32| {
        let mut design = example("bateau").unwrap();
        design.parts.push(
            Part::new(
                "cargaison",
                PartKind::Load,
                [0.0, height, 0.0],
                [0.6, 0.6, 0.6],
            )
            .weighing(weight),
        );
        let built = design.assemble().unwrap();
        let warned = built.warnings.iter().any(|w| w.contains("chavire"));
        let mut t = Trial::new(&design, CALM);
        t.s.roll = 0.05;
        t.run(40.0, (0, 0, 0));
        println!(
            "{weight} kg à {height} m : GM {:.2} m, sans retour à {:?}°, gîte finale {:.0}°",
            t.machine().hydro.as_ref().unwrap().metacentre,
            t.machine().capsize_angle(),
            t.heel()
        );
        (t.heel(), warned)
    };
    // La même charge, au fond puis en haut d'un mât.
    let (low, warned) = pushed(450.0, 0.0);
    assert!(low < 5.0 && !warned, "chargé en bas : gîte de {low}°");
    let (high, warned) = pushed(450.0, 3.0);
    assert!(high > 90.0 && warned, "chargé en haut : gîte de {high}°");
}

#[test]
fn a_heeled_boat_comes_back_until_its_point_of_no_return() {
    let design = example("bateau").unwrap();
    let limit = Trial::new(&design, CALM).machine().capsize_angle().unwrap();
    for (angle, returns) in [(limit - 12.0, true), (limit + 12.0, false)] {
        let mut t = Trial::new(&design, CALM);
        t.s.roll = angle.to_radians();
        // Tenu à la gîte, à la hauteur qui le porte, puis lâché.
        let turn = Quat::from_euler(EulerRot::YXZ, 0.0, 0.0, t.s.roll);
        let level = t.machine().waterline(turn, t.machine().mass).unwrap();
        t.s.position = Vec3::Y * -level - turn * t.machine().cg;
        t.run(40.0, (0, 0, 0));
        println!("lâché à {angle}° (limite {limit}°) : {:.0}°", t.heel());
        assert_eq!(t.heel() < 20.0, returns, "lâché à {angle}° : {}°", t.heel());
    }
}

#[test]
fn compartments_keep_a_holed_boat_afloat_until_too_many_are_open() {
    let mut design = example("bateau").unwrap();
    design
        .edit("coque", &serde_json::json!({ "compartments": 4 }))
        .unwrap();
    let holed = |open: &[usize]| {
        let mut t = Trial::new(&design, CALM);
        for i in open {
            t.s.machine.breach[*i] = breach_of(0.02);
        }
        t.run(180.0, (0, 0, 0));
        println!(
            "percé en {open:?} : eau {:?}, hauteur {:.1} m",
            t.s.machine.water, t.s.position.y
        );
        t
    };
    let one = holed(&[1]);
    assert!(one.s.position.y > -1.0);
    // L'eau s'arrête au niveau du dehors, dans le seul compartiment ouvert.
    assert!(one.s.machine.water[1] > 0.2 && one.s.machine.water[0] == 0.0);
    let all = holed(&[0, 1, 2, 3]);
    assert!(all.s.position.y < -50.0, "il doit couler");

    // Le débit d'une voie d'eau suit Torricelli : C A √(2 g h).
    let mut t = Trial::new(&design, CALM);
    t.s.machine.breach[1] = breach_of(0.001);
    let area = se_vehicle::machine::breach_area(t.s.machine.breach[1]);
    t.run(4.0, (0, 0, 0));
    let entered = t.machine().flooded(&t.s.machine.water) / 1000.0;
    // Trou à 8 % de la hauteur de la coque, mesurée à ce compartiment.
    let head = t.machine().hydro.as_ref().unwrap().draft - 0.08;
    let law = 0.6 * area * (2.0 * 9.81 * head).sqrt() * 4.0;
    assert!((entered / law - 1.0).abs() < 0.2, "{entered} m³ pour {law}");
}

#[test]
fn a_balanced_submarine_holds_its_depth_then_its_hull_gives_way() {
    let mut t = Trial::new(&example("sous-marin").unwrap(), CALM);
    let limit = t.machine().crush().unwrap();
    assert!(t.machine().dive_trim().unwrap().abs() < 3.0);
    println!("limite calculée : {limit:.1} m");
    assert!((60.0..380.0).contains(&limit), "{limit}");
    t.run(40.0, (0, 0, BUTTON_THROTTLE_DOWN));
    t.run(20.0, (0, 0, 0));
    let from = t.s.position.y;
    assert!(from < -5.0, "il a plongé à {from} m");
    t.run(120.0, (0, 0, 0));
    println!("de {from:.2} à {:.2} m en deux minutes", t.s.position.y);
    assert!((t.s.position.y - from).abs() < 0.5);
    assert_eq!(t.s.machine.breach, [0; 6]);
    // Il descend : intact au-dessus de la limite, ouvert juste dessous.
    let mut last = 0.0;
    for _ in 0..12_000 {
        last = -(t.s.position + t.s.rotation() * Vec3::ZERO).y;
        t.run(0.05, (0, 0, BUTTON_THROTTLE_DOWN));
        if t.s.machine.breach[0] > 0 {
            break;
        }
    }
    println!("rupture à {last:.1} m");
    assert!((last / limit - 1.0).abs() < 0.02, "{last} m pour {limit}");
    t.run(30.0, (0, 0, 0));
    assert!(t.s.position.y < -limit - 5.0, "plein d'eau, il coule");
}

#[test]
fn compressed_air_runs_out_faster_when_deep() {
    let design = {
        let mut d = example("sous-marin").unwrap();
        for name in ["ballast avant", "ballast arrière"] {
            d.edit(name, &serde_json::json!({ "air": 4 })).unwrap();
        }
        d
    };
    let spent = |depth: f32| {
        let mut t = Trial::new(&design, CALM);
        t.s.position.y = -depth;
        t.s.machine.ballast = 0.8;
        t.run(2.0, (0, 0, se_vehicle::controls::BUTTON_THROTTLE_UP));
        t.s.machine.air / (0.8 - t.s.machine.ballast)
    };
    // Boyle et Mariotte : (10,3 + 40) / (10,3 + 10) fois plus d'air à 40 m qu'à 10 m.
    let ratio = spent(40.0) / spent(10.0);
    assert!((ratio / 2.48 - 1.0).abs() < 0.1, "{ratio}");
}

#[test]
fn a_sailboat_goes_where_the_wind_allows() {
    // Vent du nord (il souffle vers le sud, +Z) de 7 m/s ; cap compté depuis le vent.
    let wind = Vec3::Z * 7.0;
    let sail = |heading: f32| {
        let sea = Sea { wind, ..CALM };
        let mut t = Trial::new(&example("voilier").unwrap(), sea);
        t.s.yaw = heading.to_radians();
        // Un barreur tient le cap.
        for _ in 0..1800 {
            let error = se_vehicle::physics::wrap_angle(t.s.yaw - heading.to_radians());
            let x = if error > 0.02 {
                1
            } else if error < -0.02 {
                -1
            } else {
                0
            };
            t.run(0.05, (1, x, 0));
        }
        let v = t.s.velocity;
        println!(
            "à {heading}° du vent : {:.2} m/s, au vent {:.2} m/s, gîte {:.0}°",
            v.length(),
            -v.z,
            t.heel()
        );
        v
    };
    let mut fastest = 0.0f32;
    for heading in [60.0, 90.0, 120.0, 180.0] {
        let v = sail(heading).length();
        assert!((1.2..6.0).contains(&v), "{heading}° : {v} m/s");
        fastest = fastest.max(v);
    }
    // Au près, il gagne au vent ; face au vent, il n'avance pas.
    assert!(-sail(48.0).z > 0.5);
    assert!(-sail(0.0).z < 0.2);
    assert!(sail(90.0).length() > sail(180.0).length() * 0.9);
}

#[test]
fn waves_rock_the_boat_and_a_current_carries_it() {
    let design = example("bateau").unwrap();
    let mut t = Trial::new(
        &design,
        Sea {
            swell: (0.8, 12.0),
            ..CALM
        },
    );
    t.run(10.0, (0, 0, 0));
    // En travers de la houle, il prend la pente de l'eau.
    assert!(t.heel() > 1.0, "{}", t.heel());
    let mut t = Trial::new(
        &design,
        Sea {
            current: Vec3::X * 1.5,
            ..CALM
        },
    );
    t.run(40.0, (0, 0, 0));
    println!("courant : {}", t.s.velocity);
    assert!((t.s.velocity.x - 1.5).abs() < 0.2);
}

/// Un hors-bord très puissant se soulève et glisse, au lieu de se cabrer et de se retourner.
#[test]
fn a_fast_boat_rises_on_the_water_and_stays_upright() {
    let chop = Sea {
        swell: (0.2, 14.0),
        ..CALM
    };
    for (text, sea, least) in [
        ("un hors-bord 200 km/h", CALM, 190.0),
        ("un bateau", chop, 80.0),
    ] {
        let mut t = Trial::new(&describe(text).unwrap().design, sea);
        let rest = t.s.position.y;
        let mut lean = 0.0f32;
        // Tout droit, puis un virage serré sans lever le pied.
        for i in 0..1400 {
            let turn = i8::from(i > 1200);
            t.s = step(&t.params, &t.s, drive_input(1, turn, 0), &t.sea, 0.05);
            lean = lean.max(t.s.pitch.abs()).max(t.s.roll.abs());
            if i == 1200 {
                let kmh = t.s.ground_speed() * 3.6;
                println!("{kmh:.0} km/h, soulevé de {:.2} m", t.s.position.y - rest);
                assert!(kmh > least, "{kmh}");
                assert!(sea.swell.0 > 0.0 || t.s.position.y > rest + 0.15);
            }
        }
        println!("penché de {:.0}° au plus", lean.to_degrees());
        assert!(lean < 0.8, "{}", lean.to_degrees());
    }
}

#[test]
fn a_submarine_without_rudder_keeps_its_heading() {
    let mut t = Trial::new(&example("sous-marin").unwrap(), CALM);
    for i in 0..12 {
        let keys = if i < 4 { BUTTON_THROTTLE_DOWN } else { 0 };
        t.run(10.0, (0, 0, keys));
        println!(
            "{} s : cap {:.2}°, gîte {:.2}°, assiette {:.2}°, z {:.1}, {}",
            (i + 1) * 10,
            t.s.yaw.to_degrees(),
            t.s.roll.to_degrees(),
            t.s.pitch.to_degrees(),
            t.s.position.z,
            t.s.velocity
        );
    }
    assert!(t.s.yaw.abs() < 0.02, "{}°", t.s.yaw.to_degrees());
}

/// Coût d'une flotte dans la houle : `cargo test --release -p se_vehicle --test naval -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer en release"]
fn a_fleet_of_a_hundred_costs_little() {
    let sea = Sea {
        swell: (1.0, 30.0),
        wind: Vec3::Z * 7.0,
        ..CALM
    };
    for (name, count) in [
        ("bateau", 100),
        ("voilier", 100),
        ("sous-marin", 100),
        ("avion", 100),
        ("berline", 100),
        ("drone", 100),
    ] {
        let mut boat = Trial::new(&example(name).unwrap(), sea);
        let input = drive_input(1, 0, 0);
        boat.s = step(&boat.params, &boat.s, input, &boat.sea, 0.05);
        let ticks = 100;
        let started = std::time::Instant::now();
        for _ in 0..ticks * count {
            boat.s = step(&boat.params, &boat.s, input, &boat.sea, 0.05);
        }
        let ms = started.elapsed().as_secs_f64() * 1e3 / f64::from(ticks);
        println!("{count} × {name} : {ms:.2} ms par tick");
        assert!(ms < 20.0, "{name} : {ms} ms");
    }
}

/// Aborde un bateau de 6 m par son pareil. `own` et `speed` : vitesses des deux (m/s), `angle` :
/// entre leurs caps (degrés). Renvoie la plus forte gîte et la gîte finale du premier. L'abordeur
/// garde les gaz ; l'abordé aussi s'il faisait route.
fn ram(own: f32, speed: f32, angle: f32, offset: f32) -> (f32, f32) {
    let mut boats = [(); 2].map(|()| Trial::new(&describe("un bateau").unwrap().design, CALM));
    let yaw = angle.to_radians();
    let ahead = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
    // Rencontre près de l'origine.
    boats[0].s.position += Vec3::Z * own * 0.5;
    boats[0].s.velocity = Vec3::NEG_Z * own;
    boats[0].s.speed = own;
    boats[1].s.position += Vec3::Z * offset - ahead * (5.0 + speed * 0.5);
    boats[1].s.yaw = yaw;
    boats[1].s.velocity = ahead * speed;
    boats[1].s.speed = speed;
    let mut world = World::new();
    let ids = [0, 1].map(|i: usize| {
        let vehicle = Vehicle {
            type_name: String::new(),
            cabin: Default::default(),
            params: boats[i].params.clone(),
            seats: 0,
        };
        world
            .spawn((
                EntityId(i as u64 + 1),
                vehicle,
                boats[i].s,
                Transform3d::default(),
            ))
            .id()
    });
    let (mut most, mut hit) = (0.0f32, false);
    for _ in 0..200 {
        for ((boat, id), gas) in boats.iter_mut().zip(ids).zip([own > 0.0, true]) {
            let gas = i8::from(gas);
            boat.run(0.05, (gas, 0, 0));
            *world.get_mut::<VehicleState>(id).unwrap() = boat.s;
        }
        se_vehicle::vehicle_collisions(&mut world, 0.05);
        for (boat, id) in boats.iter_mut().zip(ids) {
            let after = *world.get::<VehicleState>(id).unwrap();
            hit |= (after.velocity - boat.s.velocity).length() > 0.3;
            boat.s = after;
        }
        most = most.max(boats[0].heel());
    }
    assert!(hit, "les bateaux se sont manqués");
    (most, boats[0].heel())
}

#[test]
fn a_small_boat_rammed_from_the_side_heels_and_comes_back() {
    for speed in [5.0, 8.0, 15.0] {
        for angle in [90.0, 60.0, 30.0] {
            for offset in [0.0, 1.5] {
                let (most, end) = ram(0.0, speed, angle, offset);
                assert!(
                    most < 45.0 && end < 15.0,
                    "abordé à {speed} m/s sous {angle}°, décalé de {offset} m : gîte {most:.0}°, \
                     puis {end:.0}°"
                );
            }
        }
    }
    // Deux coureurs à 54 km/h qui se frottent restent à flot.
    let (most, end) = ram(15.0, 15.0, 30.0, 0.0);
    assert!(most < 30.0 && end < 20.0, "gîte {most:.0}°, puis {end:.0}°");
}

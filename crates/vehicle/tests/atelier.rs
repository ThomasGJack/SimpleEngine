//! Atelier de véhicules (phase 166) : chaque exemple s'assemble, roule, flotte ou vole, et
//! suit au banc les lois du mouvement.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use glam::Vec3;
use se_vehicle::machine::bench::trial;
use se_vehicle::workshop::{EXAMPLES, convert, describe, example, glb};
use se_vehicle::{Built, VehicleKind, VehicleParams, VehicleType};

fn build(name: &str) -> Built {
    example(name).unwrap().assemble().unwrap()
}

#[test]
fn every_example_works() {
    // Une famille par fil : le banc complet dure quelques secondes en débogage.
    std::thread::scope(|scope| {
        let runs: Vec<_> = EXAMPLES
            .iter()
            .map(|e| {
                scope.spawn(move || {
                    let built = build(e.name);
                    assert_eq!(built.family, e.family);
                    assert!(built.warnings.is_empty(), "{} {:?}", e.name, built.warnings);
                    let t = trial(&built, 0.0);
                    let text =
                        format!("== {} ({:.0} kg)\n{}", e.name, t.mass, t.lines().join("\n"));
                    println!("{text}");
                    (t.passed(), text)
                })
            })
            .collect();
        let failed: Vec<String> = runs
            .into_iter()
            .map(|r| r.join().unwrap())
            .filter(|(ok, _)| !ok)
            .map(|(_, text)| text)
            .collect();
        assert!(failed.is_empty(), "{}", failed.join("\n"));
    });
}

#[test]
fn a_sentence_makes_a_vehicle_of_every_family() {
    for (text, family, mass) in [
        (
            "fais une berline de 1 500 kg à traction",
            VehicleKind::Car,
            Some(1500.0),
        ),
        (
            "un camion de 12 tonnes et 400 ch",
            VehicleKind::Car,
            Some(12_000.0),
        ),
        ("une citadine électrique", VehicleKind::Car, None),
        ("une moto de 200 kg", VehicleKind::Moto, Some(200.0)),
        ("un bateau de 8 m avec 300 chevaux", VehicleKind::Boat, None),
        ("un avion de 1,2 t", VehicleKind::Plane, Some(1200.0)),
        (
            "un hélicoptère de 2 tonnes",
            VehicleKind::Helicopter,
            Some(2000.0),
        ),
        ("un petit drone", VehicleKind::Helicopter, None),
        (
            "un sous-marin de 40 t",
            VehicleKind::Submarine,
            Some(40_000.0),
        ),
        (
            "un vaisseau spatial de 10 tonnes",
            VehicleKind::Spaceship,
            Some(10_000.0),
        ),
    ] {
        let d = describe(text).unwrap_or_else(|e| panic!("{text} : {e}"));
        let built = d.design.assemble().unwrap();
        assert_eq!(built.family, family, "{text}");
        if let Some(m) = mass {
            assert!(
                (built.masses.mass / m - 1.0).abs() < 0.02,
                "{text} : {} kg",
                built.masses.mass
            );
        }
        let t = trial(&built, 0.0);
        assert!(t.passed(), "{text}\n{}", t.lines().join("\n"));
    }
    let sedan = describe("berline de 1 500 kg à traction").unwrap();
    let wheels: Vec<_> = sedan
        .design
        .parts
        .iter()
        .filter(|p| p.kind.name() == "wheel")
        .collect();
    assert_eq!(wheels[0].get("drive"), 1.0);
    assert_eq!(wheels[1].get("drive"), 0.0);
    let err = describe("un grille-pain").unwrap_err();
    assert!(
        err.contains("berline") && err.contains("sous-marin"),
        "{err}"
    );
}

#[test]
fn old_vehicles_become_parts_and_keep_their_pace() {
    for kind in VehicleKind::ALL {
        let old = VehicleParams::default_for(kind);
        if kind == VehicleKind::Horse {
            assert!(convert(&old).is_err());
            continue;
        }
        let new = convert(&old).unwrap().assemble().unwrap();
        assert_eq!(new.family, kind);
        let ratio = new.top_speed() / old.top_speed();
        assert!((0.9..1.1).contains(&ratio), "{kind:?} : pointe × {ratio}");
    }
    for (name, _) in se_vehicle::PRESETS {
        let old = VehicleType::preset(name).unwrap().params;
        let car = *old.real_car().unwrap();
        let built = convert(&old)
            .unwrap()
            .assemble()
            .unwrap_or_else(|e| panic!("{name} : {e}"));
        let new = VehicleParams::Built(Arc::new(built));
        let p = new.real_car().unwrap();
        for (what, a, b, slack) in [
            ("masse", p.mass, car.mass, 0.02),
            ("puissance", p.power_kw, car.power_kw, 0.01),
            ("empattement", p.wheelbase, car.wheelbase, 0.01),
            (
                "hauteur du centre de gravité",
                p.cg_height,
                car.cg_height,
                0.06,
            ),
            ("poids sur l'avant", p.front_weight, car.front_weight, 0.03),
            ("pointe", p.top_speed(), car.top_speed(), 0.05),
            ("freinage", p.brake_force, car.brake_force, 0.02),
        ] {
            assert!(
                (a / b - 1.0).abs() < slack,
                "{name}, {what} : {a} au lieu de {b}"
            );
        }
    }
}

#[test]
fn the_plan_alone_travels_and_gives_the_same_vehicle() {
    for e in EXAMPLES {
        let built = build(e.name);
        let params = VehicleParams::Built(Arc::new(built.clone()));
        let text = serde_json::to_string(&params).unwrap();
        let back: VehicleParams = serde_json::from_str(&text).unwrap();
        let there = back.built().unwrap();
        assert_eq!(there.design, built.design, "{}", e.name);
        assert_eq!(there.core, built.core, "{}", e.name);
        // Le fichier aussi, en TOML.
        let ty = VehicleType {
            cabin: Default::default(),
            params,
            ..VehicleType::builtin(e.family)
        };
        let file = ty.to_toml();
        let read = VehicleType::from_toml(&file, "essai").unwrap();
        assert_eq!(read.params.built().unwrap().core, built.core, "{}", e.name);
        assert_eq!(&glb(e.name, &built.design)[..4], b"glTF");
    }
}

#[test]
fn parts_change_the_vehicle_and_mistakes_are_explained() {
    let base = VehicleParams::Built(Arc::new(build("berline")));
    let patch = |v: serde_json::Value| base.merged(&v);
    let strong = patch(serde_json::json!({ "parts": { "moteur": { "power_kw": 220 } } })).unwrap();
    assert!(strong.top_speed() > base.top_speed() * 1.15);
    let heavy = patch(serde_json::json!({ "parts": { "coffre plein": {
        "kind": "load", "position": [0, 0.2, 1.7], "size": [1, 0.4, 0.6], "mass": 300
    } } }))
    .unwrap();
    let (a, b) = (base.built().unwrap().masses, heavy.built().unwrap().masses);
    assert!((b.mass - a.mass - 300.0).abs() < 0.1);
    // Le centre de gravité recule de m·d / M.
    let moved = 300.0 * (1.7 - a.center.z) / b.mass;
    assert!((b.center.z - a.center.z - moved).abs() < 1e-3);
    for (bad, says) in [
        (
            serde_json::json!({ "parts": { "moteur": { "turbo": 2 } } }),
            "power_kw",
        ),
        (
            serde_json::json!({ "parts": { "réacteur": { "power_kw": 2 } } }),
            "moteur",
        ),
        (serde_json::json!({ "parts": { "moteur": null } }), "moteur"),
        (
            serde_json::json!({ "parts": { "roue avant": { "steer": 0 } } }),
            "steer",
        ),
        (
            serde_json::json!({ "parts": { "châssis": { "material": "kryptonite" } } }),
            "kryptonite",
        ),
        (serde_json::json!({ "grip": 2 }), "assist"),
    ] {
        let err = patch(bad.clone()).unwrap_err();
        assert!(err.contains(says), "{bad} : {err}");
    }
    // Matériau : la même pièce en fibre de carbone pèse la densité du carbone.
    let mass = |name: &str| {
        let json =
            serde_json::json!({ "parts": { "châssis": { "material": name, "solid": 0.05 } } });
        let all = patch(json).unwrap().built().unwrap().masses.mass;
        all - (a.mass - 0.3 * 1450.0)
    };
    let ratio = mass("steel") / mass("cfrp");
    assert!((4.5..5.5).contains(&ratio), "acier ÷ carbone : {ratio}");
}

#[test]
fn a_shock_breaks_the_side_it_hits() {
    let built = build("berline");
    let mut health = [100u8; se_vehicle::MAX_PARTS];
    // Arrêtée net en marche avant : la vitesse change vers l'arrière.
    built.strike(&mut health, Vec3::Z * 14.0);
    let of = |name: &str| {
        let i = built.fitted.iter().position(|p| p.name == name).unwrap();
        health[i]
    };
    assert!(of("moteur") < 75, "moteur avant : {} %", of("moteur"));
    assert!(
        of("réservoir") > 95,
        "réservoir arrière : {} %",
        of("réservoir")
    );
}

/// Terrain plat balayé par un vent régulier.
struct Windy(Vec3);

impl se_vehicle::Ground for Windy {
    fn height(&self, _: f32, _: f32) -> f32 {
        0.0
    }

    fn water_level(&self, _: f32, _: f32) -> Option<f32> {
        None
    }

    fn wind(&self, _: Vec3) -> Vec3 {
        self.0
    }
}

/// État après `seconds` de vol ou d'arrêt, sans autre commande que `gas`.
fn left_alone(
    name: &str,
    wind: Vec3,
    height: Option<f32>,
    seconds: u32,
) -> se_vehicle::VehicleState {
    let params = VehicleParams::Built(Arc::new(build(name)));
    let ground = Windy(wind);
    let mut s = se_vehicle::physics::initial_state(&params, &ground, glam::Vec2::ZERO, height, 0.0);
    for _ in 0..seconds * 20 {
        s = se_vehicle::step(&params, &s, se_net::MoveInput::default(), &ground, 0.05);
    }
    s
}

#[test]
fn the_wind_carries_what_flies_and_spares_what_is_parked() {
    let wind = Vec3::new(8.0, 0.0, 0.0);
    for name in EXAMPLES.iter().map(|e| e.name) {
        let family = build(name).family;
        if matches!(family, VehicleKind::Car | VehicleKind::Moto) {
            let parked = left_alone(name, wind, None, 20).position;
            println!("{name} garé : {parked}");
            assert!(
                parked.x.abs() < 0.3 && parked.z.abs() < 0.3,
                "{name} garé : {parked}"
            );
        }
        if matches!(family, VehicleKind::Plane | VehicleKind::Helicopter) {
            let calm = left_alone(name, Vec3::ZERO, Some(200.0), 20);
            let blown = left_alone(name, wind, Some(200.0), 20);
            let drift = blown.position - calm.position;
            println!("{name} : dérive de {drift}, vitesse {}", blown.velocity);
            // Poussé par l'air, jamais plus vite que lui ; l'hélicoptère finit par compenser.
            let push = blown.velocity.x - calm.velocity.x;
            assert!(drift.x > 3.0 && push < 8.5, "{name} : {drift}, {push} m/s");
        }
    }
}

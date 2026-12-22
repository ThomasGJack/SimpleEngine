//! Critère de la phase 155, sur le moteur sans fenêtre : circuits de référence, câble trop fin,
//! électrocution, eau, foudre, aimants.
#![allow(clippy::unwrap_used)]

use se_combat::Health;
use se_command::{Command, EntityId, Signal, Signals};
use se_core::Engine;
use se_ecs::{
    Bolt, Cable, Electric, Environment, Fault, Heat, LivingSky, Power, Transform3d, WeatherSystem,
    WeatherSystemKind, find_entity,
};
use se_electric::{
    CableRequest, DeviceRequest, MagnetRequest, StrikeRequest, cable_command, describe_circuit,
    device_command, magnet_command, strike_command,
};
use serde_json::{Value, json};

struct Scene(Engine);

impl Scene {
    fn new() -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_combat::register_components(&mut engine.registry).unwrap();
        se_physics::register_physics3d_components(&mut engine.registry).unwrap();
        se_liquid::install_liquids(&mut engine);
        se_heat::install_heat(&mut engine);
        se_electric::install_electricity(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
        Self(engine)
    }

    fn run(&mut self, command: Command) {
        command.apply(&mut self.0.world, &self.0.registry).unwrap();
    }

    fn device(&mut self, request: Value) -> u64 {
        let request: DeviceRequest = serde_json::from_value(request).unwrap();
        let plan = device_command(&mut self.0.world, &request).unwrap();
        self.run(plan.command);
        plan.id.0
    }

    /// Câble presque parfait, sauf demande contraire.
    fn cable(&mut self, mut request: Value) -> u64 {
        for (name, value) in [("section", json!(100)), ("length", json!(0.1))] {
            if request.get(name).is_none() {
                request[name] = value;
            }
        }
        let request: CableRequest = serde_json::from_value(request).unwrap();
        let plan = cable_command(&mut self.0.world, &request).unwrap();
        self.run(plan.command);
        plan.id.0
    }

    /// Fil simple d'une borne à l'autre.
    fn wire(&mut self, from: (u64, &str), to: (u64, &str)) {
        self.cable(
            json!({ "from": from.0, "from_pole": from.1, "to": to.0, "to_pole": to.1, "wires": 1 }),
        );
    }

    fn entity(&mut self, components: Value) -> u64 {
        let id = self
            .0
            .world
            .get_resource_or_insert_with(se_command::IdAllocator::default)
            .allocate();
        self.run(Command::CreateEntity {
            id: Some(id),
            components: serde_json::from_value(components).unwrap(),
            scene_order: None,
        });
        id.0
    }

    fn block(&mut self, material: &str, at: [f32; 3], size: [f32; 3], moves: bool) -> u64 {
        let mut c = json!({
            "Transform3d": { "translation": at },
            "RealMaterial": { "material": material },
            "Collider3d": { "shape": { "box": { "half_extents": size.map(|s| s / 2.0) } } },
        });
        if moves {
            c["RigidBody3d"] = json!({ "kind": "dynamic" });
            c["Collider3d"]["density"] = json!(7850);
        }
        self.entity(c)
    }

    fn person(&mut self, at: [f32; 3]) -> u64 {
        self.entity(json!({ "Transform3d": { "translation": at },
                            "Health": { "current": 100, "max": 100 } }))
    }

    fn seconds(&mut self, s: f64) {
        self.0.run_ticks((s * 20.0).round() as u64);
    }

    fn get<T: bevy_ecs::component::Component + Clone>(&mut self, id: u64) -> Option<T> {
        let e = find_entity(&mut self.0.world, EntityId(id))?;
        self.0.world.get::<T>(e).cloned()
    }

    fn power(&mut self, id: u64) -> Power {
        self.get(id).unwrap()
    }
}

fn near(got: f32, want: f64, what: &str) {
    let got = f64::from(got).abs();
    assert!(
        (got - want).abs() <= 0.01 * want.abs(),
        "{what} : {got} au lieu de {want}"
    );
    println!("{what} : {got} (référence {want:.4})");
}

const BIG: f64 = 1e6;

#[test]
fn ten_reference_circuits_are_right_within_one_percent() {
    let battery = |volts: f64, ohms: f64| json!({ "kind": "battery", "volts": volts, "watt_hours": BIG, "ohms": ohms });
    let resistor = |ohms: f64| json!({ "kind": "resistor", "ohms": ohms });

    // 1. Loi d'Ohm.
    let mut s = Scene::new();
    let b = s.device(battery(12.0, 1e-6));
    let r = s.device(resistor(6.0));
    s.cable(json!({ "from": b, "to": r }));
    s.seconds(0.1);
    near(s.power(r).amps, 2.0, "1. loi d'Ohm, A");

    // 2. Série : diviseur de tension.
    let mut s = Scene::new();
    let b = s.device(battery(9.0, 1e-6));
    let (r1, r2) = (s.device(resistor(100.0)), s.device(resistor(200.0)));
    s.wire((b, "+"), (r1, "+"));
    s.wire((r1, "-"), (r2, "+"));
    s.wire((r2, "-"), (b, "-"));
    s.seconds(0.1);
    near(s.power(r2).volts, 6.0, "2. diviseur, V");

    // 3. Parallèle.
    let mut s = Scene::new();
    let b = s.device(battery(12.0, 1e-6));
    for ohms in [4.0, 6.0, 12.0] {
        let r = s.device(resistor(ohms));
        s.cable(json!({ "from": b, "to": r }));
    }
    s.seconds(0.1);
    near(s.power(b).amps, 6.0, "3. parallèle, A");

    // 4. Résistance interne d'une pile.
    let mut s = Scene::new();
    let b = s.device(battery(1.5, 0.5));
    let r = s.device(resistor(1.0));
    s.cable(json!({ "from": b, "to": r }));
    s.seconds(0.1);
    near(s.power(r).volts, 1.0, "4. pile en charge, V");

    // 5. Pont de Wheatstone déséquilibré : 10, 20 / 30, 40 Ω, 50 Ω au milieu, sous 10 V.
    let mut s = Scene::new();
    let b = s.device(battery(10.0, 1e-6));
    let r: Vec<u64> = [10.0, 20.0, 30.0, 40.0, 50.0]
        .into_iter()
        .map(|o| s.device(resistor(o)))
        .collect();
    s.wire((b, "+"), (r[0], "+"));
    s.wire((b, "+"), (r[2], "+"));
    s.wire((r[0], "-"), (r[1], "+"));
    s.wire((r[2], "-"), (r[3], "+"));
    s.wire((r[1], "-"), (b, "-"));
    s.wire((r[3], "-"), (b, "-"));
    s.wire((r[0], "-"), (r[4], "+"));
    s.wire((r[2], "-"), (r[4], "-"));
    s.seconds(0.1);
    // Thévenin : (20/30 − 40/70)·10 V, derrière 10∥20 + 30∥40 Ω.
    let open = (20.0 / 30.0 - 40.0 / 70.0) * 10.0;
    let inside = 200.0 / 30.0 + 1200.0 / 70.0;
    near(s.power(r[4]).amps, open / (inside + 50.0), "5. pont, A");

    // 6. Deux batteries sur une même charge (lois de Kirchhoff).
    let mut s = Scene::new();
    let (b1, b2) = (s.device(battery(12.0, 1.0)), s.device(battery(10.0, 0.5)));
    let r = s.device(resistor(10.0));
    s.cable(json!({ "from": b1, "to": r }));
    s.cable(json!({ "from": b2, "to": r }));
    s.seconds(0.1);
    near(
        s.power(r).volts,
        (12.0 / 1.0 + 10.0 / 0.5) / (1.0 + 2.0 + 0.1),
        "6. deux batteries, V",
    );

    // 7. Transformateur 230 V → 12 V, pertes de 4 % à 100 W.
    let mut s = Scene::new();
    let b = s.device(battery(230.0, 1e-6));
    let t = s.device(json!({ "kind": "transformer", "watts": 100 }));
    let r = s.device(resistor(1.44));
    s.cable(json!({ "from": b, "to": t }));
    s.cable(json!({ "from": t, "to": r }));
    s.seconds(0.1);
    // Pertes ramenées au secondaire : 4 % de 12²/100.
    near(
        s.power(r).amps,
        12.0 / (1.44 + 0.0576),
        "7. transformateur, A",
    );

    // 8. Chute de tension : 50 m de cuivre de 1,5 mm², 23 Ω au bout.
    let mut s = Scene::new();
    let b = s.device(battery(230.0, 1e-6));
    let r = s.device(resistor(23.0));
    let c = s.cable(json!({ "from": b, "to": r, "section": 1.5, "length": 50 }));
    s.seconds(0.1);
    let line = 2.0 * 1.678e-8 * 50.0 / 1.5e-6;
    near(
        s.power(c).volts,
        230.0 * line / (23.0 + line),
        "8. chute dans un câble, V",
    );

    // 9. Puissance constante derrière une résistance : équation du second degré.
    let mut s = Scene::new();
    let b = s.device(battery(230.0, 10.0));
    let tv = s.device(json!({ "kind": "appliance", "watts": 500 }));
    s.cable(json!({ "from": b, "to": tv }));
    s.seconds(0.1);
    let volts = (230.0 + f64::sqrt(230.0 * 230.0 - 4.0 * 10.0 * 500.0)) / 2.0;
    near(s.power(tv).volts, volts, "9. puissance constante, V");

    // 10. Moteur lancé puis bloqué : U = R·I + k·ω.
    let mut s = Scene::new();
    let b = s.device(battery(230.0, 1e-6));
    let m = s.device(json!({ "kind": "motor", "watts": 1000, "rpm": 1500 }));
    s.cable(json!({ "from": b, "to": m }));
    s.seconds(5.0);
    near(s.power(m).amps, 1000.0 / 230.0, "10. moteur lancé, A");
    near(s.power(m).level, 1.0, "10. vitesse");
    s.device(json!({ "id": m, "blocked": true }));
    s.seconds(0.1);
    near(
        s.power(m).amps,
        1000.0 / 230.0 / 0.15,
        "10. moteur bloqué, A",
    );
    s.seconds(60.0);
    assert_eq!(s.power(m).fault, Some(Fault::Burnt), "bloqué, il grille");
}

#[test]
fn a_battery_runs_flat_on_time() {
    let mut s = Scene::new();
    let b = s.device(json!({ "kind": "battery", "volts": 12, "watt_hours": 1.2, "ohms": 0.001 }));
    let r = s.device(json!({ "kind": "resistor", "ohms": 12 }));
    s.cable(json!({ "from": b, "to": r }));
    // 0,1 Ah sous environ 0,925 A : 389 s.
    s.seconds(370.0);
    assert!(s.power(b).level > 0.02, "{:?}", s.power(b));
    s.seconds(60.0);
    let p = s.power(b);
    assert_eq!(p.level, 0.0);
    assert_eq!(p.fault, Some(Fault::Empty));
}

/// Générateur, fusible, câble trop fin, radiateur posé au sol.
fn thin_cable(fuse: f64) -> (Scene, u64, u64, u64, u64) {
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "generator", "watts": 20000 }));
    let f = s.device(json!({ "kind": "fuse", "amps": fuse, "position": [1, 0, 0] }));
    let h = s.device(json!({ "kind": "heater", "watts": 7000, "position": [6, 0, 0] }));
    s.cable(json!({ "from": g, "to": f, "section": 25, "length": 1 }));
    let thin = s.cable(json!({ "from": f, "to": h, "section": 1, "length": null }));
    let floor = s.block("pine", [3.5, -0.05, 0.0], [2.0, 0.1, 1.0], false);
    (s, f, h, thin, floor)
}

#[test]
fn a_thin_cable_heats_then_blows_the_fuse() {
    // 30 A dans 1 mm² : le fusible de 32 A les laisse passer, le câble non.
    let (mut s, fuse, heater, thin, floor) = thin_cable(32.0);
    s.seconds(2.0);
    let start = s.power(thin).celsius;
    assert!(s.power(heater).level > 0.8 && !s.get::<Electric>(fuse).unwrap().burnt);
    let mut seconds = 2.0;
    let mut hottest = start;
    while !s.get::<Electric>(fuse).unwrap().burnt && seconds < 900.0 {
        s.seconds(1.0);
        seconds += 1.0;
        hottest = hottest.max(s.power(thin).celsius);
    }
    println!("fusible fondu après {seconds} s, câble à {hottest} °C (départ {start} °C)");
    assert!((20.0..600.0).contains(&seconds), "{seconds} s");
    assert!((155.0..400.0).contains(&hottest), "{hottest} °C");
    assert!(!s.get::<Cable>(thin).unwrap().insulated, "la gaine a fondu");
    assert_eq!(s.power(heater).amps, 0.0, "plus rien ne passe");
    s.seconds(30.0);
    assert!(
        s.get::<Heat>(floor).is_none_or(|h| !h.burning()),
        "pas de feu"
    );
    let signals = s.0.world.resource::<Signals>();
    assert!(
        signals.since(0).0.any(|x| matches!(x,
            Signal::Power { entity, fault: Some(Fault::Overload), .. } if entity.0 == fuse)),
        "les scripts sont prévenus"
    );
}

#[test]
fn without_a_right_fuse_the_same_cable_starts_a_fire() {
    let (mut s, fuse, _, thin, floor) = thin_cable(2000.0);
    let mut seconds = 0.0;
    while s.get::<Heat>(floor).is_none_or(|h| !h.burning()) && seconds < 900.0 {
        s.seconds(1.0);
        seconds += 1.0;
    }
    println!(
        "plancher en feu après {seconds} s, câble : {:?}",
        s.power(thin)
    );
    assert!(!s.get::<Electric>(fuse).unwrap().burnt);
    assert!(
        seconds < 900.0,
        "un court-circuit sans protection met le feu"
    );
}

#[test]
fn a_wire_melted_through_cools_down() {
    let (mut s, _, _, thin, _) = thin_cable(2000.0);
    let mut seconds = 0.0;
    while !s.get::<Cable>(thin).unwrap().cut && seconds < 900.0 {
        s.seconds(1.0);
        seconds += 1.0;
    }
    let hot = s.power(thin).celsius;
    s.seconds(60.0);
    let warm = s.power(thin).celsius;
    s.seconds(600.0);
    let cold = s.power(thin).celsius;
    println!("fil coupé après {seconds} s : {hot} °C, {warm} °C une minute après, puis {cold} °C");
    assert!(hot > 600.0, "{hot} °C");
    assert!(warm < hot * 0.5, "{warm} °C une minute après");
    assert!((19.0..30.0).contains(&cold), "{cold} °C à la fin");
    assert!(s.get::<Cable>(thin).unwrap().cut, "il reste coupé");
}

/// Tableau, disjoncteur, prise et radiateur de 3 kW au bout d'un cordon souple d'un mètre.
fn cord(guard: Value) -> (Scene, u64, u64, u64) {
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "generator", "watts": 20000 }));
    let mut guard = guard;
    guard["position"] = json!([0, 0, 1]);
    let b = s.device(guard);
    let p = s.device(json!({ "kind": "socket", "position": [0, 0, 2] }));
    let h = s.device(json!({ "kind": "heater", "watts": 3000, "position": [0.9, 0, 2] }));
    s.cable(json!({ "from": g, "to": b }));
    s.cable(json!({ "from": b, "to": p }));
    let c = s.cable(json!({ "from": p, "to": h, "section": 2.5, "length": 1, "flexible": true }));
    (s, b, h, c)
}

impl Scene {
    fn put(&mut self, id: u64, x: f32) {
        let e = find_entity(&mut self.0.world, EntityId(id)).unwrap();
        self.0
            .world
            .get_mut::<Transform3d>(e)
            .unwrap()
            .translation
            .x = x;
    }

    /// Éloigne lentement un appareil, jusqu'à `strands` brins cassés.
    fn drag(&mut self, heater: u64, cable: u64, strands: u16) -> f32 {
        let mut x = 0.9;
        while self.get::<Cable>(cable).unwrap().broken < strands {
            x += 0.0005;
            self.put(heater, x);
            self.0.run_ticks(1);
            assert!(x < 1.3, "rien ne casse");
        }
        x
    }
}

#[test]
fn a_cord_pulled_too_far_breaks_strand_by_strand_then_overheats() {
    let (mut s, breaker, heater, cord) = cord(json!({ "kind": "breaker", "amps": 16 }));
    s.seconds(600.0);
    let normal = s.power(cord);
    let whole = s.get::<Cable>(cord).unwrap();
    assert_eq!(
        (whole.strands, whole.broken),
        (50, 0),
        "il pend : rien ne casse"
    );
    let first = s.drag(heater, cord, 1);
    assert!((1.09..1.12).contains(&first), "premier brin à {first} m");
    let mut last = 1;
    let mut x = first;
    while last < 46 {
        x += 0.0005;
        s.put(heater, x);
        s.0.run_ticks(1);
        let now = s.get::<Cable>(cord).unwrap().broken;
        assert!(
            now == last || now == last + 1,
            "un à un : {last} puis {now}"
        );
        last = now;
    }
    let state = describe_circuit(&mut s.0.world, Some(EntityId(cord)), 100);
    println!("{}", state["cables"][0]);
    assert_eq!(state["cables"][0]["broken"], 46);
    assert!(state["cables"][0]["tension_newtons"].as_f64().unwrap() > 50.0);
    assert!(s.power(cord).amps > 12.0, "le radiateur marche encore");
    let mut seconds = 0.0;
    while s.get::<Cable>(cord).unwrap().insulated && seconds < 900.0 {
        s.seconds(1.0);
        seconds += 1.0;
    }
    println!("cordon entier : {normal:?} ; gaine fondue après {seconds} s à {x} m");
    assert!(normal.celsius < 60.0, "{normal:?}");
    assert!((20.0..600.0).contains(&seconds), "{seconds} s");
    s.seconds(2.0);
    assert_eq!(s.power(breaker).fault, Some(Fault::Overload));
    // Un cordon neuf, assez long, et tout repart.
    let request = json!({ "id": cord, "repair": true, "length": 1.5 });
    let request: CableRequest = serde_json::from_value(request).unwrap();
    let plan = cable_command(&mut s.0.world, &request).unwrap();
    s.run(plan.command);
    s.device(json!({ "id": breaker, "repair": true, "closed": true }));
    s.seconds(300.0);
    let new = s.get::<Cable>(cord).unwrap();
    assert_eq!((new.broken, new.insulated, new.cut), (0, true, false));
    assert!(s.power(cord).celsius < 60.0 && s.power(heater).level > 0.8);
}

#[test]
fn a_cord_much_too_short_snaps_and_repeated_tugs_wear_one_out() {
    let (mut s, _, heater, cord_id) = cord(json!({ "kind": "breaker", "amps": 16 }));
    s.seconds(1.0);
    s.put(heater, 1.3);
    s.0.run_ticks(10);
    assert_eq!(
        s.get::<Cable>(cord_id).unwrap().broken,
        10,
        "un brin par pas"
    );
    s.seconds(3.0);
    let c = s.get::<Cable>(cord_id).unwrap();
    assert!(c.cut && c.broken == 50);
    assert_eq!(s.power(heater).amps, 0.0);
    assert_eq!(s.power(cord_id).fault, Some(Fault::Cut));

    let (mut s, _, heater, cord_id) = cord(json!({ "kind": "breaker", "amps": 16 }));
    let mut tugs = 0;
    while s.get::<Cable>(cord_id).unwrap().broken == 0 && tugs < 200 {
        s.put(heater, 1.08);
        s.0.run_ticks(2);
        s.put(heater, 0.9);
        s.0.run_ticks(2);
        tugs += 1;
    }
    println!("premier brin après {tugs} tractions à 8 %");
    assert!((3..50).contains(&tugs), "{tugs}");
}

#[test]
fn a_cable_without_strands_never_breaks() {
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "generator" }));
    let l = s.device(json!({ "kind": "lamp", "position": [5, 0, 0] }));
    let c = s.cable(json!({ "from": g, "to": l, "section": 1.5, "length": 1 }));
    s.seconds(5.0);
    assert!(s.power(l).level > 0.9);
    let c = s.get::<Cable>(c).unwrap();
    assert!(!c.cut && c.broken == 0);
}

#[test]
#[ignore = "mesure de vitesse"]
fn ten_thousand_moving_cords_stay_cheap() {
    let mut s = Scene::new();
    let mut lamps = Vec::new();
    for i in 0..10_000 {
        let z = i as f32;
        let g = s.device(json!({ "kind": "generator", "position": [0, 0, z] }));
        let l = s.device(json!({ "kind": "lamp", "position": [0.9, 0, z] }));
        s.cable(json!({ "from": g, "to": l, "section": 1, "length": 1, "flexible": true }));
        lamps.push(l);
    }
    s.seconds(60.0);
    let lamps: Vec<_> = lamps
        .into_iter()
        .map(|l| find_entity(&mut s.0.world, EntityId(l)).unwrap())
        .collect();
    let mut time = |moves: bool| {
        let mut spent = 0.0;
        for tick in 0..100 {
            if moves {
                for l in &lamps {
                    s.0.world.get_mut::<Transform3d>(*l).unwrap().translation.x =
                        0.9 + 0.001 * (tick % 20) as f32;
                }
            }
            let begin = std::time::Instant::now();
            s.0.run_ticks(1);
            spent += begin.elapsed().as_secs_f64() * 10.0;
        }
        spent
    };
    let (still, moving) = (time(false), time(true));
    println!(
        "10 000 cordons : {still:.3} ms au repos, {moving:.3} ms quand tous bougent (tout le moteur)"
    );
}

#[test]
fn a_short_circuit_follows_the_standard_heating_law() {
    // IEC 60364 : t = (115·S/I)² de 70 à 160 °C pour du cuivre sous PVC.
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "battery", "volts": 230, "watt_hours": BIG, "ohms": 1e-3 }));
    let r = s.device(json!({ "kind": "resistor", "ohms": 0.6 }));
    let c = s.cable(json!({ "from": g, "to": r, "section": 1.5, "length": 5 }));
    let (mut warm, mut melted, mut charge) = (0.0, 0.0, 0.0);
    for tick in 1..4000 {
        s.seconds(0.05);
        let p = s.power(c);
        // Gaine fondue : le courant mesuré est déjà celui des fils qui se touchent.
        if !s.get::<Cable>(c).unwrap().insulated {
            melted = f64::from(tick) * 0.05;
            break;
        }
        if p.celsius >= 70.0 && warm == 0.0 {
            warm = f64::from(tick) * 0.05;
        }
        if warm > 0.0 {
            charge += f64::from(p.amps).powi(2) * 0.05;
        }
    }
    let k = charge.sqrt() / 1.5;
    println!("k = {k:.0} A·s½/mm² (norme : 115), de {warm} à {melted} s");
    // La gaine absorbe un peu de chaleur, que la norme néglige ; mesure à un pas près.
    assert!((100.0..140.0).contains(&k), "k = {k}");
}

fn house(differential: Option<f64>) -> (Scene, u64, u64) {
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "generator" }));
    let b =
        s.device(json!({ "kind": "breaker", "differential": differential, "position": [1, 1, 0] }));
    let l = s.device(json!({ "kind": "lamp", "position": [5, 1, 0] }));
    s.cable(json!({ "from": g, "to": b }));
    s.cable(json!({ "from": b, "to": l, "insulated": false }));
    s.seconds(0.5);
    assert_eq!(s.power(l).level, 1.0);
    (s, b, l)
}

#[test]
fn touching_a_bare_wire_kills_unless_the_breaker_watches() {
    let (mut s, _, lamp) = house(None);
    let person = s.person([3.0, 0.0, 0.2]);
    s.seconds(0.5);
    let shock: se_ecs::Shock = s.get(person).unwrap();
    println!("sans différentiel : {shock:?}");
    assert!((60.0..150.0).contains(&shock.milliamps) && shock.locked);
    s.seconds(6.0);
    assert_eq!(s.get::<Health>(person).unwrap().current, 0.0);
    assert_eq!(s.power(lamp).level, 1.0, "la lampe, elle, marche toujours");

    let (mut s, breaker, lamp) = house(Some(30.0));
    let person = s.person([3.0, 0.0, 0.2]);
    s.seconds(3.0);
    assert_eq!(s.power(breaker).fault, Some(Fault::Leak));
    assert_eq!(s.power(lamp).level, 0.0);
    let health = s.get::<Health>(person).unwrap().current;
    assert!(health > 80.0, "sauvé : {health}");
    s.seconds(60.0);
    assert!(s.get::<se_ecs::Shock>(person).is_none(), "remis");
}

#[test]
fn current_runs_through_metal_and_water() {
    // Un câble branché sur une clôture en acier ; un poteau d'acier la touche.
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "generator" }));
    let fence = s.block("steel", [3.0, 0.5, 0.0], [2.0, 1.0, 0.02], false);
    s.block("steel", [4.05, 0.5, 0.0], [0.1, 1.0, 0.1], false);
    s.block("oak", [-3.0, 0.5, 0.0], [2.0, 1.0, 0.02], false);
    s.cable(json!({ "from": g, "to": fence, "wires": 1 }));
    let (hit, safe) = (s.person([4.2, 0.0, 0.2]), s.person([-3.0, 0.0, 0.2]));
    s.seconds(6.0);
    assert_eq!(s.get::<Health>(hit).unwrap().current, 0.0);
    assert_eq!(
        s.get::<Health>(safe).unwrap().current,
        100.0,
        "le bois isole"
    );

    // Une lampe qui n'est pas étanche tombe dans une piscine.
    let swim = |sealed: bool, liquid: &str, away: f32| {
        let mut s = Scene::new();
        s.entity(json!({ "Transform3d": { "translation": [0, 0, 0] },
            "Water": { "size": [20, 20], "depth": 2, "liquid": liquid } }));
        let g = s.device(json!({ "kind": "generator", "position": [20, 1, 0] }));
        let l = s.device(json!({ "kind": "lamp", "position": [1, -0.5, 0], "sealed": sealed }));
        s.cable(json!({ "from": g, "to": l }));
        let person = s.person([1.0 + away, -1.2, 0.0]);
        s.seconds(40.0);
        let shock = s.get::<se_ecs::Shock>(person);
        println!("nageur à {away} m, étanche {sealed} : {shock:?}");
        s.get::<Health>(person).unwrap().current
    };
    assert_eq!(swim(false, "water", 0.3), 0.0);
    // La tension baisse vite avec la distance.
    assert!(swim(false, "water", 3.0) > 95.0);
    assert_eq!(swim(true, "water", 0.3), 100.0);
}

/// Phase 161 : l'eau d'une crue conduit aussi, mais pas à travers le sec entre deux flaques.
#[test]
fn a_flood_conducts_inside_one_puddle_only() {
    let swim = |dry: bool| {
        let mut s = Scene::new();
        s.block("concrete", [0.0, -0.5, 0.0], [20.0, 1.0, 20.0], false);
        if dry {
            s.block("concrete", [1.0, 1.0, 0.0], [0.1, 2.0, 20.0], false);
        }
        s.entity(json!({ "Transform3d": { "translation": [0, 0, 0] },
            "LiquidFlow": { "size": [10, 10], "cell": 0.25, "edges": ["wall", "wall", "wall", "wall"],
                "pools": [{ "level": 1.5, "min": [-5, -5], "max": [5, 5] }] } }));
        let g = s.device(json!({ "kind": "generator", "position": [20, 3, 0] }));
        let l = s.device(json!({ "kind": "lamp", "position": [0.8, 0.8, 0], "sealed": false }));
        s.cable(json!({ "from": g, "to": l }));
        let person = s.person([1.3, 0.1, 0.0]);
        s.seconds(20.0);
        s.get::<Health>(person).unwrap().current
    };
    assert!(swim(false) < 80.0, "la même flaque porte le courant");
    assert_eq!(swim(true), 100.0, "un mur sépare les deux flaques");
}

#[test]
fn a_heater_heats_what_carries_it_and_a_motor_turns_its_hinge() {
    let mut s = Scene::new();
    let g = s.device(json!({ "kind": "generator" }));
    let tank = s.entity(json!({ "Transform3d": { "translation": [2, 0, 0] },
        "LiquidTank": { "size": [0.1, 0.2, 0.1], "layers": [{ "liquid": "water", "volume": 0.001 }] } }));
    s.device(json!({ "id": tank, "kind": "heater", "watts": 1000 }));
    s.cable(json!({ "from": g, "to": tank }));
    s.seconds(0.5);
    let start = s.get::<Heat>(tank).unwrap().temperature;
    println!("départ {start} K, chauffage {:?}", s.power(tank));
    s.seconds(167.0);
    let kelvin = s.get::<Heat>(tank).unwrap().temperature;
    println!(
        "un litre d'eau après 167 s à 1 kW : {:.1} °C",
        kelvin - 273.15
    );
    // 1 kW × 167 s = 40 K dans un litre d'eau, moins ce que la cuve perd dans l'air.
    assert!(
        (36.0..41.0).contains(&(kelvin - start)),
        "{start} → {kelvin}"
    );

    let fan = s.block("steel", [4.0, 1.0, 0.0], [0.3, 0.05, 0.05], true);
    s.run(Command::SetComponent {
        id: EntityId(fan),
        name: "Joints3d".into(),
        value: json!({ "links": [{ "kind": "hinge", "axis": [0, 1, 0], "motor": { "speed": 0 } }] }),
    });
    s.device(json!({ "id": fan, "kind": "motor", "watts": 50, "rpm": 60 }));
    s.cable(json!({ "from": g, "to": fan }));
    s.seconds(5.0);
    let body: se_physics::RigidBody3d = s.get(fan).unwrap();
    println!("ventilateur : {:.2} rad/s", body.angular_velocity.y);
    assert!((body.angular_velocity.y.abs() - std::f32::consts::TAU).abs() < 0.7);
}

#[test]
fn magnets_hold_steel_and_let_go() {
    let mut s = Scene::new();
    let battery = s.device(json!({ "kind": "battery", "position": [3, 3, 0] }));
    let switch = s.device(json!({ "kind": "switch", "closed": true, "position": [2, 3, 0] }));
    let magnet = s.device(json!({ "kind": "electromagnet", "position": [0, 3, 0] }));
    s.cable(json!({ "from": battery, "to": switch }));
    s.cable(json!({ "from": switch, "to": magnet }));
    let steel = s.block("steel", [0.0, 2.849, 0.0], [0.3, 0.1, 0.3], true);
    let wood = s.block("oak", [2.0, 2.0, 2.0], [0.1, 0.1, 0.1], true);
    s.seconds(2.0);
    let height = |s: &mut Scene, id| s.get::<Transform3d>(id).unwrap().translation.y;
    let held = height(&mut s, steel);
    assert!(held > 2.8, "70 kg d'acier tenus : {held}");
    assert!(height(&mut s, wood) < 1.0, "le bois tombe");
    s.device(json!({ "id": switch, "closed": false }));
    s.seconds(1.0);
    assert!(height(&mut s, steel) < 1.0, "courant coupé, il tombe");

    let plan = magnet_command(
        &mut s.0.world,
        &MagnetRequest {
            position: Some([5.0, 3.0, 5.0]),
            ..MagnetRequest::default()
        },
    )
    .unwrap();
    s.run(plan.command);
    let nail = s.block("steel", [5.0, 2.975, 5.0], [0.02, 0.02, 0.02], true);
    let inox = s.block(
        "stainless_steel_304",
        [5.015, 2.6, 5.0],
        [0.02, 0.02, 0.02],
        true,
    );
    s.seconds(1.0);
    assert!(height(&mut s, nail) > 2.9, "l'aimant tient le fer");
    assert!(
        height(&mut s, inox) < 0.0,
        "l'inox 304 n'est pas magnétique"
    );
}

#[test]
fn lightning_strikes_the_tallest_and_burns_what_is_plugged_in() {
    let mut s = Scene::new();
    s.entity(json!({ "Transform3d": { "translation": [0, -0.5, 0] },
        "Collider3d": { "shape": { "box": { "half_extents": [100, 0.5, 100] } } } }));
    let tree = s.block("oak", [10.0, 5.0, 0.0], [0.5, 10.0, 0.5], false);
    let (close, far) = (s.person([12.0, 0.0, 0.0]), s.person([60.0, 0.0, 0.0]));
    let strike = |s: &mut Scene, at: [f32; 3]| {
        let request = StrikeRequest {
            position: Some(at.map(f64::from)),
            kiloamps: None,
        };
        let plan = strike_command(&mut s.0.world, &request).unwrap();
        s.run(plan.command);
        s.seconds(0.1);
        describe_circuit(&mut s.0.world, None, 100)["last_strike"].clone()
    };
    let hit = strike(&mut s, [0.0, 0.0, 0.0]);
    println!("{hit}");
    assert_eq!(hit["target"], tree);
    assert!(hit["ignited"].as_array().unwrap().contains(&json!(tree)));
    assert_eq!(s.get::<Health>(close).unwrap().current, 0.0);
    assert!(s.get::<Health>(far).unwrap().current > 95.0);
    s.seconds(1.0);
    assert!(
        s.0.world
            .query::<&se_ecs::Bolt>()
            .iter(&s.0.world)
            .next()
            .is_none()
    );

    // Antenne sur le toit : la télévision grille, celle derrière l'interrupteur ouvert non.
    let g = s.device(json!({ "kind": "generator", "position": [-50, 20, 0] }));
    let tv = s.device(json!({ "kind": "appliance", "position": [-50, 1, 0] }));
    let off = s.device(json!({ "kind": "switch", "position": [-49, 1, 0] }));
    let safe = s.device(json!({ "kind": "appliance", "position": [-48, 1, 0] }));
    for (a, b) in [(g, tv), (tv, off), (off, safe)] {
        s.cable(json!({ "from": a, "to": b }));
    }
    s.seconds(0.2);
    let hit = strike(&mut s, [-50.0, 0.0, 0.0]);
    assert_eq!(hit["target"], g);
    s.seconds(0.2);
    assert_eq!(s.power(tv).fault, Some(Fault::Burnt));
    assert_eq!(s.power(safe).fault, None);
}

/// Ville : `districts` quartiers de 100 appareils, un disjoncteur et une ligne par quartier.
fn city(s: &mut Scene, districts: usize) -> (Vec<u64>, Vec<Vec<u64>>) {
    let mut commands = Vec::new();
    let mut next = 1_u64;
    let mut add = |components: Value| {
        let id = next;
        next += 1;
        commands.push(Command::CreateEntity {
            id: Some(EntityId(id)),
            components: serde_json::from_value(components).unwrap(),
            scene_order: None,
        });
        id
    };
    let device = |at: [f32; 3], device: Value| json!({ "Transform3d": { "translation": at }, "Electric": { "device": device } });
    let cable = |from: u64, pole: &str, to: u64, section: f64| json!({ "Cable": { "from": { "id": from, "pole": pole }, "to": { "id": to }, "section": section } });
    let plant = add(device(
        [0.0; 3],
        json!({ "generator": { "volts": 230, "watts": 1e8 } }),
    ));
    let mut switches = Vec::new();
    let mut homes = Vec::new();
    for q in 0..districts {
        let (x, z) = ((q % 10) as f32 * 100.0, (q / 10) as f32 * 100.0);
        let breaker = add(device([x, 0.0, z], json!({ "breaker": { "amps": 4000 } })));
        add(cable(plant, "+", breaker, 1e5));
        switches.push(breaker);
        let mut list = Vec::new();
        let mut from = (breaker, "out");
        for h in 0..99 {
            let at = [x + (h % 10) as f32 * 8.0, 0.0, z + (h / 10) as f32 * 8.0];
            let kind = match h % 4 {
                0 => json!({ "lamp": { "volts": 230, "watts": 60, "kind": "filament" } }),
                1 => json!({ "lamp": { "volts": 230, "watts": 10 } }),
                2 => json!({ "appliance": { "volts": 230, "watts": 200 } }),
                _ => json!({ "motor": { "volts": 230, "watts": 300, "rpm": 1500 } }),
            };
            let home = add(device(at, kind));
            // Chaque rangée part de la précédente.
            add(cable(from.0, from.1, home, 500.0));
            from = (home, "+");
            list.push(home);
        }
        homes.push(list);
    }
    s.run(Command::Batch {
        label: "ville".into(),
        commands,
    });
    (switches, homes)
}

#[test]
fn cutting_a_breaker_turns_off_one_district_only() {
    let mut s = Scene::new();
    let (switches, homes) = city(&mut s, 12);
    s.seconds(2.0);
    let lit =
        |s: &mut Scene, q: usize| homes[q].iter().filter(|h| s.power(**h).level > 0.5).count();
    assert_eq!((lit(&mut s, 7), lit(&mut s, 8)), (99, 99));
    let state = describe_circuit(&mut s.0.world, None, 200);
    let used = state["total"]["used_watts"].as_f64().unwrap();
    let given = state["total"]["supplied_watts"].as_f64().unwrap();
    let lost = state["total"]["lost_watts"].as_f64().unwrap();
    println!("ville : {used:.0} W reçus et {lost:.0} W perdus pour {given:.0} W fournis");
    assert!(
        (given / (used + lost) - 1.0).abs() < 0.001,
        "rien ne se perd"
    );
    s.device(json!({ "id": switches[7], "closed": false }));
    s.seconds(2.0);
    assert_eq!((lit(&mut s, 7), lit(&mut s, 8)), (0, 99));
}

/// Mesure à lancer en `--release` : `cargo test -p se_electric --release -- --ignored --nocapture`.
#[test]
#[ignore = "mesure de vitesse"]
fn ten_thousand_devices_take_less_than_two_milliseconds() {
    let mut s = Scene::new();
    let (switches, _) = city(&mut s, 100);
    let start = std::time::Instant::now();
    s.0.run_ticks(1);
    println!(
        "premier pas : {:.1} ms",
        start.elapsed().as_secs_f64() * 1e3
    );
    let measure = |s: &mut Scene, what: &str, ticks: u64| {
        let mut worst: f64 = 0.0;
        let begin = std::time::Instant::now();
        for _ in 0..ticks {
            let t = std::time::Instant::now();
            s.0.run_ticks(1);
            worst = worst.max(t.elapsed().as_secs_f64() * 1e3);
        }
        let mean = begin.elapsed().as_secs_f64() * 1e3 / ticks as f64;
        println!("{what} : {mean:.3} ms par pas, pire {worst:.2} ms");
        mean
    };
    let running = measure(&mut s, "démarrage", 200);
    let quiet = measure(&mut s, "régime établi", 400);
    let mut closed = false;
    let begin = std::time::Instant::now();
    for tick in 0..200 {
        if tick % 10 == 0 {
            s.device(json!({ "id": switches[tick / 10], "closed": closed }));
            closed = !closed;
        }
        s.0.run_ticks(1);
    }
    let cuts = begin.elapsed().as_secs_f64() * 1e3 / 200.0;
    println!("un quartier coupé ou rallumé toutes les 0,5 s : {cuts:.3} ms par pas");
    assert!(running < 2.0 && quiet < 2.0 && cuts < 2.0);
}

/// Phase 113 : à 100 km du centre, un `f32` saute de 8 mm, plus que l'écart entre un clou et
/// son aimant ou entre deux tôles qui se touchent.
#[test]
fn magnets_and_live_metal_work_the_same_far_from_the_centre() {
    let play = |origin: glam::DVec3| {
        let mut s = Scene::new();
        let at = |x: f64, y: f64, z: f64| (origin + glam::DVec3::new(x, y, z)).to_array();
        let cube = json!({ "density": 7850,
            "shape": { "box": { "half_extents": [0.01, 0.01, 0.01] } } });
        let mut nails = Vec::new();
        for i in 0..8u32 {
            let x = f64::from(i) * 2.0037;
            s.entity(json!({ "Transform3d": { "translation": at(x, 3.0, 5.0) },
                "Magnet": {}, "Collider3d": cube }));
            // Plus ou moins près : les plus loin tombent, les autres montent se coller.
            nails.push(s.entity(json!({
                "Transform3d": { "translation": at(x, 2.975 - 0.008 * f64::from(i), 5.0) },
                "RealMaterial": { "material": "steel" }, "Collider3d": cube,
                "RigidBody3d": {} })));
        }
        s.seconds(1.0);
        nails
            .iter()
            .map(|n| (s.get::<Transform3d>(*n).unwrap().position() - origin).y)
            .collect::<Vec<f64>>()
    };
    let here = play(glam::DVec3::ZERO);
    let there = play(glam::DVec3::new(100_003.3, 0.0, -100_001.7));
    println!("{here:.4?}\n{there:.4?}");
    // Le plus proche reste collé sous l'aimant, sans le traverser ; personne ne s'envole.
    assert!((here[0] - 2.98).abs() < 0.003, "{here:.4?}");
    assert!(here.iter().all(|y| *y < 2.983), "{here:.4?}");
    for (a, b) in here.iter().zip(&there) {
        assert!((a - b).abs() < 1e-3, "{here:.4?}\n{there:.4?}");
    }
}

/// Un orage déjà formé, de `radius` mètres et de `lightning` éclairs par minute.
fn storm(radius: f32, lightning: f32, rain: f32) -> LivingSky {
    let mut sky = LivingSky::default();
    sky.add(WeatherSystem {
        radius,
        lightning,
        rain,
        life: 0.0,
        velocity: Some([0.0, 0.0]),
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [0.0, 0.0])
    });
    sky.clock += 1200.0;
    sky
}

/// Points frappés pendant `ticks` pas, dans l'ordre, et le plus d'éclairs tombés en un pas.
fn struck(scene: &mut Scene, ticks: usize) -> (Vec<[f32; 3]>, usize) {
    let mut seen = std::collections::BTreeSet::new();
    let (mut points, mut most) = (Vec::new(), 0);
    for _ in 0..ticks {
        scene.0.tick();
        let world = &mut scene.0.world;
        let mut query = world.query::<(&EntityId, &Bolt)>();
        let mut fresh: Vec<_> = query
            .iter(world)
            .filter(|(id, _)| seen.insert(id.0))
            .map(|(id, b)| (id.0, b.to.unwrap()))
            .collect();
        fresh.sort_by_key(|f| f.0);
        most = most.max(fresh.len());
        points.extend(fresh.into_iter().map(|f| f.1));
    }
    (points, most)
}

#[test]
fn a_storm_really_strikes_what_stands_out() {
    let run = |speed: f32| {
        let mut scene = Scene::new();
        scene.block("concrete", [0.0, 299.5, 0.0], [2000.0, 1.0, 2000.0], false);
        // Sur un plateau à 300 m d'altitude : l'éclair cherche le vrai sol.
        let mast = scene.block("steel", [0.0, 330.0, 0.0], [0.5, 60.0, 0.5], false);
        let mut sky = storm(300.0, 60.0, 0.0);
        sky.speed = speed;
        scene.0.world.spawn((Environment::default(), sky));
        let (points, most) = struck(&mut scene, 1200);
        let last = scene.0.world.resource::<se_electric::ElectricReport>();
        assert!(last.strike.is_some());
        (points, most, mast)
    };
    let (points, _, _) = run(1.0);
    // Une minute : environ 60 éclairs, dont trois sur dix touchent le sol.
    assert!((8..=30).contains(&points.len()), "{}", points.len());
    let mast = points.iter().filter(|p| (p[1] - 360.0).abs() < 0.1).count();
    assert!(mast > 0, "le mât n'est jamais frappé : {points:?}");
    assert!(
        points.iter().all(|p| (299.0..=360.1).contains(&p[1])),
        "{points:?}"
    );
    // Rejoué, l'orage frappe aux mêmes endroits.
    assert_eq!(run(1.0).0, points);
    // Accéléré 600 fois, il ne noie pas la partie.
    let (many, most, _) = run(600.0);
    assert!(most <= 2 && many.len() > 100, "{most} {}", many.len());
}

#[test]
fn a_jump_in_time_does_not_strike_for_the_missed_storm() {
    let mut scene = Scene::new();
    scene.block("concrete", [0.0, -0.5, 0.0], [2000.0, 1.0, 2000.0], false);
    scene
        .0
        .world
        .spawn((Environment::default(), storm(300.0, 120.0, 0.0)));
    let before = struck(&mut scene, 1).0.len();
    let mut query = scene.0.world.query::<&mut LivingSky>();
    for mut sky in query.iter_mut(&mut scene.0.world) {
        sky.clock += 3600.0;
    }
    let after = struck(&mut scene, 1).0.len();
    assert!(before <= 1 && after <= 1, "{before} {after}");
    // Un ciel arrêté ne frappe pas.
    for mut sky in query.iter_mut(&mut scene.0.world) {
        sky.speed = 0.0;
    }
    struck(&mut scene, 1);
    assert!(struck(&mut scene, 400).0.is_empty());
}

/// Coût d'un ciel d'orage quand rien ne tombe. `cargo test --release -- --ignored --nocapture`.
#[test]
#[ignore = "mesure de vitesse"]
fn a_storm_costs_little() {
    let mut scene = Scene::new();
    scene
        .0
        .world
        .spawn((Environment::default(), storm(3000.0, 4.0, 50.0)));
    let mut query = scene.0.world.query();
    let start = std::time::Instant::now();
    for _ in 0..2000 {
        se_electric::fall_from_the_sky(&mut scene.0.world, &mut query);
    }
    let each = start.elapsed().as_secs_f64() * 1e6 / 2000.0;
    println!("ciel d'orage : {each:.1} µs par pas");
}

//! La piste d'essai (`demos/piste-essais`) : le break roule sur chaque voie, et chaque obstacle se
//! sent dans la caisse.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use glam::Vec3;
use se_ecs::entity::Entity;
use se_ecs::{LayerKind, Material3d, Transform3d};
use se_net::ServerConfig;
use se_script::{LogLevel, ScriptHost};
use se_vehicle::{VehicleControls, VehicleEquipment, VehicleState};
use server::GameServer;

struct Track {
    server: GameServer,
    car: Entity,
}

/// Ce que la caisse a vécu sur une voie.
#[derive(Debug, Default)]
struct Ride {
    /// Dernière position (m).
    end: Vec3,
    /// Vitesse la plus haute (km/h).
    top: f32,
    /// Hauteur la plus basse et la plus haute de la caisse (m).
    low: f32,
    high: f32,
    /// Tangage et roulis les plus forts (degrés).
    pitch: f32,
    roll: f32,
    /// Secousse verticale : moyenne quadratique de l'accélération (m/s²).
    shake: f32,
    /// Plus grand écart à l'axe (m).
    aside: f32,
    /// Durée sans une roue au sol (s).
    air: f32,
}

impl Track {
    fn new() -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../demos/piste-essais/assets");
        let config = ServerConfig {
            port: 0,
            scene: Some(root.join("scenes/piste.sescene")),
            ..ServerConfig::default()
        };
        let mut server = GameServer::new(&config).unwrap();
        let world = &mut server.engine.world;
        if let Some(mut host) = world.get_non_send_mut::<ScriptHost>() {
            host.set_budget(std::time::Duration::from_secs(10));
        }
        let mut cars = world.query_filtered::<Entity, se_ecs::query::With<VehicleState>>();
        let car = cars.single(world).unwrap();
        world.entity_mut(car).insert(VehicleEquipment::default());
        Self { server, car }
    }

    /// Quantité de boue affichée sur la carrosserie (0 : propre).
    fn splashed(&self) -> f32 {
        (self.server.engine.world.get::<Material3d>(self.car))
            .and_then(|m| m.layers.iter().find(|l| l.kind == LayerKind::Dirt))
            .map_or(0.0, |l| l.amount)
    }

    fn state(&self) -> VehicleState {
        *self
            .server
            .engine
            .world
            .get::<VehicleState>(self.car)
            .unwrap()
    }

    /// Part de `start` vers −Z autour de `kmh`, jusqu'à ce que `done` le dise. `path` donne, pour une
    /// position, l'écart à droite de la voie (m) et le cap à tenir (radians).
    fn follow(
        &mut self,
        start: Vec3,
        kmh: f32,
        path: impl Fn(Vec3) -> (f32, f32),
        done: impl Fn(Vec3) -> bool,
    ) -> Ride {
        let world = &mut self.server.engine.world;
        *world.get_mut::<VehicleState>(self.car).unwrap() = VehicleState {
            position: start,
            ..VehicleState::default()
        };
        world.get_mut::<Transform3d>(self.car).unwrap().translation = start;
        let mut ride = Ride {
            low: f32::MAX,
            ..Ride::default()
        };
        let (mut rise, mut shakes) = (0.0, Vec::new());
        for tick in 0..20 * 60 {
            let s = self.state();
            let (aside, heading) = path(s.position);
            let wanted = (aside * 0.12).clamp(-0.25, 0.25);
            // Angle de roue voulu : corriger le cap et s'amortir sur la vitesse de lacet.
            let off = 0.9 * (wanted - (s.yaw - heading).sin()) - 0.12 * s.yaw_rate - s.steer;
            let controls = VehicleControls {
                horn: false,
                throttle: i8::from(s.speed * 3.6 < kmh) - i8::from(s.speed * 3.6 > kmh + 6.0),
                steer: if off.abs() < 0.02 {
                    0
                } else {
                    -off.signum() as i8
                },
                buttons: 0,
            };
            self.server
                .engine
                .world
                .entity_mut(self.car)
                .insert(controls);
            self.server.tick();
            let s = self.state();
            if tick > 20 {
                ride.low = ride.low.min(s.position.y);
                ride.high = ride.high.max(s.position.y);
                ride.pitch = ride.pitch.max(s.pitch.to_degrees().abs());
                ride.roll = ride.roll.max(s.roll.to_degrees().abs());
                ride.aside = ride.aside.max(path(s.position).0.abs());
                ride.top = ride.top.max(s.speed * 3.6);
                shakes.push(((s.velocity.y - rise) * 20.0).powi(2));
                if s.flags & se_vehicle::state::FLAG_GROUNDED == 0 {
                    ride.air += 0.05;
                }
            }
            rise = s.velocity.y;
            ride.end = s.position;
            if done(s.position) {
                break;
            }
        }
        ride.shake = (shakes.iter().sum::<f32>() / shakes.len().max(1) as f32).sqrt();
        ride
    }

    /// Suit l'axe `x` de `from` à `to`, tout droit.
    fn ride(&mut self, x: f32, from: f32, to: f32, kmh: f32) -> Ride {
        let start = Vec3::new(x, 0.5, from);
        self.follow(start, kmh, |p| (p.x - x, 0.0), |p| p.z < to)
    }
}

#[test]
fn the_car_rides_every_lane_and_feels_each_obstacle() {
    let mut track = Track::new();
    let flat = track.ride(4.0, 145.0, 115.0, 30.0);
    assert!(flat.shake < 0.3 && flat.pitch < 2.0, "plat : {flat:?}");
    // Voie, axe, départ, arrivée, vitesse (km/h), puis secousse et hauteur gagnée au moins.
    for (name, x, from, to, kmh, shake, rise) in [
        ("ville", -90.0, 96.0, -60.0, 30.0, 0.6, 0.08),
        ("alternées", -70.0, 96.0, -70.0, 25.0, 1.0, 0.05),
        ("pavés", -50.0, 96.0, 46.0, 50.0, 0.5, 0.0),
        ("tôle", -50.0, 50.0, 0.0, 50.0, 0.6, 0.03),
        ("trous", -50.0, 10.0, -45.0, 30.0, 0.5, 0.0),
        ("sauts", -28.0, 98.0, -40.0, 60.0, 2.0, 1.0),
        ("pente", -4.0, 96.0, 0.0, 30.0, 0.0, 5.5),
        ("terre", 29.0, 97.0, -78.0, 38.0, 1.0, 0.07),
        ("gué", 16.0, 96.0, 0.0, 20.0, 0.0, 0.0),
    ] {
        let ride = track.ride(x, from, to, kmh);
        println!("{name} : {ride:?}");
        assert!(ride.end.z < to, "{name} : pas arrivée, {ride:?}");
        assert!(ride.aside < 2.0, "{name} : sortie de la voie, {ride:?}");
        assert!(ride.shake > shake, "{name} : rien senti, {ride:?}");
        assert!(ride.high > 0.49 + rise, "{name} : {ride:?}");
        assert_eq!(track.state().car.damage, [0.0; 4], "{name} : {ride:?}");
        match name {
            "alternées" => assert!(ride.roll > 4.0, "{ride:?}"),
            "sauts" => assert!(ride.air > 0.3, "pas décollé : {ride:?}"),
            "pente" => assert!(ride.pitch > 14.0, "{ride:?}"),
            // La boue salit la voiture, l'eau du gué la lave.
            "terre" => assert!(track.splashed() > 0.5, "voiture propre après la boue"),
            "gué" => {
                assert!(ride.low < 0.2, "{ride:?}");
                assert!(track.splashed() < 0.1, "voiture encore sale après le gué");
            }
            _ => {}
        }
    }
    let world = &track.server.engine.world;
    let host = world.get_non_send::<ScriptHost>().unwrap();
    let errors: Vec<String> = (host.logs.entries())
        .filter(|l| l.level == LogLevel::Error)
        .map(ToString::to_string)
        .collect();
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn the_banked_turn_carries_the_car_at_ninety() {
    let mut track = Track::new();
    let centre = Vec3::new(0.0, 0.0, -150.0);
    let around = |p: Vec3| {
        let from = p - centre;
        if from.z > 0.0 {
            return (p.x - 130.0, 0.0);
        }
        (from.x.hypot(from.z) - 130.0, (-from.z).atan2(from.x))
    };
    let start = Vec3::new(130.0, 0.5, 60.0);
    let ride = track.follow(start, 90.0, around, |p| p.x < -120.0 && p.z > -152.0);
    println!("virage relevé : {ride:?}");
    assert!(ride.end.x < -120.0, "{ride:?}");
    assert!(ride.top > 85.0 && ride.aside < 3.5, "{ride:?}");
    assert!(ride.roll > 18.0, "la caisse suit le dévers : {ride:?}");
}

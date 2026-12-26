//! Phase 176 : voitures et motos dans le sable, la neige et la boue.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::{DVec3, IVec2, Vec2};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{LooseGround, SoilKind, Transform3d};
use se_grains::GroundBed;
use se_vehicle::{
    GroundResource, RealCarParams, SimpleGround, Vehicle, VehicleControls, VehicleKind,
    VehicleParams, VehicleState, initial_state,
};

struct Trial {
    engine: Engine,
    car: Entity,
    ground: Entity,
}

impl Trial {
    fn new(preset: &str, soil: SoilKind, deep: f32) -> Self {
        Self::long(preset, soil, deep, 80.0)
    }

    /// Sur une bande de `length` mètres.
    fn long(preset: &str, soil: SoilKind, deep: f32, length: f32) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_grains::install_loose_ground(&mut engine);
        se_vehicle::install(&mut engine).unwrap();
        let ground = LooseGround {
            depth: deep,
            ..LooseGround::new(soil, [8.0, length])
        };
        let ground = engine.world.spawn((ground, Transform3d::IDENTITY)).id();
        let flat = SimpleGround::flat();
        engine
            .world
            .insert_resource(GroundResource::new(flat.clone()));
        engine.tick();
        let mut vehicle = Vehicle::new(VehicleKind::Car);
        vehicle.params = VehicleParams::RealCar(RealCarParams::preset(preset).unwrap());
        let mut state = initial_state(&vehicle.params, &flat, Vec2::ZERO, None, 0.0);
        state.position.y += deep;
        let car = (EntityId(1), vehicle, state, Transform3d::IDENTITY);
        let car = engine.world.spawn(car).id();
        engine.run_ticks(40);
        Self {
            engine,
            car,
            ground,
        }
    }

    /// Accélère pendant `seconds` ; renvoie la distance parcourue.
    fn drive(&mut self, throttle: i8, seconds: u32) -> f32 {
        let start = self.state().position;
        self.engine
            .world
            .entity_mut(self.car)
            .insert(VehicleControls {
                throttle,
                ..VehicleControls::default()
            });
        for t in 0..seconds * 20 {
            self.engine.tick();
            if t % 20 == 0 {
                let s = self.state();
                println!(
                    "{:4.1} s  v {:6.2}  y {:.3} z {:6.2} roues {:?}",
                    t as f32 * 0.05,
                    s.speed,
                    s.position.y,
                    s.position.z,
                    s.car.wheel_speed
                );
            }
        }
        start.distance(self.state().position)
    }

    fn state(&self) -> VehicleState {
        *self.engine.world.get::<VehicleState>(self.car).unwrap()
    }

    fn state_mut(&mut self) -> se_ecs::prelude::Mut<'_, VehicleState> {
        self.engine.world.get_mut(self.car).unwrap()
    }

    fn bed(&self) -> &GroundBed {
        self.engine.world.get::<GroundBed>(self.ground).unwrap()
    }

    /// Profondeur des ornières à `z`, et hauteur entre elles.
    fn rut(&self, z: f64) -> (f32, f32) {
        let bed = &self.bed().bed;
        let row = self.bed().local(DVec3::new(0.0, 0.0, z));
        let row = bed.column(row);
        let tops = (-15..=15).map(|x| (x, bed.top(row + IVec2::new(x, 0)).unwrap()));
        let low = tops.clone().map(|t| t.1).fold(f32::MAX, f32::min);
        let middle = tops
            .filter(|t| t.0.abs() < 3)
            .map(|t| t.1)
            .fold(0.0, f32::max);
        (low, middle)
    }
}

#[test]
fn an_off_roader_crosses_sand_and_leaves_two_ruts() {
    // Deux roues motrices et des pneus de route ne sortent pas d'un sable profond et sec.
    let mut stuck = Trial::new("propulsion", SoilKind::Sand, 0.3);
    let far = stuck.drive(1, 5);
    assert!(far < 3.0, "{far}");

    let mut t = Trial::new("tout_terrain", SoilKind::Sand, 0.3);
    let before = t.bed().bed.total();
    let far = t.drive(1, 5);
    let (low, middle) = t.rut(-2.5);
    println!("{far} m, ornière {low}, milieu {middle}");
    assert!((6.0..40.0).contains(&far), "{far}");
    assert!((0.03..0.16).contains(&(0.3 - low)), "{low}");
    assert!(middle > 0.27, "{middle}");
    assert_eq!(t.bed().bed.total(), before);
    // Moteur coupé, le sable l'arrête bien plus vite que la route.
    let v = t.state().speed;
    let coast = t.drive(0, 6);
    assert!(coast < v * v / (2.0 * 0.8), "{coast} m depuis {v} m/s");
}

#[test]
fn a_car_gets_stuck_in_deep_snow_but_not_in_thin_snow() {
    let mut deep = Trial::new("propulsion", SoilKind::Snow, 0.5);
    let far = deep.drive(1, 8);
    println!("profonde : {far} m, ornière {:?}", deep.rut(0.0));
    let spin = deep.state().car.wheel_speed[2];
    assert!(far < 3.0 && spin > 1.0, "{far} m, roue à {spin} rad/s");

    let mut thin = Trial::new("propulsion", SoilKind::Snow, 0.06);
    let far = thin.drive(1, 5);
    println!("mince : {far} m");
    assert!(far > 7.0, "{far}");
}

#[test]
fn a_fast_car_is_stopped_by_deep_snow() {
    let launch = |throttle: i8, seconds: u32| {
        let mut t = Trial::long("propulsion", SoilKind::Snow, 0.45, 300.0);
        t.state_mut().velocity.z = -14.0;
        let far = t.drive(throttle, seconds);
        println!("gaz {throttle} : arrêtée après {far:.1} m");
        assert!(t.state().speed.abs() < 0.5, "{}", t.state().speed);
        far
    };
    // 14 m/s sur une route, pied levé, c'est plusieurs centaines de mètres.
    let coast = launch(0, 12);
    assert!((8.0..60.0).contains(&coast), "{coast} m");
    // Pied au plancher, elle va plus loin mais finit plantée elle aussi.
    let pushed = launch(1, 25);
    assert!((coast..120.0).contains(&pushed), "{pushed} m");
}

/// Un talus de sable cède sous les roues : la voiture le franchit sans s'envoler.
#[test]
fn a_bank_of_sand_gives_way_instead_of_launching_the_car() {
    for (soil, name) in [(SoilKind::Sand, "sable"), (SoilKind::Snow, "neige")] {
        let mut t = Trial::long("berline", soil, 0.35, 30.0);
        let rest = t.state().position.y;
        {
            let mut s = t.state_mut();
            s.position.z = 20.0;
            // Posée sur le sol dur, avant le talus.
            s.position.y = 0.516;
            s.velocity.z = -9.5;
        }
        let (mut high, mut nose) = (f32::MIN, 0.0f32);
        for _ in 0..40 {
            t.engine.tick();
            let s = t.state();
            high = high.max(s.position.y - rest);
            nose = nose.max(s.pitch.to_degrees());
        }
        println!("{name} : monte de {high:.2} m, nez à {nose:.1}°");
        assert!(high < 0.35 && nose < 14.0, "{name} : {high} m, {nose}°");
    }
}

//! Une remorque bute contre les murs du monde : elle ne les traverse pas, elle retient le
//! véhicule qui la tire, et elle se dégage quand il repart dans l'autre sens.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use bevy_ecs::world::World;
use glam::{EulerRot, Quat, Vec2, Vec3};
use se_ecs::Transform3d;
use se_net::MoveInput;
use se_physics::{Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, physics3d_step};
use se_vehicle::land::trailer::poses;
use se_vehicle::solid::WorldGround;
use se_vehicle::workshop::Wish;
use se_vehicle::{VehicleParams, VehicleState, initial_state, step};

const DT: f32 = 0.05;

/// Mur droit : centre et taille (x, z), 4 m de haut.
type Block = (Vec2, Vec2);

struct Scene {
    world: World,
    walls: Vec<Block>,
    params: VehicleParams,
    state: VehicleState,
    /// Plus grande profondeur (m) d'un point de remorque dans un mur, depuis le début.
    deepest: f32,
}

impl Scene {
    fn new(example: &str, walls: &[Block], speed: f32) -> Self {
        let mut world = World::new();
        world.insert_resource(Physics3d::default());
        world.insert_resource(Physics3dConfig::default());
        for (at, size) in walls {
            world.spawn((
                Transform3d::from_xyz(at.x, 2.0, at.y),
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::new(size.x * 0.5, 2.0, size.y * 0.5),
                }),
            ));
        }
        physics3d_step(&mut world);
        let wish = Wish {
            example: Some(example.to_owned()),
            ..Wish::default()
        };
        let design = wish.design().unwrap().0;
        let params = VehicleParams::Built(Arc::new(design.assemble().unwrap()));
        let mut state = initial_state(
            &params,
            &WorldGround::new(&world, None),
            Vec2::ZERO,
            None,
            0.0,
        );
        state.velocity = Vec3::NEG_Z * speed;
        state.speed = speed;
        Self {
            world,
            walls: walls.to_vec(),
            params,
            state,
            deepest: 0.0,
        }
    }

    fn drive(&mut self, x: i8, y: i8, ticks: usize) {
        for _ in 0..ticks {
            let ground = WorldGround::new(&self.world, None);
            self.state = step(&self.params, &self.state, MoveInput::new(x, y), &ground, DT);
            assert!(self.state.position.is_finite());
            self.deepest = self.deepest.max(self.depth());
        }
    }

    fn trailers(&self) -> Vec<(Vec3, Quat)> {
        let VehicleParams::Built(b) = &self.params else {
            unreachable!()
        };
        let s = &self.state;
        let q = Quat::from_euler(EulerRot::YXZ, s.yaw, s.pitch, s.roll);
        poses(&b.land.trailers, &s.land.tows, s.position, q, b.land.hook)
    }

    /// Pire enfoncement du contour des remorques dans un mur.
    fn depth(&self) -> f32 {
        let VehicleParams::Built(b) = &self.params else {
            unreachable!()
        };
        let mut worst = 0.0f32;
        for (t, (at, q)) in b.land.trailers.iter().zip(self.trailers()) {
            for k in 0..=20 {
                let z = t.low.z + (t.high.z - t.low.z) * k as f32 / 20.0;
                for x in [t.low.x, 0.5 * (t.low.x + t.high.x), t.high.x] {
                    let p = at + q * Vec3::new(x, t.cg.y, z);
                    for (center, size) in &self.walls {
                        let inside = *size * 0.5 - (Vec2::new(p.x, p.z) - *center).abs();
                        worst = worst.max(inside.min_element());
                    }
                }
            }
        }
        worst
    }
}

#[test]
fn reversing_a_trailer_into_a_wall_stops_the_whole_rig() {
    for (example, wall) in [("voiture-caravane", 16.0), ("camion-remorque", 26.0)] {
        let mut s = Scene::new(
            example,
            &[(Vec2::new(0.0, wall), Vec2::new(40.0, 0.3))],
            0.0,
        );
        assert_eq!(s.depth(), 0.0, "{example}");
        s.drive(0, -1, 300);
        println!(
            "{example} : {:.2} m dans le mur, voiture en {}",
            s.deepest, s.state.position
        );
        assert!(s.deepest < 0.15, "{example} : {} m", s.deepest);
        let stuck = s.state.position;
        assert!(stuck.z > 0.5, "{example} n'a pas reculé : {stuck}");
        assert!(
            s.state.speed.abs() < 0.6,
            "{example} : {} m/s",
            s.state.speed
        );
        // Repart en avant sans rester collé.
        s.drive(0, 1, 100);
        assert!(
            s.state.position.z < stuck.z - 5.0,
            "{example} : {}",
            s.state.position
        );
    }
}

#[test]
fn a_gate_too_narrow_for_the_caravan_holds_the_car() {
    // La voiture passe, la caravane non ; le mur mince ne se traverse pas non plus vite.
    // Vitesses voisines : une collision amplifie le moindre écart.
    for speed in [5.0, 5.003, 15.0, 15.003, 29.997, 30.0, 30.003] {
        let probe = Scene::new("voiture-caravane", &[], 0.0);
        let VehicleParams::Built(b) = &probe.params else {
            unreachable!()
        };
        let wide = b.land.trailers[0].high.x - b.land.trailers[0].low.x;
        let gap = wide - 0.2;
        println!(
            "caravane {wide:.2} m, voiture {:.2} m, passage {gap:.2} m",
            probe.params.width()
        );
        let side = 0.5 * gap + 10.0;
        let gate = [
            (Vec2::new(side, -20.0), Vec2::new(20.0, 0.2)),
            (Vec2::new(-side, -20.0), Vec2::new(20.0, 0.2)),
        ];
        let mut s = Scene::new("voiture-caravane", &gate, speed);
        let mut steepest = 0.0f32;
        for _ in 0..200 {
            s.drive(0, 1, 1);
            steepest = steepest.max(s.state.pitch.abs());
        }
        let (at, _) = s.trailers()[0];
        println!(
            "{speed} m/s : caravane en {at}, {:.2} m dans le mur",
            s.deepest
        );
        assert!(at.z > -20.0, "passée au travers : {at}");
        assert!(s.deepest < 0.25, "{speed} m/s : {} m", s.deepest);
        assert!(s.state.speed.abs() < 1.0, "{} m/s", s.state.speed);
        // L'attelage bute avant que la voiture ne se dresse sur le nez.
        assert!(
            steepest < 0.6,
            "{speed} m/s : voiture penchée de {steepest} rad"
        );
    }
}

#[test]
fn a_trailer_cutting_a_corner_scrapes_the_building() {
    // Angle de bâtiment à droite : le tracteur tourne au ras, la remorque coupe le virage.
    for example in ["voiture-caravane", "camion-remorque"] {
        let probe = Scene::new(example, &[], 0.0);
        let side = probe.params.width() * 0.5 + 0.6;
        let house = [(Vec2::new(side + 10.0, 0.0), Vec2::new(20.0, 24.0))];
        let (mut real, mut ghost) = (0.0f32, 0.0f32);
        for before in (40..=110).step_by(10) {
            // Le même trajet sans mur dit si la remorque aurait coupé l'angle.
            let mut free = Scene::new(example, &[], 0.0);
            free.walls = house.to_vec();
            let mut s = Scene::new(example, &house, 0.0);
            for scene in [&mut free, &mut s] {
                scene.drive(0, 1, before);
                scene.drive(1, 1, 120);
            }
            ghost = ghost.max(free.deepest);
            real = real.max(s.deepest);
        }
        println!("{example} : {real:.2} m dans l'angle, {ghost:.2} m sans mur");
        assert!(ghost > 0.5, "{example} : la remorque n'a rien coupé");
        assert!(real < 0.25, "{example} : {real} m");
    }
}

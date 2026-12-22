//! Démolition : un boulet part vers le point touché ; murs, vitres et caisses cassent selon
//! leur vraie matière (`se_destruction`).

use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use glam::Vec3;
use se_command::{EntityId, assign_ids};
use se_core::Engine;
use se_destruction::{
    DestructionSettings, ObjectKind, ObjectRequest, Ruins, install_physics_with_destruction,
    object_command,
};
use se_ecs::{Environment, Material3d, Pattern, RealMaterial, Transform3d};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};

use crate::stage::{Ray, Result, Rig, Stage, TICKS, at, block, model, paint, run};

/// Boulets gardés dans la scène.
const MAX_BALLS: usize = 14;

/// Projectile choisi : rayon (m), vitesse (m/s), nombre lancé d'un coup.
const SHOTS: [(f32, f32, usize); 3] = [(0.17, 27.0, 1), (0.5, 15.0, 1), (0.07, 34.0, 7)];

pub struct Demolition {
    engine: Engine,
    rig: Rig,
    shot: usize,
    slow: bool,
    balls: Vec<Entity>,
    thrown: u32,
}

impl Demolition {
    /// # Errors
    /// Objet refusé par le moteur.
    pub fn new() -> Result<Self> {
        let mut engine = Engine::new(TICKS).map_err(|e| e.to_string())?;
        se_physics::register_physics3d_components(&mut engine.registry)
            .map_err(|e| e.to_string())?;
        se_destruction::register_destruction_components(&mut engine.registry)
            .map_err(|e| e.to_string())?;
        se_liquid::install_liquids(&mut engine);
        install_physics_with_destruction(&mut engine, Physics3dConfig::default());
        build(&mut engine)?;
        assign_ids(&mut engine.world, &engine.registry);
        Ok(Self {
            engine,
            rig: Rig::new(
                Vec3::new(-0.3, 1.2, 0.6),
                std::f32::consts::PI - 0.42,
                0.17,
                11.5,
            ),
            shot: 0,
            slow: false,
            balls: Vec::new(),
            thrown: 0,
        })
    }

    fn throw(&mut self, from: Vec3, to: Vec3) {
        let (radius, speed, count) = SHOTS[self.shot];
        for i in 0..count {
            // Une volée se répartit en couronne autour du point visé.
            let around = if i == 0 {
                Vec3::ZERO
            } else {
                let turn = i as f32 / (count - 1) as f32 * std::f32::consts::TAU;
                Vec3::new(turn.cos(), turn.sin(), 0.0) * 0.45
            };
            let start = from + around * 0.7;
            let way = to + around - start;
            let time = way.length() / speed;
            let velocity = way / time.max(0.02) + Vec3::Y * (0.5 * 9.81 * time);
            let ball = self
                .engine
                .world
                .spawn((
                    at(start),
                    model("@sphere"),
                    Material3d {
                        metallic: 1.0,
                        ..paint([0.36, 0.37, 0.4], 0.28)
                    },
                    RigidBody3d {
                        velocity,
                        ..RigidBody3d::new(BodyKind::Dynamic)
                    },
                    Collider3d {
                        density: 7850.0,
                        ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 })
                    },
                    RealMaterial {
                        material: "steel".to_owned(),
                        finish: "raw".to_owned(),
                        wet: false,
                    },
                ))
                .id();
            if let Some(mut t) = self.engine.world.get_mut::<Transform3d>(ball) {
                t.scale = Vec3::splat(radius * 2.0);
            }
            self.balls.push(ball);
        }
        self.thrown += count as u32;
        while self.balls.len() > MAX_BALLS {
            let old = self.balls.remove(0);
            self.engine.world.despawn(old);
        }
        assign_ids(&mut self.engine.world, &self.engine.registry);
    }
}

fn object(engine: &mut Engine, request: ObjectRequest) -> Result<()> {
    let plan = object_command(&mut engine.world, &engine.registry, request)?;
    run(engine, plan.command)
}

fn build(engine: &mut Engine) -> Result<()> {
    engine.world.spawn(Environment {
        time_of_day: 15.2,
        day_length: 0.0,
        wind: [1.5, 0.5],
        ..Environment::default()
    });
    engine.world.spawn(DestructionSettings {
        max_debris: 420,
        max_pieces: 130,
        ..DestructionSettings::default()
    });
    // Cour en béton, et un muret au fond qui arrête les boulets.
    let concrete = |color: [f32; 3]| Material3d {
        pattern: Pattern::Noise,
        pattern_color: color.map(|c| c * 0.72),
        pattern_scale: 9.0,
        pattern_amount: 0.55,
        ..paint(color, 0.82)
    };
    block(
        engine,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(60.0, 1.0, 60.0),
        Material3d {
            pattern: Pattern::Checker,
            pattern_color: [0.075, 0.075, 0.08],
            pattern_scale: 40.0,
            pattern_amount: 0.5,
            ..paint([0.11, 0.108, 0.105], 0.8)
        },
    );
    block(
        engine,
        Vec3::new(0.0, 1.6, 11.0),
        Vec3::new(30.0, 3.2, 0.6),
        concrete([0.13, 0.16, 0.2]),
    );
    object(
        engine,
        ObjectRequest {
            kind: Some(ObjectKind::Wall),
            position: Some([0.0, 0.0, 1.0]),
            size: Some([4.4, 2.6, 0.22]),
            pieces: Some(120),
            seed: Some(3),
            ..ObjectRequest::default()
        },
    )?;
    // Vitres dans leur cadre d'acier.
    let steel = Material3d {
        metallic: 1.0,
        ..paint([0.1, 0.11, 0.13], 0.4)
    };
    for i in 0..3_u8 {
        let x = -7.1 + f64::from(i) * 1.7;
        object(
            engine,
            ObjectRequest {
                kind: Some(ObjectKind::Pane),
                position: Some([x, 0.35, -0.2]),
                size: Some([1.56, 2.2, 0.008]),
                pieces: Some(46),
                seed: Some(u32::from(i) + 7),
                ..ObjectRequest::default()
            },
        )?;
        for side in [-0.84_f32, 0.84] {
            let center = Vec3::new(x as f32 + side, 1.35, -0.2);
            block(engine, center, Vec3::new(0.08, 2.7, 0.08), steel.clone());
        }
        for y in [0.3_f32, 2.62] {
            let center = Vec3::new(x as f32, y, -0.2);
            block(engine, center, Vec3::new(1.6, 0.08, 0.08), steel.clone());
        }
    }
    // Derrière les vitres : des vases sur leur socle.
    for i in 0..3_u8 {
        let x = -7.1 + f64::from(i) * 1.7;
        let center = Vec3::new(x as f32, 0.45, 1.3);
        block(
            engine,
            center,
            Vec3::new(0.5, 0.9, 0.5),
            concrete([0.55; 3]),
        );
        object(
            engine,
            ObjectRequest {
                kind: Some(ObjectKind::Vase),
                position: Some([x, 0.9, 1.3]),
                size: Some([0.34, 0.7, 0.34]),
                pieces: Some(24),
                seed: Some(u32::from(i) + 20),
                ..ObjectRequest::default()
            },
        )?;
    }
    // Derrière le mur, une pyramide de caisses ; à droite, une tour de pierre.
    let mut seed = 40;
    for (row, count) in [(0_u8, 3_u8), (1, 2), (2, 1)] {
        for i in 0..count {
            seed += 1;
            let x = (f64::from(i) - f64::from(count - 1) / 2.0) * 0.86;
            object(
                engine,
                ObjectRequest {
                    kind: Some(ObjectKind::Crate),
                    position: Some([x, f64::from(row) * 0.8, 3.4]),
                    pieces: Some(18),
                    shell: Some(0.03),
                    strength: Some(4.0),
                    seed: Some(seed),
                    ..ObjectRequest::default()
                },
            )?;
        }
    }
    for row in 0..5_u8 {
        for (dx, dz) in [(-0.31, 0.0), (0.31, 0.0)] {
            seed += 1;
            let (dx, dz) = if row % 2 == 0 { (dx, dz) } else { (dz, dx) };
            let long = if row % 2 == 0 {
                [0.6, 0.55, 1.22]
            } else {
                [1.22, 0.55, 0.6]
            };
            object(
                engine,
                ObjectRequest {
                    kind: Some(ObjectKind::Block),
                    position: Some([4.6 + dx, f64::from(row) * 0.55, 0.9 + dz]),
                    size: Some(long),
                    pieces: Some(16),
                    seed: Some(seed),
                    ..ObjectRequest::default()
                },
            )?;
        }
    }
    Ok(())
}

impl Stage for Demolition {
    fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    fn rig(&mut self) -> Option<&mut Rig> {
        Some(&mut self.rig)
    }

    fn tap(&mut self, ray: Ray) {
        let to = ray
            .hit(&self.engine)
            .map_or(ray.origin + ray.dir * 14.0, |h| h.point);
        // Le boulet part d'en bas de l'image, pas de l'œil : on le voit arriver.
        let from = ray.origin + ray.dir * 1.2 - Vec3::Y * 0.5;
        self.throw(from.max(Vec3::new(f32::MIN, 0.6, f32::MIN)), to);
    }

    fn set(&mut self, name: &str, value: f32) {
        match name {
            "projectile" => self.shot = (value.max(0.0) as usize).min(SHOTS.len() - 1),
            "ralenti" => self.slow = value > 0.5,
            "recommencer" => {
                if let Ok(fresh) = Self::new() {
                    let (rig, shot, slow) = (self.rig, self.shot, self.slow);
                    *self = Self {
                        rig,
                        shot,
                        slow,
                        ..fresh
                    };
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        self.engine.tick();
        // Un boulet sorti de la cour ne sert plus.
        let world = &mut self.engine.world;
        self.balls.retain(|ball| {
            let lost = world
                .get::<Transform3d>(*ball)
                .is_none_or(|t| t.translation.y < -5.0);
            if lost {
                world.despawn(*ball);
            }
            !lost
        });
    }

    fn pace(&self) -> f32 {
        if self.slow { 0.15 } else { 1.0 }
    }

    fn figures(&mut self) -> Vec<(&'static str, String)> {
        let stats = self
            .engine
            .world
            .get_resource::<Ruins>()
            .map(Ruins::stats)
            .unwrap_or_default();
        let mut bodies = self
            .engine
            .world
            .query_filtered::<&EntityId, With<RigidBody3d>>();
        let bodies = bodies.iter(&self.engine.world).count();
        vec![
            ("Boulets lancés", self.thrown.to_string()),
            (
                "Morceaux détachés",
                (stats.loose + stats.removed).to_string(),
            ),
            ("Corps simulés", (bodies + stats.loose).to_string()),
        ]
    }
}

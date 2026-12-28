//! Tempête : le vent réel du moteur (`se_wind`) pousse chaque objet selon sa forme et son poids.
//! Le mur abrite ce qui est derrière lui.

use glam::Vec3;
use se_command::assign_ids;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{
    Environment, GrassField, Material3d, ParticleBlend, ParticleEmitter, Pattern, SmokeFire,
    Transform3d, Weather,
};
use se_physics::{BodyKind, Collider3d, ColliderShape3d, Physics3dConfig, RigidBody3d};
use se_wind::WindField;

use crate::stage::{
    Ray, Result, Rig, Stage, TICKS, at, block, chance, cuboid, model, paint, turned,
};

/// Objets mobiles au plus.
const MOST: usize = 90;

/// Ce qu'on peut lâcher : ballon, carton, bidon.
#[derive(Clone, Copy)]
enum Thing {
    Ball,
    Carton,
    Drum,
}

pub struct Storm {
    engine: Engine,
    rig: Rig,
    things: Vec<(Entity, Vec3)>,
    leaves: Entity,
    speed: f32,
    dropped: u32,
    flown: u32,
}

impl Storm {
    /// # Errors
    /// Moteur refusé.
    pub fn new() -> Result<Self> {
        let mut engine = Engine::new(TICKS).map_err(|e| e.to_string())?;
        se_physics::register_physics3d_components(&mut engine.registry)
            .map_err(|e| e.to_string())?;
        se_liquid::install_liquids(&mut engine);
        se_wind::install_wind(&mut engine);
        se_physics::add_physics3d_systems(&mut engine, Physics3dConfig::default());
        let leaves = build(&mut engine);
        let mut demo = Self {
            engine,
            rig: Rig::new(
                Vec3::new(0.0, 1.3, 0.0),
                std::f32::consts::PI - 0.32,
                0.19,
                14.5,
            ),
            things: Vec::new(),
            leaves,
            speed: 0.0,
            dropped: 0,
            flown: 0,
        };
        for i in 0..26_u32 {
            let kind = [Thing::Carton, Thing::Drum, Thing::Ball][i as usize % 3];
            let x = -7.0 + chance(i + 3) * 12.0;
            let z = -4.5 + chance(i + 60) * 8.0;
            demo.drop(kind, Vec3::new(x, 0.6, z));
        }
        // Une pile à l'abri du mur.
        for i in 0..6_u8 {
            let (row, column) = (i / 3, i % 3);
            let place = Vec3::new(
                -6.4,
                0.35 + f32::from(row) * 0.62,
                f32::from(column) * 0.75 - 0.7,
            );
            demo.drop(Thing::Carton, place);
        }
        demo.blow(9.0);
        assign_ids(&mut demo.engine.world, &demo.engine.registry);
        Ok(demo)
    }

    fn drop(&mut self, kind: Thing, place: Vec3) {
        self.dropped += 1;
        let n = self.dropped;
        let yaw = chance(n + 31) * 6.0;
        let body = RigidBody3d::new(BodyKind::Dynamic);
        let world = &mut self.engine.world;
        let entity = match kind {
            Thing::Ball => {
                let color = [[0.85, 0.08, 0.06], [0.95, 0.6, 0.05], [0.06, 0.32, 0.75]];
                world
                    .spawn((
                        turned(place, yaw, Vec3::splat(0.6)),
                        model("@sphere"),
                        Material3d {
                            pattern: Pattern::Stripes,
                            pattern_color: [0.9, 0.9, 0.88],
                            pattern_scale: 2.6,
                            pattern_amount: 1.0,
                            ..paint(color[n as usize % 3], 0.35)
                        },
                        body,
                        Collider3d {
                            density: 3.2,
                            restitution: 0.6,
                            ..Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 })
                        },
                    ))
                    .id()
            }
            Thing::Carton => {
                let size = Vec3::new(0.7, 0.55, 0.6) * (0.8 + chance(n) * 0.35);
                world
                    .spawn((
                        turned(place, yaw, size),
                        model("@cube"),
                        Material3d {
                            pattern: Pattern::Noise,
                            pattern_color: [0.34, 0.2, 0.09],
                            pattern_scale: 5.0,
                            pattern_amount: 0.35,
                            ..paint([0.46, 0.29, 0.14], 0.9)
                        },
                        body,
                        Collider3d {
                            density: 26.0,
                            friction: 0.45,
                            ..cuboid(Vec3::ONE)
                        },
                    ))
                    .id()
            }
            Thing::Drum => {
                let color = [[0.05, 0.22, 0.5], [0.55, 0.09, 0.05]];
                world
                    .spawn((
                        turned(place, yaw, Vec3::new(0.58, 0.88, 0.58)),
                        model("@cylindre"),
                        Material3d {
                            metallic: 0.55,
                            pattern: Pattern::Rust,
                            pattern_color: [0.25, 0.1, 0.04],
                            pattern_scale: 2.0,
                            pattern_amount: 0.4,
                            ..paint(color[n as usize % 2], 0.45)
                        },
                        body,
                        Collider3d {
                            density: 80.0,
                            friction: 0.4,
                            ..Collider3d::new(ColliderShape3d::Cylinder {
                                half_height: 0.5,
                                radius: 0.5,
                            })
                        },
                    ))
                    .id()
            }
        };
        self.things.push((entity, place));
        if self.things.len() > MOST {
            let (old, _) = self.things.remove(0);
            self.engine.world.despawn(old);
        }
    }

    /// Règle le vent (m/s), le ciel et les feuilles qui volent.
    fn blow(&mut self, speed: f32) {
        self.speed = speed.clamp(0.0, 45.0);
        let world = &mut self.engine.world;
        let storm = self.speed > 24.0;
        for mut env in world.query::<&mut Environment>().iter_mut(world) {
            env.wind = [self.speed, 0.0];
            // Sans pluie : elle cacherait les objets qui s'envolent.
            env.weather = if self.speed > 13.0 {
                Weather::Cloudy
            } else {
                Weather::Clear
            };
        }
        if let Some(mut leaves) = world.get_mut::<ParticleEmitter>(self.leaves) {
            leaves.rate = if self.speed < 3.0 {
                0.0
            } else {
                12.0 + self.speed * 9.0
            };
            leaves.turbulence = 2.0 + self.speed * 0.5;
            leaves.color_start = if storm {
                [0.2, 0.16, 0.08, 1.0]
            } else {
                [0.55, 0.32, 0.06, 1.0]
            };
        }
    }
}

fn build(engine: &mut Engine) -> Entity {
    engine.world.spawn(Environment {
        time_of_day: 15.4,
        day_length: 0.0,
        wind: [9.0, 0.0],
        ..Environment::default()
    });
    block(
        engine,
        Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(240.0, 1.0, 240.0),
        paint([0.1, 0.16, 0.05], 0.95),
    );
    block(
        engine,
        Vec3::new(0.0, -0.46, 0.0),
        Vec3::new(17.0, 1.0, 11.0),
        Material3d {
            pattern: Pattern::Noise,
            pattern_color: [0.14, 0.11, 0.08],
            pattern_scale: 9.0,
            pattern_amount: 0.6,
            ..paint([0.22, 0.18, 0.13], 0.95)
        },
    );
    for (center, area) in [
        (Vec3::new(0.0, 0.0, 20.0), [70.0, 28.0]),
        (Vec3::new(0.0, 0.0, -10.5), [44.0, 9.0]),
        (Vec3::new(-19.0, 0.0, 0.0), [20.0, 12.0]),
        (Vec3::new(19.0, 0.0, 0.0), [20.0, 12.0]),
    ] {
        engine.world.spawn((
            at(center),
            GrassField {
                area,
                density: 11.0,
                height: 0.46,
                radius: 32.0,
                color: [0.16, 0.3, 0.07],
                ground: None,
            },
        ));
    }
    // Mur coupe-vent, face au vent qui souffle vers +X.
    block(
        engine,
        Vec3::new(-7.6, 1.4, 0.0),
        Vec3::new(0.35, 2.8, 5.2),
        Material3d {
            pattern: Pattern::Noise,
            pattern_color: [0.36, 0.33, 0.28],
            pattern_scale: 1.6,
            pattern_amount: 0.6,
            ..paint([0.52, 0.48, 0.42], 0.9)
        },
    );
    // Cheminée : sa fumée se couche avec le vent.
    block(
        engine,
        Vec3::new(3.5, 1.1, 5.2),
        Vec3::new(1.1, 2.2, 1.1),
        paint([0.3, 0.12, 0.08], 0.9),
    );
    engine.world.spawn((
        at(Vec3::new(3.5, 2.25, 5.2)),
        SmokeFire {
            smoke: 9.0,
            smoke_temperature: 160.0,
            smoke_color: [0.82; 3],
            radius: Some(0.4),
            size: Some([9.0, 6.0, 5.0]),
            on_ground: false,
            ..SmokeFire::default()
        },
    ));
    for i in 0..15_u32 {
        let x = -34.0 + i as f32 * 5.0 + chance(i) * 3.0;
        let z = 17.0 + chance(i + 40) * 15.0;
        let size = 1.0 + chance(i + 80) * 0.7;
        engine.world.spawn((
            turned(Vec3::new(x, 0.0, z), chance(i + 9) * 6.0, Vec3::splat(size)),
            model("@feuillu"),
        ));
    }
    engine
        .world
        .spawn((
            at(Vec3::new(-15.0, 3.2, -1.0)),
            ParticleEmitter {
                max_particles: 1600,
                rate: 90.0,
                lifetime: [2.5, 5.0],
                speed: [0.5, 2.0],
                spread: 180.0,
                gravity: [0.0, -1.1, 0.0],
                drag: 2.2,
                turbulence: 6.0,
                shape: se_ecs::EmitterShape::Sphere,
                radius: 5.5,
                size: [0.11, 0.09],
                color_start: [0.55, 0.32, 0.06, 1.0],
                color_end: [0.4, 0.2, 0.05, 0.9],
                intensity: 1.0,
                blend: ParticleBlend::Alpha,
                lit: true,
                ..ParticleEmitter::default()
            },
        ))
        .id()
}

impl Stage for Storm {
    fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    fn rig(&mut self) -> Option<&mut Rig> {
        Some(&mut self.rig)
    }

    fn tap(&mut self, ray: Ray) {
        let place = ray
            .hit(&self.engine)
            .map(|h| h.point)
            .filter(|p| p.length() < 60.0);
        let Some(place) = place else { return };
        for i in 0..3_u8 {
            let kind = [Thing::Ball, Thing::Carton, Thing::Drum][usize::from(i)];
            let turn = f32::from(i) * 2.1;
            let around = Vec3::new(turn.cos() * 0.5, 2.4 + f32::from(i) * 0.8, turn.sin() * 0.5);
            self.drop(kind, place + around);
        }
        assign_ids(&mut self.engine.world, &self.engine.registry);
    }

    fn set(&mut self, name: &str, value: f32) {
        match name {
            "vent" => self.blow(value),
            "recommencer" => {
                if let Ok(fresh) = Self::new() {
                    let (rig, speed) = (self.rig, self.speed);
                    *self = Self { rig, ..fresh };
                    self.blow(speed);
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        self.engine.tick();
        let world = &mut self.engine.world;
        let mut flown = 0;
        self.things.retain(|(entity, _)| {
            let Some(t) = world.get::<Transform3d>(*entity) else {
                return false;
            };
            let gone = t.translation.x.abs() > 45.0 || t.translation.y < -5.0;
            if gone {
                world.despawn(*entity);
                flown += 1;
            }
            !gone
        });
        self.flown += flown;
    }

    fn figures(&mut self) -> Vec<(&'static str, String)> {
        let here = |x: f32, z: f32| {
            self.engine
                .world
                .get_resource::<WindField>()
                .map_or(0.0, |w| w.at(Vec3::new(x, 1.2, z)).length() * 3.6)
        };
        vec![
            ("Vent", format!("{:.0} km/h", self.speed * 3.6)),
            ("En plein vent", format!("{:.0} km/h", here(-6.4, -9.0))),
            ("Derrière le mur", format!("{:.0} km/h", here(-6.4, 0.0))),
            ("Objets emportés", self.flown.to_string()),
        ]
    }
}

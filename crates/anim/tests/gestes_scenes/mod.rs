//! Scènes de la phase 202 : un personnage piloté par ses touches, devant une échelle, un mur à
//! prises, une corde, un muret, dans l'eau, ou chargé. Partagées par les tests et la planche.

#![allow(clippy::expect_used)]

use std::sync::Arc;

use glam::Vec3;
use se_anim::stride::Stride;
use se_anim::{AnimAssets, install_anim};
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::{Model3d, Transform3d};
use se_physics::{
    Burden, CharacterConfig, CharacterController, CharacterInput, CharacterMotion, CharacterWater,
    Climbable, Collider3d, ColliderShape3d, Physics3d,
};

pub const DT: f32 = 0.05;

pub struct Stage {
    pub engine: Engine,
    pub who: Entity,
    /// Solides à dessiner : centre et taille.
    pub blocks: Vec<(Vec3, Vec3)>,
    pub surface: Option<f32>,
    /// Entrée tenue à partir de cet instant (s).
    pub script: Vec<(f32, CharacterInput)>,
    pub time: f32,
}

fn press(wish: Vec3, jump: bool, crouch: bool) -> CharacterInput {
    CharacterInput {
        wish,
        jump,
        crouch,
        ..CharacterInput::default()
    }
}

impl Stage {
    fn new(feet: Vec3) -> Self {
        let mut engine = Engine::new(20.0).expect("moteur");
        let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets");
        install_anim(&mut engine, assets, true).expect("animation");
        let who = engine
            .world
            .spawn((
                Transform3d {
                    translation: feet,
                    ..Transform3d::IDENTITY
                },
                Model3d::new("models/corps_reference.glb"),
                Stride::default(),
                CharacterController {
                    config: CharacterConfig {
                        motion: CharacterMotion::Realistic,
                        ..CharacterConfig::default()
                    },
                    ..CharacterController::default()
                },
            ))
            .id();
        Self {
            engine,
            who,
            blocks: Vec::new(),
            surface: None,
            script: Vec::new(),
            time: 0.0,
        }
    }

    fn block(&mut self, at: Vec3, size: Vec3) -> Entity {
        self.blocks.push((at, size));
        self.engine
            .world
            .spawn((
                Transform3d {
                    translation: at,
                    ..Transform3d::IDENTITY
                },
                Collider3d::new(ColliderShape3d::Box {
                    half_extents: size * 0.5,
                }),
            ))
            .id()
    }

    fn on_ground(feet: Vec3) -> Self {
        let mut s = Self::new(feet);
        s.block(Vec3::new(0.0, -0.5, 0.0), Vec3::new(40.0, 1.0, 40.0));
        s
    }

    pub fn named(name: &str) -> Option<Self> {
        let ahead = Vec3::NEG_Z;
        let mut s = match name {
            "echelle" => {
                let mut s = Self::on_ground(Vec3::ZERO);
                for x in [-0.225, 0.225] {
                    s.block(Vec3::new(x, 2.1, -0.55), Vec3::new(0.03, 4.2, 0.05));
                }
                for i in 1..15 {
                    let at = Vec3::new(0.0, 0.28 * i as f32, -0.55);
                    s.block(at, Vec3::new(0.45, 0.03, 0.03));
                }
                s.block(Vec3::new(0.0, 1.9, -1.7), Vec3::new(3.0, 3.8, 2.0));
                s.script = vec![
                    (0.0, press(ahead, false, false)),
                    (0.3, press(ahead, true, false)),
                ];
                s
            }
            "mur" => {
                let mut s = Self::on_ground(Vec3::ZERO);
                s.block(Vec3::new(0.0, 2.5, -1.5), Vec3::new(5.0, 5.0, 2.0));
                // Prises de 4 cm, tous les 30 à 40 cm, comme sur un mur d'escalade.
                for row in 0..15 {
                    for column in -4..=4 {
                        let shift = ((row * 7 + column * 5) % 5) as f32 * 0.05;
                        let at = Vec3::new(
                            column as f32 * 0.42 + shift,
                            0.3 + row as f32 * 0.32 + shift * 0.5,
                            -0.48,
                        );
                        s.block(at, Vec3::new(0.12, 0.05, 0.05));
                    }
                }
                s.script = vec![
                    (0.0, press(ahead, false, false)),
                    (0.3, press(ahead, true, false)),
                    (6.0, press(Vec3::X, false, false)),
                    (9.0, press(ahead, false, false)),
                ];
                s
            }
            "corde" => {
                let mut s = Self::on_ground(Vec3::ZERO);
                let at = Vec3::new(0.0, 2.6, -0.45);
                s.blocks.push((at, Vec3::new(0.05, 5.0, 0.05)));
                s.engine.world.spawn((
                    Transform3d {
                        translation: at,
                        ..Transform3d::IDENTITY
                    },
                    Collider3d::new(ColliderShape3d::Capsule {
                        half_height: 2.5,
                        radius: 0.025,
                    }),
                    Climbable::default(),
                ));
                s.script = vec![
                    (0.0, press(ahead, false, false)),
                    (0.3, press(ahead, true, false)),
                ];
                s
            }
            "muret" => {
                let mut s = Self::on_ground(Vec3::new(0.0, 0.0, 0.4));
                s.block(Vec3::new(0.0, 0.95, -1.5), Vec3::new(3.0, 1.9, 2.0));
                s.script = vec![
                    (0.0, press(ahead * 1.4, false, false)),
                    (0.3, press(ahead * 1.4, true, false)),
                ];
                s
            }
            "saut" => {
                let mut s = Self::on_ground(Vec3::ZERO);
                s.script = vec![
                    (0.0, press(Vec3::ZERO, false, false)),
                    (0.5, press(Vec3::ZERO, true, false)),
                    (0.7, press(Vec3::ZERO, false, false)),
                ];
                s
            }
            "charge" => {
                let mut s = Self::on_ground(Vec3::new(0.0, 0.0, 3.0));
                s.engine.world.entity_mut(s.who).insert(Burden {
                    mass: 40.0,
                    volume: 40.0,
                    ahead: -0.2,
                    ..Burden::default()
                });
                s.script = vec![(0.0, press(ahead * 1.4, false, false))];
                s
            }
            "surplace" | "crawl" | "brasse" | "plongee" | "noye" => {
                let mut s = Self::new(Vec3::new(0.0, -1.5, 4.0));
                s.block(Vec3::new(0.0, -5.5, 0.0), Vec3::new(40.0, 1.0, 40.0));
                s.surface = Some(0.0);
                let mut physics = Physics3d::default();
                physics.set_waters(Some(Arc::new(|p: Vec3| {
                    (p.y < 0.0).then_some(CharacterWater {
                        surface: 0.0,
                        velocity: Vec3::ZERO,
                        density: 1000.0,
                    })
                })));
                s.engine.world.insert_resource(physics);
                let mut c = s
                    .engine
                    .world
                    .get_mut::<CharacterController>(s.who)
                    .expect("contrôleur");
                let input = match name {
                    "crawl" => press(ahead * 1.4, false, false),
                    "brasse" => press(ahead * 0.7, false, false),
                    "plongee" => press(ahead * 0.8, false, true),
                    "noye" => {
                        c.config.swims = false;
                        press(Vec3::ZERO, false, false)
                    }
                    _ => press(Vec3::ZERO, false, false),
                };
                s.script = vec![(0.0, input)];
                s
            }
            _ => return None,
        };
        s.engine.world.init_resource::<Physics3d>();
        Some(s)
    }

    pub fn step(&mut self) {
        let now = self
            .script
            .iter()
            .rev()
            .find(|(at, _)| *at <= self.time)
            .map(|(_, input)| *input)
            .unwrap_or_default();
        if let Some(mut c) = self.engine.world.get_mut::<CharacterController>(self.who) {
            c.input = now;
        }
        self.engine.tick();
        self.time += DT;
    }

    pub fn feet(&self) -> Vec3 {
        self.engine
            .world
            .get::<Transform3d>(self.who)
            .map_or(Vec3::ZERO, |t| t.translation)
    }

    #[allow(dead_code)]
    pub fn assets(&self) -> &AnimAssets {
        self.engine.world.resource::<AnimAssets>()
    }
}

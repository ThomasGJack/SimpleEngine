//! Essais du corps en mouvement (phase 202) : saut, marche chargée, flottaison. Joués par les
//! tests et par le tableau de fidélité, avec le même pas que le jeu.

use std::sync::Arc;

use glam::Vec3;
use se_ecs::Transform3d;
use se_ecs::world::World;

use crate::character::{CharacterConfig, CharacterInput, CharacterState, CharacterWater};
use crate::leap::Leap;
use crate::momentum::CharacterMotion;
use crate::{Collider3d, ColliderShape3d, Physics3d, effort, float};

const DT: f32 = 0.05;
const G: f32 = 9.81;

struct Body {
    physics: Physics3d,
    config: CharacterConfig,
    feet: Vec3,
    state: CharacterState,
}

impl Body {
    /// Debout sur un sol dont le dessus est à `floor`.
    fn new(feet: Vec3, floor: f32) -> Self {
        let mut world = World::new();
        world.spawn((
            Transform3d::from_xyz(0.0, floor - 0.5, 0.0),
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::new(200.0, 0.5, 200.0),
            }),
        ));
        let mut physics = Physics3d::default();
        physics.mirror(&mut world);
        Self {
            physics,
            config: CharacterConfig {
                motion: CharacterMotion::Realistic,
                ..CharacterConfig::default()
            },
            feet,
            state: CharacterState::default(),
        }
    }

    /// Un pas ; renvoie la force du sol (N).
    fn step(&mut self, wish: Vec3, jump: bool) -> f32 {
        let input = CharacterInput {
            wish,
            jump,
            ..CharacterInput::default()
        };
        let out =
            self.physics
                .move_character(&self.config, self.feet, &self.state, &input, DT, None);
        (self.feet, self.state) = (out.position, out.state);
        out.ground_force
    }

    fn go(&mut self, wish: Vec3, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            self.step(wish, false);
        }
    }
}

/// Saut mesuré.
#[derive(Debug, Clone, Copy)]
pub struct Jumped {
    /// Montée du bassin (m), lue sur la parabole du vol.
    pub top: f32,
    /// Vitesse de départ de cette parabole (m/s).
    pub flight: f32,
    /// Vitesse de départ que donne la force au sol, poids retiré (m/s).
    pub push: f32,
}

/// Saute sur place, réglé pour monter de `height` m, avec `load` kg sur le dos.
///
/// # Errors
/// Il n'a pas quitté le sol.
pub fn jump(height: f32, load: f32) -> Result<Jumped, String> {
    let mut b = Body::new(Vec3::ZERO, 0.0);
    b.config.jump_height = height;
    b.config.climb = false;
    b.state.load = load;
    b.go(Vec3::ZERO, 0.5);
    let weight = (b.config.mass + load) * G;
    let leap = Leap::new(height, b.config.mass, load, G);
    let (mut path, mut impulse) = (Vec::new(), 0.0);
    for i in 0..40 {
        let pushed = b.state.push;
        let force = b.step(Vec3::ZERO, i < 3);
        if force > 0.0 && !b.state.grounded || b.state.push > 0.0 {
            // Au départ du sol, le poids ne s'exerce que tant que le pied touche.
            let contact = if b.state.grounded {
                1.0
            } else {
                ((leap.seconds - pushed) / DT).clamp(0.0, 1.0)
            };
            impulse += (force - weight * contact) * DT;
        }
        if !b.state.grounded {
            path.push((i as f32 * DT, b.feet.y));
        }
    }
    let [a, .., b_, _] = path[..] else {
        return Err("il n'a pas quitté le sol".to_owned());
    };
    let slope = (b_.1 - a.1) / (b_.0 - a.0) + 0.5 * G * (b_.0 - a.0);
    let top = a.1 + slope * slope / (2.0 * G);
    Ok(Jumped {
        top,
        flight: (2.0 * G * top).sqrt(),
        push: impulse / (b.config.mass + load),
    })
}

/// Marche à plat avec `load` kg, à l'effort d'une marche de 1,34 m/s sans charge : vitesse tenue,
/// et celle de même dépense cherchée dans l'équation de Pandolf (m/s).
#[must_use]
pub fn loaded_walk(load: f32) -> (f32, f32) {
    let mut b = Body::new(Vec3::ZERO, 0.0);
    b.state.load = load;
    let mass = b.config.mass;
    b.go(Vec3::X * 1.34, 3.0);
    let from = b.feet.x;
    b.go(Vec3::X * 1.34, 5.0);
    let spent = effort::pandolf(mass, 0.0, 1.34, 0.0, 1.0);
    let expected = (0..2000)
        .map(|i| i as f32 * 0.001)
        .filter(|v| effort::pandolf(mass, load, *v, 0.0, 1.0) <= spent)
        .fold(0.0, f32::max);
    ((b.feet.x - from) / 5.0, expected)
}

/// Corps immobile une minute dans un liquide de `density` kg/m³, avec une charge de `load` kg et
/// `volume` litres : part de son volume sous la surface, et sa densité rapportée au liquide.
/// `None` : il a coulé.
#[must_use]
pub fn floating(density: f32, load: f32, volume: f32) -> (Option<f32>, f32) {
    let mut b = Body::new(Vec3::new(0.0, -1.9, 0.0), -20.0);
    b.physics.set_waters(Some(Arc::new(move |p: Vec3| {
        (p.y < 0.0).then_some(CharacterWater {
            surface: 0.0,
            velocity: Vec3::ZERO,
            density,
        })
    })));
    b.config.swims = false;
    (b.state.load, b.state.load_volume) = (load, volume);
    b.go(Vec3::ZERO, 60.0);
    let mass = b.config.mass;
    let body = float::Floater {
        mass,
        load,
        load_volume: volume,
        clothes: 0.0,
        breathed_out: false,
    };
    let whole = body.volume(0.0) + volume * 1e-3;
    let ratio = (mass + load) / whole / density;
    let part = (-b.feet.y / b.config.height).min(1.0);
    let sunk = (float::volume_below(part) * body.volume(0.0) + volume * 1e-3) / whole;
    ((b.feet.y > -15.0).then_some(sunk), ratio)
}

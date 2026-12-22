//! Foule : chacun choisit son chemin et évite les autres (`se_nav`). Toucher la place y jette un
//! pétard : tout le monde s'écarte.

use bevy_ecs::entity::Entity;
use glam::{Vec2, Vec3};
use se_command::assign_ids;
use se_core::{Engine, PreviousTransform3d};
use se_ecs::{
    CrowdLook, Environment, Material3d, ParticleEmitter, Pattern, PointLight, Transform3d,
};
use se_nav::{
    CrowdSettings, NavAgent, NavConfig, NavMode, NavObstacle, NavPath, NavState, NavWorld,
    ObstacleShape, build_nav_world, install_nav,
};

use crate::stage::{
    Ray, Result, Rig, Stage, TICKS, Walker, at, block, chance, heading, model, paint,
};

/// Demi-côté de la place (m).
const HALF: f32 = 24.0;
/// Personnages au départ, et au plus.
const START: usize = 260;
const MOST: usize = 700;
/// Peur d'un pétard : rayon (m) et durée (s).
const FEAR: (f32, f32) = (11.0, 5.0);

struct Person {
    entity: Entity,
    look: CrowdLook,
    /// Vitesse de promenade (m/s) et temps dans la marche (s).
    speed: f32,
    time: f32,
    yaw: f32,
    /// Peur qui reste (s).
    fear: f32,
}

pub struct Crowd {
    engine: Engine,
    rig: Rig,
    people: Vec<Person>,
    /// Pétards : entité et temps qui reste (s).
    bangs: Vec<(Entity, f32)>,
    concert: bool,
    drawn: u32,
}

/// Kiosques et fontaine : place et rayon ou demi-côtés (m).
const KIOSKS: [(f32, f32, f32); 6] = [
    (-14.0, -9.0, 0.0),
    (-14.0, 9.0, 0.0),
    (14.0, -9.0, 0.0),
    (14.0, 9.0, 0.0),
    (0.0, -16.0, 1.0),
    (0.0, 16.0, 1.0),
];

impl Crowd {
    /// # Errors
    /// Carte de marche refusée par le moteur.
    pub fn new() -> Result<Self> {
        let mut engine = Engine::new(TICKS).map_err(|e| e.to_string())?;
        install_nav(&mut engine).map_err(|e| e.to_string())?;
        build(&mut engine);
        assign_ids(&mut engine.world, &engine.registry);
        let config = NavConfig {
            min: [-HALF; 2],
            max: [HALF; 2],
            cell_size: 0.4,
            agent_radius: 0.35,
            ..NavConfig::default()
        };
        let settings = CrowdSettings {
            repath_budget: 24,
            ..CrowdSettings::default()
        };
        build_nav_world(&mut engine.world, config, settings).map_err(|e| e.to_string())?;
        let mut demo = Self {
            engine,
            rig: Rig::new(Vec3::new(1.0, 0.8, 2.0), 0.6, 0.36, 24.0),
            people: Vec::new(),
            bangs: Vec::new(),
            concert: false,
            drawn: 0,
        };
        demo.fill(START);
        Ok(demo)
    }

    fn draw(&mut self) -> f32 {
        self.drawn += 1;
        chance(self.drawn)
    }

    /// Point libre de la place.
    fn spot(&mut self) -> Vec3 {
        for _ in 0..12 {
            let p = Vec2::new(self.draw() - 0.5, self.draw() - 0.5) * (HALF * 2.0 - 3.0);
            let free = self
                .engine
                .world
                .get_resource::<NavWorld>()
                .is_none_or(|n| n.mesh.is_walkable(p));
            if free {
                return Vec3::new(p.x, 0.0, p.y);
            }
        }
        Vec3::new(8.0, 0.0, 0.0)
    }

    fn fill(&mut self, count: usize) {
        let count = count.clamp(20, MOST);
        while self.people.len() > count {
            if let Some(gone) = self.people.pop() {
                self.engine.world.despawn(gone.entity);
            }
        }
        while self.people.len() < count {
            let place = self.spot();
            let goal = self.spot();
            let speed = 1.05 + self.draw() * 0.6;
            let time = self.draw() * 2.0;
            let seed = self.people.len() as u64 + 11;
            let agent = NavAgent {
                destination: Some(goal),
                speed,
                mode: NavMode::Path,
                arrive_radius: 1.0,
                ..NavAgent::default()
            };
            let entity = self.engine.world.spawn((at(place), agent)).id();
            self.people.push(Person {
                entity,
                look: CrowdLook::generate(seed),
                speed,
                time,
                yaw: heading(Vec2::new(goal.x - place.x, goal.z - place.z)),
                fear: 0.0,
            });
        }
        assign_ids(&mut self.engine.world, &self.engine.registry);
    }

    fn send(&mut self, i: usize, goal: Vec3, speed: f32) {
        if let Some(mut agent) = self.engine.world.get_mut::<NavAgent>(self.people[i].entity) {
            agent.destination = Some(goal);
            agent.speed = speed;
        }
    }

    /// Destination habituelle : la scène pendant le concert, sinon n'importe où.
    fn outing(&mut self) -> Vec3 {
        if !self.concert {
            return self.spot();
        }
        // En demi-cercle devant la scène.
        let turn = (self.draw() - 0.5) * 2.2;
        let far = 6.0 + self.draw().sqrt() * 12.0;
        Vec3::new(turn.sin() * far, 0.0, -13.0 + turn.cos() * far)
    }

    fn bang(&mut self, place: Vec3) {
        let sparks = self
            .engine
            .world
            .spawn((
                at(place + Vec3::Y * 0.15),
                ParticleEmitter {
                    rate: 0.0,
                    burst: 260,
                    max_particles: 260,
                    lifetime: [0.5, 1.5],
                    speed: [3.0, 11.0],
                    spread: 80.0,
                    gravity: [0.0, -9.8, 0.0],
                    drag: 0.8,
                    size: [0.07, 0.02],
                    color_start: [1.0, 0.72, 0.3, 1.0],
                    color_end: [1.0, 0.2, 0.05, 0.0],
                    intensity: 14.0,
                    streak: 0.6,
                    ..ParticleEmitter::default()
                },
                PointLight {
                    color: [1.0, 0.6, 0.3],
                    intensity: 30.0,
                    range: 14.0,
                    shadows: false,
                    ..PointLight::default()
                },
            ))
            .id();
        self.bangs.push((sparks, 1.6));
        for i in 0..self.people.len() {
            let Some(t) = self
                .engine
                .world
                .get::<Transform3d>(self.people[i].entity)
                .map(|t| t.translation)
            else {
                continue;
            };
            let away = Vec3::new(t.x - place.x, 0.0, t.z - place.z);
            let gap = away.length();
            if gap > FEAR.0 {
                continue;
            }
            let goal = place + away.normalize_or(Vec3::X) * (FEAR.0 + 7.0 - gap * 0.2);
            let inside = HALF - 1.5;
            let goal = Vec3::new(
                goal.x.clamp(-inside, inside),
                0.0,
                goal.z.clamp(-inside, inside),
            );
            let hurry = 4.6 - gap * 0.16;
            self.people[i].fear = FEAR.1 * (1.2 - gap / FEAR.0 * 0.6);
            self.send(i, goal, hurry);
        }
    }
}

fn build(engine: &mut Engine) {
    engine.world.spawn(Environment {
        time_of_day: 10.2,
        day_length: 0.0,
        ..Environment::default()
    });
    let paving = Material3d {
        pattern: Pattern::Checker,
        pattern_color: [0.17, 0.15, 0.13],
        pattern_scale: 33.0,
        pattern_amount: 0.35,
        ..paint([0.22, 0.2, 0.175], 0.85)
    };
    let side = HALF * 2.0;
    let ground = Vec3::new(side + 2.0, 0.4, side + 2.0);
    block(engine, Vec3::new(0.0, -0.2, 0.0), ground, paving);
    block(
        engine,
        Vec3::new(0.0, -0.32, 0.0),
        Vec3::new(260.0, 0.5, 260.0),
        paint([0.13, 0.22, 0.08], 0.95),
    );
    // Fontaine au milieu.
    let stone = paint([0.62, 0.6, 0.56], 0.7);
    let round = |center: Vec3, size: Vec3| Transform3d {
        scale: size,
        ..at(center)
    };
    engine.world.spawn((
        round(Vec3::new(0.0, 0.3, 0.0), Vec3::new(6.4, 0.6, 6.4)),
        model("@cylindre"),
        stone.clone(),
        NavObstacle {
            shape: ObstacleShape::Circle { radius: 0.5 },
            height: 0.0,
        },
    ));
    engine.world.spawn((
        round(Vec3::new(0.0, 0.58, 0.0), Vec3::new(5.8, 0.1, 5.8)),
        model("@cylindre"),
        paint([0.05, 0.2, 0.26], 0.06),
    ));
    engine.world.spawn((
        round(Vec3::new(0.0, 1.0, 0.0), Vec3::new(0.7, 1.6, 0.7)),
        model("@cylindre"),
        stone,
    ));
    engine.world.spawn((
        at(Vec3::new(0.0, 1.85, 0.0)),
        ParticleEmitter {
            max_particles: 900,
            rate: 520.0,
            lifetime: [1.0, 1.5],
            speed: [3.6, 4.8],
            spread: 24.0,
            gravity: [0.0, -9.8, 0.0],
            size: [0.05, 0.09],
            color_start: [0.75, 0.88, 1.0, 0.7],
            color_end: [0.8, 0.9, 1.0, 0.1],
            intensity: 0.9,
            blend: se_ecs::ParticleBlend::Alpha,
            lit: true,
            streak: 0.3,
            ..ParticleEmitter::default()
        },
    ));
    // Pétard éteint : le premier ne fait pas attendre la carte graphique.
    engine.world.spawn((
        at(Vec3::new(0.0, 0.7, 0.0)),
        PointLight {
            intensity: 0.05,
            range: 2.0,
            shadows: false,
            ..PointLight::default()
        },
        ParticleEmitter {
            rate: 0.0,
            streak: 0.6,
            ..ParticleEmitter::default()
        },
    ));
    for (i, (x, z, kind)) in KIOSKS.into_iter().enumerate() {
        let (size, roof) = if kind > 0.5 {
            // La scène du concert, et la tribune en face.
            (Vec3::new(9.0, 0.9, 3.6), [0.09, 0.1, 0.13])
        } else {
            let color = [[0.7, 0.13, 0.08], [0.06, 0.3, 0.42]][i % 2];
            (Vec3::new(3.2, 2.2, 3.2), color)
        };
        engine.world.spawn((
            Transform3d {
                scale: size,
                ..at(Vec3::new(x, size.y * 0.5, z))
            },
            model("@cube"),
            paint(if kind > 0.5 { roof } else { [0.6, 0.55, 0.46] }, 0.8),
            NavObstacle {
                shape: ObstacleShape::Box {
                    half_extents: [0.5; 2],
                },
                height: 0.0,
            },
        ));
        if kind < 0.5 {
            engine.world.spawn((
                Transform3d {
                    scale: Vec3::new(4.0, 0.22, 4.0),
                    ..at(Vec3::new(x, 2.3, z))
                },
                model("@cube"),
                paint(roof, 0.6),
            ));
        }
    }
    for i in 0..20_u32 {
        let turn = i as f32 / 20.0 * std::f32::consts::TAU;
        let far = HALF * 1.45 + chance(i + 90) * 7.0;
        let size = 0.9 + chance(i + 7) * 0.6;
        engine.world.spawn((
            Transform3d {
                scale: Vec3::splat(size),
                rotation: Vec3::new(0.0, chance(i) * 360.0, 0.0),
                ..at(Vec3::new(turn.cos() * far, -0.07, turn.sin() * far))
            },
            model("@feuillu"),
        ));
    }
}

impl Stage for Crowd {
    fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    fn rig(&mut self) -> Option<&mut Rig> {
        Some(&mut self.rig)
    }

    fn tap(&mut self, ray: Ray) {
        if let Some(p) = ray.on_floor(0.0)
            && p.x.abs() < HALF
            && p.z.abs() < HALF
        {
            self.bang(p);
        }
    }

    fn set(&mut self, name: &str, value: f32) {
        match name {
            "personnes" => self.fill(value.max(0.0) as usize),
            "concert" => {
                self.concert = value > 0.5;
                for i in 0..self.people.len() {
                    let (goal, speed) = (self.outing(), self.people[i].speed);
                    if self.people[i].fear <= 0.0 {
                        self.send(i, goal, speed);
                    }
                }
            }
            _ => {}
        }
    }

    fn tick(&mut self) {
        self.engine.tick();
        let dt = (1.0 / TICKS) as f32;
        let world = &mut self.engine.world;
        self.bangs.retain_mut(|(entity, left)| {
            *left -= dt;
            // L'éclair s'éteint tout de suite, les étincelles retombent.
            if *left < 1.45 {
                world.entity_mut(*entity).remove::<PointLight>();
            }
            if *left <= 0.0 {
                world.despawn(*entity);
            }
            *left > 0.0
        });
        for i in 0..self.people.len() {
            let world = &self.engine.world;
            let entity = self.people[i].entity;
            let (Some(agent), Some(path)) =
                (world.get::<NavAgent>(entity), world.get::<NavPath>(entity))
            else {
                continue;
            };
            let (idle, pace) = (
                matches!(
                    agent.state,
                    NavState::Idle | NavState::Arrived | NavState::Unreachable
                ) || agent.destination.is_none(),
                path.velocity.length(),
            );
            let velocity = path.velocity;
            let person = &mut self.people[i];
            // Le clip est fait pour 1,4 m/s.
            person.time += dt * (pace / 1.4).max(0.0);
            if pace > 0.25 {
                let wanted = heading(velocity);
                let turn = (wanted - person.yaw + std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU)
                    - std::f32::consts::PI;
                person.yaw += turn * (dt * 9.0).min(1.0);
            } else if self.concert && idle {
                // Tourné vers la scène.
                if let Some(t) = world.get::<Transform3d>(entity) {
                    person.yaw = heading(Vec2::new(-t.translation.x, -16.0 - t.translation.z));
                }
            }
            let was_afraid = person.fear > 0.0;
            person.fear = (person.fear - dt).max(0.0);
            let calmed = was_afraid && person.fear == 0.0;
            if calmed || (idle && person.fear == 0.0 && !self.concert) {
                let speed = person.speed;
                let goal = self.outing();
                self.send(i, goal, speed);
            }
        }
    }

    fn figures(&mut self) -> Vec<(&'static str, String)> {
        let afraid = self.people.iter().filter(|p| p.fear > 0.0).count();
        vec![
            ("Personnages", self.people.len().to_string()),
            ("En fuite", afraid.to_string()),
        ]
    }

    fn crowd(&mut self, alpha: f32) -> Vec<Walker> {
        let world = &self.engine.world;
        let step = (1.0 / TICKS) as f32;
        self.people
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let now = world.get::<Transform3d>(p.entity)?;
                let before = world
                    .get::<PreviousTransform3d>(p.entity)
                    .map_or(now.translation, |b| b.0.translation);
                let pace = before.distance(now.translation) / step;
                let colors = p.look.slots().map(|c| c.unwrap_or([0.5; 3]));
                Some(Walker {
                    key: i as u64 + 1,
                    place: before.lerp(now.translation, alpha),
                    yaw: p.yaw,
                    height: p.look.height,
                    walking: pace > 0.2,
                    time: p.time + pace / 1.4 * step * alpha,
                    colors,
                })
            })
            .collect()
    }
}

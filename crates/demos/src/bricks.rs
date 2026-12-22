//! Casse-briques : une balle, une raquette, et des briques que la physique 2D fait tomber une
//! fois touchées. Se dessine aussi sans WebGPU.

use std::collections::BTreeSet;

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use glam::Vec2;
use se_command::{EntityId, Signal, Signals, assign_ids};
use se_core::Engine;
use se_ecs::{Sprite, Transform};
use se_physics::{Collider, ColliderShape, PhysicsConfig, RigidBody, install_physics};

use crate::stage::{Result, Stage, chance};

/// Terrain : demi-largeur, bas et haut (m).
const SIDE: f32 = 6.0;
const FLOOR: f32 = -8.0;
const ROOF: f32 = 8.0;
const PADDLE_Y: f32 = -6.6;
const COLUMNS: u32 = 8;
/// Couleurs des rangées (linéaires).
const COLORS: [[f32; 3]; 6] = [
    [0.95, 0.12, 0.2],
    [0.98, 0.32, 0.05],
    [0.98, 0.66, 0.06],
    [0.12, 0.72, 0.32],
    [0.05, 0.5, 0.9],
    [0.42, 0.18, 0.92],
];

/// Brique debout : points, et place dans l'arc-en-ciel.
#[derive(Component, Clone, Copy)]
struct Brick(u32, usize);
#[derive(Component)]
struct Ball;
/// Débris ou lueur : temps qui reste et durée (s).
#[derive(Component, Clone, Copy)]
struct Fading(f32, f32);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// La balle attend sur la raquette.
    Ready,
    Playing,
    Lost,
}

pub struct Bricks {
    engine: Engine,
    paddle: Entity,
    paddle_x: f32,
    aim: Option<f32>,
    push: f32,
    launch: bool,
    phase: Phase,
    seen: u64,
    score: u32,
    best: u32,
    combo: u32,
    lives: u32,
    level: u32,
    broken: u32,
}

fn sprite(size: Vec2, color: [f32; 4]) -> Sprite {
    Sprite {
        image: "@white".to_owned(),
        size,
        color,
        filter: None,
        region: None,
        layer: 0,
    }
}

fn place(at: Vec2) -> Transform {
    Transform {
        translation: at,
        ..Transform::default()
    }
}

fn solid(half: Vec2) -> Collider {
    Collider {
        friction: 0.0,
        restitution: 1.0,
        ..Collider::cuboid(half.x, half.y)
    }
}

impl Bricks {
    /// # Errors
    /// Physique refusée par le moteur.
    pub fn new() -> Result<Self> {
        let mut engine = Engine::new(60.0).map_err(|e| e.to_string())?;
        let config = PhysicsConfig {
            gravity: Vec2::new(0.0, -14.0),
            substep_rate: 120.0,
            ..PhysicsConfig::default()
        };
        install_physics(&mut engine, config).map_err(|e| e.to_string())?;
        engine.world.insert_resource(Signals::default());
        let world = &mut engine.world;
        // Autour du terrain, quelle que soit la forme de l'écran.
        world.spawn((
            place(Vec2::ZERO),
            sprite(Vec2::splat(200.0), [0.003, 0.0035, 0.006, 1.0]),
        ));
        world.spawn((
            place(Vec2::ZERO),
            sprite(
                Vec2::new(SIDE * 2.0 + 0.5, ROOF - FLOOR + 0.5),
                [0.008, 0.01, 0.02, 1.0],
            ),
        ));
        for i in 0..70_u32 {
            let at = Vec2::new(
                (chance(i) - 0.5) * SIDE * 2.0,
                FLOOR + chance(i + 100) * (ROOF - FLOOR),
            );
            let glow = 0.06 + chance(i + 200) * 0.2;
            let size = Vec2::splat(0.03 + chance(i + 300) * 0.05);
            world.spawn((place(at), sprite(size, [0.6, 0.75, 1.0, glow])));
        }
        let edge = [0.035, 0.05, 0.11, 1.0];
        for (at, half) in [
            (Vec2::new(-SIDE - 0.25, 0.0), Vec2::new(0.25, ROOF + 0.5)),
            (Vec2::new(SIDE + 0.25, 0.0), Vec2::new(0.25, ROOF + 0.5)),
            (Vec2::new(0.0, ROOF + 0.25), Vec2::new(SIDE + 0.5, 0.25)),
        ] {
            world.spawn((
                place(at),
                sprite(half * 2.0, edge),
                RigidBody::fixed(),
                solid(half),
            ));
        }
        let half = Vec2::new(1.1, 0.17);
        let paddle = world
            .spawn((
                place(Vec2::new(0.0, PADDLE_Y)),
                sprite(half * 2.0, [0.94, 0.42, 0.1, 1.0]),
                RigidBody::kinematic(),
                solid(half),
            ))
            .id();
        let mut game = Self {
            engine,
            paddle,
            paddle_x: 0.0,
            aim: None,
            push: 0.0,
            launch: false,
            phase: Phase::Ready,
            seen: 0,
            score: 0,
            best: 0,
            combo: 0,
            lives: 3,
            level: 0,
            broken: 0,
        };
        game.start_level(1);
        Ok(game)
    }

    fn clear<T: Component>(&mut self) {
        let world = &mut self.engine.world;
        let all: Vec<Entity> = world
            .query_filtered::<Entity, With<T>>()
            .iter(world)
            .collect();
        for e in all {
            world.despawn(e);
        }
    }

    fn start_level(&mut self, level: u32) {
        self.level = level;
        self.clear::<Brick>();
        self.clear::<Ball>();
        let rows = (3 + level).min(8);
        let size = Vec2::new(SIDE * 2.0 / COLUMNS as f32 - 0.12, 0.52);
        for row in 0..rows {
            for column in 0..COLUMNS {
                // Un motif différent à chaque niveau.
                let hole = match level % 4 {
                    2 => (row + column) % 3 == 0,
                    3 => column.abs_diff(row) < 1 || column + row == COLUMNS - 1,
                    0 => row % 2 == 1 && (column == 2 || column == 5),
                    _ => false,
                };
                if hole {
                    continue;
                }
                let color = row as usize % COLORS.len();
                let [r, g, b] = COLORS[color];
                let step = SIDE * 2.0 / COLUMNS as f32;
                let at = Vec2::new(
                    -SIDE + (column as f32 + 0.5) * step,
                    6.6 - row as f32 * 0.64,
                );
                self.engine.world.spawn((
                    Brick(10 * (rows - row), color),
                    place(at),
                    sprite(size, [r, g, b, 1.0]),
                    RigidBody::fixed(),
                    solid(size * 0.5),
                ));
            }
        }
        self.serve(self.paddle_x);
        self.phase = Phase::Ready;
        assign_ids(&mut self.engine.world, &self.engine.registry);
    }

    fn serve(&mut self, x: f32) {
        self.engine.world.spawn((
            Ball,
            place(Vec2::new(x, PADDLE_Y + 0.42)),
            sprite(Vec2::splat(0.36), [1.0, 0.97, 0.9, 1.0]),
            RigidBody {
                gravity_scale: 0.0,
                lock_rotation: true,
                ccd: true,
                ..RigidBody::dynamic()
            },
            Collider {
                friction: 0.0,
                restitution: 1.0,
                ..Collider {
                    shape: ColliderShape::Circle { radius: 0.18 },
                    ..Collider::cuboid(1.0, 1.0)
                }
            },
        ));
        assign_ids(&mut self.engine.world, &self.engine.registry);
    }

    fn speed(&self) -> f32 {
        8.6 + self.level as f32 * 0.7
    }

    fn balls(&mut self) -> Vec<Entity> {
        let world = &mut self.engine.world;
        world
            .query_filtered::<Entity, With<Ball>>()
            .iter(world)
            .collect()
    }

    /// Une brique touchée vole en quatre morceaux qui tombent.
    fn shatter(&mut self, entity: Entity, brick: Brick) {
        let Some(at) = self
            .engine
            .world
            .get::<Transform>(entity)
            .map(|t| t.translation)
        else {
            return;
        };
        self.engine.world.despawn(entity);
        self.combo += 1;
        self.broken += 1;
        self.score += brick.0 * self.combo;
        self.best = self.best.max(self.score);
        let [r, g, b] = COLORS[brick.1];
        for i in 0..4_u32 {
            let side = i as f32 - 1.5;
            let n = self.broken * 4 + i;
            self.engine.world.spawn((
                Fading(1.5, 1.5),
                place(at + Vec2::new(side * 0.34, 0.0)),
                sprite(Vec2::new(0.32, 0.46), [r, g, b, 1.0]),
                Falling {
                    velocity: Vec2::new(side * 2.2 + chance(n) - 0.5, 2.0 + chance(n + 9) * 4.0),
                    spin: (chance(n + 5) - 0.5) * 16.0,
                },
            ));
        }
        self.engine.world.spawn((
            Fading(0.18, 0.18),
            place(at),
            sprite(Vec2::new(1.7, 0.8), [1.0, 1.0, 1.0, 0.8]),
        ));
        // Toutes les douze briques, une balle de plus.
        if self.broken.is_multiple_of(12) && self.balls().len() < 4 {
            self.serve_from(at);
        }
    }

    fn serve_from(&mut self, at: Vec2) {
        let before = self.balls();
        self.serve(at.x);
        let speed = self.speed();
        for ball in self.balls() {
            if !before.contains(&ball) {
                if let Some(mut t) = self.engine.world.get_mut::<Transform>(ball) {
                    t.translation = at;
                }
                if let Some(mut b) = self.engine.world.get_mut::<RigidBody>(ball) {
                    b.velocity = Vec2::new(0.4, -1.0).normalize() * speed;
                }
            }
        }
    }

    fn move_paddle(&mut self, dt: f32) {
        let reach = SIDE - 1.15;
        let wanted = match self.aim {
            Some(x) if self.push == 0.0 => x,
            _ => self.paddle_x + self.push * 14.0 * dt,
        };
        let step = (wanted.clamp(-reach, reach) - self.paddle_x).clamp(-42.0 * dt, 42.0 * dt);
        self.paddle_x += step;
        if let Some(mut t) = self.engine.world.get_mut::<Transform>(self.paddle) {
            t.translation.x = self.paddle_x;
        }
    }

    fn move_balls(&mut self) {
        let speed = self.speed();
        for ball in self.balls() {
            let paddle_x = self.paddle_x;
            let waiting = self.phase == Phase::Ready;
            let Ok(mut e) = self.engine.world.get_entity_mut(ball) else {
                continue;
            };
            let Some(at) = e.get::<Transform>().map(|t| t.translation) else {
                continue;
            };
            if waiting {
                if let Some(mut t) = e.get_mut::<Transform>() {
                    t.translation = Vec2::new(paddle_x, PADDLE_Y + 0.42);
                }
                if let Some(mut b) = e.get_mut::<RigidBody>() {
                    b.velocity = Vec2::ZERO;
                }
                continue;
            }
            if at.y < FLOOR - 1.0 {
                e.despawn();
                continue;
            }
            let Some(mut body) = e.get_mut::<RigidBody>() else {
                continue;
            };
            let mut v = body.velocity;
            // Le bord de la raquette renvoie de côté : le joueur vise.
            if at.y < PADDLE_Y + 0.5 && at.y > PADDLE_Y && (at.x - paddle_x).abs() < 1.35 {
                let lean = ((at.x - paddle_x) / 1.2).clamp(-1.0, 1.0);
                v = Vec2::from_angle(std::f32::consts::FRAC_PI_2 - lean * 1.05);
                self.combo = 0;
            }
            // Jamais à l'horizontale : la balle ne resterait pas coincée entre deux murs.
            if v.y.abs() < v.length() * 0.2 {
                v.y = v.length().max(0.1) * if v.y < 0.0 { -0.25 } else { 0.25 };
            }
            body.velocity = v.normalize_or(Vec2::Y) * speed;
        }
    }

    fn fade(&mut self, dt: f32) {
        let world = &mut self.engine.world;
        let mut done = Vec::new();
        let mut all = world.query::<(
            Entity,
            &mut Fading,
            &mut Sprite,
            &mut Transform,
            Option<&mut Falling>,
        )>();
        for (e, mut fading, mut sprite, mut t, falling) in all.iter_mut(world) {
            fading.0 -= dt;
            if fading.0 <= 0.0 {
                done.push(e);
                continue;
            }
            sprite.color[3] = (fading.0 / fading.1).min(1.0);
            if let Some(mut falling) = falling {
                falling.velocity.y -= 16.0 * dt;
                t.translation += falling.velocity * dt;
                t.rotation += falling.spin * dt;
            }
        }
        for e in done {
            world.despawn(e);
        }
        // Traînée des balles.
        let mut balls = world.query_filtered::<&Transform, With<Ball>>();
        let spots: Vec<Vec2> = balls.iter(world).map(|t| t.translation).collect();
        if self.phase == Phase::Playing {
            for at in spots {
                world.spawn((
                    Fading(0.22, 0.3),
                    place(at),
                    sprite(Vec2::splat(0.26), [1.0, 0.55, 0.2, 0.6]),
                ));
            }
        }
    }
}

/// Morceau de brique en chute libre, sans collision.
#[derive(Component)]
struct Falling {
    velocity: Vec2,
    spin: f32,
}

impl Stage for Bricks {
    fn engine(&mut self) -> &mut Engine {
        &mut self.engine
    }

    fn view_2d(&self) -> Vec2 {
        Vec2::new(SIDE * 2.0 + 1.0, ROOF - FLOOR + 1.0)
    }

    fn point(&mut self, at: Vec2) {
        self.aim = Some(at.x);
    }

    fn tap(&mut self, _ray: crate::stage::Ray) {
        self.launch = true;
    }

    fn keys(&mut self, keys: &BTreeSet<String>) {
        let held = |names: &[&str]| f32::from(u8::from(names.iter().any(|n| keys.contains(*n))));
        self.push = held(&["ArrowRight", "KeyD"]) - held(&["ArrowLeft", "KeyA"]);
        if self.push != 0.0 {
            self.aim = None;
        }
        self.launch |= keys.contains("Space") || keys.contains("ArrowUp");
    }

    fn set(&mut self, name: &str, _value: f32) {
        if name == "recommencer"
            && let Ok(fresh) = Self::new()
        {
            let best = self.best;
            *self = Self { best, ..fresh };
        }
    }

    fn tick(&mut self) {
        let dt = 1.0 / 60.0;
        self.move_paddle(dt);
        if std::mem::take(&mut self.launch) {
            match self.phase {
                Phase::Ready => {
                    self.phase = Phase::Playing;
                    let speed = self.speed();
                    let lean = (chance(self.broken + self.lives) - 0.5) * 0.7;
                    for ball in self.balls() {
                        if let Some(mut b) = self.engine.world.get_mut::<RigidBody>(ball) {
                            b.velocity = Vec2::new(lean, 1.0).normalize() * speed;
                        }
                        if let Some(mut t) = self.engine.world.get_mut::<Transform>(ball) {
                            t.translation.y = PADDLE_Y + 0.55;
                        }
                    }
                }
                Phase::Lost => {
                    self.set("recommencer", 1.0);
                    return;
                }
                Phase::Playing => {}
            }
        }
        self.move_balls();
        self.engine.tick();
        let mut touched: BTreeSet<EntityId> = BTreeSet::new();
        if let Some(signals) = self.engine.world.get_resource::<Signals>() {
            let (new, last) = signals.since(self.seen);
            for signal in new {
                if let Signal::Contact {
                    a,
                    b,
                    started: true,
                } = signal
                {
                    touched.extend([*a, *b]);
                }
            }
            self.seen = last;
        }
        let world = &mut self.engine.world;
        let hit: Vec<(Entity, Brick)> = world
            .query::<(Entity, &EntityId, &Brick)>()
            .iter(world)
            .filter(|(_, id, _)| touched.contains(id))
            .map(|(e, _, b)| (e, *b))
            .collect();
        for (entity, brick) in hit {
            self.shatter(entity, brick);
        }
        self.fade(dt);
        if self.phase != Phase::Playing {
            return;
        }
        let world = &mut self.engine.world;
        let left = world
            .query_filtered::<(), With<Brick>>()
            .iter(world)
            .count();
        if left == 0 {
            self.start_level(self.level + 1);
        } else if self.balls().is_empty() {
            self.lives = self.lives.saturating_sub(1);
            self.combo = 0;
            if self.lives == 0 {
                self.phase = Phase::Lost;
            } else {
                self.phase = Phase::Ready;
                self.serve(self.paddle_x);
            }
        }
    }

    fn step(&self) -> f32 {
        1.0 / 60.0
    }

    fn figures(&mut self) -> Vec<(&'static str, String)> {
        vec![
            ("Score", self.score.to_string()),
            ("Meilleur", self.best.to_string()),
            ("Vies", self.lives.to_string()),
            ("Niveau", self.level.to_string()),
        ]
    }

    fn banner(&self) -> Option<String> {
        match self.phase {
            Phase::Ready => Some("Touchez l'écran ou Espace pour lancer la balle".to_owned()),
            Phase::Lost => Some(format!(
                "Partie finie : {} points. Touchez pour rejouer",
                self.score
            )),
            Phase::Playing => None,
        }
    }
}

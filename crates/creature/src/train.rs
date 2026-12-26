//! Le terrain d'entraînement : la physique du jeu, un sol bosselé tiré au sort, des bousculades.

use std::sync::{Arc, Mutex, PoisonError};

use glam::{DVec3, Quat, Vec3};
use rapier3d::prelude as rp;
use se_brain::math::BrainRng;
use se_brain::{Environment, Episode, Network};
use se_core::FixedStep;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_physics::{
    CollisionLayer, Physics3d, Physics3dConfig, PhysicsDriver, StaticCollider3d, StaticShape3d,
    physics3d_step,
};

use crate::gait::{BRAIN_RATE, Brains, Command, Mind, SUBSTEP_RATE, Stance};
use crate::plan::CreaturePlan;
use crate::rig::Rig;

const TICK: f32 = 0.05;

/// Ce que la créature et son pilote se partagent.
pub(crate) struct Shared {
    pub rig: Rig,
    pub mind: Mind,
    pub command: Command,
    /// Temps passé à réfléchir (s) depuis la dernière lecture.
    pub thought: f64,
}

/// Fait réfléchir la créature entre deux sous-pas de la physique.
pub(crate) struct Pilot {
    pub plan: Arc<CreaturePlan>,
    pub brains: Brains,
    pub shared: Arc<Mutex<Shared>>,
    pub wait: f32,
}

impl PhysicsDriver for Pilot {
    fn rate(&self) -> f32 {
        SUBSTEP_RATE
    }

    fn before_substep(&mut self, world: &mut rp::PhysicsWorld, h: f32) {
        self.wait -= h;
        if self.wait > 1e-4 {
            return;
        }
        let period = 1.0 / BRAIN_RATE;
        self.wait += period;
        let start = web_time::Instant::now();
        let mut shared = self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        let Shared {
            rig, mind, command, ..
        } = &mut *shared;
        mind.think(&self.brains, &self.plan, rig, world, *command, period);
        shared.thought += start.elapsed().as_secs_f64();
    }
}

/// Sol d'essai : bosses et pente, plat au départ.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ground {
    /// Graine.
    pub seed: u64,
    /// Hauteur des bosses, du creux à la crête (m).
    pub bumps: f32,
    /// Largeur d'une bosse (m).
    pub width: f32,
}

const SIDE: usize = 161;

impl Ground {
    /// Sol bosselé pour une créature aux pattes de `leg` mètres : des bosses d'un sixième de patte.
    #[must_use]
    pub fn bumpy(seed: u64, leg: f32) -> Self {
        Self {
            seed,
            bumps: leg / 6.0,
            width: 2.5 * leg,
        }
    }

    fn corner(&self, x: i64, z: i64) -> f32 {
        let key = self.seed ^ (x as u64).wrapping_mul(0x9E37_79B9) ^ ((z as u64) << 32);
        BrainRng::new(key.wrapping_mul(0x2545_F491_4F6C_DD1D)).signed()
    }

    /// Hauteur du sol (m).
    #[must_use]
    pub fn height(&self, x: f32, z: f32) -> f32 {
        let (u, w) = (x / self.width, z / self.width);
        let (i, j) = (u.floor(), w.floor());
        let ease = |t: f32| t * t * (3.0 - 2.0 * t);
        let (a, b) = (ease(u - i), ease(w - j));
        let at = |di: i64, dj: i64| self.corner(i as i64 + di, j as i64 + dj);
        let low = at(0, 0) + (at(1, 0) - at(0, 0)) * a;
        let high = at(0, 1) + (at(1, 1) - at(0, 1)) * a;
        let start = (x.hypot(z) / self.width - 0.6).clamp(0.0, 1.0);
        (low + (high - low) * b) * 0.5 * self.bumps * start
    }

    fn collider(&self, size: f32) -> StaticCollider3d {
        let step = size / (SIDE - 1) as f32;
        let place = |k: usize| k as f32 * step - 0.5 * size;
        let heights = (0..SIDE * SIDE)
            .map(|k| self.height(place(k % SIDE), place(k / SIDE)))
            .collect();
        StaticCollider3d::new(
            StaticShape3d::Heightfield {
                heights,
                columns: SIDE,
                rows: SIDE,
                size: [size, size],
                holes: Vec::new(),
            },
            DVec3::ZERO,
            CollisionLayer::Terrain,
        )
    }
}

/// Un essai : combien de temps, quelles consignes, quelles bousculades.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Trial {
    /// Durée au plus (s).
    pub seconds: f32,
    /// Vitesse demandée, en part de l'allure de voyage.
    pub pace: f32,
    /// Virage demandé (rad par temps propre).
    pub turn: f32,
    /// Bousculade (m/s), en part de √(gL), et son instant (s).
    pub shove: f32,
    pub shove_at: f32,
    /// Direction de la bousculade (rad, 0 = de la gauche).
    pub shove_from: f32,
    /// Distance qui termine l'essai (m), 0 pour aller au bout du temps.
    pub distance: f32,
}

/// Résultat d'un essai.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct Outcome {
    /// Note, 0 à 1.
    pub score: f32,
    /// Tombée.
    pub fell: bool,
    /// Distance parcourue vers l'avant (m).
    pub distance: f32,
    /// Écart sur le côté (m).
    pub drift: f32,
    /// Durée (s).
    pub seconds: f32,
    /// Temps de cerveau par tick (µs).
    pub brain_us: f32,
}

/// Terrain d'entraînement d'une créature.
pub struct Yard {
    world: World,
    plan: Arc<CreaturePlan>,
    creature: Entity,
    ground: Ground,
}

impl Yard {
    /// Pose un sol de `size` mètres de côté.
    ///
    /// # Errors
    /// Sol refusé par la physique.
    pub fn new(plan: Arc<CreaturePlan>, ground: Ground, size: f32) -> Result<Self, String> {
        let mut world = World::new();
        world.insert_resource(FixedStep(TICK));
        world.insert_resource(Physics3dConfig {
            threads: 1,
            ..Physics3dConfig::default()
        });
        let owner = world.spawn_empty().id();
        let creature = world.spawn_empty().id();
        let mut physics = Physics3d::default();
        physics
            .insert_static(owner, 0, &ground.collider(size))
            .map_err(|e| e.to_string())?;
        world.insert_resource(physics);
        Ok(Self {
            world,
            plan,
            creature,
            ground,
        })
    }

    /// Pose la créature et branche son cerveau.
    fn enter(&mut self, brains: &Brains, at: DVec3, turn: Quat) -> Arc<Mutex<Shared>> {
        let mut physics = self.world.resource_mut::<Physics3d>();
        let rig = Rig::insert(physics.rapier_mut(), self.creature, &self.plan, at, turn);
        let shared = Arc::new(Mutex::new(Shared {
            rig,
            mind: Mind::new(&self.plan),
            command: Command::default(),
            thought: 0.0,
        }));
        let pilot = Pilot {
            plan: Arc::clone(&self.plan),
            brains: brains.clone(),
            shared: Arc::clone(&shared),
            wait: 0.0,
        };
        physics.set_driver(self.creature, Box::new(pilot));
        shared
    }

    fn leave(&mut self, rig: &Rig) {
        let mut physics = self.world.resource_mut::<Physics3d>();
        physics.remove_driver(self.creature);
        rig.remove(physics.rapier_mut());
    }

    /// Lâche la créature renversée, `turn` disant comment, et lui laisse `seconds` pour se
    /// relever et tenir debout. `watch` voit chaque tick.
    pub fn rise(
        &mut self,
        brains: &Brains,
        turn: Quat,
        seconds: f32,
        mut watch: impl FnMut(&Rig, &mut World),
    ) -> Outcome {
        let plan = Arc::clone(&self.plan);
        let length = plan.leg_length();
        let time = (length / 9.81).sqrt();
        let reach = plan.stand_height().max(0.5 * plan.body.max_element());
        let start = DVec3::Y * f64::from(self.ground.height(0.0, 0.0) + 1.1 * reach);
        let shared = self.enter(brains, start, turn);
        let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
        let rig = lock().rig.clone();
        let mut out = Outcome {
            fell: true,
            ..Outcome::default()
        };
        let ticks = (seconds / TICK).round().max(1.0) as u32;
        let mut upright = 0.0f32;
        for tick in 0..ticks {
            physics3d_step(&mut self.world);
            watch(&rig, &mut self.world);
            out.seconds = (tick + 1) as f32 * TICK;
            let s = lock();
            let felt = &s.mind.felt;
            if !felt.at.is_finite() {
                break;
            }
            let up = (felt.rotation * Vec3::Y).y;
            let ground = self.ground.height(felt.at.x as f32, felt.at.z as f32);
            let height = (felt.at.y as f32 - ground) / plan.stand_height();
            let good = 0.5 * (up + 1.0);
            out.score += 0.6 * good * good + 0.4 * height.clamp(0.0, 1.0) * good;
            upright = if s.mind.stance == Stance::Up && !felt.belly && up > 0.9 {
                upright + TICK / time
            } else {
                0.0
            };
            // Debout et stable : le reste du temps compte plein.
            if upright > 8.0 {
                out.fell = false;
                out.score += (ticks - tick - 1) as f32;
                break;
            }
        }
        out.score /= ticks as f32;
        self.leave(&rig);
        out
    }

    /// Fait marcher la créature avec `net`. `watch` voit chaque tick.
    pub fn run(
        &mut self,
        brains: &Brains,
        trial: &Trial,
        mut watch: impl FnMut(&Rig, &mut World),
    ) -> Outcome {
        let plan = Arc::clone(&self.plan);
        let length = plan.leg_length();
        let time = (length / 9.81).sqrt();
        let pace = length / time;
        let cruise = plan.cruise_speed() * trial.pace;
        let start = DVec3::new(
            0.0,
            f64::from(self.ground.height(0.0, 0.0) + plan.stand_height() + 0.02 * length),
            0.0,
        );
        let shared = self.enter(brains, start, Quat::IDENTITY);
        let lock = || shared.lock().unwrap_or_else(PoisonError::into_inner);
        let rig = lock().rig.clone();
        let mut out = Outcome::default();
        let ticks = (trial.seconds / TICK).round().max(1.0) as u32;
        let settle = (2.0 * time / TICK).ceil() as u32;
        let mut ran = 0;
        for tick in 0..ticks {
            let now = tick as f32 * TICK;
            {
                let mut s = lock();
                let ramp = ((tick.saturating_sub(settle)) as f32 * TICK / (3.0 * time)).min(1.0);
                s.command = Command {
                    speed: cruise * ramp,
                    aside: 0.0,
                    turn: trial.turn / time * ramp,
                };
                if trial.turn == 0.0 {
                    // Garde le cap, comme le fera le jeu.
                    let ahead = s.mind.felt.rotation * Vec3::NEG_Z;
                    let yaw = (-ahead.x).atan2(-ahead.z);
                    s.command.turn = (-1.5 * yaw).clamp(-0.25 / time, 0.25 / time) * ramp;
                }
            }
            if trial.shove > 0.0 && now <= trial.shove_at && now + TICK > trial.shove_at {
                let (sin, cos) = trial.shove_from.sin_cos();
                let kick = Vec3::new(cos, 0.0, sin) * (trial.shove * pace);
                rig.push(self.world.resource_mut::<Physics3d>().rapier_mut(), kick);
            }
            physics3d_step(&mut self.world);
            watch(&rig, &mut self.world);
            ran = tick + 1;
            let s = lock();
            let felt = &s.mind.felt;
            let up = felt.rotation * Vec3::Y;
            if felt.belly || up.y < 0.4 || !felt.at.is_finite() {
                out.fell = true;
                break;
            }
            let ahead = if trial.turn == 0.0 {
                Vec3::NEG_Z
            } else {
                (felt.rotation * Vec3::NEG_Z).with_y(0.0).normalize_or(Vec3::NEG_Z)
            };
            let velocity = felt.velocity / pace;
            let want = s.command.speed / pace;
            let miss = (velocity.dot(ahead) - want) / 0.2;
            let aside = velocity.dot(ahead.cross(Vec3::Y)) / 0.25;
            let turning = (felt.spin.y - s.command.turn) * time / 0.35;
            let tilt = (1.0 - up.y) / 0.12;
            let shake = felt.spin.with_y(0.0).length() * time / 0.6;
            let bell = |x: f32| 1.0 / (1.0 + x * x);
            out.score += 0.25
                + 0.35 * bell(miss)
                + 0.1 * bell(aside)
                + 0.1 * bell(turning)
                + 0.1 * bell(tilt)
                + 0.1 * bell(shake);
            out.distance = -felt.at.z as f32;
            out.drift = felt.at.x as f32;
            if trial.distance > 0.0 && out.distance >= trial.distance {
                break;
            }
        }
        out.score /= ticks as f32;
        out.seconds = ran as f32 * TICK;
        out.brain_us = (lock().thought * 1e6 / f64::from(ran.max(1))) as f32;
        self.leave(&rig);
        out
    }
}

fn episode(out: &Outcome) -> Episode {
    Episode {
        reward: out.score,
        success: !out.fell,
        goals_reached: u32::from(!out.fell),
        ticks: (out.seconds / TICK) as u32,
        blocked: 0,
        path: Vec::new(),
        decision_rewards: Vec::new(),
    }
}

/// Apprendre à se relever, une fois qu'elle sait marcher.
pub struct Fallen {
    /// Terrain.
    pub yard: Yard,
    /// Cerveau de marche, déjà appris.
    pub walk: Arc<Network>,
}

/// Orientation d'une créature renversée, tirée au sort : sur le côté ou sur le dos.
#[must_use]
pub fn tumble(seed: u64) -> Quat {
    let mut rng = BrainRng::new(seed);
    let side = if rng.signed() < 0.0 { -1.0 } else { 1.0 };
    Quat::from_rotation_y(std::f32::consts::PI * rng.signed())
        * Quat::from_rotation_z(side * (2.1 + 0.9 * rng.signed()))
        * Quat::from_rotation_x(0.4 * rng.signed())
}

/// Durée laissée pour se relever (s).
#[must_use]
pub fn rise_time(plan: &CreaturePlan) -> f32 {
    (40.0 * (plan.leg_length() / 9.81).sqrt()).clamp(4.0, 15.0)
}

impl Environment for Fallen {
    fn run(&mut self, net: &Network, seed: u64) -> Result<Episode, String> {
        let brains = Brains {
            walk: Arc::clone(&self.walk),
            rise: Some(Arc::new(net.clone())),
        };
        let seconds = rise_time(&self.yard.plan);
        let turn = tumble(seed ^ self.yard.ground.seed.rotate_left(23));
        let out = self.yard.rise(&brains, turn, seconds, |_, _| {});
        Ok(episode(&out))
    }
}

/// Un essai d'entraînement par épisode, tiré au sort.
impl Environment for Yard {
    fn run(&mut self, net: &Network, seed: u64) -> Result<Episode, String> {
        let mut rng = BrainRng::new(seed ^ self.ground.seed.rotate_left(17));
        let mut part = || 0.5 * (rng.signed() + 1.0);
        let time = (self.plan.leg_length() / 9.81).sqrt();
        let seconds = (30.0 * time).clamp(3.0, 12.0);
        let turning = part() < 0.3;
        let trial = Trial {
            seconds,
            pace: 0.6 + 0.6 * part(),
            turn: if turning { 0.3 * (part() - 0.5) } else { 0.0 },
            shove: 0.6 * part(),
            shove_at: seconds * (0.3 + 0.5 * part()),
            shove_from: std::f32::consts::TAU * part(),
            distance: 0.0,
        };
        let brains = Brains {
            walk: Arc::new(net.clone()),
            rise: None,
        };
        let out = Yard::run(self, &brains, &trial, |_, _| {});
        Ok(episode(&out))
    }
}

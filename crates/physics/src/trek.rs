//! Un trajet (phase 202) : mener un personnage à un point du monde en franchissant ce qu'il
//! rencontre, avec les mêmes touches qu'un joueur. Il marche droit au but ; ce qui l'arrête, il
//! le saute, l'escalade ou le contourne ; l'eau, il la nage.
//!
//! La navigation (`se_nav`) choisit un chemin dans tout un décor ; un trajet franchit ce que le
//! chemin direct oppose. Il n'écrit que l'entrée du contrôleur : le reste est de la physique.

use glam::{DVec3, Vec3};
use se_ecs::Transform3d;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::character::{CharacterInput, CharacterState};
use crate::controller::CharacterController;

/// Distance (m) à laquelle un point est atteint, à plat puis en hauteur.
const THERE: (f32, f32) = (0.35, 0.6);
/// Part de la vitesse voulue sous laquelle il est arrêté par quelque chose.
const HELD_BACK: f32 = 0.25;
/// Arrêté depuis ce temps (s), il tente de sauter ou de s'agripper.
const TRY: f32 = 0.15;
/// Un appui sur le saut, puis un relâchement (s).
const PRESS: (f32, f32) = (0.6, 0.15);
/// Sans progrès depuis ce temps (s), il cherche un passage de côté.
const LOST: f32 = 3.0;

/// Où en est un trajet.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrekStatus {
    /// En route.
    #[default]
    Going,
    /// Arrivé.
    Arrived,
    /// Rien ne le fait plus avancer.
    Stuck,
}

/// Trajet d'un personnage ([`CharacterController`]) vers des points, dans l'ordre.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Trek {
    /// Points à rejoindre (m), dans le monde.
    pub to: Vec<DVec3>,
    /// Allure (m/s).
    pub speed: f32,
    /// Court si le personnage sait courir.
    pub sprint: bool,
    /// Rang du point visé.
    pub next: usize,
    /// Où il en est.
    pub status: TrekStatus,
    /// Durée du trajet (s).
    pub seconds: f32,
    /// Chemin parcouru (m).
    pub distance: f32,
    /// Temps passé à nager puis à grimper (s).
    pub swum: f32,
    /// Voir `swum`.
    pub climbed: f32,
    /// Sauts et prises.
    pub jumps: u32,
    last: Option<DVec3>,
    /// Temps passé arrêté (s).
    held: f32,
    /// Plus courte distance au but, et temps depuis qu'elle a baissé.
    best: f32,
    idle: f32,
    /// Écart de côté en cours : secondes restantes, avec le côté pour signe.
    detour: f32,
    tries: u32,
    pressed: bool,
}

impl Default for Trek {
    fn default() -> Self {
        Self {
            to: Vec::new(),
            speed: 1.4,
            sprint: false,
            next: 0,
            status: TrekStatus::Going,
            seconds: 0.0,
            distance: 0.0,
            swum: 0.0,
            climbed: 0.0,
            jumps: 0,
            last: None,
            held: 0.0,
            best: f32::INFINITY,
            idle: 0.0,
            detour: 0.0,
            tries: 0,
            pressed: false,
        }
    }
}

impl Trek {
    /// Trajet vers `to` à `speed` m/s.
    #[must_use]
    pub fn to(to: impl Into<Vec<DVec3>>, speed: f32) -> Self {
        Self {
            to: to.into(),
            speed,
            ..Self::default()
        }
    }

    /// Touches du prochain pas d'un personnage dont les pieds sont en `feet`. `swims` : l'eau le
    /// porte.
    pub fn steer(
        &mut self,
        feet: DVec3,
        state: &CharacterState,
        swims: bool,
        dt: f32,
    ) -> CharacterInput {
        let moved = self.last.map_or(Vec3::ZERO, |l| (feet - l).as_vec3());
        self.last = Some(feet);
        let Some(goal) = self
            .to
            .get(self.next)
            .copied()
            .filter(|_| self.status == TrekStatus::Going)
        else {
            if self.status == TrekStatus::Going {
                self.status = TrekStatus::Arrived;
            }
            return CharacterInput::default();
        };
        self.seconds += dt;
        self.distance += moved.length();
        self.swum += if swims { dt } else { 0.0 };
        self.climbed += if state.climb.is_some() { dt } else { 0.0 };
        let way = (goal - feet).as_vec3();
        let level = way.with_y(0.0);
        if level.length() < THERE.0 && (way.y.abs() < THERE.1 || swims) {
            self.next += 1;
            (self.best, self.idle, self.held, self.detour) = (f32::INFINITY, 0.0, 0.0, 0.0);
            self.tries = 0;
            if self.next >= self.to.len() {
                self.status = TrekStatus::Arrived;
            }
            return CharacterInput::default();
        }
        // Monter compte comme avancer.
        let far = level.length() + way.y.max(0.0);
        if far < self.best - 0.1 {
            (self.best, self.idle, self.tries) = (far, 0.0, 0);
        } else {
            self.idle += dt;
        }
        if self.idle > LOST && self.detour == 0.0 && state.climb.is_none() {
            self.tries += 1;
            self.idle = 0.0;
            if self.tries > 12 {
                self.status = TrekStatus::Stuck;
                return CharacterInput::default();
            }
            // De plus en plus loin, d'un côté puis de l'autre.
            let side = if self.tries % 2 == 1 { 1.0 } else { -1.0 };
            self.detour = side * (0.8 * self.tries as f32).min(2.0);
        }
        let ahead = level.normalize_or_zero();
        let mut wish = ahead;
        if let Some(climb) = state.climb {
            wish = -climb.normal;
            self.held = 0.0;
        } else if self.detour != 0.0 {
            let side = self.detour.signum();
            wish = (ahead.cross(Vec3::Y) * side + ahead * 0.15).normalize_or_zero();
            let left = self.detour.abs() - dt;
            self.detour = if left > 0.0 { side * left } else { 0.0 };
        }
        let advance = moved.with_y(0.0).dot(wish).max(moved.y) / dt.max(1e-6);
        let slow = self.speed * HELD_BACK * if swims { 0.5 } else { 1.0 };
        if state.climb.is_none() && advance < slow {
            self.held += dt;
        } else if state.grounded || swims {
            self.held = 0.0;
        }
        // En l'air, le bouton reste tenu : c'est ainsi qu'on s'agrippe.
        let phase = (self.held - TRY).rem_euclid(PRESS.0 + PRESS.1);
        let jump = state.climb.is_none()
            && self.held > TRY
            && (phase < PRESS.0 || !(state.grounded || swims));
        if jump && !self.pressed {
            self.jumps += 1;
        }
        self.pressed = jump;
        CharacterInput {
            wish: wish * self.speed,
            jump,
            sprint: self.sprint,
            ..CharacterInput::default()
        }
    }
}

/// Mène les personnages qui ont un [`Trek`]. À appeler avant le pas de physique.
pub(crate) fn step(world: &mut World, dt: f32) {
    if world.component_id::<Trek>().is_none() {
        return;
    }
    let walkers: Vec<Entity> = world
        .query_filtered::<Entity, (
            se_ecs::query::With<Trek>,
            se_ecs::query::With<CharacterController>,
        )>()
        .iter(world)
        .collect();
    for entity in walkers {
        let (Some(t), Some(c)) = (
            world.get::<Transform3d>(entity).copied(),
            world.get::<CharacterController>(entity).copied(),
        ) else {
            continue;
        };
        let height = c.config.height_of(c.state.crouched);
        let swims = !c.state.grounded
            && world
                .get_resource::<crate::Physics3d>()
                .and_then(|p| p.water_at(t.translation))
                .is_some_and(|w| w.surface - t.translation.y > 0.5 * height);
        let Some(mut trek) = world.get_mut::<Trek>(entity) else {
            continue;
        };
        if trek.status != TrekStatus::Going {
            continue;
        }
        let input = trek.steer(t.position(), &c.state, swims, dt);
        if let Some(mut c) = world.get_mut::<CharacterController>(entity) {
            c.input = input;
        }
    }
}

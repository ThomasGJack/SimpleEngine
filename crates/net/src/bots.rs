//! Bots côté serveur (tests de charge, outil MCP `spawn_bots`) : chaque bot est un joueur
//! simulé qui se déplace au hasard (déterministe) et reçoit **sa propre réplication** (AOI,
//! delta, quantification), encodée comme pour un vrai client mais non envoyée : le coût
//! serveur et le débit par client mesurés sont donc ceux de vrais joueurs.

use glam::Vec2;

use crate::movement::MoveInput;

/// Cerveau d'un bot : marche au hasard dans une zone rectangulaire.
///
/// Sérialisable (phase 34) : un bot transféré d'un shard à l'autre garde son cerveau et
/// continue exactement la même marche.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BotBrain {
    rng: u64,
    input: MoveInput,
    ticks_left: u32,
    area_min: Vec2,
    area_max: Vec2,
    /// Phase 34 : voyageur, marche en ligne droite vers ce point puis en tire un autre
    /// (traverse les frontières des zones bien plus souvent qu'une marche au hasard).
    #[serde(default)]
    target: Option<Vec2>,
    /// Phase 43 : but donné par une IA (outil MCP `bot_goto`) ; `None` = marche au hasard.
    goal: Option<Vec2>,
}

/// Distance (m) à laquelle un bot considère son but atteint.
pub const GOAL_REACHED: f32 = 0.4;

impl BotBrain {
    /// Bot n° `seed` qui reste dans `[area_min, area_max]`.
    #[must_use]
    pub fn new(seed: u64, area_min: Vec2, area_max: Vec2) -> Self {
        Self {
            rng: seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1,
            input: MoveInput::default(),
            ticks_left: 0,
            area_min,
            area_max,
            target: None,
            goal: None,
        }
    }

    /// Phase 34 : bot voyageur n° `seed`, qui va de point en point (tirés au hasard dans
    /// `[area_min, area_max]`) en ligne droite, par les 8 directions.
    #[must_use]
    pub fn traveler(seed: u64, area_min: Vec2, area_max: Vec2) -> Self {
        let mut brain = Self::new(seed, area_min, area_max);
        let target = brain.random_position();
        brain.target = Some(target);
        brain
    }

    /// Donne un but au bot (piloté par une IA) ou le rend à la marche au hasard (`None`).
    pub fn set_goal(&mut self, goal: Option<Vec2>) {
        self.goal = goal;
        self.ticks_left = 0;
    }

    /// But actuel.
    #[must_use]
    pub fn goal(&self) -> Option<Vec2> {
        self.goal
    }

    /// Nombre pseudo-aléatoire (xorshift64*).
    pub fn next_u32(&mut self) -> u32 {
        self.rng ^= self.rng >> 12;
        self.rng ^= self.rng << 25;
        self.rng ^= self.rng >> 27;
        (self.rng.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 32) as u32
    }

    /// Position de départ aléatoire dans la zone.
    pub fn random_position(&mut self) -> Vec2 {
        let fx = self.next_u32() as f32 / u32::MAX as f32;
        let fy = self.next_u32() as f32 / u32::MAX as f32;
        self.area_min + (self.area_max - self.area_min) * Vec2::new(fx, fy)
    }

    /// Entrée du tick, sachant la position actuelle du bot.
    pub fn next_input(&mut self, position: Vec2) -> MoveInput {
        if let Some(goal) = self.goal {
            // Piloté par une IA : va droit au but puis s'arrête (le but reste affiché).
            let to = goal - position;
            let axis = |d: f32| {
                if d.abs() < GOAL_REACHED * 0.5 {
                    0
                } else {
                    d.signum() as i8
                }
            };
            self.input = if to.length() <= GOAL_REACHED {
                MoveInput::default()
            } else {
                MoveInput::new(axis(to.x), axis(to.y))
            };
            return self.input;
        }
        if let Some(target) = self.target {
            return self.travel(position, target);
        }
        let outside_x = position.x < self.area_min.x || position.x > self.area_max.x;
        let outside_y = position.y < self.area_min.y || position.y > self.area_max.y;
        if outside_x || outside_y {
            let back = (self.area_min + self.area_max) * 0.5 - position;
            self.input = MoveInput::new(back.x.signum() as i8, back.y.signum() as i8);
            self.ticks_left = 20;
        } else if self.ticks_left == 0 {
            // 1 fois sur 4 : pause ; sinon une des 8 directions, pendant 1 à 3 s.
            let pick = self.next_u32();
            self.input = if pick.is_multiple_of(4) {
                MoveInput::default()
            } else {
                let dir = (pick >> 2) % 8;
                const DIRS: [(i8, i8); 8] = [
                    (1, 0),
                    (1, 1),
                    (0, 1),
                    (-1, 1),
                    (-1, 0),
                    (-1, -1),
                    (0, -1),
                    (1, -1),
                ];
                let (x, y) = DIRS[dir as usize];
                MoveInput::new(x, y)
            };
            self.ticks_left = 20 + self.next_u32() % 40;
        }
        self.ticks_left = self.ticks_left.saturating_sub(1);
        self.input
    }
}

impl BotBrain {
    fn travel(&mut self, position: Vec2, target: Vec2) -> MoveInput {
        let mut delta = target - position;
        if delta.abs().max_element() < 1.5 {
            let next = self.random_position();
            self.target = Some(next);
            delta = next - position;
        }
        let axis = |d: f32| {
            if d > 0.75 {
                1
            } else if d < -0.75 {
                -1
            } else {
                0
            }
        };
        self.input = MoveInput::new(axis(delta.x), axis(delta.y));
        self.input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_and_stays_in_area() {
        let mut a = BotBrain::new(7, Vec2::splat(-10.0), Vec2::splat(10.0));
        let mut b = BotBrain::new(7, Vec2::splat(-10.0), Vec2::splat(10.0));
        let mut pos = Vec2::ZERO;
        for _ in 0..2000 {
            let input = a.next_input(pos);
            assert_eq!(input, b.next_input(pos));
            pos += input.direction() * 0.2;
            assert!(pos.abs().max_element() < 12.0, "{pos}");
        }
    }

    #[test]
    fn traveler_reaches_targets_and_roundtrips() {
        let mut brain = BotBrain::traveler(3, Vec2::new(-100.0, -10.0), Vec2::new(100.0, 10.0));
        let mut pos = Vec2::ZERO;
        let (mut min_x, mut max_x) = (0.0f32, 0.0f32);
        for _ in 0..20_000 {
            let input = brain.next_input(pos);
            pos += input.direction() * 0.2;
            min_x = min_x.min(pos.x);
            max_x = max_x.max(pos.x);
        }
        assert!(min_x < -60.0 && max_x > 60.0, "{min_x} {max_x}");
        let json = serde_json::to_string(&brain).unwrap();
        let back: BotBrain = serde_json::from_str(&json).unwrap();
        assert_eq!(back, brain);
    }
}

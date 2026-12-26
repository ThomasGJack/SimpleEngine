//! Force d'une main : ce qu'elle retient par son serrage, et ce qui glisse.
//!
//! Le pouce (ou la paume) et les doigts serrent chacun avec la même force. Un contact retient
//! l'objet par frottement, et porte directement la part du poids qui s'appuie sur lui (une anse
//! posée sur les doigts). La main place son effort là où il porte le mieux.

use std::sync::OnceLock;

use glam::Vec3;
use se_ecs::Grip;
use serde::{Deserialize, Serialize};

use crate::plan::Touch;

/// Frottement une fois l'objet en mouvement, en part du frottement au repos : une peau qui
/// glisse retient un peu moins.
const MOVING: f32 = 0.85;

#[derive(Debug, Clone, Deserialize)]
struct SkinPair {
    families: Vec<String>,
    dry: f32,
    wet: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Pair {
    dry: f32,
    wet: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Strength {
    power: f32,
    pinch: f32,
    three_fingers: f32,
    between: f32,
}

#[derive(Debug, Clone, Copy, Deserialize)]
struct Reflex {
    delay: f32,
    margin: f32,
}

#[derive(Debug, Clone, Deserialize)]
struct Skin {
    skin: Vec<SkinPair>,
    default: Pair,
    strength: Strength,
    reflex: Reflex,
}

fn skin() -> &'static Skin {
    static SKIN: OnceLock<Skin> = OnceLock::new();
    SKIN.get_or_init(|| {
        toml::from_str(include_str!("../data/peau.toml")).unwrap_or(Skin {
            skin: Vec::new(),
            default: Pair {
                dry: 0.49,
                wet: 0.28,
            },
            strength: Strength {
                power: 446.0,
                pinch: 66.0,
                three_fingers: 98.0,
                between: 10.0,
            },
            reflex: Reflex {
                delay: 0.1,
                margin: 1.4,
            },
        })
    })
}

/// Frottement de la peau sur une famille de matières (`glass`, `wood`…).
#[must_use]
pub fn skin_friction(family: Option<&str>, wet: bool) -> f32 {
    let table = skin();
    let found = family.and_then(|f| {
        table
            .skin
            .iter()
            .find(|p| p.families.iter().any(|k| k == f))
            .map(|p| (p.dry, p.wet))
    });
    let (dry, wet_value) = found.unwrap_or((table.default.dry, table.default.wet));
    if wet { wet_value } else { dry }
}

/// Force la plus grande d'une prise (N), pour un adulte de force moyenne.
#[must_use]
pub fn strength(grip: Grip) -> f32 {
    let s = skin().strength;
    match grip {
        Grip::LargeWrap
        | Grip::MediumWrap
        | Grip::SmallWrap
        | Grip::PowerSphere
        | Grip::PowerDisk
        | Grip::Hammer
        | Grip::Hook
        | Grip::Tray
        | Grip::IndexAlong => s.power,
        Grip::Pinch | Grip::Pen | Grip::Chopsticks => s.pinch,
        Grip::BetweenFingers => s.between,
        _ => s.three_fingers,
    }
}

/// Part d'un effort `along` (direction du poids, repère de la main) que retient un newton de
/// serrage : somme des deux côtés, chacun par son meilleur contact.
#[must_use]
pub fn support(touches: &[Touch], friction: f32, along: Vec3) -> f32 {
    let mut sides = [0.0f32; 2];
    for t in touches {
        let side = usize::from(t.digit != 0 && t.digit != 5);
        let under = t.normal.dot(along);
        let held = under + friction * (1.0 - under * under).max(0.0).sqrt();
        sides[side] = sides[side].max(held);
    }
    sides[0] + sides[1]
}

/// Serrage d'une main sur un objet.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Squeeze {
    /// Force de chaque côté (N).
    pub force: f32,
    /// Vitesse de l'objet dans la main (m/s).
    pub speed: f32,
    /// Distance déjà glissée (m).
    pub slid: f32,
    /// Poids et élan retenus (N).
    pub load: f32,
    /// Ce que la main peut retenir à cet instant (N).
    pub grip: f32,
}

impl Squeeze {
    /// Avance de `dt` : la main adapte son serrage à `load` (N) sans dépasser `most`, et ce
    /// qu'elle ne retient pas glisse. `support` : voir [`support`].
    pub fn step(&mut self, load: f32, support: f32, mass: f32, most: f32, dt: f32) {
        let reflex = skin().reflex;
        let wanted = (reflex.margin * load / support.max(1e-3)).min(most);
        let ease = 1.0 - (-dt / reflex.delay).exp();
        // Elle serre plus fort par réflexe, et ne relâche que doucement.
        self.force += (wanted - self.force)
            * if wanted > self.force {
                ease
            } else {
                0.2 * ease
            };
        self.load = load;
        self.grip = self.force * support;
        let friction = if self.speed > 0.0 {
            MOVING * self.grip
        } else {
            self.grip
        };
        if self.speed > 0.0 || load > friction {
            self.speed = (self.speed + (load - friction) / mass.max(1e-4) * dt).max(0.0);
        }
        self.slid += self.speed * dt;
    }

    /// Serrage déjà réglé pour `load` : l'objet est pris, puis soulevé.
    #[must_use]
    pub fn ready(load: f32, support: f32, most: f32) -> Self {
        let force = (skin().reflex.margin * load / support.max(1e-3)).min(most);
        Self {
            force,
            load,
            grip: force * support,
            ..Self::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plates() -> [Touch; 2] {
        [(0, Vec3::X), (1, Vec3::NEG_X)].map(|(digit, normal)| Touch {
            digit,
            at: normal * 0.02,
            normal,
        })
    }

    /// Entre deux doigts à plat, l'objet tient tant que serrage × frottement > poids.
    #[test]
    fn an_object_slips_when_the_squeeze_is_too_weak() {
        let mu = skin_friction(Some("metal"), false);
        let k = support(&plates(), mu, Vec3::NEG_Y);
        assert!((k - 2.0 * mu).abs() < 1e-6);
        let most = strength(Grip::Pinch);
        let limit = most * k / 9.81;
        for (mass, falls) in [(0.95 * limit, false), (1.05 * limit, true)] {
            let load = mass * 9.81;
            let mut s = Squeeze::ready(load, k, most);
            for _ in 0..60 {
                s.step(load, k, mass, most, 0.05);
            }
            assert_eq!(s.slid > 0.05, falls, "{mass} kg : {s:?}");
        }
    }

    #[test]
    fn a_wet_glass_needs_more_force() {
        let load = 0.45 * 9.81;
        let force = |wet| {
            let k = support(&plates(), skin_friction(Some("glass"), wet), Vec3::NEG_Y);
            Squeeze::ready(load, k, 446.0).force
        };
        assert!(force(true) > 1.5 * force(false));
    }

    /// Une anse posée sur les doigts porte sans dépendre du frottement.
    #[test]
    fn a_hook_carries_by_its_shape() {
        let touch = |digit, normal| Touch {
            digit,
            at: Vec3::ZERO,
            normal,
        };
        let hook = [touch(1, Vec3::NEG_Y), touch(5, Vec3::X)];
        assert!(support(&hook, 0.0, Vec3::NEG_Y) >= 1.0);
    }

    #[test]
    fn a_sudden_load_starts_a_slip_then_the_reflex_stops_it() {
        let k = support(&plates(), 0.5, Vec3::NEG_Y);
        let mut s = Squeeze::ready(5.0, k, 100.0);
        for _ in 0..40 {
            s.step(12.0, k, 0.5, 100.0, 0.05);
        }
        assert!(s.slid > 0.0 && s.slid < 0.1 && s.speed == 0.0, "{s:?}");
    }
}

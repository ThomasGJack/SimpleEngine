//! Ce qu'un corps porte (phase 202) : poids, volume, et où se trouve la charge.

use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Gesture, Transform3d};

use crate::character::{CharacterConfig, CharacterInput, CharacterState};

/// Buste et tête : part de la masse du corps, et hauteur de leur centre au-dessus des hanches,
/// rapportée à la taille (Dempster).
const TRUNK: (f32, f32) = (0.66, 0.2);
/// Plus en arrière que cette distance (m), une charge est dans le dos.
const IN_BACK: f32 = -0.12;
/// Ce qu'il passe tout seul dans son dos pour grimper (kg) : la charge conseillée au travail,
/// ISO 11228-1.
const SLUNG: f32 = 25.0;
/// Le dos ne se penche pas davantage (degrés).
const MOST: f32 = 30.0;

/// Charge d'un personnage. Écrite par les mains (`se_hands`), un script ou un outil ; le
/// contrôleur et la marche en réseau la lisent.
#[derive(
    Component, Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize,
)]
#[serde(default, deny_unknown_fields)]
pub struct Burden {
    /// Masse (kg).
    pub mass: f32,
    /// Volume (litres).
    pub volume: f32,
    /// Distance devant la colonne vertébrale (m) ; négative : dans le dos ou sur l'épaule.
    pub ahead: f32,
    /// Ce que tiennent ses mains, écrit par le moteur : masse, volume, distance devant.
    #[serde(skip_serializing_if = "unheld")]
    pub held: [f32; 3],
}

fn unheld(held: &[f32; 3]) -> bool {
    *held == [0.0; 3]
}

impl Burden {
    /// Charge posée sur l'épaule.
    pub const SHOULDER: f32 = -0.05;

    /// Inclinaison (degrés, positive vers l'avant) qui ramène au-dessus des pieds le centre de
    /// gravité d'un corps de `mass` kg et `height` m : le moment du buste équilibre la charge.
    #[must_use]
    pub fn lean(&self, mass: f32, height: f32) -> f32 {
        let all = self.total();
        let arm = -all.ahead * all.mass;
        let trunk = (TRUNK.0 * mass + all.mass) * TRUNK.1 * height;
        (arm / trunk.max(1e-3))
            .clamp(-1.0, 1.0)
            .asin()
            .to_degrees()
            .clamp(-MOST, MOST)
    }

    /// Fait peser la charge sur un personnage.
    pub fn weigh(&self, state: &mut CharacterState) {
        let all = self.total();
        state.load = all.mass.max(0.0);
        state.load_volume = all.volume.max(0.0);
        state.laden = self.fills_hands();
    }

    /// `true` si la charge lui prend les mains : dans les bras, sur l'épaule ou tirée. Plus légère,
    /// il la passe dans son dos pour grimper.
    #[must_use]
    pub fn fills_hands(&self) -> bool {
        self.held[0] > SLUNG && self.held[2] > IN_BACK
    }

    /// Ce qu'il porte sur lui et ce que tiennent ses mains, en une seule charge.
    #[must_use]
    pub fn total(&self) -> Self {
        let [mass, volume, ahead] = self.held;
        let own = Self {
            held: [0.0; 3],
            ..*self
        };
        own.with(Self {
            mass,
            volume,
            ahead,
            held: [0.0; 3],
        })
    }

    /// Ajoute une autre charge.
    #[must_use]
    pub fn with(self, other: Self) -> Self {
        let mass = self.mass + other.mass;
        Self {
            mass,
            volume: self.volume + other.volume,
            ahead: if mass > 0.0 {
                (self.ahead * self.mass + other.ahead * other.mass) / mass
            } else {
                0.0
            },
            held: self.held,
        }
    }
}

/// Écrit le geste d'un personnage après son pas. Un corps qui n'a jamais rien fait d'autre que
/// marcher ne porte pas le composant.
pub fn show_gesture(
    world: &mut World,
    entity: Entity,
    config: &CharacterConfig,
    state: &CharacterState,
    input: &CharacterInput,
    deep: f32,
) {
    let lean = world
        .get::<Burden>(entity)
        .map_or(0.0, |b| b.lean(config.mass, config.height));
    let now = state.gesture(config, input, deep, lean);
    match world.get::<Gesture>(entity) {
        Some(was) if *was == now => return,
        None if now.is_plain() || !world.entity(entity).contains::<Transform3d>() => return,
        _ => {}
    }
    world.entity_mut(entity).insert(now);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pack_leans_forward_and_a_crate_backward() {
        let pack = Burden {
            mass: 20.0,
            volume: 40.0,
            ahead: -0.2,
            ..Burden::default()
        };
        let held = Burden {
            ahead: 0.35,
            ..pack
        };
        assert!((5.0..15.0).contains(&pack.lean(75.0, 1.8)));
        assert!((-25.0..-8.0).contains(&held.lean(75.0, 1.8)));
        assert!(pack.with(held).lean(75.0, 1.8).abs() < 6.0);
        assert_eq!(Burden::default().lean(75.0, 1.8), 0.0);
    }
}

//! Ce qu'un joueur a sous les doigts, et la suite de ses gestes.

use std::sync::Arc;

use serde::{Deserialize, Serialize};

/// Un geste possible : les mêmes que ceux d'une personne devant le jeu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Press {
    /// Action d'`input.toml`.
    Action(String),
    /// Visée : action poussée par la souris ou la molette, et mouvement par tick.
    Look(String, f32),
    /// Touche lue directement par un script (`input.key_down`).
    Key(String),
    /// Souris posée sur ce point du monde 2D (`input.mouse_position`).
    Point([f32; 2]),
}

impl Press {
    /// Nom court pour une phrase.
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Action(name) | Self::Look(name, _) => name.clone(),
            Self::Key(key) => format!("touche {key}"),
            Self::Point([x, y]) => format!("souris en {x:.0} ; {y:.0}"),
        }
    }
}

/// Ensemble de gestes tenus ensemble : un bit par bouton de la liste du jeu.
pub type Held = u64;

/// Nombre de boutons suivis au plus (un bit chacun).
pub const MAX_BUTTONS: usize = 64;

/// Gestes tenus pendant quelques ticks.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    /// Durée.
    pub ticks: u32,
    /// Boutons enfoncés.
    pub held: Held,
    /// Bouton d'un menu cliqué au premier tick.
    pub click: Option<Arc<str>>,
}

/// Suite de gestes depuis le départ de la partie.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Moves {
    steps: Vec<Step>,
    ticks: u32,
}

impl Moves {
    /// Ajoute un tick.
    pub fn push(&mut self, held: Held, click: Option<Arc<str>>) {
        self.ticks += 1;
        if click.is_none()
            && let Some(last) = self.steps.last_mut()
            && last.held == held
        {
            last.ticks += 1;
            return;
        }
        self.steps.push(Step {
            ticks: 1,
            held,
            click,
        });
    }

    /// Durée totale.
    #[must_use]
    pub fn ticks(&self) -> u32 {
        self.ticks
    }

    /// Les gestes, tick par tick.
    pub fn iter(&self) -> impl Iterator<Item = (Held, Option<Arc<str>>)> + '_ {
        self.steps.iter().flat_map(|s| {
            (0..s.ticks).map(move |i| (s.held, if i == 0 { s.click.clone() } else { None }))
        })
    }

    /// Les `ticks` premiers ticks.
    #[must_use]
    pub fn first(&self, ticks: u32) -> Self {
        let mut out = Self::default();
        for (held, click) in self.iter().take(ticks as usize) {
            out.push(held, click);
        }
        out
    }
}

/// Tirages au hasard reproductibles (xorshift64*), sans dépendance.
#[derive(Debug, Clone)]
pub struct Dice(u64);

impl Dice {
    /// Suite de tirages propre à `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// Nombre au hasard.
    pub fn roll(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Nombre entre 0 et `count` exclu (0 si `count` vaut 0).
    pub fn below(&mut self, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        usize::try_from(self.roll() >> 33).unwrap_or(0) % count
    }

    /// Nombre entre `low` et `high`.
    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (self.below(1 << 20) as f32 / (1 << 20) as f32)
    }

    /// Vrai avec cette probabilité.
    pub fn chance(&mut self, probability: f32) -> bool {
        self.between(0.0, 1.0) < probability
    }

    /// Un élément au hasard.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(self.below(items.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_keep_every_tick_and_every_click() {
        let mut moves = Moves::default();
        for tick in 0..10_u32 {
            let click = (tick == 4 || tick == 5).then(|| Arc::from("menu.jouer"));
            moves.push(u64::from(tick < 7), click);
        }
        assert_eq!(moves.ticks(), 10);
        let ticks: Vec<_> = moves.iter().collect();
        assert_eq!(ticks.len(), 10);
        assert!(ticks[4].1.is_some() && ticks[5].1.is_some() && ticks[6].1.is_none());
        assert_eq!((ticks[6].0, ticks[7].0), (1, 0));
        assert_eq!(moves.first(6).iter().collect::<Vec<_>>(), ticks[..6]);
    }

    #[test]
    fn dice_stay_in_range() {
        let mut dice = Dice::new(3);
        assert!((0..1000).all(|_| dice.below(7) < 7));
        assert!((0..1000).all(|_| (2.0..=5.0).contains(&dice.between(2.0, 5.0))));
        assert_eq!(dice.below(0), 0);
    }
}

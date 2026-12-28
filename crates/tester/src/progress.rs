//! Où en est la partie : ce qu'un joueur lit à l'écran et ce que le jeu retient (pièces prises,
//! portes passées, niveau). Deux instants au même endroit ne sont pas les mêmes si l'on a avancé
//! entre les deux.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use se_ecs::{EntityId, UiLabel};
use se_script::Data;
use serde_json::Value;

use crate::game::{Game, first_id};

/// Une valeur retenue par le jeu.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Fact {
    /// Vrai ou faux.
    Flag(bool),
    /// Nombre entier.
    Count(i64),
    /// Mot court.
    Word(String),
    /// Nombre à virgule : une mesure, pas une étape.
    Measure,
}

/// « Pièces : 3 / 8 » lu à l'écran.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tally {
    /// Texte affiché par cet objet.
    pub label: u64,
    /// Ce qui est fait.
    pub done: i64,
    /// Ce qu'il faut.
    pub wanted: i64,
}

/// État d'avancement.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Progress {
    /// Champs des composants `Data` : (objet, champ).
    pub facts: BTreeMap<(u64, String), Fact>,
    /// Compteurs affichés.
    pub tallies: Vec<Tally>,
}

/// Compteurs « n / m » d'un texte.
fn tallies(label: u64, text: &str, out: &mut Vec<Tally>) {
    let mut rest = text;
    while let Some(at) = rest.find('/') {
        let before = rest[..at].trim_end();
        let digits = before.len() - before.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let after = rest[at + 1..].trim_start();
        let wanted: String = after.chars().take_while(char::is_ascii_digit).collect();
        let number = |text: &str| text.parse::<i64>();
        if let (Ok(done), Ok(wanted)) = (number(&before[before.len() - digits..]), number(&wanted))
        {
            let minus = before[..before.len() - digits].ends_with('-');
            out.push(Tally {
                label,
                done: if minus { -done } else { done },
                wanted,
            });
        }
        rest = &rest[at + 1..];
    }
}

/// Ajoute à `out` les compteurs d'un texte.
pub(crate) fn read_tallies(label: u64, text: &str, out: &mut Progress) {
    tallies(label, text, &mut out.tallies);
}

impl Progress {
    /// Lit l'avancement de la partie.
    pub fn read(game: &mut Game<'_>) -> Self {
        let world = &mut game.engine.world;
        let mut out = Self::default();
        let mut data = world.query::<(&EntityId, &Data)>();
        for (id, data) in data.iter(world) {
            let id = first_id(world, *id);
            for (field, value) in &data.0 {
                let fact = match value {
                    Value::Bool(b) => Fact::Flag(*b),
                    Value::Number(n) => match n.as_i64() {
                        Some(n) => Fact::Count(n),
                        None => match n.as_f64() {
                            Some(x) if x.fract() == 0.0 && x.abs() < 1e9 => Fact::Count(x as i64),
                            _ => Fact::Measure,
                        },
                    },
                    Value::String(s) if s.len() <= 40 => Fact::Word(s.clone()),
                    _ => continue,
                };
                out.facts.insert((id, field.clone()), fact);
            }
        }
        let mut labels = world.query::<(&EntityId, &UiLabel)>();
        for (id, label) in labels.iter(world) {
            if label.visible {
                tallies(first_id(world, *id), &label.text, &mut out.tallies);
            }
        }
        out.tallies.sort_by_key(|t| t.label);
        out
    }

    /// Champs différents entre deux instants, sous la forme « objet.champ ».
    #[must_use]
    pub fn differences(&self, other: &Self) -> BTreeSet<String> {
        self.facts
            .iter()
            .filter(|(key, fact)| other.facts.get(*key) != Some(fact))
            .map(|(key, _)| key)
            .chain(other.facts.keys().filter(|k| !self.facts.contains_key(*k)))
            .map(|(id, field)| format!("{id}.{field}"))
            .collect()
    }

    /// Empreinte de l'avancement, sans les champs de `ignored` ni les mesures.
    #[must_use]
    pub fn signature(&self, ignored: &BTreeSet<String>) -> u64 {
        let mut hash = DefaultHasher::new();
        for ((id, field), fact) in &self.facts {
            if *fact != Fact::Measure
                && (ignored.is_empty() || !ignored.contains(&format!("{id}.{field}")))
            {
                (id, field, fact).hash(&mut hash);
            }
        }
        hash.finish()
    }

    /// Valeur vraie d'un champ dont le nom parle de victoire.
    #[must_use]
    pub fn wins(&self) -> Vec<(&(u64, String), bool)> {
        const WORDS: [&str; 9] = [
            "won", "win", "victory", "victoire", "gagn", "finish", "fini", "complete", "termin",
        ];
        self.facts
            .iter()
            .filter_map(|(key, fact)| match fact {
                Fact::Flag(on) => {
                    let name = key.1.to_lowercase();
                    WORDS.iter().any(|w| name.contains(w)).then_some((key, *on))
                }
                _ => None,
            })
            .collect()
    }

    /// Le jeu dit-il que la partie est perdue ?
    #[must_use]
    pub fn lost(&self) -> bool {
        const WORDS: [&str; 8] = [
            "over", "gameover", "lost", "dead", "defeat", "perdu", "mort", "vaincu",
        ];
        self.facts.iter().any(|((_, field), fact)| {
            *fact == Fact::Flag(true)
                && field
                    .to_lowercase()
                    .split('_')
                    .any(|word| WORDS.contains(&word))
        })
    }

    /// Numéro du niveau, de la vague ou du tour en cours : (objet, champ), valeur.
    #[must_use]
    pub fn stages(&self) -> Vec<(&(u64, String), i64)> {
        const WORDS: [&str; 11] = [
            "level", "niveau", "lap", "tour", "wave", "vague", "stage", "etape", "étape", "manche",
            "round",
        ];
        self.facts
            .iter()
            .filter_map(|(key, fact)| match fact {
                Fact::Count(n) => {
                    let name = key.1.to_lowercase();
                    WORDS.iter().any(|w| name == *w).then_some((key, *n))
                }
                _ => None,
            })
            .collect()
    }
}

/// Champs trop changeants pour être des étapes : compteurs de temps, positions, points de vie.
#[derive(Debug, Default)]
pub struct Restless {
    seen: BTreeMap<(u64, String), BTreeSet<Fact>>,
    /// Champs à ignorer.
    pub ignored: BTreeSet<String>,
}

impl Ord for Fact {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let rank = |f: &Self| match f {
            Self::Flag(b) => (0, i64::from(*b), String::new()),
            Self::Count(n) => (1, *n, String::new()),
            Self::Word(w) => (2, 0, w.clone()),
            Self::Measure => (3, 0, String::new()),
        };
        rank(self).cmp(&rank(other))
    }
}

impl PartialOrd for Fact {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Valeurs différentes au-delà desquelles un champ n'est plus une étape.
const MANY: usize = 40;

impl Restless {
    /// Part de champs déjà connus pour bouger seuls.
    #[must_use]
    pub fn new(clocks: &BTreeSet<String>) -> Self {
        Self {
            seen: BTreeMap::new(),
            ignored: clocks.clone(),
        }
    }

    /// Apprend d'un instant de plus. Vrai si un champ vient d'être écarté.
    pub fn learn(&mut self, progress: &Progress) -> bool {
        let mut news = false;
        for (key, fact) in &progress.facts {
            let known = self.seen.get(key);
            if known.is_some_and(|s| s.contains(fact) || s.len() > MANY) {
                continue;
            }
            let seen = self.seen.entry(key.clone()).or_default();
            seen.insert(fact.clone());
            // Une mesure qui passe par un nombre rond reste une mesure.
            let measured = seen.contains(&Fact::Measure);
            if (measured && seen.len() > 1) || seen.len() > MANY {
                news |= self.ignored.insert(format!("{}.{}", key.0, key.1));
            }
        }
        news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counters_are_read_in_any_sentence() {
        let mut out = Vec::new();
        tallies(1, "Tour 2\nPorte 3 / 8\n12.4 s", &mut out);
        tallies(2, "Vies : -1/3 et/ou 2", &mut out);
        let read: Vec<_> = out.iter().map(|t| (t.label, t.done, t.wanted)).collect();
        assert_eq!(read, [(1, 3, 8), (2, -1, 3)]);
    }

    #[test]
    fn a_lost_game_says_so() {
        let with = |field: &str, on: bool| Progress {
            facts: BTreeMap::from([((1, field.to_owned()), Fact::Flag(on))]),
            tallies: Vec::new(),
        };
        assert!(with("over", true).lost());
        assert!(with("is_dead", true).lost());
        assert!(!with("over", false).lost());
        assert!(!with("hovered", true).lost());
    }

    #[test]
    fn a_stopwatch_is_not_a_step() {
        let mut restless = Restless::default();
        let at = |time: Fact, coins: i64| Progress {
            facts: BTreeMap::from([
                ((1, "time".to_owned()), time),
                ((1, "coins".to_owned()), Fact::Count(coins)),
            ]),
            tallies: Vec::new(),
        };
        restless.learn(&at(Fact::Count(0), 0));
        assert!(restless.learn(&at(Fact::Measure, 1)));
        assert_eq!(restless.ignored, BTreeSet::from(["1.time".to_owned()]));
        let a = at(Fact::Count(2), 1).signature(&restless.ignored);
        assert_eq!(a, at(Fact::Measure, 1).signature(&restless.ignored));
        assert_ne!(a, at(Fact::Measure, 2).signature(&restless.ignored));
    }
}

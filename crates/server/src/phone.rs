//! Appels en attente : le téléphone sonne, et la ligne ne s'ouvre que si l'autre décroche.
//!
//! `/call Alice` fait sonner chez Alice ; elle décroche avec `/call` vers celui qui l'appelle,
//! ou refuse avec `/hangup`. Personne n'entend le micro d'un joueur qui n'a pas répondu.

use std::collections::{BTreeMap, BTreeSet};

/// Durée d'une sonnerie, en secondes.
pub const RING_SECONDS: f64 = 30.0;

/// Ce que donne un `/call`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialed {
    /// Le téléphone de l'autre se met à sonner.
    Rings,
    /// Il sonnait déjà : rien de neuf à lui dire.
    StillRings,
    /// L'autre appelait justement : la ligne s'ouvre.
    Answered,
}

/// Appels qui sonnent, par joueur qui appelle.
#[derive(Debug, Default)]
pub struct Phones {
    /// Joueur qui appelle → joueur appelé et secondes de sonnerie restantes.
    ringing: BTreeMap<u32, (u32, f64)>,
}

impl Phones {
    /// `from` compose le numéro de `to`. Un joueur n'appelle qu'une personne à la fois.
    pub fn dial(&mut self, from: u32, to: u32) -> Dialed {
        if self.ringing.get(&to).is_some_and(|(id, _)| *id == from) {
            self.ringing.remove(&to);
            self.ringing.remove(&from);
            return Dialed::Answered;
        }
        match self.ringing.insert(from, (to, RING_SECONDS)) {
            // La sonnerie en cours garde son heure de fin.
            Some(before) if before.0 == to => {
                self.ringing.insert(from, before);
                Dialed::StillRings
            }
            _ => Dialed::Rings,
        }
    }

    /// `who` renonce à son appel. Renvoie celui qu'il appelait.
    pub fn cancel(&mut self, who: u32) -> Option<u32> {
        self.ringing.remove(&who).map(|(to, _)| to)
    }

    /// `who` compose un nouveau numéro : renonce à celui qui sonnait ailleurs que chez `to`.
    pub fn cancel_other(&mut self, who: u32, to: u32) -> Option<u32> {
        if self.ringing.get(&who).is_some_and(|(id, _)| *id != to) {
            self.cancel(who)
        } else {
            None
        }
    }

    /// `who` refuse tous les appels qui sonnent chez lui. Renvoie ceux qui l'appelaient.
    pub fn refuse(&mut self, who: u32) -> Vec<u32> {
        let callers: Vec<u32> = self
            .ringing
            .iter()
            .filter(|(_, (to, _))| *to == who)
            .map(|(from, _)| *from)
            .collect();
        for from in &callers {
            self.ringing.remove(from);
        }
        callers
    }

    /// Avance de `dt` secondes et oublie les joueurs partis. Renvoie les appels restés sans
    /// réponse (qui appelait, qui n'a pas répondu).
    pub fn tick(&mut self, dt: f64, alive: &BTreeSet<u32>) -> Vec<(u32, u32)> {
        let mut missed = Vec::new();
        self.ringing.retain(|from, (to, left)| {
            *left -= dt;
            if !alive.contains(from) {
                return false;
            }
            if *left > 0.0 && alive.contains(to) {
                return true;
            }
            missed.push((*from, *to));
            false
        });
        missed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_opens_only_when_the_other_answers() {
        let mut phones = Phones::default();
        assert_eq!(phones.dial(1, 2), Dialed::Rings);
        assert_eq!(phones.dial(1, 2), Dialed::StillRings);
        // Un troisième joueur ne décroche pas à la place du deuxième.
        assert_eq!(phones.dial(3, 1), Dialed::Rings);
        assert_eq!(phones.dial(2, 1), Dialed::Answered);
        // La sonnerie est consommée ; celle du troisième continue.
        assert_eq!(phones.refuse(2), Vec::<u32>::new());
        assert_eq!(phones.refuse(1), vec![3]);
    }

    #[test]
    fn a_ring_stops_by_itself_or_when_someone_leaves() {
        let mut phones = Phones::default();
        let all = BTreeSet::from([1, 2, 3]);
        phones.dial(1, 2);
        assert!(phones.tick(RING_SECONDS - 1.0, &all).is_empty());
        // Rappeler ne prolonge pas la sonnerie.
        phones.dial(1, 2);
        assert_eq!(phones.tick(2.0, &all), vec![(1, 2)]);
        phones.dial(1, 2);
        phones.dial(3, 1);
        assert_eq!(phones.tick(0.1, &BTreeSet::from([1])), vec![(1, 2)]);
        assert_eq!(phones.cancel(3), None);
    }
}

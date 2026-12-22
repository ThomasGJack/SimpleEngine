//! Phase 138 : bruits du jeu, tels que les PNJ peuvent les entendre.
//!
//! Tout ce qui fait du bruit (pas, tir, son joué par un script, objet qui tombe) dépose un
//! [`Noise`] dans la ressource [`Noises`]. Les sens des PNJ (`se_senses`) les lisent au tick
//! suivant. Rien n'est joué ici : c'est la version « gameplay » du son, la même sur un serveur
//! sans carte son.

use std::collections::VecDeque;

use bevy_ecs::resource::Resource;
use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::EntityId;

/// Bruits en attente au plus : au-delà, les plus anciens sont oubliés.
pub const NOISE_CAPACITY: usize = 4096;
/// Niveau (dB à 1 m) d'un son joué par un script (`audio.play`).
pub const SOUND_DB: f32 = 60.0;
/// Derniers bruits entendables gardés pour l'éditeur et le MCP.
const RECENT: usize = 64;

/// Un bruit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Noise {
    /// Position dans le monde (m).
    pub position: Vec3,
    /// Niveau sonore à 1 m (dB). Repères : chuchotement 30, pas 50, conversation 60,
    /// cri 85, coup de feu 140. 0 avec le genre `step` : pas d'une animation, dont le niveau
    /// est calculé d'après la vitesse du personnage.
    pub loudness: f32,
    /// Genre : `step`, `sound`, `impact`, `shot`, `voice`, ou un mot choisi par le jeu.
    pub kind: String,
    /// Entité qui fait ce bruit, si elle est connue.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<EntityId>,
    /// Monde 2D (`Transform`) : la profondeur est ignorée.
    #[serde(default)]
    pub flat: bool,
}

/// Bruits déposés depuis le dernier passage des sens (ressource ECS).
#[derive(Resource, Debug, Clone, Default)]
pub struct Noises {
    total: u64,
    pending: Vec<Noise>,
    recent: VecDeque<Noise>,
}

impl Noises {
    /// Dépose un bruit.
    pub fn push(&mut self, noise: Noise) {
        if self.pending.len() >= NOISE_CAPACITY {
            self.pending.remove(0);
        }
        self.pending.push(noise);
        self.total += 1;
    }

    /// Prend les bruits en attente (les sens, une fois par tick).
    pub fn take(&mut self) -> Vec<Noise> {
        let taken = std::mem::take(&mut self.pending);
        for noise in taken.iter().filter(|n| n.loudness > 0.0) {
            if self.recent.len() == RECENT {
                self.recent.pop_front();
            }
            self.recent.push_back(noise.clone());
        }
        taken
    }

    /// Bruits en attente et nombre de bruits déposés depuis le départ (partie rejouable).
    #[must_use]
    pub fn pending(&self) -> (u64, &[Noise]) {
        (self.total, &self.pending)
    }

    /// Remplace les bruits en attente (relecture d'une partie).
    pub fn replace_pending(&mut self, noises: Vec<Noise>) {
        self.pending = noises;
    }

    /// Derniers bruits déjà lus par les sens, du plus ancien au plus récent.
    pub fn recent(&self) -> impl DoubleEndedIterator<Item = &Noise> {
        self.recent.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noises_are_taken_once_and_stay_visible() {
        let mut noises = Noises::default();
        noises.push(Noise {
            position: Vec3::X,
            loudness: 50.0,
            kind: "step".into(),
            source: Some(EntityId(1)),
            flat: false,
        });
        assert_eq!(noises.pending().0, 1);
        assert_eq!(noises.take().len(), 1);
        assert!(noises.take().is_empty());
        assert_eq!(noises.recent().count(), 1);
    }
}

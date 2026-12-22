//! Accord du joueur, demandé avant tout envoi.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{read_json, write_json};
use crate::{CreatorError, now_unix, random_id};

/// Fichier du choix du joueur, dans le dossier de données du jeu.
pub const CONSENT_FILE: &str = "accord.json";

/// Choix du joueur. Tant qu'il n'a pas répondu, tout est refusé.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consent {
    /// Version du format.
    pub version: u32,
    /// Le joueur a répondu.
    pub asked: bool,
    /// Envoyer les rapports de plantage.
    pub crashes: bool,
    /// Envoyer les statistiques de jeu.
    pub stats: bool,
    /// Date de l'accord (secondes Unix) : ce qui est arrivé avant n'est jamais envoyé.
    pub since: u64,
    /// Numéro au hasard, tiré à l'accord. Il ne contient rien sur le joueur ni sur son PC et
    /// sert seulement à compter les joueurs et à effacer leurs données.
    pub player: String,
    /// Numéros d'accords retirés, gardés sur ce PC seulement : ils permettent d'effacer plus
    /// tard ce qui avait été envoyé.
    #[serde(default)]
    pub former: Vec<String>,
    /// Le joueur a demandé l'effacement, le serveur ne l'a pas encore fait.
    #[serde(default)]
    pub erase_requested: bool,
}

impl Consent {
    /// Réponse du joueur. Un nouveau numéro est tiré à chaque accord donné après un refus.
    ///
    /// # Errors
    /// Générateur aléatoire indisponible.
    pub fn answer(&self, crashes: bool, stats: bool) -> Result<Self, CreatorError> {
        let any = crashes || stats;
        let continued = any && self.any();
        let mut former = self.former.clone();
        if !continued && !self.player.is_empty() {
            former.push(self.player.clone());
        }
        Ok(Self {
            version: 1,
            asked: true,
            crashes,
            stats,
            since: match (any, continued) {
                (false, _) => 0,
                (true, true) => self.since,
                (true, false) => now_unix(),
            },
            player: match (any, continued) {
                (false, _) => String::new(),
                (true, true) => self.player.clone(),
                (true, false) => random_id(16)?,
            },
            former,
            erase_requested: self.erase_requested,
        })
    }

    /// Au moins un envoi est accepté.
    #[must_use]
    pub fn any(&self) -> bool {
        self.crashes || self.stats
    }

    /// Lit le choix rangé dans `dir`. Un fichier abîmé vaut un refus : on redemandera.
    #[must_use]
    pub fn load(dir: &Path) -> Self {
        read_json(&dir.join(CONSENT_FILE))
            .ok()
            .flatten()
            .unwrap_or_default()
    }

    /// Enregistre le choix.
    ///
    /// # Errors
    /// Dossier impossible à écrire.
    pub fn save(&self, dir: &Path) -> Result<(), CreatorError> {
        write_json(&dir.join(CONSENT_FILE), self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_allowed_before_an_answer() {
        let first = Consent::default();
        assert!(!first.any() && !first.asked);
        let yes = first.answer(true, false).unwrap();
        assert!(yes.crashes && !yes.stats && yes.player.len() == 32);
        // Changer un seul réglage garde le même numéro.
        assert_eq!(yes.answer(true, true).unwrap().player, yes.player);
        let no = yes.answer(false, false).unwrap();
        assert_eq!((no.asked, no.player.as_str(), no.since), (true, "", 0));
        assert_eq!(no.former, std::slice::from_ref(&yes.player));
        let never = first.answer(false, false).unwrap();
        assert!(never.asked && never.former.is_empty());
        // Un nouvel accord ne se rattache pas à l'ancien.
        assert_ne!(no.answer(true, true).unwrap().player, yes.player);
    }
}

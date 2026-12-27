//! Phase 226 : l'éditeur, vu comme un « jeu » dont l'équipe du moteur est le créateur.

use serde_json::{Value, json};

use crate::CreatorConfig;

/// Nom de l'éditeur sur le serveur de l'équipe.
pub const ENGINE_GAME: &str = "simpleengine";

/// Conservation des rapports et des statistiques (jours).
pub const ENGINE_KEEP_DAYS: u32 = 90;

/// Délai le plus long d'un effacement demandé, sauvegardes du serveur comprises (jours). Le
/// serveur et ses copies s'effacent aussitôt ; une copie faite par l'hébergeur vit au plus
/// ce temps.
pub const ENGINE_ERASE_DAYS: u32 = 14;

/// Adresse du serveur de l'équipe (`site/deploy/rapports`). Vide, l'éditeur ne demanderait et
/// n'enverrait rien.
pub const ENGINE_REPORTS_URL: &str = "https://se.simplegames.fr/rapports";

/// Réglages d'envoi de l'éditeur vers `url`.
#[must_use]
pub fn engine_config(url: &str) -> CreatorConfig {
    CreatorConfig {
        url: url.to_owned(),
        game: ENGINE_GAME.to_owned(),
        cloud_saves: false,
    }
}

/// Ce qui partirait, au mot près : les octets de l'aperçu sont ceux de l'envoi.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preview {
    /// Rapports de plantage en attente, ou un exemple s'il n'y en a pas.
    pub crashes: Vec<Value>,
    /// `true` : aucun plantage n'attend, `crashes` montre un exemple.
    pub example: bool,
    /// Statistiques de la séance en cours.
    pub usage: Value,
}

impl Preview {
    /// Texte lisible des deux parties.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({ "crashes": self.crashes, "crashes_are_an_example": self.example, "usage": self.usage })
    }
}

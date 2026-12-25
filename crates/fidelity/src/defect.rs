//! Défauts introduits exprès, pour vérifier que le tableau les voit.

use serde::{Deserialize, Serialize};

/// Défaut simulé dans ce que le moteur calcule ; les valeurs attendues ne changent pas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Defect {
    /// Frottement des objets trop fort de 10 %.
    Friction,
    /// Lampes et soleil deux fois trop forts dans le rendu temps réel.
    Lamp,
    /// Bruit du moteur trop aigu de 3 %.
    Sound,
}

impl Defect {
    /// Tous les défauts.
    pub const ALL: [Self; 3] = [Self::Friction, Self::Lamp, Self::Sound];

    /// Nom en ligne de commande et par MCP.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Friction => "friction",
            Self::Lamp => "lamp",
            Self::Sound => "sound",
        }
    }

    /// Sonde qui le simule : les lignes rouges des autres ont une autre cause.
    #[must_use]
    pub fn probe(self) -> &'static str {
        match self {
            Self::Friction => "physics",
            Self::Lamp => "light",
            Self::Sound => "sound",
        }
    }

    /// Défaut de ce nom.
    ///
    /// # Errors
    /// Nom inconnu : la liste des noms.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|d| d.name() == name)
            .ok_or_else(|| {
                format!(
                    "défaut « {name} » inconnu ; défauts : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }
}

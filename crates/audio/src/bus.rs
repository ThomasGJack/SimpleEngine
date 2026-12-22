//! Bus de mixage : six bus standard, toujours présents, et les bus libres du projet
//! (`audio/mixer.toml`).

use std::str::FromStr;

use crate::AudioError;

/// Bus de mixage. Chaque bus a son propre volume.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bus {
    /// Musique (une seule piste à la fois, en boucle).
    Music,
    /// Effets du jeu (rebonds, impacts…).
    Effects,
    /// Sons d'interface (navigation, validation).
    Ui,
    /// Voix : dialogues, voix des joueurs. La musique baisse quand il y en a.
    Voice,
    /// Ambiance : vent, foule, pluie.
    Ambience,
    /// Radio et talkie : son filtré, comme par un petit haut-parleur.
    Radio,
    /// Bus défini par le projet ; le numéro vient de [`crate::AudioEngine::bus`].
    Custom(u16),
}

impl Bus {
    /// Les bus standard, dans l'ordre.
    pub const ALL: [Bus; 6] = [
        Bus::Music,
        Bus::Effects,
        Bus::Ui,
        Bus::Voice,
        Bus::Ambience,
        Bus::Radio,
    ];

    /// Nom texte d'un bus standard. Un bus du projet répond « custom » : son vrai nom est
    /// donné par [`crate::AudioEngine::bus_name`].
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Bus::Music => "music",
            Bus::Effects => "effects",
            Bus::Ui => "ui",
            Bus::Voice => "voice",
            Bus::Ambience => "ambience",
            Bus::Radio => "radio",
            Bus::Custom(_) => "custom",
        }
    }

    pub(crate) fn index(self) -> usize {
        match self {
            Bus::Music => 0,
            Bus::Effects => 1,
            Bus::Ui => 2,
            Bus::Voice => 3,
            Bus::Ambience => 4,
            Bus::Radio => 5,
            Bus::Custom(n) => Self::ALL.len() + usize::from(n),
        }
    }

    pub(crate) fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_else(|| {
            Bus::Custom(u16::try_from(index - Self::ALL.len()).unwrap_or(u16::MAX))
        })
    }

    /// Noms des bus standard, séparés par des virgules (messages d'erreur).
    #[must_use]
    pub fn standard_names() -> String {
        Self::ALL.map(Bus::name).join(", ")
    }
}

impl FromStr for Bus {
    type Err = AudioError;

    /// Bus standard seulement ; pour les bus du projet, voir [`crate::AudioEngine::bus`].
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|b| b.name() == s)
            .ok_or_else(|| AudioError::UnknownBus {
                name: s.to_owned(),
                known: Self::standard_names(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_names_roundtrip() {
        for (i, bus) in Bus::ALL.into_iter().enumerate() {
            assert_eq!(bus.name().parse::<Bus>().unwrap(), bus);
            assert_eq!((bus.index(), Bus::from_index(i)), (i, bus));
        }
        assert_eq!(Bus::from_index(8), Bus::Custom(2));
        let err = "voix".parse::<Bus>().unwrap_err().to_string();
        assert!(err.contains("music, effects, ui, voice"), "{err}");
    }
}

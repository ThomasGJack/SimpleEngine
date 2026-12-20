//! Détection des machines faibles (phase 69) : cœurs, mémoire et vitesse mesurée du
//! modèle de dialogue, puis choix automatique du niveau de dialogue (micro, petit ou
//! dialogues écrits).
//!
//! Aucune dépendance ni code `unsafe` : la mémoire est lue dans `/proc/meminfo` (Linux)
//! ou par `sysctl hw.memsize` (macOS) ; ailleurs elle reste inconnue et seuls les cœurs
//! et la vitesse mesurée comptent.

use serde::{Deserialize, Serialize};

/// Niveau des dialogues IA.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkTier {
    /// Dialogues écrits par les auteurs du jeu (aucun modèle).
    Ecrit,
    /// Modèle « micro » (≈ 1 M de paramètres, ≈ 1 Mo) pour les petites machines.
    Micro,
    /// Modèle « petit » (le modèle de base du moteur, ≈ 4,5 M de paramètres).
    Petit,
}

impl TalkTier {
    /// Nom court (`ecrit`, `micro`, `petit`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ecrit => "ecrit",
            Self::Micro => "micro",
            Self::Petit => "petit",
        }
    }
}

/// Ce que l'on sait de la machine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MachineProfile {
    /// Cœurs logiques disponibles.
    pub cores: usize,
    /// Mémoire totale (Mo), si connue.
    pub memory_mb: Option<u64>,
}

impl MachineProfile {
    /// Profil de cette machine.
    #[must_use]
    pub fn detect() -> Self {
        Self {
            cores: std::thread::available_parallelism().map_or(1, std::num::NonZero::get),
            memory_mb: total_memory_mb(),
        }
    }

    /// Machine faible : 2 cœurs ou moins, ou moins de 6 Go de mémoire.
    #[must_use]
    pub fn is_weak(&self) -> bool {
        self.cores <= 2 || self.memory_mb.is_some_and(|m| m < 6 * 1024)
    }
}

/// Mémoire totale de la machine (Mo), si le système la donne sans code natif.
#[must_use]
pub fn total_memory_mb() -> Option<u64> {
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        return parse_meminfo(&text);
    }
    if cfg!(target_os = "macos") {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
            .ok()?;
        let bytes: u64 = String::from_utf8_lossy(&out.stdout).trim().parse().ok()?;
        return Some(bytes / (1024 * 1024));
    }
    None
}

fn parse_meminfo(text: &str) -> Option<u64> {
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// Choisit le niveau de dialogue.
///
/// - `petit_wps` / `micro_wps` : vitesse mesurée de chaque modèle (mots par seconde ;
///   `None` si le modèle n'est pas fourni par le jeu) ;
/// - `min_wps` : vitesse minimale pour qu'une réplique ne fasse pas attendre.
///
/// Le petit modèle est gardé s'il est assez rapide, sur une machine qui n'est pas faible,
/// ou deux fois plus rapide que le minimum sur une machine faible (le jeu tourne à côté).
/// Sinon le micro s'il est assez rapide, sinon les dialogues écrits.
#[must_use]
pub fn choose_tier(
    profile: &MachineProfile,
    petit_wps: Option<f32>,
    micro_wps: Option<f32>,
    min_wps: f32,
) -> TalkTier {
    let margin = if profile.is_weak() { 2.0 } else { 1.0 };
    if petit_wps.is_some_and(|w| w >= min_wps * margin) {
        return TalkTier::Petit;
    }
    if micro_wps.is_some_and(|w| w >= min_wps) {
        return TalkTier::Micro;
    }
    // Machine forte sans micro, petit modèle tout juste assez rapide : on le garde.
    if petit_wps.is_some_and(|w| w >= min_wps) && micro_wps.is_none() {
        return TalkTier::Petit;
    }
    TalkTier::Ecrit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn meminfo_is_parsed() {
        let t = "MemTotal:        4030464 kB\nMemFree:  12 kB\n";
        assert_eq!(parse_meminfo(t), Some(3936));
    }

    #[test]
    fn tiers_follow_speed_and_machine() {
        let strong = MachineProfile {
            cores: 8,
            memory_mb: Some(16_000),
        };
        let weak = MachineProfile {
            cores: 2,
            memory_mb: Some(4_000),
        };
        assert_eq!(
            choose_tier(&strong, Some(60.0), Some(200.0), 15.0),
            TalkTier::Petit
        );
        assert_eq!(
            choose_tier(&weak, Some(20.0), Some(80.0), 15.0),
            TalkTier::Micro
        );
        assert_eq!(
            choose_tier(&weak, Some(40.0), Some(80.0), 15.0),
            TalkTier::Petit
        );
        assert_eq!(
            choose_tier(&weak, Some(5.0), Some(9.0), 15.0),
            TalkTier::Ecrit
        );
        assert_eq!(choose_tier(&weak, Some(20.0), None, 15.0), TalkTier::Petit);
        assert_eq!(choose_tier(&weak, None, None, 15.0), TalkTier::Ecrit);
    }
}

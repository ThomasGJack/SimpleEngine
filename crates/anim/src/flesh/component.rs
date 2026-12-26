//! Composant `Flesh` : corpulence et fermeté d'un personnage.

use se_ecs::component::Component;
use serde::{Deserialize, Serialize};

use super::Build;
use super::study::Shown;

/// Chair d'un personnage. Facultatif : sans lui, un corps humain a une chair moyenne.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Flesh {
    /// Corpulence : épaisseur de la chair, 1 = moyenne (0,3 à 2,5).
    pub fat: f32,
    /// Fermeté, 1 = moyenne : plus haut, la chair s'écrase et ballotte moins (0,3 à 4).
    pub firm: f32,
    /// `false` : la peau suit les os sans se déformer. Les chocs restent amortis.
    pub shown: bool,
    /// Qui rend la forme fine : le moteur choisit, sauf demande.
    pub calc: FleshCalc,
}

/// Façon de calculer la chair (phase 213).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FleshCalc {
    /// La plus rapide selon le nombre de personnages à l'écran.
    #[default]
    Auto,
    /// Le calcul exact seul.
    Exact,
    /// Une nappe légère complétée par le réseau, exacte là où il ne connaît pas la situation.
    Learned,
}

impl FleshCalc {
    /// Toutes les façons.
    pub const ALL: [Self; 3] = [Self::Auto, Self::Exact, Self::Learned];

    /// Nom dans les fichiers, les scripts et les outils.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Exact => "exact",
            Self::Learned => "learned",
        }
    }

    /// Façon qui porte ce nom.
    ///
    /// # Errors
    /// Nom inconnu : la phrase donne ceux qui existent.
    pub fn from_name(name: &str) -> Result<Self, String> {
        (Self::ALL.into_iter())
            .find(|c| c.name() == name)
            .ok_or_else(|| format!("calcul « {name} » inconnu ; calculs : auto, exact, learned"))
    }
}

impl Default for Flesh {
    fn default() -> Self {
        Self {
            fat: 1.0,
            firm: 1.0,
            shown: true,
            calc: FleshCalc::Auto,
        }
    }
}

impl Flesh {
    /// Réglages gardés dans leurs bornes.
    #[must_use]
    pub fn build(&self) -> Build {
        let within = |v: f32, low, high| {
            if v.is_finite() {
                v.clamp(low, high)
            } else {
                1.0
            }
        };
        Build {
            fat: within(self.fat, 0.3, 2.5),
            firm: within(self.firm, 0.3, 4.0),
        }
    }
}

/// Ce que montre un personnage étudié.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyView {
    /// La peau, comme sans le composant.
    #[default]
    Skin,
    /// Muscles colorés par leur tension, tendons et os, sans la peau.
    Muscles,
    /// Os et articulations colorées par leur butée, sous une peau transparente.
    Bones,
    /// Carte de déformation de la chair, de 0 à 35 mm.
    Strain,
    /// Muscles et os sous une peau transparente.
    Inside,
}

impl StudyView {
    /// Toutes les vues, dans l'ordre des menus.
    pub const ALL: [Self; 5] = [
        Self::Skin,
        Self::Muscles,
        Self::Bones,
        Self::Strain,
        Self::Inside,
    ];

    /// Formes à construire ; `None` : la peau suffit.
    #[must_use]
    pub fn shown(self) -> Option<Shown> {
        let shown = |muscles, joints| Shown {
            muscles,
            bones: true,
            joints,
        };
        match self {
            Self::Skin | Self::Strain => None,
            Self::Muscles | Self::Inside => Some(shown(true, false)),
            Self::Bones => Some(shown(false, true)),
        }
    }

    /// Nom dans les fichiers et les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Skin => "skin",
            Self::Muscles => "muscles",
            Self::Bones => "bones",
            Self::Strain => "strain",
            Self::Inside => "inside",
        }
    }
}

/// Vue d'étude d'un personnage : muscles, squelette ou carte de déformation à la place de la peau.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BodyStudy {
    /// Ce qui est montré.
    pub view: StudyView,
}

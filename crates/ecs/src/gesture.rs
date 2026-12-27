//! Ce que fait un corps quand il ne marche pas (phase 202) : grimper, nager, prendre son élan,
//! porter lourd, s'essouffler. Écrit par la machine qui décide, à partir de l'état du personnage ;
//! chaque écran en tire la pose des bras et des jambes.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::component::Component;

/// Nom de [`Gesture`] dans les scènes, scripts et outils.
pub const GESTURE: &str = "Gesture";

/// Geste du corps entier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GestureKind {
    /// Il marche, court ou se tient debout.
    #[default]
    None,
    /// Paroi à prises : trois appuis sur quatre.
    ClimbWall,
    /// Échelle.
    ClimbLadder,
    /// Tronc, poteau ou corde.
    ClimbPole,
    /// Il se hisse sur un rebord.
    Hoist,
    /// Nage sur place, tête dehors.
    Tread,
    /// Crawl.
    Crawl,
    /// Brasse, tête dehors.
    Breaststroke,
    /// Nage sous l'eau.
    Dive,
    /// Il flotte ou coule sans nager.
    Drift,
    /// Ses jambes poussent sur le sol pour sauter.
    Push,
}

/// Geste d'un personnage. Nombres arrondis : un corps qui grimpe à la même allure n'envoie rien.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Gesture {
    /// Ce qu'il fait.
    pub kind: GestureKind,
    /// Paroi : direction qui en sort.
    #[serde(skip_serializing_if = "is_zero")]
    pub normal: Vec3,
    /// Buste penché par la charge (degrés) : en avant si elle est dans le dos, en arrière si elle
    /// est dans les bras.
    pub lean: f32,
    /// Part de sa réserve d'effort dépensée, de 0 (frais) à 1 (épuisé).
    pub tired: f32,
    /// Élan : durée de la poussée des jambes (s).
    pub push: f32,
}

fn is_zero(v: &Vec3) -> bool {
    *v == Vec3::ZERO
}

impl Gesture {
    /// Rien à montrer : debout, frais et les mains vides.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        *self == Self::default()
    }

    /// Accroché à une paroi.
    #[must_use]
    pub fn climbs(&self) -> bool {
        matches!(
            self.kind,
            GestureKind::ClimbWall
                | GestureKind::ClimbLadder
                | GestureKind::ClimbPole
                | GestureKind::Hoist
        )
    }

    /// Dans l'eau.
    #[must_use]
    pub fn swims(&self) -> bool {
        matches!(
            self.kind,
            GestureKind::Tread
                | GestureKind::Crawl
                | GestureKind::Breaststroke
                | GestureKind::Dive
                | GestureKind::Drift
        )
    }
}

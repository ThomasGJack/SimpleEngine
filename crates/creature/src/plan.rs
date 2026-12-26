//! Le corps d'une créature : tronc, pattes, tête et queue, en mètres et en kilogrammes.
//!
//! Repère du corps : l'avant est −Z, la droite +X, le haut +Y, l'origine au centre du tronc.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::CreatureError;

/// Version du format `.secreature`.
pub const PLAN_VERSION: u32 = 1;
/// Pattes au plus.
pub const MAX_LEGS: usize = 12;

/// Part de la plante en avant de la cheville.
pub(crate) const TOES: f32 = 0.7;

/// Vers où pointe le genou.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Bend {
    /// Vers l'avant (humain, patte arrière d'un quadrupède).
    #[default]
    Front,
    /// Vers l'arrière (oiseau, patte avant d'un quadrupède).
    Back,
    /// Vers le haut et le dehors (araignée, insecte, crabe).
    Up,
}

/// Une patte : hanche, genou, bout.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Leg {
    /// Attache au tronc (m, repère du corps).
    pub hip: Vec3,
    /// Bout de la patte au repos (m, repère du corps).
    pub foot: Vec3,
    /// Longueur de la cuisse (m).
    pub upper: f32,
    /// Longueur du bas de patte (m).
    pub lower: f32,
    /// Rayon de la patte (m).
    pub radius: f32,
    /// Longueur de la plante du pied (m) ; 0 : la patte finit en pointe.
    #[serde(default)]
    pub sole: f32,
    /// Côté du genou.
    #[serde(default)]
    pub bend: Bend,
}

/// Le corps entier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreaturePlan {
    /// Version du format.
    pub version: u32,
    /// Nom.
    pub name: String,
    /// Phrase d'origine, si la créature a été décrite.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// Masse totale (kg).
    pub mass: f32,
    /// Tronc : largeur, hauteur, longueur (m).
    pub body: Vec3,
    /// Répartition du poids : −1 tout à l'arrière, 0 au milieu, 1 tout à l'avant.
    #[serde(default)]
    pub front_weight: f32,
    /// Pattes.
    pub legs: Vec<Leg>,
    /// Diamètre de la tête (m), 0 sans tête.
    #[serde(default)]
    pub head: f32,
    /// Longueur de la queue (m), 0 sans queue.
    #[serde(default)]
    pub tail: f32,
    /// Force des muscles : 1 pour un animal de cette masse.
    #[serde(default = "one")]
    pub strength: f32,
    /// Couleur (RVB, 0 à 1).
    #[serde(default = "earth")]
    pub color: [f32; 3],
}

fn one() -> f32 {
    1.0
}

fn earth() -> [f32; 3] {
    [0.36, 0.26, 0.18]
}

impl Leg {
    /// De quel côté du corps : −1 à gauche, 1 à droite.
    #[must_use]
    pub fn side(&self) -> f32 {
        if self.hip.x < 0.0 { -1.0 } else { 1.0 }
    }

    /// Normale du plan de la patte : tourner autour d'elle plie le genou.
    #[must_use]
    pub fn hinge(&self) -> Vec3 {
        let down = (self.foot - self.hip).normalize_or(Vec3::NEG_Y);
        let pole = match self.bend {
            Bend::Front => Vec3::NEG_Z,
            Bend::Back => Vec3::Z,
            Bend::Up => Vec3::Y,
        };
        // Le genou est du côté de `pole` : la cuisse part vers lui, le bas de patte en revient.
        pole.cross(down)
            .try_normalize()
            .unwrap_or_else(|| down.any_orthonormal_vector())
    }
}

impl CreaturePlan {
    /// Hauteur des hanches au-dessus du bout des pattes (m) : l'échelle de tous les mouvements.
    #[must_use]
    pub fn leg_length(&self) -> f32 {
        let sum: f32 = self.legs.iter().map(|l| l.hip.y - l.foot.y).sum();
        (sum / self.legs.len().max(1) as f32).max(0.01)
    }

    /// Hauteur du centre du tronc, debout (m).
    #[must_use]
    pub fn stand_height(&self) -> f32 {
        let lowest = self.legs.iter().map(|l| l.radius - l.foot.y).sum::<f32>();
        lowest / self.legs.len().max(1) as f32
    }

    /// Allure de voyage (m/s) : nombre de Froude de 0,2, le pas tranquille des animaux.
    #[must_use]
    pub fn cruise_speed(&self) -> f32 {
        (0.2 * 9.81 * self.leg_length()).sqrt()
    }

    /// Vérifie le corps.
    ///
    /// # Errors
    /// Ce qui ne va pas, et la valeur attendue.
    pub fn validate(&self) -> Result<(), CreatureError> {
        let bad = |what: String| Err(CreatureError::Plan(self.name.clone(), what));
        if self.version != PLAN_VERSION {
            return bad(format!(
                "version {} (version actuelle : {PLAN_VERSION})",
                self.version
            ));
        }
        if !(2..=MAX_LEGS).contains(&self.legs.len()) {
            return bad(format!(
                "{} patte(s) (attendu : 2 à {MAX_LEGS})",
                self.legs.len()
            ));
        }
        if !(0.05..=20_000.0).contains(&self.mass) {
            return bad(format!(
                "masse de {} kg (attendu : 0,05 à 20 000)",
                self.mass
            ));
        }
        if !(self.body.is_finite()
            && self.body.min_element() >= 0.01
            && self.body.max_element() <= 20.0)
        {
            return bad(format!(
                "tronc de {} m (attendu : 0,01 à 20 par côté)",
                self.body
            ));
        }
        if !(-1.0..=1.0).contains(&self.front_weight) || !(0.1..=5.0).contains(&self.strength) {
            return bad(format!(
                "front_weight {} (attendu : −1 à 1) ou strength {} (attendu : 0,1 à 5)",
                self.front_weight, self.strength
            ));
        }
        let extras = [self.head, self.tail];
        if extras.iter().any(|x| !(0.0..=20.0).contains(x)) {
            return bad(format!(
                "tête de {} m, queue de {} m (attendu : 0 à 20)",
                self.head, self.tail
            ));
        }
        for (i, leg) in self.legs.iter().enumerate() {
            let n = i + 1;
            let sizes = [leg.upper, leg.lower, leg.radius];
            if !(leg.hip.is_finite() && leg.foot.is_finite())
                || sizes.iter().any(|s| !(0.002..=20.0).contains(s))
                || !(0.0..=5.0).contains(&leg.sole)
            {
                return bad(format!("patte {n} : mesure absente ou hors limites"));
            }
            if leg.foot.y > leg.hip.y - 0.02 || leg.foot.y > -0.5 * self.body.y {
                return bad(format!(
                    "patte {n} : son bout ({} m) doit être sous la hanche et sous le ventre",
                    leg.foot.y
                ));
            }
            let reach = leg.foot.distance(leg.hip);
            let (most, least) = (leg.upper + leg.lower, (leg.upper - leg.lower).abs());
            if reach > most * 0.985 || reach < least * 1.05 {
                return bad(format!(
                    "patte {n} : le bout est à {reach:.2} m de la hanche, la patte en couvre {:.2} à {:.2}",
                    least * 1.05,
                    most * 0.985
                ));
            }
        }
        // Le poids doit pouvoir tomber entre les appuis.
        let (front, back) = self.legs.iter().fold((f32::MAX, f32::MIN), |(a, b), l| {
            (
                a.min(l.foot.z - TOES * l.sole),
                b.max(l.foot.z + (1.0 - TOES) * l.sole),
            )
        });
        let (left, right) = self.legs.iter().fold((f32::MAX, f32::MIN), |(a, b), l| {
            (a.min(l.foot.x), b.max(l.foot.x))
        });
        let centre = self.centre_of_mass();
        if !(front..=back).contains(&centre.z) || !(left..=right).contains(&centre.x) {
            return bad(format!(
                "le poids tombe en ({:.2}, {:.2}), hors des appuis (x de {left:.2} à {right:.2}, z de {front:.2} à {back:.2})",
                centre.x, centre.z
            ));
        }
        Ok(())
    }

    /// Part de la masse dans une patte.
    #[must_use]
    pub fn leg_mass(&self) -> f32 {
        // Des pattes d'animaux : un quart à un tiers de la masse en tout.
        self.mass * 0.3 / self.legs.len().max(1) as f32
    }

    /// Masse du tronc, tête et queue comprises (kg).
    #[must_use]
    pub fn trunk_mass(&self) -> f32 {
        self.mass - self.leg_mass() * self.legs.len() as f32
    }

    /// Centre de masse du tronc (m, repère du corps).
    #[must_use]
    pub fn trunk_centre(&self) -> Vec3 {
        Vec3::new(
            0.0,
            -0.1 * self.body.y,
            -0.3 * self.front_weight * self.body.z,
        )
    }

    /// Centre de masse du corps entier, au repos (m, repère du corps).
    #[must_use]
    pub fn centre_of_mass(&self) -> Vec3 {
        let legs: Vec3 = self
            .legs
            .iter()
            .map(|l| (l.hip + l.foot) * 0.5 * self.leg_mass())
            .sum();
        (legs + self.trunk_centre() * self.trunk_mass()) / self.mass
    }

    /// Lit un fichier `.secreature` (JSON).
    ///
    /// # Errors
    /// JSON illisible ou corps impossible.
    pub fn from_json(text: &str) -> Result<Self, CreatureError> {
        let plan: Self =
            serde_json::from_str(text).map_err(|e| CreatureError::Json(e.to_string()))?;
        plan.validate()?;
        Ok(plan)
    }

    /// Texte d'un fichier `.secreature`.
    ///
    /// # Errors
    /// Valeur non représentable (NaN).
    pub fn to_json(&self) -> Result<String, CreatureError> {
        serde_json::to_string_pretty(self).map_err(|e| CreatureError::Json(e.to_string()))
    }
}

impl CreaturePlan {
    /// Centre de la tête (m, repère du corps).
    #[must_use]
    pub fn head_place(&self) -> Vec3 {
        Vec3::new(
            0.0,
            0.25 * self.body.y,
            -0.5 * self.body.z - 0.35 * self.head,
        )
    }
}

//! Frottement et rebond : mesurés par paire, calculés pour les métaux, sinon signalés.

use serde::Serialize;

use crate::{Library, Material, Origin, Property, Sourced};

/// Frottement pris par le moteur quand rien n'a été mesuré.
const DEFAULT_FRICTION: f64 = 0.5;
/// Rebond pris par le moteur quand rien n'a été mesuré.
const DEFAULT_RESTITUTION: f64 = 0.1;
/// Vitesse d'impact de référence (m/s) des rebonds donnés sans vitesse.
const REFERENCE_SPEED: f64 = 1.0;

/// État des surfaces en contact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    /// Sec.
    #[default]
    Dry,
    /// Mouillé à l'eau.
    Wet,
    /// Huilé.
    Lubricated,
}

impl Surface {
    /// État depuis son nom de fichier : `dry`, `wet` ou `lubricated`.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "dry" => Self::Dry,
            "wet" => Self::Wet,
            "lubricated" => Self::Lubricated,
            _ => return None,
        })
    }
}

/// Frottement mesuré entre deux matières.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FrictionPair {
    /// Première matière (identifiant ou classe).
    pub a: String,
    /// Seconde matière.
    pub b: String,
    /// État des surfaces.
    pub surface: Surface,
    /// Coefficient statique, plus petite et plus grande mesures.
    #[serde(rename = "static")]
    pub static_friction: Option<[f64; 2]>,
    /// Coefficient dynamique.
    #[serde(rename = "kinetic")]
    pub kinetic_friction: Option<[f64; 2]>,
    /// Source.
    pub source: String,
}

/// Rebond mesuré d'une bille sur une cible.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReboundPair {
    /// Matière de la bille.
    pub ball: String,
    /// Matière de la cible.
    pub target: String,
    /// Rapport des vitesses après et avant le choc.
    pub restitution: [f64; 2],
    /// Vitesse d'impact (m/s).
    pub speed: f64,
    /// Source.
    pub source: String,
}

/// Contact entre deux matériaux.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Contact {
    /// Frottement au départ du glissement.
    pub static_friction: Sourced,
    /// Frottement pendant le glissement.
    pub kinetic_friction: Sourced,
    /// Rebond.
    pub restitution: Sourced,
}

/// Réglages physiques d'un matériau pris seul, pour un collider à un seul coefficient.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PhysicsProfile {
    /// Masse volumique (kg/m³).
    pub density: Sourced,
    /// Frottement.
    pub friction: Sourced,
    /// Rebond.
    pub restitution: Sourced,
}

fn middle(range: [f64; 2]) -> f64 {
    (range[0] + range[1]) / 2.0
}

/// Rang de la paire (plus petit = plus précis), ou `None` si elle ne convient pas.
fn rank(a: &Material, b: &Material, first: &str, second: &str) -> Option<usize> {
    let position = |m: &Material, name: &str| m.classes().position(|c| c == name);
    let straight = position(a, first).zip(position(b, second));
    let swapped = position(b, first).zip(position(a, second));
    [straight, swapped]
        .into_iter()
        .flatten()
        .map(|(i, j)| i + j)
        .min()
}

/// Rebond de deux solides élastoplastiques (Johnson, *Contact Mechanics*, éq. 11.46), pour
/// une bille du plus mou des deux.
///
/// `pressure` est la pression d'écoulement dynamique du plus mou en Pa (sa dureté, soit
/// environ trois fois sa limite élastique), `reduced_modulus` vaut
/// `1 / ((1-ν₁²)/E₁ + (1-ν₂²)/E₂)` en Pa, `density` est celle de la bille en kg/m³ et
/// `speed` la vitesse d'impact en m/s. Le rayon se simplifie pour une bille pleine.
#[must_use]
pub fn impact_restitution(pressure: f64, reduced_modulus: f64, density: f64, speed: f64) -> f64 {
    use std::f64::consts::PI;
    if speed <= 0.0 {
        return 1.0;
    }
    let shape = 3.0 * PI.powf(1.25) * 4f64.powf(0.75) / 10.0;
    let energy = 2.0 / 3.0 * PI * density * speed * speed / pressure;
    (shape * pressure / reduced_modulus * energy.powf(-0.25))
        .sqrt()
        .min(1.0)
}

/// Pression d'écoulement d'un métal (Pa) : dureté mesurée, sinon trois fois la limite élastique.
fn flow_pressure(material: &Material) -> Option<f64> {
    material
        .value(Property::YieldStrength)
        .map(|v| 3.0 * v)
        .or_else(|| material.value(Property::HardnessVickers))
        .or_else(|| material.value(Property::HardnessBrinell))
        .map(|mpa| mpa * 1e6)
}

/// `(1-ν²)/E` en 1/Pa, et `true` si le coefficient de Poisson est inconnu (0,3 pris).
fn compliance(material: &Material) -> Option<(f64, bool)> {
    let young = material.value(Property::YoungModulus)? * 1e9;
    let poisson = material.value(Property::PoissonRatio);
    let nu = poisson.unwrap_or(0.3);
    Some(((1.0 - nu * nu) / young, poisson.is_none()))
}

impl Library {
    fn friction_pair(
        &self,
        a: &Material,
        b: &Material,
        surface: Surface,
        kinetic: bool,
    ) -> Option<Sourced> {
        self.friction_pairs()
            .iter()
            .filter(|p| p.surface == surface)
            .filter_map(|p| {
                let range = if kinetic {
                    p.kinetic_friction
                } else {
                    p.static_friction
                }?;
                Some((rank(a, b, &p.a, &p.b)?, p, range))
            })
            .min_by_key(|(rank, _, _)| *rank)
            .map(|(_, p, range)| {
                Sourced::new(
                    middle(range),
                    Origin::Measured,
                    format!(
                        "{} sur {} ({} à {}), {}",
                        p.a, p.b, range[0], range[1], p.source
                    ),
                )
            })
    }

    /// Frottement d'une matière contre elle-même, sinon moyenne de ses paires mesurées.
    fn own_friction(&self, material: &Material, surface: Surface) -> Option<Sourced> {
        for kinetic in [false, true] {
            if let Some(found) = self.friction_pair(material, material, surface, kinetic) {
                return Some(found);
            }
        }
        // Classe la plus précise du matériau qui figure dans la table.
        for class in material.classes() {
            let values: Vec<f64> = self
                .friction_pairs()
                .iter()
                .filter(|p| p.surface == surface && (p.a == class || p.b == class))
                .filter_map(|p| p.static_friction.or(p.kinetic_friction))
                .map(middle)
                .collect();
            if !values.is_empty() {
                return Some(Sourced::new(
                    values.iter().sum::<f64>() / values.len() as f64,
                    Origin::Estimated,
                    format!(
                        "moyenne de {} paire(s) mesurée(s) avec « {class} »",
                        values.len()
                    ),
                ));
            }
        }
        None
    }

    fn friction_or_guess(
        &self,
        a: &Material,
        b: &Material,
        surface: Surface,
        kinetic: bool,
    ) -> Sourced {
        if let Some(found) = self.friction_pair(a, b, surface, kinetic) {
            return found;
        }
        if let Some(mut other) = self.friction_pair(a, b, surface, !kinetic) {
            other.origin = Origin::Estimated;
            other.detail = format!(
                "coefficient {} jamais mesuré, l'autre est repris : {}",
                if kinetic { "dynamique" } else { "statique" },
                other.detail
            );
            return other;
        }
        if surface != Surface::Dry {
            let mut dry = self.friction_or_guess(a, b, Surface::Dry, kinetic);
            dry.origin = dry.origin.max_uncertainty(Origin::Estimated);
            dry.detail = format!("jamais mesuré dans cet état, valeur à sec : {}", dry.detail);
            return dry;
        }
        match (self.own_friction(a, surface), self.own_friction(b, surface)) {
            (Some(x), Some(y)) => Sourced::new(
                (x.value * y.value).sqrt(),
                Origin::Estimated,
                format!(
                    "paire jamais mesurée ; moyenne géométrique de {} et {}",
                    a.name_fr, b.name_fr
                ),
            ),
            _ => Sourced::new(
                DEFAULT_FRICTION,
                Origin::EngineDefault,
                "paire jamais mesurée, valeur par défaut du moteur",
            ),
        }
    }

    fn restitution(&self, a: &Material, b: &Material, speed: f64) -> Option<Sourced> {
        let measured = self
            .rebound_pairs()
            .iter()
            .filter_map(|p| Some((rank(a, b, &p.ball, &p.target)?, p)))
            .min_by_key(|(rank, _)| *rank);
        if let Some((_, p)) = measured {
            return Some(Sourced::new(
                middle(p.restitution),
                Origin::Measured,
                format!(
                    "bille de {} sur {} à {} m/s, {}",
                    p.ball, p.target, p.speed, p.source
                ),
            ));
        }
        if !(a.is("metal") && b.is("metal")) {
            return None;
        }
        let ((ca, guess_a), (cb, guess_b)) = compliance(a).zip(compliance(b))?;
        let (pa, pb) = flow_pressure(a).zip(flow_pressure(b))?;
        let (pressure, softer) = if pa <= pb { (pa, a) } else { (pb, b) };
        let density = softer.value(Property::Density)?;
        let assumed = if guess_a || guess_b {
            ", coefficient de Poisson supposé 0,3"
        } else {
            ""
        };
        Some(Sourced::new(
            impact_restitution(pressure, 1.0 / (ca + cb), density, speed),
            Origin::Computed,
            format!("choc élastoplastique de Johnson à {speed} m/s{assumed}"),
        ))
    }

    /// Frottement et rebond entre deux matériaux.
    ///
    /// Une paire mesurée est toujours préférée, de la plus précise (`copper`/`steel`) à la
    /// plus large (`wood`/`metal`). Une paire jamais mesurée reste utilisable, mais son
    /// [`Origin`] vaut [`Origin::Estimated`] ou [`Origin::EngineDefault`].
    #[must_use]
    pub fn contact(&self, a: &Material, b: &Material, surface: Surface) -> Contact {
        self.contact_at(a, b, surface, REFERENCE_SPEED)
    }

    /// Comme [`Library::contact`], à une vitesse d'impact donnée (m/s) : le rebond calculé
    /// des métaux baisse quand la vitesse monte.
    #[must_use]
    pub fn contact_at(&self, a: &Material, b: &Material, surface: Surface, speed: f64) -> Contact {
        let restitution = self.restitution(a, b, speed).unwrap_or_else(|| {
            match (self.own_restitution(a), self.own_restitution(b)) {
                (Some(x), Some(y)) => Sourced::new(
                    x.value.min(y.value),
                    Origin::Estimated,
                    "paire jamais mesurée ; rebond du matériau qui rebondit le moins",
                ),
                _ => default_restitution(),
            }
        });
        Contact {
            static_friction: self.friction_or_guess(a, b, surface, false),
            kinetic_friction: self.friction_or_guess(a, b, surface, true),
            restitution,
        }
    }

    /// Rebond d'une bille de ce matériau sur du béton, sinon sur lui-même.
    fn own_restitution(&self, material: &Material) -> Option<Sourced> {
        self.material("concrete")
            .ok()
            .and_then(|concrete| self.restitution(material, concrete, REFERENCE_SPEED))
            .or_else(|| self.restitution(material, material, REFERENCE_SPEED))
    }

    /// Densité, frottement et rebond d'un matériau pris seul.
    ///
    /// Un collider ne porte qu'un coefficient de chaque : on prend le frottement du matériau
    /// contre lui-même et son rebond sur du béton (à défaut, sur lui-même). Pour une paire
    /// précise, utiliser [`Library::contact`].
    #[must_use]
    pub fn physics(&self, material: &Material, wet: bool) -> PhysicsProfile {
        let density = material.get(Property::Density).map_or_else(
            || {
                Sourced::new(
                    1000.0,
                    Origin::EngineDefault,
                    "densité inconnue, celle de l'eau est prise",
                )
            },
            |q| Sourced::new(q.value, Origin::Measured, q.source.clone()),
        );
        let surface = if wet { Surface::Wet } else { Surface::Dry };
        let friction = self
            .own_friction(material, surface)
            .or_else(|| {
                let mut dry = self.own_friction(material, Surface::Dry)?;
                dry.origin = dry.origin.max_uncertainty(Origin::Estimated);
                dry.detail = format!("jamais mesuré mouillé, valeur à sec : {}", dry.detail);
                Some(dry)
            })
            .unwrap_or_else(|| {
                Sourced::new(
                    DEFAULT_FRICTION,
                    Origin::EngineDefault,
                    "jamais mesuré, valeur par défaut du moteur",
                )
            });
        PhysicsProfile {
            density,
            friction,
            restitution: self
                .own_restitution(material)
                .unwrap_or_else(default_restitution),
        }
    }
}

fn default_restitution() -> Sourced {
    Sourced::new(
        DEFAULT_RESTITUTION,
        Origin::EngineDefault,
        "jamais mesuré, valeur par défaut du moteur",
    )
}

impl Origin {
    /// La moins sûre des deux origines.
    fn max_uncertainty(self, other: Self) -> Self {
        if (self as u8) >= (other as u8) {
            self
        } else {
            other
        }
    }
}

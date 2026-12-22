//! Ce que porte une section, d'après sa matière réelle, et comment elle cède.
//!
//! - Matière fragile (verre, pierre, béton nu, bois) : contrainte de flexion élastique,
//!   `M = f·I/c` ; la compression referme les fissures et porte jusqu'au bord de la section.
//! - Métal : moment plastique `M = f·Z`, puis rotation jusqu'à l'allongement de rupture.
//! - Béton armé : `M = As·fy·z + N·h/2·(1 − N/(fc·A))` (section à nappes symétriques), avec le
//!   cisaillement de l'ACI 318, puis rotation limitée (EN 1992-1-1, 5.6.3).
//! - Poteau : compression réduite par le flambement (Euler et Rankine).

use std::f64::consts::PI;

use se_matter::{Library, Property};
use serde::Serialize;

use crate::strength::value;

/// Limite élastique des armatures B500 (Pa, EN 10080).
pub const REBAR_YIELD: f64 = 500e6;
/// Rotation d'une rotule de béton armé avant rupture (rad, EN 1992-1-1, figure 5.6N : 5 à
/// 35 mrad ; section peu armée et peu comprimée).
pub const CONCRETE_ROTATION: f64 = 0.03;
/// Bras de levier entre les deux nappes d'armatures, en part de la hauteur.
const LEVER: f64 = 0.8;
/// Part des armatures en travers (cadres), rapportée aux armatures en long.
const STIRRUPS: f64 = 0.25;
/// Frottement entre deux éléments simplement posés.
const RESTING_FRICTION: f64 = 0.6;

/// Le bois écrasé en travers des fibres se densifie : il porte bien plus que sa limite de
/// tassement avant de se fendre (valeur estimée).
const PACKING: f64 = 6.0;

/// Lois de rupture d'une matière, en unités SI.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Law {
    /// Matériau.
    pub material: String,
    /// Famille.
    pub family: String,
    /// Module d'Young (Pa).
    pub young: f64,
    /// Coefficient de Poisson.
    pub poisson: f64,
    /// Densité (kg/m³).
    pub density: f64,
    /// Traction (Pa) ; limite élastique pour un métal.
    pub tension: f64,
    /// Flexion (Pa) ; limite élastique pour un métal.
    pub bending: f64,
    /// Compression (Pa).
    pub compression: f64,
    /// Cisaillement (Pa).
    pub shear: f64,
    /// Traction et compression en travers des fibres (Pa).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub across: Option<(f64, f64)>,
    /// Métal : résistance à la rupture (Pa) et allongement à la rupture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ductile: Option<(f64, f64)>,
    /// Valeurs jamais mesurées, avec ce qui est pris à la place.
    pub assumptions: Vec<String>,
}

impl Law {
    /// Lois du matériau `name`.
    ///
    /// # Errors
    /// Matériau inconnu ou trop souple pour porter.
    pub fn of(library: &Library, name: &str) -> Result<Self, String> {
        let material = library.material(name).map_err(|e| e.to_string())?;
        let family = material.family.clone();
        if matches!(
            family.as_str(),
            "rubber" | "textile" | "leather" | "tissue" | "liquid" | "gas" | "paper"
        ) {
            return Err(format!(
                "« {} » ne porte pas de charge dans une structure. Matières porteuses : béton, \
                 brique, pierre, bois, verre, acier et autres métaux",
                material.name_fr
            ));
        }
        let mut notes = Vec::new();
        let missing = |p: Property| {
            format!(
                "« {} » : {} inconnue, impossible de calculer une structure",
                material.name_fr,
                p.label()
            )
        };
        let mut get = |p: Property| value(library, material, p, &mut notes);
        let young =
            get(Property::YoungModulus).ok_or_else(|| missing(Property::YoungModulus))? * 1e9;
        let density = library.physics(material, false).density.value;
        let poisson = material.value(Property::PoissonRatio).unwrap_or(0.25);
        let base = |tension, bending, compression, shear, across, ductile, notes| Self {
            material: material.id.clone(),
            family: family.clone(),
            young,
            poisson,
            density,
            tension,
            bending,
            compression,
            shear,
            across,
            ductile,
            assumptions: notes,
        };
        let cast = material.id.starts_with("cast_iron_gjl") || material.id == "cast_iron";
        if family == "metal" && !cast {
            let yields =
                get(Property::YieldStrength).ok_or_else(|| missing(Property::YieldStrength))? * 1e6;
            let breaks = get(Property::TensileStrength).map_or(1.3 * yields, |v| v * 1e6);
            let strain = if material.tags.iter().any(|t| t == "steel") {
                0.22
            } else if material.id.contains("alumin") {
                0.12
            } else {
                0.15
            };
            notes.push(format!(
                "allongement à la rupture : {:.0} % (ordre de grandeur de la famille, EN 10025 \
                 pour l'acier de construction)",
                strain * 100.0
            ));
            return Ok(base(
                yields,
                yields,
                yields,
                yields / 3.0_f64.sqrt(),
                None,
                Some((breaks.max(1.01 * yields), strain)),
                notes,
            ));
        }
        let wood = family == "wood";
        let first = if wood {
            Property::BendingStrength
        } else {
            Property::TensileStrength
        };
        let bending = match material
            .value(Property::BendingStrength)
            .or_else(|| material.value(Property::TensileStrength))
        {
            Some(v) => v,
            None => get(first).ok_or_else(|| missing(first))?,
        } * 1e6;
        let tension = material
            .value(Property::TensileStrength)
            .map_or(bending, |v| v * 1e6);
        let compression = get(Property::CompressiveStrength).map_or(10.0 * bending, |v| v * 1e6);
        let shear = if wood {
            get(Property::ShearStrength).map(|v| v * 1e6)
        } else {
            material.value(Property::ShearStrength).map(|v| v * 1e6)
        }
        .unwrap_or(bending);
        let across = if wood {
            let t = get(Property::TensileStrengthPerpendicular).map_or(0.04 * bending, |v| v * 1e6);
            let c = get(Property::CompressiveStrengthPerpendicular)
                .map_or(0.15 * compression, |v| v * 1e6);
            Some((t, c))
        } else {
            None
        };
        Ok(base(
            tension,
            bending,
            compression,
            shear,
            across,
            None,
            notes,
        ))
    }

    /// Module de cisaillement (Pa).
    #[must_use]
    pub fn rigidity(&self) -> f64 {
        self.young / (2.0 * (1.0 + self.poisson))
    }

    /// Peut plier en restant entier.
    #[must_use]
    pub fn bends(&self) -> bool {
        self.ductile.is_some()
    }
}

/// Section rectangulaire, pleine ou creuse. `u` et `v` : côtés (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Section {
    /// Côté le long du premier axe.
    pub u: f64,
    /// Côté le long du second axe.
    pub v: f64,
    /// Épaisseur des parois d'un profil creux.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall: Option<f64>,
}

impl Section {
    /// Section pleine.
    #[must_use]
    pub fn full(u: f64, v: f64) -> Self {
        Self { u, v, wall: None }
    }

    fn hole(&self) -> (f64, f64) {
        match self.wall {
            Some(t) if 2.0 * t < self.u.min(self.v) => (self.u - 2.0 * t, self.v - 2.0 * t),
            _ => (0.0, 0.0),
        }
    }

    /// Aire (m²).
    #[must_use]
    pub fn area(&self) -> f64 {
        let (a, b) = self.hole();
        self.u * self.v - a * b
    }

    /// Moments quadratiques (m⁴) : flexion qui étire le long de `u`, puis de `v`.
    #[must_use]
    pub fn inertia(&self) -> (f64, f64) {
        let (a, b) = self.hole();
        let i = |h: f64, w: f64| w * h * h * h / 12.0;
        (i(self.u, self.v) - i(a, b), i(self.v, self.u) - i(b, a))
    }

    /// Modules plastiques (m³), mêmes sens que [`Section::inertia`].
    #[must_use]
    pub fn plastic(&self) -> (f64, f64) {
        let (a, b) = self.hole();
        let z = |h: f64, w: f64| w * h * h / 4.0;
        (z(self.u, self.v) - z(a, b), z(self.v, self.u) - z(b, a))
    }

    /// Constante de torsion (m⁴) : Bredt pour un tube, série de Saint-Venant sinon.
    #[must_use]
    pub fn torsion(&self) -> f64 {
        let (a, b) = self.hole();
        if a > 0.0 && b > 0.0 {
            let t = self.wall.unwrap_or(0.0);
            let (u, v) = (self.u - t, self.v - t);
            return 2.0 * t * (u * v) * (u * v) / (u + v);
        }
        let (long, short) = (self.u.max(self.v), self.u.min(self.v));
        let r = short / long;
        long * short * short * short * (1.0 / 3.0 - 0.21 * r * (1.0 - r * r * r * r / 12.0))
    }

    /// Plus petit rayon de giration (m).
    #[must_use]
    pub fn gyration(&self) -> f64 {
        let (a, b) = self.inertia();
        (a.min(b) / self.area()).sqrt()
    }
}

/// Efforts dans une section : traction positive, cisaillement et flexion selon `u` et `v`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Forces {
    /// Effort normal (N).
    pub axial: f64,
    /// Efforts tranchants (N).
    pub shear: [f64; 2],
    /// Torsion (N·m).
    pub twist: f64,
    /// Moments (N·m) qui étirent la matière le long de `u`, puis de `v`.
    pub bending: [f64; 2],
}

/// Ce qui cède.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Flexion.
    #[default]
    Bending,
    /// Traction.
    Tension,
    /// Écrasement.
    Compression,
    /// Cisaillement ou torsion.
    Shear,
    /// Flambement.
    Buckling,
}

/// Part de la résistance employée : au-delà de 1, la section cède.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Demand {
    /// Flexion et effort normal.
    pub bending: f64,
    /// Plus fort taux des modes sans rotule : cisaillement, écrasement, arrachement.
    pub brittle: f64,
    /// Mode de ce taux.
    pub mode: Mode,
}

impl Demand {
    /// Plus fort taux.
    #[must_use]
    pub fn worst(&self) -> f64 {
        self.bending.max(self.brittle)
    }

    /// Mode du plus fort taux.
    #[must_use]
    pub fn worst_mode(&self) -> Mode {
        if self.bending >= self.brittle {
            Mode::Bending
        } else {
            self.mode
        }
    }
}

/// Section et matière d'un joint entre deux cellules.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Capacity {
    /// Section.
    pub section: Section,
    /// Part de la résistance réelle qui reste.
    pub strength: f64,
    /// Armatures en long, en part de la section.
    pub rebar: f64,
    /// Résistance imposée des joints (Pa) : mortier.
    pub joint: Option<f64>,
    /// Simplement posé : ni traction ni flexion, un frottement.
    pub resting: bool,
    /// La section coupe les fibres du bois (`true`) ou les sépare.
    pub along_grain: bool,
    /// Longueur libre de l'élément comprimé (m).
    pub length: f64,
}

impl Capacity {
    /// Taux d'emploi sous `f`.
    #[must_use]
    pub fn demand(&self, law: &Law, f: &Forces) -> Demand {
        let s = self.strength.max(1e-6);
        let area = self.section.area().max(1e-9);
        let (tension, compression) = match law.across {
            Some(a) if !self.along_grain => a,
            _ => (law.tension, law.compression),
        };
        let bending = match law.across {
            Some((t, _)) if !self.along_grain => t,
            _ => law.bending,
        };
        let (tension, bending, shear) = match self.joint {
            Some(j) => (j, j, j),
            None => (tension, bending, law.shear),
        };
        let push = (-f.axial).max(0.0);
        let pull = f.axial.max(0.0);
        let steel = self.rebar * area * REBAR_YIELD * s;
        // Écrasement, réduit par l'élancement.
        // En travers des fibres, le bois se tasse et durcit sans céder.
        let packs = if law.across.is_some() && !self.along_grain {
            PACKING
        } else {
            1.0
        };
        let squash = compression * packs * area * s + steel;
        let euler = PI * PI * law.young * area * self.section.gyration().powi(2)
            / self.length.max(1e-3).powi(2);
        let crush = push / squash + push / euler;
        // Moment porté dans chaque sens.
        let (iu, iv) = self.section.inertia();
        let (zu, zv) = self.section.plastic();
        let load = push * (1.0 - (push / squash).min(1.0)) / 2.0;
        let cap = |i: f64, z: f64, h: f64| -> f64 {
            if self.resting {
                load * h
            } else if law.bends() {
                z * law.bending * s
            } else if self.rebar > 0.0 {
                0.5 * steel * LEVER * h + load * h
            } else {
                // La compression retarde la fissure ; une fois ouverte, elle retient encore
                // le bloc jusqu'à son bord.
                (2.0 * i / h * (bending * s + push / area)).max(load * h)
            }
        };
        let caps = [
            cap(iu, zu, self.section.u).max(1e-6),
            cap(iv, zv, self.section.v).max(1e-6),
        ];
        let mut bend = f.bending[0].abs() / caps[0] + f.bending[1].abs() / caps[1];
        let pulled = if self.resting {
            // Décollement franc : au-delà de quelques newtons, plus de contact.
            pull / 10.0
        } else {
            pull / (tension * area * s).max(steel)
        };
        if law.bends() {
            bend += push.max(pull) / (law.tension * area * s);
        }
        // Cisaillement (parabole : 1,5 fois la moyenne) et torsion.
        let across = (f.shear[0] * f.shear[0] + f.shear[1] * f.shear[1]).sqrt();
        let sheared = if self.resting {
            across / (RESTING_FRICTION * push).max(10.0)
        } else {
            let (long, short) = (
                self.section.u.max(self.section.v),
                self.section.u.min(self.section.v),
            );
            let twist = if self.section.wall.is_some() {
                f.twist.abs() * short / (2.0 * self.section.torsion())
            } else {
                f.twist.abs() * (3.0 + 1.8 * short / long) / (long * short * short)
            };
            if self.rebar > 0.0 {
                // ACI 318 : 0,17·√fc (MPa), et les cadres.
                let plain = 0.17e6 * (law.compression * 1e-6).sqrt();
                let tied = STIRRUPS * self.rebar * REBAR_YIELD;
                across / (0.9 * area * s * (plain + tied) + 0.3 * push)
                    + twist / (s * (2.0 * plain + tied))
            } else {
                // Une section comprimée frotte (Coulomb).
                (1.5 * across / area + twist) / (shear * s + 0.4 * push / area)
            }
        };
        let modes = [
            (sheared, Mode::Shear),
            (pulled, Mode::Tension),
            (
                crush,
                if push / euler > push / squash {
                    Mode::Buckling
                } else {
                    Mode::Compression
                },
            ),
        ];
        let (brittle, mode) = modes
            .into_iter()
            .fold((0.0, Mode::Shear), |a, b| if b.0 > a.0 { b } else { a });
        // La flexion s'ajoute à l'effort normal d'une matière fragile.
        if !law.bends() && !self.resting {
            bend += pulled;
        }
        Demand {
            bending: bend,
            brittle,
            mode,
        }
    }

    /// Rotation (rad) avant rupture d'une section qui plie ; `None` si elle casse net, l'infini
    /// si elle bascule sans rien rompre.
    #[must_use]
    pub fn rotation(&self, law: &Law) -> Option<f64> {
        if self.resting {
            return Some(f64::INFINITY);
        }
        // Allongement réparti sur une longueur égale à la hauteur : θ = 2·ε.
        law.ductile
            .map(|(_, strain)| 2.0 * strain)
            .or((self.rebar > 0.0).then_some(CONCRETE_ROTATION))
    }

    /// Moment plastique le plus faible (N·m) d'une section de métal ou de béton armé.
    #[must_use]
    pub fn plastic_moment(&self, law: &Law) -> f64 {
        let (zu, zv) = self.section.plastic();
        if law.bends() {
            zu.min(zv) * law.bending * self.strength
        } else {
            let h = self.section.u.min(self.section.v);
            0.5 * self.rebar * self.section.area() * REBAR_YIELD * LEVER * h * self.strength
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn law(name: &str) -> Law {
        Law::of(Library::builtin().unwrap(), name).unwrap()
    }

    fn capacity(u: f64, v: f64) -> Capacity {
        Capacity {
            section: Section::full(u, v),
            strength: 1.0,
            rebar: 0.0,
            joint: None,
            resting: false,
            along_grain: true,
            length: 1.0,
        }
    }

    fn moment(m: f64) -> Forces {
        Forces {
            bending: [m, 0.0],
            ..Forces::default()
        }
    }

    #[test]
    fn known_sections_carry_their_textbook_moment() {
        // Pin 5 × 15 cm : W = b·h²/6.
        let pine = law("pine");
        let m = pine.bending * 0.05 * 0.15 * 0.15 / 6.0;
        let d = capacity(0.15, 0.05).demand(&pine, &moment(m));
        assert!(
            (d.worst() - 1.0).abs() < 1e-9 && d.worst_mode() == Mode::Bending,
            "{d:?}"
        );
        // Acier plein : Z = b·h²/4.
        let steel = law("steel");
        let m = 235e6 * 0.05 * 0.1 * 0.1 / 4.0;
        let d = capacity(0.1, 0.05).demand(&steel, &moment(m));
        assert!((d.worst() - 1.0).abs() < 1e-9, "{d:?}");
        // Tube 100 × 100 × 5 : I = 2,866e-6 m⁴, aire 19 cm².
        let tube = Section {
            wall: Some(0.005),
            ..Section::full(0.1, 0.1)
        };
        assert!((tube.inertia().0 / 2.866e-6 - 1.0).abs() < 1e-3);
        assert!((tube.area() - 19e-4).abs() < 1e-9);
        // Carré plein : J = 0,1406·a⁴.
        assert!((Section::full(1.0, 1.0).torsion() / 0.1406 - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_slender_post_buckles_at_the_euler_load() {
        let steel = law("steel");
        let mut c = capacity(0.02, 0.02);
        c.length = 4.0;
        let euler = PI * PI * steel.young * 0.02_f64.powi(4) / 12.0 / 16.0;
        let f = Forces {
            axial: -euler,
            ..Forces::default()
        };
        let d = c.demand(&steel, &f);
        assert!((1.0..1.02).contains(&d.brittle), "{d:?}");
        assert_eq!(d.mode, Mode::Buckling);
    }

    #[test]
    fn reinforced_concrete_carries_far_more_in_bending() {
        let concrete = law("concrete");
        let plain = capacity(0.5, 0.3);
        let bars = Capacity {
            rebar: 0.012,
            ..plain.clone()
        };
        let m = moment(150e3);
        assert!(plain.demand(&concrete, &m).worst() > 3.0);
        assert!(bars.demand(&concrete, &m).worst() < 1.0);
        assert!(plain.rotation(&concrete).is_none());
        assert!(bars.rotation(&concrete).is_some());
        assert!(Law::of(Library::builtin().unwrap(), "rubber").is_err());
    }

    #[test]
    fn a_resting_joint_tips_but_carries_no_tension() {
        let c = Capacity {
            resting: true,
            ..capacity(0.2, 0.2)
        };
        let concrete = law("concrete");
        let held = Forces {
            axial: -1000.0,
            bending: [99.0, 0.0],
            ..Forces::default()
        };
        assert!(c.demand(&concrete, &held).worst() < 1.0);
        let tipped = Forces {
            bending: [101.0, 0.0],
            ..held
        };
        assert!(c.demand(&concrete, &tipped).bending > 1.0);
        let lifted = Forces {
            axial: 100.0,
            ..Forces::default()
        };
        assert!(c.demand(&concrete, &lifted).brittle > 1.0);
    }
}

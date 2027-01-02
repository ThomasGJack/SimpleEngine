//! Ce que vaut une corde selon sa sorte et son diamètre.
//!
//! Chaque valeur est rapportée au carré du diamètre : une corde deux fois plus grosse pèse, tire et
//! tient quatre fois plus. Masse et rupture viennent des fiches de fabricants ou des tables de la
//! FAO citées sur chaque ligne ; ce qui est estimé est dit.

use se_ecs::RopeKind;
use se_matter::{Library, Property};

use crate::web::Law;

const DISC: f64 = std::f64::consts::FRAC_PI_4;

/// Grandeurs rapportées au diamètre `d` (m).
struct Data {
    /// Masse : kg/m par m².
    mass: f64,
    /// Rupture : N par m².
    strength: f64,
    /// Raideur : N par m².
    stretch: f64,
    /// Flexion : N·m² par m⁴.
    bend: f64,
    /// Fermeté du contact (N/m²).
    firmness: f64,
    friction: f64,
    /// Retard de la traction (s).
    lag: f64,
    /// Perte par radian d'oscillation.
    loss: f64,
    strands: f64,
    /// Usure (m³ par joule de frottement).
    wear: f64,
    /// Allongement où la gaine se tend, et sa raideur (N par m²).
    sheath: Option<(f64, f64)>,
    /// Diamètre hors tout, en diamètres.
    width: f64,
}

fn data(kind: RopeKind) -> Data {
    // Allongement à la rupture des cordages : 15 % pour le polyester, 12 % pour le chanvre
    // (valeurs courantes, estimées). Frottement, usure et flexion : estimés.
    let base = Data {
        mass: 0.0,
        strength: 0.0,
        stretch: 0.0,
        bend: 0.0,
        firmness: 5e7,
        friction: 0.5,
        lag: 1e-4,
        loss: 0.15,
        strands: 3.0,
        wear: 1e-12,
        sheath: None,
        width: 1.0,
    };
    match kind {
        // FAO : 1 mm, 0,98 g/m, 54 kgf.
        RopeKind::Twine => Data {
            mass: 980.0,
            strength: 5.296e8,
            stretch: 3.5e9,
            bend: 1e6,
            friction: 0.35,
            ..base
        },
        // FAO : chanvre, 10 mm, 66 g/m, 631 kgf.
        RopeKind::Rope => Data {
            mass: 660.0,
            strength: 6.188e7,
            stretch: 5.2e8,
            bend: 1e5,
            ..base
        },
        // Marlow, polyester à trois torons : 12 mm, 109 g/m, 22,27 kN.
        RopeKind::Polyester => Data {
            mass: 757.0,
            strength: 1.5465e8,
            stretch: 1.03e9,
            bend: 1e5,
            friction: 0.35,
            wear: 3e-13,
            ..base
        },
        // Katradis 6×19 âme textile, 1 770 N/mm² : 10 mm, 0,359 kg/m, 58,4 kN. Raideur : 100 GPa
        // sur la section d'acier (45,7 % du disque), estimée. Flexion : fils indépendants, puis
        // triplée pour leur frottement.
        RopeKind::SteelCable => Data {
            mass: 3590.0,
            strength: 5.84e8,
            stretch: 3.67e10,
            bend: 4e7,
            firmness: 2e9,
            friction: 0.2,
            loss: 0.05,
            strands: 6.0,
            wear: 2e-14,
            ..base
        },
        // Crosby, classe 80 : 8 mm, 1,4 kg/m, 80,6 kN ; soit 800 MPa sur les deux brins du
        // maillon. Raideur d'une chaîne sans étai : 0,854·10¹¹ d² (N), estimée.
        RopeKind::Chain => Data {
            mass: 21_900.0,
            strength: 1.26e9,
            stretch: 8.54e10,
            firmness: 5e9,
            friction: 0.3,
            loss: 0.05,
            strands: 2.0,
            wear: 2e-14,
            width: 3.4,
            ..base
        },
        // Marlow : 10 mm, 77 g/m, 8 à 12 kgf à 100 %. Southern Ropes : rompt à 500 kgf, une fois
        // la gaine tendue (vers 120 %, estimé).
        RopeKind::Bungee => Data {
            mass: 770.0,
            strength: 4.9e7,
            stretch: 1e6,
            firmness: 3e6,
            loss: 0.1,
            strands: 8.0,
            sheath: Some((1.2, 2.5e8)),
            ..base
        },
        // Caoutchouc armé de fils, paroi d'un sixième du diamètre : estimé.
        RopeKind::Hose => Data {
            mass: 520.0,
            strength: 4e6,
            stretch: 2e7,
            bend: 4e5,
            firmness: 5e6,
            friction: 0.6,
            loss: 0.2,
            strands: 1.0,
            ..base
        },
    }
}

/// Ce que vaut une sorte de corde.
pub trait RopeMatter: Sized {
    /// Loi d'une corde de diamètre `d` (m), faite de sa matière d'origine ou de `material`.
    ///
    /// # Errors
    /// Matière inconnue ou dont une grandeur manque, avec le remède.
    fn law(self, d: f64, material: Option<(&Library, &str)>) -> Result<Law, String>;
    /// Part pleine du disque de diamètre `d`.
    fn fill(self) -> f64;
    /// Contrainte de rupture de sa section pleine (Pa).
    fn stress(self) -> f64;
}

impl RopeMatter for RopeKind {
    fn law(self, d: f64, material: Option<(&Library, &str)>) -> Result<Law, String> {
        let x = data(self);
        let square = d * d;
        let mut law = Law {
            mass: x.mass * square,
            stretch: x.stretch * square,
            bend: x.bend * square * square,
            lag: x.lag,
            loss: x.loss,
            radius: 0.5 * x.width * d,
            firmness: x.firmness,
            friction: x.friction,
            strength: x.strength * square,
            most: f64::MAX,
            strands: x.strands,
            wear: x.wear,
            section: self.fill() * DISC * square,
            sheath: x.sheath.map(|(at, k)| (at, k * square)),
            rigid: false,
        };
        if let Some((library, name)) = material {
            let m = library.material(name).map_err(|e| e.to_string())?;
            let value = |p: Property| {
                m.value(p).ok_or_else(|| {
                    format!(
                        "« {name} » n'a pas de {} connu : choisir une autre matière, ou n'en donner \
                         aucune pour garder celle d'origine ({})",
                        p.label(),
                        self.label()
                    )
                })
            };
            law.mass = value(Property::Density)? * law.section;
            // Des fils tordus en corde rendent la moitié de la raideur de la matière.
            law.stretch = 0.5 * value(Property::YoungModulus)? * 1e9 * law.section;
            law.strength = value(Property::TensileStrength)? * 1e6 * law.section;
            law.sheath = None;
        }
        Ok(law)
    }

    fn fill(self) -> f64 {
        match self {
            // Deux brins de fil par maillon.
            Self::Chain => 2.0,
            // 58,4 kN pour 10 mm de fils à 1 770 MPa.
            Self::SteelCable => 0.42,
            Self::Hose => 0.55,
            _ => 0.7,
        }
    }

    fn stress(self) -> f64 {
        data(self).strength / (self.fill() * DISC)
    }
}

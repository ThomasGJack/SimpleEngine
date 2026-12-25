//! Ce que vaut une corde selon sa sorte et son diamètre.
//!
//! Chaque valeur est rapportée au carré du diamètre : une corde deux fois plus grosse pèse, tire et
//! tient quatre fois plus. Masse et rupture viennent des fiches de fabricants ou des tables de la
//! FAO citées sur chaque ligne ; ce qui est estimé est dit.

use se_matter::{Library, Property};
use serde::{Deserialize, Serialize};

use crate::web::Law;

const DISC: f64 = std::f64::consts::FRAC_PI_4;

/// Sorte de corde.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RopeKind {
    /// Ficelle de polyester retordue.
    Twine,
    /// Corde de chanvre à trois torons.
    #[default]
    Rope,
    /// Cordage de polyester à trois torons (marine, escalade, levage léger).
    Polyester,
    /// Câble d'acier 6×19, âme textile, fils de 1 770 MPa.
    SteelCable,
    /// Chaîne de levage à maillons courts, classe 80 ; le diamètre est celui du fil.
    Chain,
    /// Élastique gainé (sandow).
    Bungee,
    /// Tuyau souple.
    Hose,
}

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
    strands: f64,
    /// Usure (m³ par joule de frottement).
    wear: f64,
    /// Allongement où la gaine se tend, et sa raideur (N par m²).
    sheath: Option<(f64, f64)>,
    /// Diamètre hors tout, en diamètres.
    width: f64,
}

impl RopeKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 7] = [
        Self::Twine,
        Self::Rope,
        Self::Polyester,
        Self::SteelCable,
        Self::Chain,
        Self::Bungee,
        Self::Hose,
    ];

    /// Nom dans les fichiers.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Twine => "twine",
            Self::Rope => "rope",
            Self::Polyester => "polyester",
            Self::SteelCable => "steel_cable",
            Self::Chain => "chain",
            Self::Bungee => "bungee",
            Self::Hose => "hose",
        }
    }

    /// Nom en clair.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Twine => "ficelle",
            Self::Rope => "corde",
            Self::Polyester => "cordage",
            Self::SteelCable => "câble d'acier",
            Self::Chain => "chaîne",
            Self::Bungee => "élastique",
            Self::Hose => "tuyau",
        }
    }

    /// Diamètre courant (m).
    #[must_use]
    pub fn usual(self) -> f32 {
        match self {
            Self::Twine => 0.002,
            Self::Rope => 0.02,
            Self::Polyester | Self::SteelCable => 0.012,
            Self::Chain => 0.008,
            Self::Bungee => 0.01,
            Self::Hose => 0.025,
        }
    }

    fn data(self) -> Data {
        // Allongement à la rupture des cordages : 15 % pour le polyester, 12 % pour le chanvre
        // (valeurs courantes, estimées). Frottement, usure et flexion : estimés.
        let base = Data {
            mass: 0.0,
            strength: 0.0,
            stretch: 0.0,
            bend: 0.0,
            firmness: 5e7,
            friction: 0.5,
            lag: 4e-3,
            strands: 3.0,
            wear: 1e-12,
            sheath: None,
            width: 1.0,
        };
        match self {
            // FAO : 1 mm, 0,98 g/m, 54 kgf.
            Self::Twine => Data {
                mass: 980.0,
                strength: 5.296e8,
                stretch: 3.5e9,
                bend: 1e6,
                friction: 0.35,
                ..base
            },
            // FAO : chanvre, 10 mm, 66 g/m, 631 kgf.
            Self::Rope => Data {
                mass: 660.0,
                strength: 6.188e7,
                stretch: 5.2e8,
                bend: 1e5,
                ..base
            },
            // Marlow, polyester à trois torons : 12 mm, 109 g/m, 22,27 kN.
            Self::Polyester => Data {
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
            Self::SteelCable => Data {
                mass: 3590.0,
                strength: 5.84e8,
                stretch: 3.67e10,
                bend: 4e7,
                firmness: 2e9,
                friction: 0.2,
                lag: 3e-4,
                strands: 6.0,
                wear: 2e-14,
                ..base
            },
            // Crosby, classe 80 : 8 mm, 1,4 kg/m, 80,6 kN ; soit 800 MPa sur les deux brins du
            // maillon. Raideur d'une chaîne sans étai : 0,854·10¹¹ d² (N), estimée.
            Self::Chain => Data {
                mass: 21_900.0,
                strength: 1.26e9,
                stretch: 8.54e10,
                firmness: 5e9,
                friction: 0.3,
                lag: 1e-3,
                strands: 2.0,
                wear: 2e-14,
                width: 3.4,
                ..base
            },
            // Marlow : 10 mm, 77 g/m, 8 à 12 kgf à 100 %. Southern Ropes : rompt à 500 kgf, une fois
            // la gaine tendue (vers 120 %, estimé).
            Self::Bungee => Data {
                mass: 770.0,
                strength: 4.9e7,
                stretch: 1e6,
                firmness: 3e6,
                lag: 1e-2,
                strands: 8.0,
                sheath: Some((1.2, 2.5e8)),
                ..base
            },
            // Caoutchouc armé de fils, paroi d'un sixième du diamètre : estimé.
            Self::Hose => Data {
                mass: 520.0,
                strength: 4e6,
                stretch: 2e7,
                bend: 4e5,
                firmness: 5e6,
                friction: 0.6,
                lag: 1e-2,
                strands: 1.0,
                ..base
            },
        }
    }

    /// Diamètre hors tout pour un diamètre nominal `d` : un maillon est plus large que son fil.
    #[must_use]
    pub fn width(self, d: f64) -> f64 {
        d * self.data().width
    }

    /// Loi d'une corde de diamètre `d` (m). `material` : matière de la bibliothèque à la place de la
    /// matière d'origine ; ses fils remplissent la même part du disque.
    ///
    /// # Errors
    /// Matière inconnue, ou sans module d'Young, densité ou résistance.
    pub fn law(self, d: f64, material: Option<(&Library, &str)>) -> Result<Law, String> {
        let x = self.data();
        let square = d * d;
        let mut law = Law {
            mass: x.mass * square,
            stretch: x.stretch * square,
            bend: x.bend * square * square,
            lag: x.lag,
            radius: 0.5 * x.width * d,
            firmness: x.firmness,
            friction: x.friction,
            strength: x.strength * square,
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

    /// Part du disque de diamètre `d` remplie par la matière qui porte.
    #[must_use]
    pub fn fill(self) -> f64 {
        match self {
            // Deux brins de fil par maillon.
            Self::Chain => 2.0,
            // 58,4 kN pour 10 mm de fils à 1 770 MPa.
            Self::SteelCable => 0.42,
            Self::Hose => 0.55,
            _ => 0.7,
        }
    }

    /// Résistance de la matière dans la corde (Pa) : effort de rupture par section.
    #[must_use]
    pub fn stress(self) -> f64 {
        self.data().strength / (self.fill() * DISC)
    }
}

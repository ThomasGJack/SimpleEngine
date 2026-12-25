//! Ce qu'il faut savoir d'une matière pour calculer le son d'un objet.

use std::f32::consts::PI;

use se_matter::{Library, Material, Property};

/// Matière vue par le son.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Substance {
    /// Masse volumique (kg/m³).
    pub density: f32,
    /// Module d'Young en flexion (Pa).
    pub young: f32,
    /// Module d'Young au point de contact (Pa) : en travers des fibres pour le bois.
    pub contact_young: f32,
    /// Coefficient de Poisson.
    pub poisson: f32,
    /// Facteur de perte η : part de l'énergie de vibration changée en chaleur à chaque radian.
    /// Une vibration de fréquence f s'éteint de 60 dB en 2,2 / (f·η) secondes.
    pub loss: f32,
    /// Taille des grains d'un sol meuble (m) ; 0 pour un solide d'un seul bloc.
    pub grain: f32,
    /// Épaisseur habituelle d'une paroi de cette matière (m), pour un objet creux.
    pub wall: f32,
    /// Hauteur des aspérités de la surface (m).
    pub roughness: f32,
    /// Assemblage de planches : les joints freinent la vibration.
    pub jointed: bool,
    /// Raideur le long des fibres sur raideur en travers ; 1 sans fibres.
    pub fibres: f32,
    /// Chaleur que déplace la flexion : force de l'effet (sans unité) et diffusion (m²/s).
    /// Nulle quand la bibliothèque n'a pas les grandeurs de la matière.
    pub thermal: [f32; 2],
}

/// Une ligne par famille, de la plus précise à la plus large : étiquette, module d'Young pris
/// quand la bibliothèque n'en a pas (GPa), facteur de perte, paroi (m), aspérités (m).
///
/// Facteurs de perte des métaux : Cremer et Heckl, *Structure-Borne Sound*, moins ce que
/// [`Substance::thermal`] calcule. Brique et béton cellulaire : Hopkins, *Sound Insulation*.
/// Bois : planche d'épicéa de Chaigne et Lambourg (2001), Q ≈ 80. Panneaux : plaque de MDF
/// mesurée dans *Acta Acustica* (2026), amortissement réduit de 1,03 %. Les autres sont des ordres de grandeur, l'écart d'un échantillon à l'autre atteignant un
/// facteur 3.
const FAMILIES: [(&str, f32, f32, f32, f32); 31] = [
    ("aluminium", 70.0, 1e-4, 0.003, 2e-6),
    ("cast_iron", 110.0, 1e-3, 0.008, 2e-5),
    ("steel", 210.0, 3e-4, 0.002, 3e-6),
    ("iron", 200.0, 4e-4, 0.002, 1e-5),
    ("brass", 100.0, 8e-4, 0.002, 2e-6),
    ("bronze", 110.0, 5e-4, 0.004, 3e-6),
    ("copper", 120.0, 2e-3, 0.002, 2e-6),
    ("lead", 16.0, 2e-2, 0.004, 5e-6),
    ("metal", 100.0, 1e-3, 0.002, 4e-6),
    ("foam", 0.01, 0.2, 0.05, 2e-4),
    ("glass", 65.0, 1e-3, 0.005, 1e-7),
    ("ceramic", 70.0, 1e-3, 0.006, 2e-6),
    ("concrete", 28.0, 6e-3, 0.15, 5e-5),
    ("brick", 15.0, 1e-2, 0.11, 6e-5),
    ("stone", 45.0, 4e-3, 0.08, 3e-5),
    ("asphalt", 5.0, 5e-2, 0.10, 2e-4),
    ("mineral", 5.0, 8e-3, 0.0125, 1e-5),
    ("wood_panel", 5.0, 2.06e-2, 0.015, 1e-5),
    ("wood", 10.0, 1.25e-2, 0.018, 3e-5),
    ("bone", 16.0, 2e-2, 0.004, 1e-5),
    ("plastic", 2.5, 3e-2, 0.003, 2e-6),
    ("ice", 9.0, 1e-2, 0.05, 1e-6),
    ("rubber", 0.01, 0.12, 0.01, 2e-5),
    ("cork", 0.02, 0.15, 0.02, 1e-4),
    ("leather", 0.1, 0.12, 0.003, 2e-5),
    ("paper", 2.5, 4e-2, 0.004, 1e-5),
    ("textile", 0.001, 0.3, 0.005, 1e-4),
    ("tissue", 0.001, 0.4, 0.01, 1e-5),
    ("wax", 0.2, 0.1, 0.01, 1e-6),
    ("straw", 0.01, 0.3, 0.05, 1e-3),
    ("solid", 10.0, 1e-2, 0.01, 1e-5),
];

/// Rapport des modules d'Young du bois le long et en travers des fibres (*Wood Handbook*,
/// chapitre 5 : 12 à 20 selon l'essence).
const WOOD_GRAIN: f32 = 15.0;

/// Perte d'un verre à boire : Q de 1 800 à 4 200 sur six verres (Skeldon et coll., 1998), au
/// lieu de 1 000 pour une vitre.
pub(crate) const TABLEWARE_LOSS: f32 = 3.6e-4;
/// Température d'une pièce (K).
const ROOM: f32 = 293.0;

/// Taille des grains d'un sol meuble (m).
fn grain(material: &Material) -> f32 {
    match material.id.as_str() {
        "gravel" => 0.012,
        "sand" => 0.0004,
        "snow_fresh" | "snow_soft" => 0.0008,
        "snow_settled" | "snow_compacted" => 0.0015,
        _ if material.is("soil") => 0.003,
        _ => 0.0,
    }
}

impl Substance {
    /// Matière de la bibliothèque ; `None` pour un liquide ou un gaz.
    #[must_use]
    pub fn of(material: &Material) -> Option<Self> {
        if material.is_liquid() || material.is_gas() {
            return None;
        }
        let row = FAMILIES
            .iter()
            .find(|(tag, ..)| material.is(tag))
            .unwrap_or(&FAMILIES[FAMILIES.len() - 1]);
        let (_, young, loss, wall, roughness) = *row;
        let value = |p| material.value(p).map(|v| v as f32);
        let along = value(Property::YoungModulus).unwrap_or(young) * 1e9;
        // Une planche plie dans les deux sens : moyenne géométrique des deux modules.
        let plank = material.is("wood") && !material.is("wood_panel");
        let (young, contact_young) = if plank {
            (along / WOOD_GRAIN.sqrt(), along / WOOD_GRAIN)
        } else {
            (along, along)
        };
        let density = value(Property::Density).unwrap_or(1000.0);
        // Zener : la face comprimée chauffe, l'autre refroidit, et la chaleur qui passe de
        // l'une à l'autre est perdue pour la vibration.
        let thermal = match (
            value(Property::ThermalExpansion),
            value(Property::ThermalConductivity),
            value(Property::SpecificHeat),
        ) {
            (Some(expansion), Some(conductivity), Some(heat)) if material.is("metal") => {
                let stored = density * heat;
                [
                    along * (expansion * 1e-6).powi(2) * ROOM / stored,
                    conductivity / stored,
                ]
            }
            _ => [0.0; 2],
        };
        Some(Self {
            density,
            young,
            contact_young,
            poisson: value(Property::PoissonRatio)
                .unwrap_or(0.3)
                .clamp(0.0, 0.49),
            loss,
            grain: grain(material),
            wall,
            roughness,
            jointed: material.is("wood"),
            fibres: if plank { WOOD_GRAIN } else { 1.0 },
            thermal,
        })
    }

    /// Matière prise quand un objet n'a pas de `RealMaterial` : contreplaqué pour ce qui
    /// bouge, béton pour le décor.
    #[must_use]
    pub fn unnamed(library: &Library, fixed: bool) -> Option<Self> {
        let id = if fixed { "concrete" } else { "plywood" };
        library.material(id).ok().and_then(Self::of)
    }

    /// Module d'Young de contact, une fois bloquée la contraction latérale (Pa).
    pub(crate) fn contact_modulus(&self) -> f32 {
        self.contact_young / (1.0 - self.poisson * self.poisson)
    }

    /// Facteur de perte par la chaleur d'une plaque de `t` mètres qui fléchit à `hz`.
    pub(crate) fn heating(&self, t: f32, hz: f32) -> f32 {
        let [strength, diffusion] = self.thermal;
        if strength <= 0.0 || diffusion <= 0.0 {
            return 0.0;
        }
        let x = 2.0 * PI * hz * t * t / (PI * PI * diffusion);
        strength * (1.0 + self.poisson) / (1.0 - self.poisson) * x / (1.0 + x * x)
    }

    /// Rigidité en flexion d'une plaque d'épaisseur `t` (N·m).
    pub(crate) fn bending(&self, t: f32) -> f32 {
        self.young * t.powi(3) / (12.0 * (1.0 - self.poisson * self.poisson))
    }
}

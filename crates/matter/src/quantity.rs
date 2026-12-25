use serde::Serialize;

macro_rules! properties {
    ($($(#[$meta:meta])* $variant:ident = $key:literal, $unit:literal, $label:literal, $min:literal, $max:literal;)+) => {
        /// Propriété chiffrée d'un élément ou d'un matériau. Son unité est imposée.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum Property {
            $($(#[$meta])* $variant),+
        }

        impl Property {
            /// Toutes les propriétés, dans l'ordre d'affichage.
            pub const ALL: &'static [Self] = &[$(Self::$variant),+];

            /// Nom écrit dans les fichiers.
            #[must_use]
            pub fn key(self) -> &'static str {
                match self { $(Self::$variant => $key),+ }
            }

            /// Unité obligatoire.
            #[must_use]
            pub fn unit(self) -> &'static str {
                match self { $(Self::$variant => $unit),+ }
            }

            /// Nom affiché en français.
            #[must_use]
            pub fn label(self) -> &'static str {
                match self { $(Self::$variant => $label),+ }
            }

            /// Bornes physiques : hors de là, le fichier contient une erreur d'unité.
            #[must_use]
            pub fn bounds(self) -> (f64, f64) {
                match self { $(Self::$variant => ($min, $max)),+ }
            }
        }
    };
}

properties! {
    /// Masse atomique.
    AtomicMass = "atomic_mass", "u", "masse atomique", 1.0, 300.0;
    /// Masse volumique.
    Density = "density", "kg/m3", "densité", 0.05, 23000.0;
    /// Module d'Young.
    YoungModulus = "young_modulus", "GPa", "module d'Young", 1e-5, 1300.0;
    /// Coefficient de Poisson.
    PoissonRatio = "poisson_ratio", "1", "coefficient de Poisson", -1.0, 0.5;
    /// Limite élastique.
    YieldStrength = "yield_strength", "MPa", "limite élastique", 1e-3, 10000.0;
    /// Résistance à la traction (rupture).
    TensileStrength = "tensile_strength", "MPa", "résistance à la traction", 1e-3, 10000.0;
    /// Résistance à la traction en travers des fibres.
    TensileStrengthPerpendicular = "tensile_strength_perpendicular", "MPa", "traction en travers des fibres", 1e-3, 100.0;
    /// Résistance à la compression.
    CompressiveStrength = "compressive_strength", "MPa", "résistance à la compression", 1e-3, 10000.0;
    /// Résistance à la compression en travers des fibres.
    CompressiveStrengthPerpendicular = "compressive_strength_perpendicular", "MPa", "compression en travers des fibres", 1e-3, 1000.0;
    /// Résistance à la flexion (module de rupture).
    BendingStrength = "bending_strength", "MPa", "résistance à la flexion", 1e-3, 10000.0;
    /// Résistance au cisaillement.
    ShearStrength = "shear_strength", "MPa", "résistance au cisaillement", 1e-3, 10000.0;
    /// Ténacité : résistance à la propagation d'une fissure.
    FractureToughness = "fracture_toughness", "MPa.m^0.5", "ténacité", 1e-4, 1000.0;
    /// Compression gardée à la surface d'un verre trempé, qui s'ajoute à sa résistance.
    SurfaceCompression = "surface_compression", "MPa", "compression de surface (trempe)", 1.0, 1500.0;
    /// Dureté Mohs.
    HardnessMohs = "hardness_mohs", "Mohs", "dureté Mohs", 0.1, 10.0;
    /// Dureté Vickers.
    HardnessVickers = "hardness_vickers", "MPa", "dureté Vickers", 0.1, 120000.0;
    /// Dureté Brinell.
    HardnessBrinell = "hardness_brinell", "MPa", "dureté Brinell", 0.1, 20000.0;
    /// Dureté Janka (bois).
    HardnessJanka = "hardness_janka", "N", "dureté Janka", 10.0, 50000.0;
    /// Capacité thermique massique.
    SpecificHeat = "specific_heat", "J/(kg.K)", "capacité thermique", 10.0, 20000.0;
    /// Conductivité thermique.
    ThermalConductivity = "thermal_conductivity", "W/(m.K)", "conductivité thermique", 1e-3, 5000.0;
    /// Dilatation thermique linéaire.
    ThermalExpansion = "thermal_expansion", "1e-6/K", "dilatation thermique", -10.0, 1000.0;
    /// Point de fusion.
    MeltingPoint = "melting_point", "K", "point de fusion", 0.5, 4500.0;
    /// Point d'ébullition ou de sublimation.
    BoilingPoint = "boiling_point", "K", "point d'ébullition", 4.0, 6500.0;
    /// Résistivité électrique.
    ElectricalResistivity = "electrical_resistivity", "ohm.m", "résistivité électrique", 1e-9, 1e26;
    /// Hausse relative de la résistivité par kelvin, autour de 20 °C.
    ResistivityTemperatureCoefficient = "resistivity_temperature_coefficient", "1/K", "effet de la température sur la résistivité", -0.1, 0.1;
    /// Émissivité infrarouge.
    Emissivity = "emissivity", "1", "émissivité", 0.0, 1.0;
    /// Indice de réfraction à 590 nm.
    Ior = "ior", "1", "indice de réfraction", 1.0, 5.0;
    /// Viscosité dynamique d'un fluide.
    Viscosity = "viscosity", "Pa.s", "viscosité", 1e-7, 1e14;
    /// Énergie d'activation de la viscosité : plus elle est grande, plus la chaleur le fluidifie
    /// (loi d'Arrhenius autour de la température de mesure).
    ViscosityActivation = "viscosity_activation", "kJ/mol", "effet de la chaleur sur la viscosité", 0.1, 1000.0;
    /// Tension de surface d'un liquide.
    SurfaceTension = "surface_tension", "N/m", "tension de surface", 1e-6, 5.0;
    /// Contrainte sous laquelle un fluide pâteux (boue, sauce) ne s'écoule pas.
    YieldStress = "yield_stress", "Pa", "seuil d'écoulement", 1e-3, 1e6;
    /// Température de surface à laquelle une flamme voisine l'allume (solide), ou à laquelle
    /// il s'allume seul (liquide, gaz).
    IgnitionTemperature = "ignition_temperature", "K", "température d'inflammation", 100.0, 2000.0;
    /// Point d'éclair d'un liquide : au-dessus, une flamme allume ses vapeurs.
    FlashPoint = "flash_point", "K", "point d'éclair", 50.0, 900.0;
    /// Pouvoir calorifique : chaleur dégagée par kilogramme brûlé.
    HeatOfCombustion = "heat_of_combustion", "MJ/kg", "pouvoir calorifique", 0.1, 145.0;
    /// Chaleur à fournir pour changer un kilogramme de solide en gaz combustibles.
    HeatOfGasification = "heat_of_gasification", "MJ/kg", "chaleur de gazéification", 0.1, 20.0;
    /// Chaleur latente de fusion.
    HeatOfFusion = "heat_of_fusion", "kJ/kg", "chaleur de fusion", 0.1, 10000.0;
    /// Chaleur latente de vaporisation.
    HeatOfVaporization = "heat_of_vaporization", "kJ/kg", "chaleur de vaporisation", 1.0, 100000.0;
    /// Part de la masse qui reste en charbon ou en cendre.
    CharYield = "char_yield", "1", "part de charbon", 0.0, 1.0;
    /// Suie produite par kilogramme brûlé.
    SootYield = "soot_yield", "1", "rendement en suie", 0.0, 1.0;
    /// Part de la chaleur des flammes qui part en rayonnement.
    RadiantFraction = "radiant_fraction", "1", "part rayonnée", 0.0, 1.0;
}

impl Property {
    /// Propriété depuis son nom de fichier.
    #[must_use]
    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|p| p.key() == key)
    }
}

/// Même grandeur lue dans une seconde source indépendante.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    /// Valeur de la seconde source.
    pub value: f64,
    /// Identifiant de la seconde source.
    pub source: String,
}

/// Grandeur mesurée, avec tout ce qu'il faut pour la vérifier.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Quantity {
    /// Valeur, dans l'unité `unit`.
    pub value: f64,
    /// Unité.
    pub unit: &'static str,
    /// Identifiant de la source (voir [`crate::Library::source`]).
    pub source: String,
    /// Température de la mesure (K).
    pub temperature: f64,
    /// Marge : plus petite et plus grande valeur rencontrées. `None` = la source n'en donne pas.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<[f64; 2]>,
    /// Confirmation par une seconde source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    /// Remarque (humidité, sens des fibres, sources en désaccord…).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// D'où vient un nombre donné à la physique, au son ou au rendu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// Mesuré, source à l'appui.
    Measured,
    /// Calculé par une loi physique à partir de mesures.
    Computed,
    /// Estimé à partir de matières voisines ou d'une autre paire.
    Estimated,
    /// Jamais mesuré : le moteur prend sa valeur par défaut.
    EngineDefault,
}

/// Nombre utilisable tout de suite, avec son origine.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Sourced {
    /// Valeur.
    pub value: f64,
    /// Origine.
    pub origin: Origin,
    /// Source ou calcul, en clair.
    pub detail: String,
}

impl Sourced {
    pub(crate) fn new(value: f64, origin: Origin, detail: impl Into<String>) -> Self {
        Self {
            value,
            origin,
            detail: detail.into(),
        }
    }
}

//! Pièces d'un véhicule (phase 166) : ce qu'elles sont, où elles sont, comment elles sont
//! réglées. Repère du véhicule : X vers la droite, Y vers le haut, −Z vers l'avant.

use std::collections::BTreeMap;

use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::machine::hull::{HullForm, Section};

/// Sorte de pièce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartKind {
    /// Structure qui porte les autres pièces.
    Chassis,
    /// Carrosserie, fuselage : ce que l'air (ou l'eau) freine.
    Body,
    /// Moteur thermique ou électrique : entraîne roues, hélices et rotors.
    Engine,
    /// Roue et son pneu.
    Wheel,
    /// Ressort et amortisseur de la roue la plus proche.
    Suspension,
    /// Frein de la roue la plus proche.
    Brake,
    /// Aile, gouverne, dérive, barre de plongée ou safran : une surface portante.
    Wing,
    /// Hélice, dans l'air ou dans l'eau : pousse vers l'avant de la pièce.
    Propeller,
    /// Rotor : pousse vers le haut de la pièce.
    Rotor,
    /// Coque étanche : flotte.
    Hull,
    /// Réservoir de carburant.
    Tank,
    /// Ballast : se remplit d'eau pour descendre.
    Ballast,
    /// Propulseur à réaction : pousse vers l'avant de la pièce.
    Thruster,
    /// Toile de parachute : freine la chute une fois ouverte.
    Parachute,
    /// Enveloppe de montgolfière et son brûleur.
    Balloon,
    /// Siège et son occupant.
    Seat,
    /// Charge quelconque.
    Load,
    /// Voile : le vent la pousse et la tire vers l'avant.
    Sail,
    /// Sonar : entend et repère sous l'eau.
    Sonar,
    /// Attelage : à l'arrière il tire, à l'avant d'une remorque il est tiré.
    Hitch,
    /// Chenille.
    Track,
    /// Tourelle : tourne avec les bras et les charges qu'elle porte.
    Turret,
    /// Segment de bras hydraulique : son axe est à l'arrière de la pièce, son bout à l'avant.
    Arm,
    /// Bogie ferroviaire : ses roues suivent les rails.
    Bogie,
}

/// Réglage d'une pièce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setting {
    /// Nom dans les fichiers.
    pub name: &'static str,
    /// Valeur de départ.
    pub default: f32,
    /// Bornes acceptées.
    pub range: (f32, f32),
    /// Explication, avec l'unité.
    pub help: &'static str,
}

const fn set(name: &'static str, default: f32, range: (f32, f32), help: &'static str) -> Setting {
    Setting {
        name,
        default,
        range,
        help,
    }
}

impl PartKind {
    /// Toutes les sortes.
    pub const ALL: [Self; 24] = [
        Self::Chassis,
        Self::Body,
        Self::Engine,
        Self::Wheel,
        Self::Suspension,
        Self::Brake,
        Self::Wing,
        Self::Propeller,
        Self::Rotor,
        Self::Hull,
        Self::Tank,
        Self::Ballast,
        Self::Thruster,
        Self::Parachute,
        Self::Balloon,
        Self::Seat,
        Self::Load,
        Self::Sail,
        Self::Sonar,
        Self::Hitch,
        Self::Track,
        Self::Turret,
        Self::Arm,
        Self::Bogie,
    ];

    /// Nom dans les fichiers.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Chassis => "chassis",
            Self::Body => "body",
            Self::Engine => "engine",
            Self::Wheel => "wheel",
            Self::Suspension => "suspension",
            Self::Brake => "brake",
            Self::Wing => "wing",
            Self::Propeller => "propeller",
            Self::Rotor => "rotor",
            Self::Hull => "hull",
            Self::Tank => "tank",
            Self::Ballast => "ballast",
            Self::Thruster => "thruster",
            Self::Parachute => "parachute",
            Self::Balloon => "balloon",
            Self::Seat => "seat",
            Self::Load => "load",
            Self::Sail => "sail",
            Self::Sonar => "sonar",
            Self::Hitch => "hitch",
            Self::Track => "track",
            Self::Turret => "turret",
            Self::Arm => "arm",
            Self::Bogie => "bogie",
        }
    }

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Chassis => "Châssis",
            Self::Body => "Carrosserie",
            Self::Engine => "Moteur",
            Self::Wheel => "Roue",
            Self::Suspension => "Suspension",
            Self::Brake => "Frein",
            Self::Wing => "Aile ou gouverne",
            Self::Propeller => "Hélice",
            Self::Rotor => "Rotor",
            Self::Hull => "Coque",
            Self::Tank => "Réservoir",
            Self::Ballast => "Ballast",
            Self::Thruster => "Propulseur",
            Self::Parachute => "Parachute",
            Self::Balloon => "Ballon à air chaud",
            Self::Seat => "Siège",
            Self::Load => "Charge",
            Self::Sail => "Voile",
            Self::Sonar => "Sonar",
            Self::Hitch => "Attelage",
            Self::Track => "Chenille",
            Self::Turret => "Tourelle",
            Self::Arm => "Bras hydraulique",
            Self::Bogie => "Bogie",
        }
    }

    /// Sorte d'après son nom.
    ///
    /// # Errors
    /// Message qui liste les sortes.
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .ok_or_else(|| {
                format!(
                    "pièce « {name} » inconnue ; pièces : {}",
                    Self::ALL.map(Self::name).join(", ")
                )
            })
    }

    /// Réglages de la pièce.
    #[must_use]
    pub fn settings(self) -> &'static [Setting] {
        match self {
            Self::Chassis | Self::Seat | Self::Load => &[],
            Self::Body => {
                const S: &[Setting] = &[
                    set(
                        "drag",
                        0.32,
                        (0.02, 5.0),
                        "coefficient de traînée vu de face (Cx), rapporté à la face de la pièce",
                    ),
                    set(
                        "drag_side",
                        0.9,
                        (0.02, 2.5),
                        "coefficient de traînée vu de côté et de dessus",
                    ),
                    set(
                        "tunnel",
                        0.0,
                        (0.0, 99.0),
                        "avion entier mesuré en soufflerie : 16 = F-16 ; ses tables remplacent la traînée de la pièce et l'effet des ailes, qui ne servent plus qu'à l'image. 0 = calcul pièce par pièce",
                    ),
                ];
                S
            }
            Self::Engine => {
                const S: &[Setting] = &[
                    set(
                        "power_kw",
                        110.0,
                        (0.05, 60_000.0),
                        "puissance maximale (kW ; 1 ch = 0,736 kW)",
                    ),
                    set("electric", 0.0, (0.0, 1.0), "1 = électrique, 0 = thermique"),
                    set(
                        "limit_kmh",
                        0.0,
                        (0.0, 2000.0),
                        "vitesse bridée (km/h) : engin de chantier, poids lourd ; 0 = libre",
                    ),
                    set(
                        "redline_rpm",
                        6500.0,
                        (300.0, 25_000.0),
                        "régime maximal (tr/min)",
                    ),
                    set(
                        "consumption",
                        270.0,
                        (0.0, 2000.0),
                        "carburant brûlé (g par kWh fourni)",
                    ),
                    set("gears", 6.0, (1.0, 8.0), "nombre de rapports de la boîte"),
                    set(
                        "limit_kmh",
                        0.0,
                        (0.0, 1500.0),
                        "voiture : vitesse bridée (km/h), 0 = aucune",
                    ),
                ];
                S
            }
            Self::Wheel => {
                const S: &[Setting] = &[
                    set(
                        "steer",
                        0.0,
                        (0.0, 60.0),
                        "braquage maximal (degrés), 0 = roue fixe",
                    ),
                    set("drive", 0.0, (0.0, 1.0), "1 = entraînée par le moteur"),
                    set("grip", 1.0, (0.1, 3.0), "adhérence sur asphalte sec"),
                    set("softness", 0.4, (0.0, 1.0), "gomme : 0 dure, 1 tendre"),
                    set("winter", 0.0, (0.0, 1.0), "part de gomme hiver"),
                    set(
                        "retract",
                        0.0,
                        (0.0, 1.0),
                        "1 = train d'avion qui rentre en vol",
                    ),
                    set("pressure", 2.4, (0.5, 12.0), "pression à froid (bar)"),
                ];
                S
            }
            Self::Suspension => {
                const S: &[Setting] = &[
                    set("frequency", 1.5, (0.5, 6.0), "raideur du ressort (Hz)"),
                    set(
                        "bump",
                        0.25,
                        (0.0, 2.0),
                        "amortissement en compression (1 = critique)",
                    ),
                    set(
                        "rebound",
                        0.45,
                        (0.0, 2.0),
                        "amortissement en détente (1 = critique)",
                    ),
                    set("travel", 0.1, (0.01, 1.0), "débattement avant la butée (m)"),
                    set(
                        "antiroll",
                        15_000.0,
                        (0.0, 1_000_000.0),
                        "barre antiroulis (N par mètre)",
                    ),
                ];
                S
            }
            Self::Brake => {
                const S: &[Setting] = &[
                    set(
                        "force",
                        0.35,
                        (0.0, 2.0),
                        "freinage de cette roue, en multiple du poids du véhicule",
                    ),
                    set("drum", 0.0, (0.0, 1.0), "1 = tambour, 0 = disque"),
                    set(
                        "fade_temp",
                        280.0,
                        (100.0, 1200.0),
                        "température où il commence à faiblir (°C)",
                    ),
                    set("abs", 1.0, (0.0, 1.0), "1 = antiblocage"),
                ];
                S
            }
            Self::Wing => {
                const S: &[Setting] = &[
                    set("incidence", 0.0, (-20.0, 20.0), "calage (degrés)"),
                    set(
                        "control",
                        0.0,
                        (0.0, 1.0),
                        "part mobile : 0 fixe, 1 toute la surface tourne",
                    ),
                    set(
                        "camber",
                        0.0,
                        (-1.0, 1.0),
                        "portance sans incidence (Cz0), profil bombé",
                    ),
                    set(
                        "flap",
                        0.0,
                        (0.0, 0.5),
                        "volets : part de la corde, sur la moitié proche du fuselage",
                    ),
                    set("stall", 15.0, (5.0, 40.0), "angle de décrochage (degrés)"),
                    set(
                        "travel",
                        24.0,
                        (0.0, 45.0),
                        "braquage maximal de la part mobile (degrés) ; 35 pour le gouvernail d'un navire",
                    ),
                    set(
                        "profile",
                        0.0,
                        (0.0, 9999.0),
                        "profil mesuré en soufflerie : 2412 ou 12 (NACA 0012) ; 0 = quelconque, réglé par camber et stall",
                    ),
                ];
                S
            }
            Self::Propeller => {
                const S: &[Setting] = &[
                    set("efficiency", 0.8, (0.1, 1.0), "rendement en croisière"),
                    set(
                        "steer",
                        0.0,
                        (0.0, 60.0),
                        "orientable (degrés), comme un moteur hors-bord",
                    ),
                    set("reverse", 0.5, (0.0, 1.0), "poussée en marche arrière"),
                ];
                S
            }
            Self::Rotor => {
                const S: &[Setting] = &[
                    set(
                        "efficiency",
                        0.7,
                        (0.1, 1.0),
                        "figure de mérite en vol stationnaire",
                    ),
                    set(
                        "tip_speed",
                        0.0,
                        (0.0, 300.0),
                        "vitesse du bout des pales (m/s) ; 0 = courante pour cette taille",
                    ),
                    set(
                        "tilt",
                        8.0,
                        (0.0, 90.0),
                        "inclinaison maximale du disque (degrés)",
                    ),
                ];
                S
            }
            Self::Hull => {
                const S: &[Setting] = &[
                    set(
                        "tank",
                        0.0,
                        (0.0, 99.0),
                        "carène mesurée en bassin : 2 = pétrolier KVLCC2 ; 0 = lois publiées, d'après la forme",
                    ),
                    set(
                        "fullness",
                        0.6,
                        (0.1, 1.0),
                        "part de la boîte réellement remplie par la coque",
                    ),
                    set(
                        "drag",
                        0.12,
                        (0.005, 2.0),
                        "traînée vers l'avant, rapportée à la section immergée",
                    ),
                    set(
                        "drag_side",
                        1.0,
                        (0.05, 2.5),
                        "traînée de côté et de haut en bas",
                    ),
                    set(
                        "compartments",
                        1.0,
                        (1.0, 6.0),
                        "compartiments étanches, séparés par des cloisons (6 en tout au plus)",
                    ),
                    set(
                        "deck",
                        1.0,
                        (0.0, 1.0),
                        "1 = pontée, 0 = ouverte : l'eau entre quand le bord est submergé",
                    ),
                    set(
                        "foam",
                        0.0,
                        (0.0, 1.0),
                        "part du volume que l'eau ne remplit jamais (mousse, bois)",
                    ),
                    set(
                        "pump",
                        0.0,
                        (0.0, 1.0e6),
                        "débit des pompes de cale (L/min)",
                    ),
                    set(
                        "thickness",
                        0.0,
                        (0.0, 1.0),
                        "sous-marin : épaisseur de la coque (m), 0 = déduite de sa masse",
                    ),
                    set(
                        "frames",
                        0.6,
                        (0.05, 20.0),
                        "sous-marin : distance entre deux couples (m)",
                    ),
                ];
                S
            }
            Self::Tank => {
                const S: &[Setting] = &[
                    set(
                        "capacity",
                        50.0,
                        (0.0, 2_000_000.0),
                        "contenance (L), ou kWh pour une batterie",
                    ),
                    set(
                        "density",
                        0.745,
                        (0.0, 2.0),
                        "masse d'un litre (kg) ; 0 pour une batterie",
                    ),
                ];
                S
            }
            Self::Ballast => {
                const S: &[Setting] = &[
                    set("fill_time", 20.0, (0.5, 600.0), "durée de remplissage (s)"),
                    set(
                        "air",
                        30.0,
                        (0.0, 10_000.0),
                        "air comprimé : fois où il peut se vider en surface (0 = sans limite) ; à 10 m de fond, deux fois moins",
                    ),
                ];
                S
            }
            Self::Sail => {
                const S: &[Setting] = &[
                    set(
                        "camber",
                        0.35,
                        (0.0, 1.0),
                        "creux de la toile : portance sans incidence",
                    ),
                    set("stall", 16.0, (5.0, 40.0), "angle de décrochage (degrés)"),
                ];
                S
            }
            Self::Sonar => {
                const S: &[Setting] = &[
                    set(
                        "power_db",
                        210.0,
                        (100.0, 260.0),
                        "niveau d'émission (dB à 1 m, référence 1 µPa)",
                    ),
                    set(
                        "frequency_khz",
                        10.0,
                        (0.5, 500.0),
                        "fréquence (kHz) : basse, elle porte plus loin ; haute, elle est plus fine",
                    ),
                    set(
                        "beam",
                        360.0,
                        (5.0, 360.0),
                        "ouverture vers l'avant (degrés)",
                    ),
                ];
                S
            }
            Self::Hitch => {
                const S: &[Setting] = &[
                    set(
                        "saddle",
                        0.0,
                        (0.0, 1.0),
                        "1 = sellette de semi-remorque, qui la tient droite ; 0 = boule",
                    ),
                    set(
                        "damping",
                        0.0,
                        (0.0, 200_000.0),
                        "stabilisateur : frottement en lacet (N·m par rad/s)",
                    ),
                    set("slack", 0.04, (0.0, 0.3), "train : jeu de l'attelage (m)"),
                ];
                S
            }
            Self::Track => {
                const S: &[Setting] = &[
                    set("drive", 1.0, (0.0, 1.0), "1 = entraînée par le moteur"),
                    set("grip", 0.8, (0.1, 2.0), "adhérence sur sol dur"),
                    set("top_kmh", 6.0, (0.5, 80.0), "vitesse maximale (km/h)"),
                    set("frequency", 3.5, (1.0, 8.0), "raideur des galets (Hz)"),
                ];
                S
            }
            Self::Turret => {
                const S: &[Setting] = &[set(
                    "speed",
                    40.0,
                    (1.0, 180.0),
                    "vitesse de rotation (degrés par seconde)",
                )];
                S
            }
            Self::Arm => {
                const S: &[Setting] = &[
                    set("low", -60.0, (-170.0, 0.0), "angle le plus bas (degrés)"),
                    set("high", 60.0, (0.0, 170.0), "angle le plus haut (degrés)"),
                    set("bore", 100.0, (10.0, 600.0), "diamètre du piston (mm)"),
                    set("cylinders", 1.0, (1.0, 4.0), "nombre de vérins"),
                    set("lever", 0.6, (0.05, 5.0), "bras de levier du vérin (m)"),
                    set("pressure", 300.0, (10.0, 700.0), "pression maximale (bar)"),
                    set("flow", 150.0, (1.0, 2000.0), "débit de la pompe (L/min)"),
                    set(
                        "tool",
                        0.0,
                        (0.0, 2.0),
                        "au bout du bras : 0 rien, 1 godet, 2 lame",
                    ),
                ];
                S
            }
            Self::Bogie => {
                const S: &[Setting] = &[
                    set("drive", 0.0, (0.0, 1.0), "1 = entraîné par le moteur"),
                    set(
                        "brake",
                        0.09,
                        (0.0, 0.3),
                        "freinage, en part du poids du véhicule qu'il porte",
                    ),
                    set(
                        "fill_time",
                        5.0,
                        (0.5, 60.0),
                        "montée du frein à air (s) : 5 voyageurs, 25 marchandises",
                    ),
                ];
                S
            }
            Self::Thruster => {
                const S: &[Setting] = &[
                    set(
                        "thrust",
                        5000.0,
                        (0.1, 50_000_000.0),
                        "poussée maximale (N)",
                    ),
                    set(
                        "isp",
                        300.0,
                        (20.0, 20_000.0),
                        "impulsion spécifique (s) : sobriété",
                    ),
                    set(
                        "jet",
                        0.0,
                        (0.0, 1.0),
                        "1 = réacteur d'avion, qui brûle l'air ambiant",
                    ),
                    set(
                        "gimbal",
                        0.0,
                        (0.0, 30.0),
                        "orientation de la tuyère (degrés)",
                    ),
                ];
                S
            }
            Self::Parachute => {
                const S: &[Setting] = &[
                    set(
                        "drag",
                        0.8,
                        (0.1, 2.0),
                        "coefficient de traînée de la toile",
                    ),
                    set(
                        "glide",
                        0.0,
                        (0.0, 6.0),
                        "finesse : 0 parachute rond, 3 aile de parachutiste",
                    ),
                ];
                S
            }
            Self::Balloon => {
                const S: &[Setting] = &[
                    set(
                        "burner_kw",
                        2500.0,
                        (10.0, 50_000.0),
                        "puissance du brûleur (kW)",
                    ),
                    set(
                        "max_temperature",
                        120.0,
                        (40.0, 200.0),
                        "température que la toile supporte (°C)",
                    ),
                    set(
                        "drag",
                        0.45,
                        (0.1, 2.0),
                        "coefficient de traînée de l'enveloppe",
                    ),
                ];
                S
            }
        }
    }

    /// Matière et part de matière pleine quand la masse n'est pas donnée.
    #[must_use]
    pub fn default_matter(self) -> (&'static str, f32) {
        match self {
            Self::Chassis => ("steel", 0.03),
            Self::Body | Self::Hull => ("aluminium_alloy", 0.02),
            Self::Engine => ("aluminium_alloy", 0.45),
            Self::Wheel => ("aluminium_alloy", 0.17),
            Self::Suspension | Self::Brake => ("steel", 0.35),
            Self::Wing => ("aluminium_alloy", 0.05),
            Self::Propeller | Self::Rotor => ("aluminium_alloy", 0.05),
            Self::Tank | Self::Ballast => ("aluminium_alloy", 0.06),
            Self::Thruster => ("steel", 0.1),
            Self::Parachute | Self::Balloon => ("water", 1.0e-5),
            Self::Seat | Self::Load => ("water", 0.2),
            Self::Sail => ("cotton_curtain", 0.01),
            Self::Sonar => ("steel", 0.3),
            Self::Hitch => ("steel", 0.5),
            Self::Track => ("steel", 0.2),
            Self::Turret => ("steel", 0.12),
            Self::Arm => ("steel", 0.15),
            Self::Bogie => ("steel", 0.25),
        }
    }

    /// Durée de vie de référence, en heures d'usage à pleine charge.
    #[must_use]
    pub fn life_hours(self) -> f32 {
        match self {
            Self::Engine | Self::Thruster => 2000.0,
            Self::Wheel => 400.0,
            Self::Brake => 300.0,
            Self::Suspension | Self::Track | Self::Arm => 1500.0,
            Self::Propeller | Self::Rotor => 1500.0,
            _ => 20_000.0,
        }
    }
}

/// Une pièce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Nom unique dans le véhicule.
    pub name: String,
    /// Sorte.
    pub kind: PartKind,
    /// Centre (m).
    #[serde(default)]
    pub position: [f32; 3],
    /// Orientation (degrés, autour de X, Y, Z).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub rotation: [f32; 3],
    /// Dimensions (m) : largeur, hauteur, longueur. Roue, hélice et rotor : le diamètre est
    /// la plus grande.
    pub size: [f32; 3],
    /// Deuxième exemplaire symétrique, de l'autre côté du véhicule.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub mirror: bool,
    /// Masse d'un exemplaire (kg) ; sinon calculée depuis `material` et `solid`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mass: Option<f32>,
    /// Matériau de la bibliothèque (phase 152).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Part du volume réellement occupée par la matière (0 à 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solid: Option<f32>,
    /// Réglages propres à la sorte ; ce qui manque prend sa valeur de départ.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub settings: BTreeMap<String, f32>,
    /// Coque sur mesure : sections de l'avant vers l'arrière, `[place, demi-largeur, bas,
    /// haut, rondeur]` en parts des demi-dimensions ; vide : la forme suit `fullness`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
}

fn is_zero(v: &[f32; 3]) -> bool {
    *v == [0.0; 3]
}

impl Part {
    /// Pièce de sorte `kind`, réglages de départ.
    #[must_use]
    pub fn new(name: &str, kind: PartKind, position: [f32; 3], size: [f32; 3]) -> Self {
        Self {
            name: name.to_owned(),
            kind,
            position,
            rotation: [0.0; 3],
            size,
            mirror: false,
            mass: None,
            material: None,
            solid: None,
            settings: BTreeMap::new(),
            sections: Vec::new(),
        }
    }

    /// Avec un exemplaire symétrique.
    #[must_use]
    pub fn mirrored(mut self) -> Self {
        self.mirror = true;
        self
    }

    /// Masse d'un exemplaire (kg).
    #[must_use]
    pub fn weighing(mut self, mass: f32) -> Self {
        self.mass = Some(mass);
        self
    }

    /// Matériau de la bibliothèque.
    #[must_use]
    pub fn made_of(mut self, material: &str) -> Self {
        self.material = Some(material.to_owned());
        self
    }

    /// Coque sur mesure, voir [`Self::sections`].
    #[must_use]
    pub fn shaped(mut self, sections: &[[f32; 5]]) -> Self {
        self.sections = sections.iter().copied().map(Section::from).collect();
        self
    }

    /// Orientation (degrés).
    #[must_use]
    pub fn turned(mut self, rotation: [f32; 3]) -> Self {
        self.rotation = rotation;
        self
    }

    /// Règle `name`.
    #[must_use]
    pub fn with(mut self, name: &str, value: f32) -> Self {
        self.settings.insert(name.to_owned(), value);
        self
    }

    /// Valeur d'un réglage, ou sa valeur de départ.
    #[must_use]
    pub fn get(&self, name: &str) -> f32 {
        self.settings.get(name).copied().unwrap_or_else(|| {
            self.kind
                .settings()
                .iter()
                .find(|s| s.name == name)
                .map_or(0.0, |s| s.default)
        })
    }

    /// Dimensions.
    #[must_use]
    pub fn dims(&self) -> Vec3 {
        Vec3::from_array(self.size)
    }

    /// Volume étanche d'une coque, `cells` compartiments ; `turn` : son orientation.
    #[must_use]
    pub(crate) fn hull(&self, tube: bool, cells: usize, turn: Quat) -> HullForm {
        if self.sections.is_empty() {
            HullForm::fitted(self.dims(), self.get("fullness"), tube, cells, turn)
        } else {
            HullForm::new(self.dims(), &self.sections, cells, turn)
        }
    }

    /// Orientation.
    #[must_use]
    pub fn quat(&self) -> Quat {
        let [x, y, z] = self.rotation.map(f32::to_radians);
        Quat::from_euler(EulerRot::YXZ, y, x, z)
    }

    /// Vérifie dimensions, réglages et nom.
    ///
    /// # Errors
    /// Ce qui ne va pas et ce qui est accepté.
    pub fn check(&self) -> Result<(), String> {
        let who = format!("pièce « {} »", self.name);
        if self.name.trim().is_empty() {
            return Err(format!("une pièce ({}) n'a pas de nom", self.kind.name()));
        }
        if !self.size.iter().all(|v| (0.001..=500.0).contains(v)) {
            return Err(format!(
                "{who} : dimensions {:?} hors limites (0,001 à 500 m chacune)",
                self.size
            ));
        }
        if !self.position.iter().all(|v| v.abs() <= 500.0)
            || !self.rotation.iter().all(|v| v.is_finite())
        {
            return Err(format!("{who} : position ou orientation hors limites"));
        }
        if let Some(mass) = self.mass.filter(|m| !(0.0..=5.0e8).contains(m)) {
            return Err(format!(
                "{who} : masse {mass} kg hors limites (0 à 500 000 000)"
            ));
        }
        if let Some(solid) = self.solid.filter(|s| !(0.0..=1.0).contains(s)) {
            return Err(format!("{who} : `solid` vaut {solid}, 0 à 1 attendu"));
        }
        if !self.sections.is_empty() {
            if self.kind != PartKind::Hull {
                return Err(format!(
                    "{who} : seule une coque (« hull ») a des `sections`"
                ));
            }
            let ordered = self.sections.windows(2).all(|w| w[0].along < w[1].along);
            let sane = self.sections.iter().all(|s| {
                s.along.abs() <= 1.0
                    && (0.0..=1.0).contains(&s.half)
                    && s.low.abs() <= 2.0
                    && s.high.abs() <= 2.0
                    && s.low < s.high
                    && (1.0..=60.0).contains(&s.bulge)
            });
            if !ordered || !sane || !(2..=24).contains(&self.sections.len()) {
                return Err(format!(
                    "{who} : `sections` attend 2 à 24 lignes [place −1 à 1 croissante, demi-largeur 0 à 1, bas, haut (−2 à 2, bas < haut), rondeur 1 à 60], ex. [[-1, 0.1, 0.2, 1, 2], [0, 1, -1, 1, 6], [1, 0.9, -1, 1, 6]]"
                ));
            }
        }
        for (name, value) in &self.settings {
            let known = self.kind.settings();
            let Some(setting) = known.iter().find(|s| s.name == name) else {
                return Err(format!(
                    "{who} : réglage « {name} » inconnu ; réglages d'une pièce « {} » : {}",
                    self.kind.name(),
                    if known.is_empty() {
                        "aucun".to_owned()
                    } else {
                        known.iter().map(|s| s.name).collect::<Vec<_>>().join(", ")
                    }
                ));
            };
            let (min, max) = setting.range;
            if !(min..=max).contains(value) {
                return Err(format!(
                    "{who} : `{name}` vaut {value}, {min} à {max} attendu ({})",
                    setting.help
                ));
            }
        }
        Ok(())
    }
}

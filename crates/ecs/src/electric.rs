//! Phase 155 : appareils électriques, câbles et aimants posés dans la scène.
//!
//! Les identifiants cités sont ceux des entités (`EntityId`), comme dans les articulations.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Appareil électrique.
///
/// ```json
/// "Electric": { "device": { "generator": { "volts": 230, "watts": 3000 } } }
/// "Electric": { "device": { "lamp": { "volts": 230, "watts": 60 } } }
/// "Electric": { "device": { "switch": { "closed": false } } }
/// ```
///
/// Bornes : `+` et `-` pour un appareil simple. Un interrupteur, un fusible, un disjoncteur ou un
/// transformateur a en plus une sortie (`out`) ; son neutre (`-`) traverse.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Electric {
    /// Genre et valeurs.
    pub device: Device,
    /// Étanche : l'eau n'y entre pas.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sealed: bool,
    /// Grillé : il ne laisse plus passer de courant.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub burnt: bool,
}

/// Genre d'appareil. Les valeurs sont celles écrites sur l'étiquette d'un vrai appareil.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Device {
    /// Pile ou batterie.
    Battery {
        /// Tension à pleine charge (V).
        volts: f32,
        /// Énergie contenue (Wh).
        watt_hours: f32,
        /// Résistance interne (Ω) ; absente : déduite de l'énergie contenue.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ohms: Option<f32>,
        /// Part de charge au départ (0 à 1).
        #[serde(default = "one")]
        charge: f32,
        /// `false` : une pile, qui ne se recharge pas.
        #[serde(default = "yes")]
        rechargeable: bool,
    },
    /// Générateur, groupe électrogène, panneau solaire ou arrivée du réseau.
    Generator {
        /// Tension (V).
        volts: f32,
        /// Puissance maximale (W) ; au-delà, il se coupe.
        watts: f32,
        /// En marche.
        #[serde(default = "yes")]
        on: bool,
        /// Neutre relié à la terre, comme dans une maison.
        #[serde(default = "yes")]
        earthed: bool,
    },
    /// Lampe. La lumière de l'entité (`PointLight`…) suit sa tension.
    Lamp {
        /// Tension prévue (V).
        volts: f32,
        /// Puissance prévue (W).
        watts: f32,
        /// À filament ou à DEL.
        #[serde(default)]
        kind: BulbKind,
    },
    /// Moteur. Il fait tourner la charnière (`Joints3d` avec un moteur) de l'entité.
    Motor {
        /// Tension prévue (V).
        volts: f32,
        /// Puissance prévue (W).
        watts: f32,
        /// Vitesse prévue (tours par minute).
        rpm: f32,
        /// Part de la puissance prévue que la machine demande (0 : à vide).
        #[serde(default = "one")]
        load: f32,
        /// Bloqué : il ne tourne plus et chauffe.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        blocked: bool,
    },
    /// Radiateur, plaque, grille-pain : tout devient chaleur, donnée à l'objet.
    Heater {
        /// Tension prévue (V).
        volts: f32,
        /// Puissance prévue (W).
        watts: f32,
    },
    /// Résistance.
    Resistor {
        /// Résistance (Ω).
        ohms: f32,
    },
    /// Appareil électronique (télévision, ordinateur, réfrigérateur) : puissance constante.
    Appliance {
        /// Tension prévue (V) ; sous 70 %, il s'éteint.
        volts: f32,
        /// Puissance (W).
        watts: f32,
    },
    /// Interrupteur.
    Switch {
        /// Fermé : le courant passe.
        #[serde(default)]
        closed: bool,
    },
    /// Fusible : fond une fois pour toutes (`burnt`) si le courant dépasse longtemps son calibre.
    Fuse {
        /// Calibre (A).
        amps: f32,
    },
    /// Disjoncteur : comme un fusible, mais se réarme.
    Breaker {
        /// Calibre (A).
        amps: f32,
        /// Différentiel (mA) : se coupe si ce courant part à la terre, par exemple à travers
        /// quelqu'un.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        differential: Option<f32>,
        /// Fermé : le courant passe.
        #[serde(default = "yes")]
        closed: bool,
    },
    /// Transformateur : du primaire (`+`) au secondaire (`out`).
    Transformer {
        /// Tension du primaire (V).
        primary: f32,
        /// Tension du secondaire (V).
        secondary: f32,
        /// Puissance prévue (W).
        watts: f32,
    },
    /// Électroaimant : attire le fer et l'acier tant que le courant passe.
    Electromagnet {
        /// Tension prévue (V).
        volts: f32,
        /// Puissance prévue (W).
        watts: f32,
        /// Tours de fil.
        turns: f32,
        /// Surface d'un pôle (cm²).
        pole: f32,
    },
    /// Prise ou boîte de dérivation : relie les câbles qui y arrivent.
    Socket,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

impl Device {
    /// Nom français.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Battery { .. } => "batterie",
            Self::Generator { .. } => "générateur",
            Self::Lamp { .. } => "lampe",
            Self::Motor { .. } => "moteur",
            Self::Heater { .. } => "chauffage",
            Self::Resistor { .. } => "résistance",
            Self::Appliance { .. } => "appareil électronique",
            Self::Switch { .. } => "interrupteur",
            Self::Fuse { .. } => "fusible",
            Self::Breaker { .. } => "disjoncteur",
            Self::Transformer { .. } => "transformateur",
            Self::Electromagnet { .. } => "électroaimant",
            Self::Socket => "prise",
        }
    }

    /// `true` : il a une sortie (`out`) en plus de `+` et `-`.
    #[must_use]
    pub fn has_output(&self) -> bool {
        matches!(
            self,
            Self::Switch { .. }
                | Self::Fuse { .. }
                | Self::Breaker { .. }
                | Self::Transformer { .. }
        )
    }
}

/// Genre de lampe.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulbKind {
    /// À filament : baisse et rougit quand la tension baisse, grille quand elle monte.
    Filament,
    /// À DEL : même lumière tant que la tension suffit.
    #[default]
    Led,
}

/// Borne d'un appareil.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Pole {
    /// Phase, ou pôle positif.
    #[default]
    #[serde(rename = "+")]
    Plus,
    /// Neutre, ou pôle négatif.
    #[serde(rename = "-")]
    Minus,
    /// Sortie d'un interrupteur, d'un fusible, d'un disjoncteur ou d'un transformateur.
    #[serde(rename = "out")]
    Out,
}

/// Bout d'un câble.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plug {
    /// Appareil, ou objet conducteur (clôture, plaque…).
    pub id: u64,
    /// Borne. Pour un câble à deux fils, celle du premier fil : le second va au neutre.
    #[serde(default)]
    pub pole: Pole,
}

/// Câble entre deux appareils.
///
/// ```json
/// "Cable": { "from": { "id": 3 }, "to": { "id": 5 }, "section": 1.5 }
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cable {
    /// Premier bout.
    pub from: Plug,
    /// Second bout.
    pub to: Plug,
    /// Métal des fils, de la bibliothèque des matériaux.
    #[serde(default = "Cable::default_material")]
    pub material: String,
    /// Section d'un fil (mm²).
    #[serde(default = "Cable::default_section")]
    pub section: f32,
    /// Nombre de fils : 2 (aller et retour) ou 1.
    #[serde(default = "Cable::default_wires")]
    pub wires: u8,
    /// Longueur (m) ; absente : celle du chemin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f32>,
    /// Points de passage (monde, m) entre les deux bouts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<[f32; 3]>,
    /// Gaine intacte. Sans gaine, le toucher électrocute.
    #[serde(default = "yes")]
    pub insulated: bool,
    /// Coupé.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cut: bool,
    /// Brins de chaque fil d'un cordon souple. Avec une longueur (`length`), ils cassent un à un
    /// quand le cordon est trop tendu ; 0 : un câble qui ne casse pas.
    #[serde(default, skip_serializing_if = "none")]
    pub strands: u16,
    /// Brins déjà cassés dans chaque fil, à la sortie du premier bout (`from`).
    #[serde(default, skip_serializing_if = "none")]
    pub broken: u16,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "forme demandée par serde"
)]
fn none(n: &u16) -> bool {
    *n == 0
}

impl Cable {
    /// Longueur (m) abîmée quand des brins cassent : là où un cordon plie, à la sortie de sa fiche.
    pub const WORN: f32 = 0.3;

    /// Part des brins encore entiers (0 à 1).
    #[must_use]
    pub fn whole(&self) -> f32 {
        if self.strands == 0 {
            return 1.0;
        }
        f32::from(self.strands.saturating_sub(self.broken)) / f32::from(self.strands)
    }

    /// `true` : assez tendu, il casse.
    #[must_use]
    pub fn breakable(&self) -> bool {
        self.strands > 0 && self.length.is_some() && !self.cut
    }

    fn default_material() -> String {
        "copper".to_owned()
    }
    fn default_section() -> f32 {
        1.5
    }
    fn default_wires() -> u8 {
        2
    }

    /// Câble en cuivre de 1,5 mm² à deux fils.
    #[must_use]
    pub fn between(from: Plug, to: Plug) -> Self {
        Self {
            from,
            to,
            material: Self::default_material(),
            section: Self::default_section(),
            wires: Self::default_wires(),
            length: None,
            path: Vec::new(),
            insulated: true,
            cut: false,
            strands: 0,
            broken: 0,
        }
    }
}

/// Aimant permanent : attire le fer et l'acier, attire ou repousse un autre aimant.
///
/// ```json
/// "Magnet": { "tesla": 1.2, "size": [0.05, 0.02] }
/// ```
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Magnet {
    /// Aimantation rémanente (T) : 0,4 pour une ferrite, 1,2 pour un néodyme.
    pub tesla: f32,
    /// Diamètre et épaisseur (m). Le pôle nord regarde l'axe Y de l'objet.
    pub size: [f32; 2],
}

impl Default for Magnet {
    fn default() -> Self {
        Self {
            tesla: 1.2,
            size: [0.05, 0.02],
        }
    }
}

/// Ce que mesure un multimètre sur un appareil ou un câble. Décidé par le serveur et envoyé aux
/// clients : lampes allumées, câbles rougis et défauts se dessinent à partir de lui seul.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Power {
    /// Tension aux bornes (V). Câble : tension perdue en route.
    pub volts: f32,
    /// Courant (A).
    pub amps: f32,
    /// Puissance reçue (W) ; négative : l'appareil en fournit.
    pub watts: f32,
    /// Marche de l'appareil : lumière d'une lampe, vitesse d'un moteur, charge d'une batterie
    /// (1 : valeur prévue).
    pub level: f32,
    /// Température (°C) d'un câble ou d'un bobinage.
    pub celsius: f32,
    /// Ce qui l'empêche de marcher.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fault: Option<Fault>,
}

/// Défaut électrique.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// Fusible ou disjoncteur coupé par un courant trop fort.
    Overload,
    /// Disjoncteur différentiel coupé : du courant partait à la terre.
    Leak,
    /// Court-circuit.
    ShortCircuit,
    /// Grillé.
    Burnt,
    /// Batterie vide.
    Empty,
    /// Câble coupé ou fondu.
    Cut,
}

impl Fault {
    /// Phrase pour un joueur.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Overload => "coupé : trop de courant",
            Self::Leak => "coupé : du courant partait à la terre",
            Self::ShortCircuit => "court-circuit",
            Self::Burnt => "grillé",
            Self::Empty => "batterie vide",
            Self::Cut => "câble coupé",
        }
    }
}

/// État exact du calcul, au serveur seulement (jamais envoyé), gardé dans les sauvegardes.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ElectricState {
    /// Charge d'une batterie (0 à 1).
    pub charge: f64,
    /// Échauffement (K au-dessus de l'air) d'un câble ou d'un bobinage.
    pub heat: f64,
    /// Échauffement de la gaine d'un câble (K).
    pub sheath: f64,
    /// Échauffement d'un fusible ou d'un disjoncteur (1 : au calibre).
    pub trip: f64,
    /// Vitesse d'un moteur (rad/s).
    pub speed: f64,
    /// Tension vue au dernier calcul (V).
    pub volts: f64,
    /// Allongement d'un cordon (0,1 : 10 %) : le plus loin atteint dans le sens actuel.
    #[serde(skip_serializing_if = "still")]
    pub pull: f64,
    /// Allongement au dernier changement de sens.
    #[serde(skip_serializing_if = "still")]
    pub turn: f64,
    /// Fatigue laissée par les tractions passées.
    #[serde(skip_serializing_if = "still")]
    pub fatigue: f64,
}

// Clippy ne le signale qu'en 64 bits : un `f64` y tient dans un pointeur, pas dans le navigateur.
#[cfg_attr(
    target_pointer_width = "64",
    expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "forme demandée par serde"
    )
)]
fn still(x: &f64) -> bool {
    *x == 0.0
}

impl Default for ElectricState {
    fn default() -> Self {
        Self {
            charge: 1.0,
            heat: 0.0,
            sheath: 0.0,
            trip: 0.0,
            speed: 0.0,
            volts: 0.0,
            pull: 0.0,
            turn: 0.0,
            fatigue: 0.0,
        }
    }
}

/// Courant qui traverse quelqu'un. Posé et retiré par le serveur.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Shock {
    /// Courant (mA).
    pub milliamps: f32,
    /// Au-dessus de 10 mA, les muscles se contractent : il ne peut plus lâcher prise.
    pub locked: bool,
    /// Énergie du choc rapportée à celle qui arrête un cœur (1 : mortel).
    pub dose: f32,
}

/// Coup de foudre. Posé avec son seul courant, il frappe au pas suivant ce qui dépasse le plus
/// autour du `Transform3d` ; il reste ensuite visible, du nuage à `to`, puis disparaît.
///
/// ```json
/// "Bolt": { "kiloamps": 30 }
/// ```
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Bolt {
    /// Courant (kA).
    pub kiloamps: f32,
    /// Point frappé (monde, m), écrit par la simulation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<[f32; 3]>,
    /// Durée d'affichage qui reste (s).
    pub seconds: f32,
}

impl Default for Bolt {
    fn default() -> Self {
        Self {
            kiloamps: 30.0,
            to: None,
            seconds: 0.4,
        }
    }
}

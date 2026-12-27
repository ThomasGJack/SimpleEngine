//! Machines (phase 209) : engrenages, courroies, treuils, vérins, moteurs et outils. Une machine est
//! un ensemble d'entités qui portent chacune une pièce ([`MachinePart`]). Le calcul est dans
//! `se_machine`.
//!
//! Repère d'une pièce : elle tourne autour de son axe Z ; une pièce qui coulisse (crémaillère, tige,
//! coulisseau) avance le long de son axe X.

use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::EntityId;
use crate::component::Component;

/// Membre d'un train planétaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Port {
    /// Roue centrale.
    #[default]
    Sun,
    /// Porte-satellites.
    Carrier,
    /// Couronne.
    Ring,
}

/// Outil mené par une machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolKind {
    /// Scie : résiste toujours autant, tant qu'elle coupe.
    #[default]
    Saw,
    /// Meule à grain.
    Millstone,
    /// Ventilateur : l'effort croît avec le carré de la vitesse.
    Fan,
    /// Dynamo : l'effort croît avec la vitesse.
    Generator,
}

impl ToolKind {
    /// Nom en clair.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Saw => "scie",
            Self::Millstone => "meule",
            Self::Fan => "ventilateur",
            Self::Generator => "dynamo",
        }
    }
}

/// Pièce de machine et ses mesures (mètres, watts, tours par minute, bars).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PartKind {
    /// Moteur électrique. Avec un composant `Electric` sur la même entité, il suit sa tension.
    Motor {
        /// Puissance écrite sur la plaque (W).
        watts: f32,
        /// Vitesse à cette puissance (tours par minute).
        rpm: f32,
        /// Commande, de -1 (plein régime à l'envers) à 1 ; 0 : coupé, il tourne librement.
        #[serde(default = "one")]
        on: f32,
    },
    /// Moteur thermique.
    Engine {
        /// Puissance maximale (W).
        watts: f32,
        /// Vitesse à cette puissance (tours par minute).
        rpm: f32,
        /// Gaz, de 0 à 1.
        #[serde(default = "one")]
        throttle: f32,
    },
    /// Manivelle tournée à la main.
    Handle {
        /// Longueur du bras (m).
        radius: f32,
        /// Force de la main (N) ; un adulte tient 100 à 150 N.
        force: f32,
        /// Sens et part de cette force, de -1 à 1.
        #[serde(default = "one")]
        turn: f32,
    },
    /// Roue à eau. Dans un cours d'eau (`LiquidFlow`), le courant la pousse par-dessous ; avec
    /// `flow`, un canal lui verse l'eau par-dessus.
    WaterWheel {
        /// Rayon (m).
        radius: f32,
        /// Largeur (m).
        width: f32,
        /// Débit versé par un canal (m³/s).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        flow: Option<f32>,
    },
    /// Ailes de moulin à vent : leur axe Z fait face au vent.
    Windmill {
        /// Rayon (m).
        radius: f32,
        /// Nombre d'ailes.
        blades: u32,
    },
    /// Ressort de pendule, remonté d'avance.
    Spring {
        /// Couple au repos du ressort, presque détendu (N·m).
        torque: f32,
        /// Couple ajouté par tour remonté (N·m).
        rate: f32,
        /// Tours remontés au départ.
        turns: f32,
    },
    /// Engrenage : droit, conique (`bevel`) ou couronne à denture intérieure (`ring`).
    Gear {
        /// Dents.
        teeth: u32,
        /// Module (m) : diamètre primitif divisé par le nombre de dents.
        module: f32,
        /// Largeur (m).
        width: f32,
        /// Demi-angle du cône (°) ; 0 : roue droite.
        #[serde(default, skip_serializing_if = "is_zero")]
        bevel: f32,
        /// Denture intérieure.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        ring: bool,
    },
    /// Vis sans fin : une roue dentée du même module s'y engrène à angle droit.
    Worm {
        /// Filets.
        starts: u32,
        /// Module (m).
        module: f32,
        /// Rayon primitif (m).
        radius: f32,
    },
    /// Train planétaire. Le membre tenu ne tourne pas ; sans lui, c'est un différentiel.
    Planetary {
        /// Dents de la roue centrale.
        sun: u32,
        /// Dents de la couronne.
        ring: u32,
        /// Module (m).
        module: f32,
        /// Membre tenu.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hold: Option<Port>,
    },
    /// Roue lisse pour courroie.
    Wheel {
        /// Rayon (m).
        radius: f32,
        /// Largeur (m).
        width: f32,
    },
    /// Roue pour chaîne.
    Sprocket {
        /// Dents.
        teeth: u32,
        /// Pas de la chaîne (m) ; 0,0127 pour un vélo.
        pitch: f32,
    },
    /// Crémaillère : barre dentée qui coulisse.
    Rack {
        /// Dents.
        teeth: u32,
        /// Module (m).
        module: f32,
    },
    /// Vis qui fait avancer un écrou (lien `nut` vers un coulisseau).
    Screw {
        /// Avance par tour (m).
        pitch: f32,
        /// Rayon moyen (m).
        radius: f32,
    },
    /// Manivelle de bielle : pousse un coulisseau (lien `rod`).
    Crank {
        /// Rayon (m) : la moitié de la course.
        radius: f32,
        /// Longueur de la bielle (m).
        rod: f32,
    },
    /// Came : soulève un coulisseau (lien `cam`).
    Cam {
        /// Rayon de base (m).
        radius: f32,
        /// Levée (m).
        lift: f32,
    },
    /// Pièce guidée qui va et vient : coulisseau, écrou, poussoir.
    Slider {
        /// Course (m).
        stroke: f32,
        /// Masse (kg).
        mass: f32,
    },
    /// Rochet : ne laisse tourner que dans le sens positif.
    Ratchet {
        /// Dents.
        teeth: u32,
        /// Rayon (m).
        radius: f32,
        /// Cliquet levé : il laisse tout passer.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lifted: bool,
    },
    /// Frein.
    Brake {
        /// Rayon du disque (m).
        radius: f32,
        /// Couple serré à fond (N·m).
        torque: f32,
        /// Serrage, de 0 à 1.
        on: f32,
    },
    /// Volant d'inertie.
    Flywheel {
        /// Rayon (m).
        radius: f32,
        /// Largeur (m).
        width: f32,
    },
    /// Arbre.
    Shaft {
        /// Rayon (m).
        radius: f32,
        /// Longueur (m).
        length: f32,
    },
    /// Échappement d'horloge : laisse passer une demi-dent à chaque battement du pendule.
    Escapement {
        /// Dents de la roue.
        teeth: u32,
        /// Longueur du pendule (m) ; 0,994 bat la seconde.
        pendulum: f32,
    },
    /// Tambour de treuil.
    Drum {
        /// Rayon (m).
        radius: f32,
        /// Largeur (m).
        width: f32,
        /// Corde (`Rope`) enroulée par son premier bout.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rope: Option<EntityId>,
        /// Brins du moufle qui portent la charge.
        #[serde(default = "one_line", skip_serializing_if = "is_one")]
        lines: u32,
        /// Réas du moufle, renvois compris.
        #[serde(default, skip_serializing_if = "is_none")]
        sheaves: u32,
        /// Perte par réa, en part de la tension d'un brin (3 à 5 %).
        #[serde(default = "sheave_loss")]
        sheave_loss: f32,
    },
    /// Pompe à huile, menée par un arbre.
    Pump {
        /// Huile déplacée par tour (cm³).
        displacement: f32,
        /// Pression où la soupape s'ouvre (bar).
        max_bar: f32,
    },
    /// Distributeur : envoie l'huile dans les vérins qui le suivent.
    Valve {
        /// De -1 (rentre) à 1 (sort) ; 0 : fermé.
        #[serde(default)]
        open: f32,
        /// Clapet : fermé, il tient la charge.
        #[serde(default = "yes")]
        check: bool,
    },
    /// Vérin. `moves` désigne ce qu'il pousse.
    Cylinder {
        /// Diamètre du piston (m).
        bore: f32,
        /// Diamètre de la tige (m).
        rod: f32,
        /// Course (m).
        stroke: f32,
        /// Fuite interne à 100 bar et 40 °C (cm³/s).
        #[serde(default, skip_serializing_if = "is_zero")]
        leak: f32,
    },
    /// Outil : ce que la machine fait tourner ou va-et-venir.
    Tool {
        /// Genre.
        kind: ToolKind,
        /// Rayon (m).
        radius: f32,
        /// Puissance demandée à pleine charge (W).
        watts: f32,
        /// Vitesse de travail (tours par minute, ou allers-retours par minute).
        rpm: f32,
        /// Charge, de 0 (à vide) à 1 ; au-delà, on le force.
        #[serde(default = "one")]
        load: f32,
    },
}

fn one() -> f32 {
    1.0
}
fn yes() -> bool {
    true
}
fn one_line() -> u32 {
    1
}
fn sheave_loss() -> f32 {
    0.05
}
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "forme demandée par serde"
)]
fn is_zero(x: &f32) -> bool {
    *x == 0.0
}
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "forme demandée par serde"
)]
fn is_one(x: &u32) -> bool {
    *x == 1
}
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "forme demandée par serde"
)]
fn is_none(x: &u32) -> bool {
    *x == 0
}

impl PartKind {
    /// Nom en clair.
    #[must_use]
    pub fn label(&self) -> &'static str {
        match self {
            Self::Motor { .. } => "moteur électrique",
            Self::Engine { .. } => "moteur thermique",
            Self::Handle { .. } => "manivelle",
            Self::WaterWheel { .. } => "roue à eau",
            Self::Windmill { .. } => "ailes de moulin",
            Self::Spring { .. } => "ressort",
            Self::Gear { ring: true, .. } => "couronne",
            Self::Gear { bevel, .. } if *bevel != 0.0 => "engrenage conique",
            Self::Gear { .. } => "engrenage",
            Self::Worm { .. } => "vis sans fin",
            Self::Planetary { hold: None, .. } => "différentiel",
            Self::Planetary { .. } => "train planétaire",
            Self::Wheel { .. } => "poulie",
            Self::Sprocket { .. } => "pignon de chaîne",
            Self::Rack { .. } => "crémaillère",
            Self::Screw { .. } => "vis",
            Self::Crank { .. } => "vilebrequin",
            Self::Cam { .. } => "came",
            Self::Slider { .. } => "coulisseau",
            Self::Ratchet { .. } => "rochet",
            Self::Brake { .. } => "frein",
            Self::Flywheel { .. } => "volant",
            Self::Shaft { .. } => "arbre",
            Self::Escapement { .. } => "échappement",
            Self::Drum { .. } => "tambour",
            Self::Pump { .. } => "pompe",
            Self::Valve { .. } => "distributeur",
            Self::Cylinder { .. } => "vérin",
            Self::Tool { kind, .. } => kind.label(),
        }
    }

    /// Coulisse le long de X au lieu de tourner autour de Z.
    #[must_use]
    pub fn slides(&self) -> bool {
        matches!(
            self,
            Self::Rack { .. } | Self::Slider { .. } | Self::Cylinder { .. }
        )
    }

    /// Rayon où passent les dents, la courroie ou la corde (m) ; zéro pour les autres pièces.
    #[must_use]
    pub fn pitch_radius(&self) -> f32 {
        match *self {
            Self::Gear { teeth, module, .. } => 0.5 * teeth as f32 * module,
            Self::Sprocket { teeth, pitch } => {
                0.5 * pitch / (std::f32::consts::PI / teeth.max(3) as f32).sin()
            }
            Self::Wheel { radius, .. } | Self::Worm { radius, .. } | Self::Drum { radius, .. } => {
                radius
            }
            _ => 0.0,
        }
    }

    /// Rayon hors tout (m).
    #[must_use]
    pub fn reach(&self) -> f32 {
        match *self {
            Self::Gear {
                teeth,
                module,
                ring,
                ..
            } => (0.5 * teeth as f32 + if ring { 3.0 } else { 1.0 }) * module,
            Self::Worm { radius, module, .. } => radius + module,
            Self::Planetary { ring, module, .. } => (0.5 * ring as f32 + 3.0) * module,
            Self::WaterWheel { radius, .. }
            | Self::Windmill { radius, .. }
            | Self::Handle { radius, .. }
            | Self::Ratchet { radius, .. }
            | Self::Brake { radius, .. }
            | Self::Flywheel { radius, .. }
            | Self::Shaft { radius, .. }
            | Self::Tool { radius, .. }
            | Self::Screw { radius, .. }
            | Self::Drum { radius, .. }
            | Self::Crank { radius, .. } => radius,
            Self::Cam { radius, lift } => radius + lift,
            Self::Escapement { pendulum, .. } => 0.12 * pendulum.max(0.1),
            Self::Rack { teeth, module } => 0.5 * teeth as f32 * module * std::f32::consts::PI,
            Self::Slider { stroke, .. } | Self::Cylinder { stroke, .. } => stroke,
            Self::Wheel { .. } | Self::Sprocket { .. } => self.pitch_radius(),
            Self::Motor { watts, .. } | Self::Engine { watts, .. } => {
                // Un moteur de 1 kW tient dans 18 cm de diamètre, un de 100 kW dans 60 cm.
                0.09 * (watts.max(1.0) / 1000.0).powf(0.26)
            }
            Self::Spring { .. } | Self::Pump { .. } | Self::Valve { .. } => 0.1,
        }
    }
}

/// Façon dont une pièce en mène une autre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkKind {
    /// Même arbre : elles tournent ensemble.
    #[default]
    Shaft,
    /// Dents dans dents. Deux roues qui se touchent s'engrènent aussi sans lien.
    Mesh,
    /// Courroie.
    Belt,
    /// Courroie croisée : l'autre roue tourne à l'envers.
    CrossedBelt,
    /// Chaîne.
    Chain,
    /// Bielle, d'un vilebrequin à un coulisseau.
    Rod,
    /// Came contre un coulisseau.
    Cam,
    /// Vis dans un écrou (coulisseau).
    Nut,
    /// Tuyau d'huile : de la pompe au distributeur, du distributeur au vérin.
    Hose,
}

impl LinkKind {
    /// Nom en clair.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Shaft => "arbre commun",
            Self::Mesh => "denture",
            Self::Belt => "courroie",
            Self::CrossedBelt => "courroie croisée",
            Self::Chain => "chaîne",
            Self::Rod => "bielle",
            Self::Cam => "came",
            Self::Nut => "écrou",
            Self::Hose => "tuyau d'huile",
        }
    }
}

/// Lien d'une pièce vers une autre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PartLink {
    /// Autre pièce.
    pub to: EntityId,
    /// Genre.
    #[serde(default)]
    pub by: LinkKind,
    /// Membre de cette pièce, si c'est un train planétaire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<Port>,
    /// Membre de l'autre pièce, si c'est un train planétaire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_port: Option<Port>,
}

impl PartLink {
    /// Lien simple.
    #[must_use]
    pub fn new(to: EntityId, by: LinkKind) -> Self {
        Self {
            to,
            by,
            port: None,
            to_port: None,
        }
    }
}

/// Pièce d'une machine.
///
/// ```json
/// "MachinePart": { "part": { "gear": { "teeth": 36, "module": 0.01, "width": 0.04 } },
///                  "links": [ { "to": 12, "by": "shaft" } ] }
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachinePart {
    /// Genre et mesures.
    pub part: PartKind,
    /// Pièces qu'elle mène ou qui la mènent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<PartLink>,
    /// Matière de la bibliothèque ; absente : acier, ou bois pour les grandes roues.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Objet mené : celui dont la charnière ou la glissière (`Joints3d`) suit cette pièce.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moves: Option<EntityId>,
    /// Vérin qui pousse un objet à charnière : point de cet objet (dans son repère, m) où tient sa
    /// tige. Absent : là où elle arrive au premier tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook: Option<Vec3>,
    /// Cassée : elle ne transmet plus rien.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub broken: bool,
    /// Ne casse jamais.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unbreakable: bool,
}

impl MachinePart {
    /// Pièce seule.
    #[must_use]
    pub fn new(part: PartKind) -> Self {
        Self {
            part,
            links: Vec::new(),
            material: None,
            moves: None,
            hook: None,
            broken: false,
            unbreakable: false,
        }
    }

    /// La même, liée à `to`.
    #[must_use]
    pub fn linked(mut self, to: EntityId, by: LinkKind) -> Self {
        self.links.push(PartLink::new(to, by));
        self
    }
}

/// Comment une pièce suit sa machine. Écrit par le serveur quand la machine change ; avec
/// [`MachineMotion`], chaque joueur en tire la même position à chaque instant.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MachineTurn {
    /// Pièce qui porte le mouvement ([`MachineMotion`]).
    pub lead: EntityId,
    /// Rang de sa rotation dans ce mouvement.
    pub group: u32,
    /// Radians (ou mètres) de cette pièce pour un radian de cette rotation.
    pub ratio: f64,
    /// Angle (rad) ou place (m) quand cette rotation est à zéro.
    pub start: f64,
    /// Bielle ou came qui la pousse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Push>,
    /// Porte-satellites d'un train planétaire ; le reste décrit sa roue centrale.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carrier: Option<Follow>,
    /// Horloge : la rotation avance par battements de cet angle (rad).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beat: Option<f64>,
    /// Elle coulisse le long de X au lieu de tourner autour de Z.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub slides: bool,
}

/// Rotation tirée d'une autre.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Follow {
    /// Rang de la rotation suivie.
    pub group: u32,
    /// Radians pour un radian de celle-ci.
    pub ratio: f64,
    /// Angle (rad) quand elle est à zéro.
    pub start: f64,
}

/// Mouvement de va-et-vient tiré d'une rotation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Push {
    /// Bielle : rayon du vilebrequin et longueur (m).
    Rod {
        /// Rayon (m).
        radius: f64,
        /// Longueur (m).
        length: f64,
    },
    /// Came : levée (m).
    Cam {
        /// Levée (m).
        lift: f64,
    },
}

impl Push {
    /// Place du coulisseau (m), nulle au milieu de la course d'une bielle et au creux d'une came,
    /// et sa vitesse (m par radian).
    #[must_use]
    pub fn at(self, angle: f64) -> (f64, f64) {
        let (s, c) = angle.sin_cos();
        match self {
            Self::Rod { radius: r, length } => {
                let l = length.max(1.001 * r);
                let side = (l * l - r * r * s * s).sqrt();
                (r * c + side - l, -r * s - r * r * s * c / side)
            }
            Self::Cam { lift } => (0.5 * lift * (1.0 - c), 0.5 * lift * s),
        }
    }
}

impl MachineTurn {
    /// Angle (rad) ou place (m) de la pièce, `angle` étant la rotation de son groupe.
    #[must_use]
    pub fn place(&self, angle: f64) -> f64 {
        let own = self.start + self.ratio * self.ticked(angle);
        self.push.map_or(own, |p| p.at(own).0)
    }

    /// Une horloge saute au début de chaque battement, puis attend le suivant.
    fn ticked(&self, angle: f64) -> f64 {
        let Some(beat) = self.beat.filter(|b| *b > 0.0) else {
            return angle;
        };
        let done = (angle / beat).floor();
        beat * (done + ((angle / beat - done) * 6.0).min(1.0))
    }
}

/// Mouvement d'une machine, porté par sa première pièce. Le serveur ne le renvoie que lorsqu'il
/// s'écarte de ce que chacun en déduit.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MachineMotion {
    /// Tick de la mesure.
    pub tick: u64,
    /// Angle (rad ou m) de chaque rotation, puis sa vitesse (par seconde).
    pub turns: Vec<[f64; 2]>,
}

impl MachineMotion {
    /// Angle de la rotation `group` au tick `now` (avec sa fraction), `step` secondes par tick.
    #[must_use]
    pub fn angle(&self, group: usize, now: f64, step: f64) -> f64 {
        self.turns
            .get(group)
            .map_or(0.0, |[a, v]| a + v * (now - self.tick as f64) * step)
    }
}

/// État d'une pièce tenu par le serveur : une partie reprise continue sans secousse.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct MachineState {
    /// Angle (rad) ou place (m).
    pub at: f64,
    /// Vitesse (rad/s ou m/s).
    pub speed: f64,
    /// Ressort : tours restants. Pompe : température de l'huile (°C). Échappement : secondes
    /// écoulées. Dents sautées pour un engrenage.
    pub store: f64,
}

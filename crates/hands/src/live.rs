//! Ce que les mains d'un personnage font et tiennent : ordres reçus et objets en main.

use glam::{Quat, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::{Grip, HandGrip};
use serde::{Deserialize, Serialize};

use crate::force::Squeeze;
use crate::haul::{Haul, Stage, Way};
use crate::plan::Touch;

/// Nom de [`Hands`] dans les scènes, scripts et outils.
pub const HANDS: &str = "Hands";

/// Une main.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// Droite.
    Right,
    /// Gauche.
    Left,
}

impl Side {
    /// Les deux mains.
    pub const BOTH: [Self; 2] = [Self::Right, Self::Left];

    /// 0 : droite, 1 : gauche (ordre de [`se_ecs::Reach`]).
    #[must_use]
    pub const fn index(self) -> usize {
        match self {
            Self::Right => 0,
            Self::Left => 1,
        }
    }

    /// L'autre main.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
        }
    }

    /// Os suivi par l'objet tenu ([`se_ecs::BoneSocket`]).
    #[must_use]
    pub const fn bone(self) -> &'static str {
        match self {
            Self::Right => "main_droite",
            Self::Left => "main_gauche",
        }
    }

    /// Nom affiché.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Right => "main droite",
            Self::Left => "main gauche",
        }
    }
}

/// Un geste demandé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Prend un objet à portée. La prise est choisie toute seule, sauf si `grip` en impose une.
    Take {
        /// Objet.
        item: u64,
        /// Prise voulue.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grip: Option<Grip>,
    },
    /// Passe l'objet tenu dans l'autre main.
    Pass,
    /// Donne l'objet tenu au personnage `to`.
    Give {
        /// Personnage qui reçoit.
        to: u64,
    },
    /// Lance l'objet tenu : vers le point `at`, ou à la vitesse `velocity` (m/s).
    Throw {
        /// Point visé (monde).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Vec3>,
        /// Vitesse de départ (monde).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        velocity: Option<Vec3>,
    },
    /// Pose l'objet tenu : son origine arrive en `at`.
    Put {
        /// Point (monde).
        at: Vec3,
        /// Lacet de l'objet posé (degrés) ; le plus commode par défaut.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        yaw: Option<f32>,
    },
    /// Lâche l'objet tenu.
    Drop,
    /// Pousse un objet des deux mains à plat.
    Push {
        /// Objet.
        item: u64,
        /// Force (N).
        force: f32,
        /// Durée (s).
        seconds: f32,
    },
    /// Tourne un objet fixé sur lui-même, sans l'emporter : clé dans une serrure, levier, vanne.
    Turn {
        /// Objet : il tourne autour de son origine.
        item: u64,
        /// Angle (degrés).
        degrees: f32,
        /// Axe, dans le repère de l'objet.
        axis: Vec3,
        /// Durée (s).
        seconds: f32,
    },
    /// Porte un objet lourd de tout le corps.
    Lift {
        /// Objet.
        item: u64,
        /// Dans les bras, sur l'épaule, dans le dos, ou tiré au sol.
        #[serde(default)]
        way: Way,
        /// Personnage qui aide, placé à l'autre bout.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        with: Option<u64>,
    },
    /// Reçoit l'objet qu'une autre main tend (interne).
    Receive {
        /// Objet.
        item: u64,
    },
}

impl Act {
    /// Ce geste prend `item`.
    fn takes(&self, item: u64) -> bool {
        matches!(self, Self::Take { item: i, .. } | Self::Lift { item: i, .. } | Self::Receive { item: i } if *i == item)
    }
}

/// Un ordre et la main qui l'exécute (la plus commode par défaut).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Order {
    /// Main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<Side>,
    /// Geste.
    pub act: Act,
}

/// Une prise choisie : où la main se place sur l'objet, et comment les doigts se ferment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hold {
    /// Objet.
    pub item: u64,
    /// Famille de prise.
    pub grip: Grip,
    /// Creux de la paume dans le repère de l'objet, à l'échelle (m).
    pub at: Vec3,
    /// Orientation de la main dans ce repère.
    pub turn: Quat,
    /// Doigts ouverts, avant de prendre.
    pub open: HandGrip,
    /// Doigts fermés.
    pub closed: HandGrip,
    /// Contacts, dans le repère de la main.
    pub touches: Vec<Touch>,
    /// Longueur tenue (m) : au-delà, l'objet qui glisse tombe.
    pub length: f32,
    /// Masse (kg).
    pub mass: f32,
    /// L'objet doit rester droit : un récipient, un plateau.
    pub level: bool,
    /// Serrage.
    #[serde(default)]
    pub squeeze: Squeeze,
    /// Direction où l'objet glisse, dans le repère de la main.
    #[serde(default)]
    pub drift: Vec3,
    /// Fin du trajet de l'objet jusqu'à sa place exacte dans la main (s).
    #[serde(default)]
    pub settle: f32,
    /// Place de la main quand l'objet est porté, dans le repère du personnage (m).
    #[serde(default)]
    pub carry: Option<(Vec3, Quat)>,
    /// Récipient plein : son trajet sans secousse.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gentle: Option<Gentle>,
    /// L'objet a pivoté entre les doigts pour rester droit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub upright: bool,
    /// Dernière place et vitesse de l'objet, pour connaître son élan.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<(glam::DVec3, Vec3)>,
    /// Rien ne bouge : l'objet dort dans la main.
    #[serde(skip)]
    pub(crate) quiet: Option<Quiet>,
}

/// Ce qui réveillerait un objet endormi dans une main.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Quiet {
    pub(crate) item: Entity,
    pub(crate) at: glam::DVec3,
    pub(crate) turn: Vec3,
    pub(crate) wet: bool,
    pub(crate) strength: f32,
}

/// Trajet d'un récipient plein : le bras absorbe les à-coups du corps.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Gentle {
    /// Place du récipient (monde).
    pub at: glam::DVec3,
    /// Vitesse (monde).
    pub speed: Vec3,
    /// Orientation de la main, dans le repère du personnage.
    pub turn: Quat,
    /// Place voulue au tick précédent (monde).
    pub goal: glam::DVec3,
}

/// Étape d'un geste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Cherche une prise.
    Think,
    /// La main s'approche, ouverte.
    Approach,
    /// Elle va au contact.
    Contact,
    /// Les doigts se ferment.
    Close,
    /// L'objet tenu va où il faut (tendu, armé, au-dessus de l'endroit où le poser).
    Carry,
    /// L'autre main prend l'objet.
    Offer,
    /// Le geste lui-même : lancer, pousser, tourner.
    Move,
    /// Les doigts s'ouvrent.
    Open,
    /// La main s'écarte.
    Retreat,
}

/// Geste en cours d'une main.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Work {
    /// Geste.
    pub act: Act,
    /// Étape.
    pub step: Step,
    /// Temps passé dans l'étape (s).
    pub time: f32,
    /// Prise choisie, tant que l'objet n'est pas en main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<Box<Hold>>,
    /// Place de départ : l'objet qui tourne, la main qui s'écarte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<(glam::DVec3, Quat)>,
    /// Le choix de la prise est lancé.
    #[serde(skip)]
    pub(crate) picking: bool,
}

impl Work {
    pub(crate) fn new(act: Act, step: Step) -> Self {
        Self {
            act,
            step,
            time: 0.0,
            plan: None,
            from: None,
            picking: false,
        }
    }
}

/// Mains d'un personnage : objets tenus, geste en cours, ordres à venir. La machine qui décide
/// (serveur, éditeur, jeu solo) est la seule à s'en servir ; les autres reçoivent la pose.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hands {
    /// Force, 1 pour un adulte moyen.
    pub strength: f32,
    /// Ordres à venir, dans l'ordre.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub orders: Vec<Order>,
    /// Objet tenu par la main droite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<Box<Hold>>,
    /// Objet tenu par la main gauche.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<Box<Hold>>,
    /// Objet lourd porté de tout le corps.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub haul: Option<Haul>,
    /// Gestes en cours, main droite puis gauche.
    #[serde(skip_serializing_if = "idle")]
    pub work: [Option<Work>; 2],
    /// Le personnage ne se tourne pas de lui-même : un joueur le conduit.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub steady: bool,
    /// Mains dont ce composant commande la pose, droite puis gauche.
    #[serde(skip_serializing_if = "unposed")]
    pub posed: [bool; 2],
}

fn unposed(posed: &[bool; 2]) -> bool {
    *posed == [false; 2]
}

fn idle(work: &[Option<Work>; 2]) -> bool {
    work.iter().all(Option::is_none)
}

impl Default for Hands {
    fn default() -> Self {
        Self {
            strength: 1.0,
            orders: Vec::new(),
            right: None,
            left: None,
            haul: None,
            work: [None, None],
            steady: false,
            posed: [false; 2],
        }
    }
}

impl Hands {
    /// Objet tenu par une main.
    #[must_use]
    pub fn held(&self, side: Side) -> Option<&Hold> {
        match side {
            Side::Right => self.right.as_deref(),
            Side::Left => self.left.as_deref(),
        }
    }

    pub(crate) fn slot(&mut self, side: Side) -> &mut Option<Box<Hold>> {
        match side {
            Side::Right => &mut self.right,
            Side::Left => &mut self.left,
        }
    }

    /// Main qui tient `item`.
    #[must_use]
    pub fn side_of(&self, item: u64) -> Option<Side> {
        // Porté de tout le corps : la main droite répond pour les deux.
        if self.hauls() == Some(item) {
            return Some(Side::Right);
        }
        Side::BOTH
            .into_iter()
            .find(|s| self.held(*s).is_some_and(|h| h.item == item))
    }

    /// Objet lourd porté en ce moment, déjà soulevé.
    #[must_use]
    pub fn hauls(&self) -> Option<u64> {
        self.haul
            .filter(|h| h.stage != Stage::Reach)
            .map(|h| h.item)
    }

    /// Main libre, sans objet ni geste.
    #[must_use]
    pub fn free(&self, side: Side) -> bool {
        self.held(side).is_none() && self.work[side.index()].is_none() && self.haul.is_none()
    }

    /// `true` si un geste en cours ou à venir vise `item`.
    #[must_use]
    pub fn wants(&self, item: u64) -> bool {
        let aims = |act: &Act| act.takes(item);
        self.haul.is_some_and(|h| h.item == item)
            || self.orders.iter().any(|o| aims(&o.act))
            || self.work.iter().flatten().any(|w| aims(&w.act))
    }

    /// Renonce à prendre `item`.
    pub fn give_up(&mut self, item: u64) {
        let aims = |act: &Act| act.takes(item);
        self.orders.retain(|o| !aims(&o.act));
        self.haul
            .take_if(|h| h.item == item && h.stage == Stage::Reach);
        for work in &mut self.work {
            work.take_if(|w| aims(&w.act));
        }
    }

    /// Rien à faire ni à tenir.
    #[must_use]
    pub fn at_rest(&self) -> bool {
        self.orders.is_empty()
            && idle(&self.work)
            && self.right.is_none()
            && self.left.is_none()
            && self.haul.is_none()
    }
}

/// Ce qui vient d'arriver à un objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum What {
    /// Pris.
    Taken,
    /// Passé dans une autre main, du même personnage ou d'un autre.
    Given,
    /// Posé.
    Put,
    /// Lancé.
    Thrown,
    /// Lâché sur ordre.
    Dropped,
    /// Tombé : trop lourd ou trop glissant.
    Slipped,
    /// Poussé.
    Pushed,
    /// Tourné.
    Turned,
    /// Geste impossible ; `detail` dit pourquoi.
    Failed,
}

/// Un événement des mains.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandEvent {
    /// Tick.
    pub tick: u64,
    /// Personnage.
    pub who: u64,
    /// Main.
    pub hand: Side,
    /// Ce qui s'est passé.
    pub what: What,
    /// Objet.
    pub item: u64,
    /// Explication.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

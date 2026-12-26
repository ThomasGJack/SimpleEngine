//! Phase 127 : ce qu'un personnage tient, touche et regarde.
//!
//! - [`BoneSocket`] : un objet attaché ([`crate::Parent`]) suit un os du parent (une épée dans
//!   la main) au lieu de suivre le personnage entier.
//! - [`Reach`] : mains posées sur un objet ou un point (poignée de porte, volant, rampe).
//! - [`LookAt`] : tête et buste tournés vers une entité ou un point.
//! - [`Sitting`] : corps assis à une place de véhicule, ou en train d'y monter ou d'en descendre.
//! - [`Thrown`] : corps lancé par un choc, que la physique reprend.
//!
//! Ces composants ne portent que l'intention ; la pose est calculée par `se_anim`. Ils sont
//! ici pour que la navigation, l'IA et les véhicules puissent les poser sans dépendre de
//! l'animation.

use crate::component::Component;
use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Transform3d;

/// Nom de [`Reach`] dans les scènes, scripts et outils.
pub const REACH: &str = "Reach";
/// Nom de [`LookAt`] dans les scènes, scripts et outils.
pub const LOOK_AT: &str = "LookAt";

/// Os du parent suivi par un objet attaché. `Parent.local` est alors le placement dans le
/// repère de l'os.
///
/// ```json
/// "Parent": { "id": 3, "local": { "translation": [0, 0, 0] } }, "BoneSocket": { "bone": "main_droite" }
/// ```
///
/// Repère d'une main : origine au creux de la paume, +Y du côté du pouce (la lame d'une épée),
/// −Z vers le bout des doigts. Autres os : axes du personnage debout, origine à l'os.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BoneSocket {
    /// `main_droite`, `main_gauche`, `tete`, `torse`, `bassin`, ou le nom exact d'un os.
    pub bone: String,
    /// Os dans le repère du parent, à la fin du dernier tick (écrit par l'animation).
    #[serde(skip)]
    pub frame: Transform3d,
}

impl BoneSocket {
    /// Suit l'os `bone`.
    #[must_use]
    pub fn new(bone: impl Into<String>) -> Self {
        Self {
            bone: bone.into(),
            frame: Transform3d::IDENTITY,
        }
    }
}

/// But d'une main.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HandTarget {
    /// Entité touchée : la main la suit quand elle bouge. Absente : `point` est dans le monde.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<u64>,
    /// Point touché, dans le repère de `target` (sinon dans le monde).
    pub point: Vec3,
    /// Direction sortante de la surface au point touché, même repère : la paume s'y pose à
    /// plat. Absente : la main reste dans l'axe de l'avant-bras.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub normal: Option<Vec3>,
    /// Orientation complète de la main (même repère), pour une prise calculée : `point` est
    /// alors exactement le creux de la paume, et `normal` ne sert plus. Repère d'une main :
    /// voir [`BoneSocket`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub turn: Option<Quat>,
}

/// Nom de [`Grasp`] dans les scènes, scripts et outils.
pub const GRASP: &str = "Grasp";

/// Doigts d'un personnage : la prise de chaque main (phase 201). Calculé une fois par la
/// machine qui décide quand la main s'ouvre, puis se ferme ; toutes les autres n'ont plus qu'à
/// poser les doigts.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Grasp {
    /// Main droite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<HandGrip>,
    /// Main gauche.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<HandGrip>,
}

/// Prise d'une main.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HandGrip {
    /// Famille de prise.
    pub grip: Grip,
    /// Angles des doigts, du pouce à l'auriculaire, en dixièmes de degré depuis la main au
    /// repos : écartement (opposition pour le pouce), puis trois flexions.
    pub fingers: [[i16; 4]; 5],
}

/// Familles de prise d'une main humaine, d'après la taxonomie GRASP (Feix et al., 2016). Les
/// noms suivent l'usage : ce que la main fait, pas l'objet.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Grip {
    /// Gros cylindre à pleine main (bouteille, verre). GRASP 1.
    #[default]
    LargeWrap,
    /// Manche moyen, le pouce par-dessus les doigts (rampe, poignée). GRASP 3.
    MediumWrap,
    /// Petit manche serré. GRASP 2.
    SmallWrap,
    /// Balle au creux de la main. GRASP 11.
    PowerSphere,
    /// Grand disque, paume dessus (couvercle). GRASP 10.
    PowerDisk,
    /// Manche tenu pouce le long (marteau, raquette). GRASP 4.
    Hammer,
    /// Anse portée par les doigts en crochet (valise, seau). GRASP 15.
    Hook,
    /// Objet posé à plat sur la main ouverte (plateau). GRASP 30.
    Tray,
    /// Index tendu sur le dos de l'objet (couteau). GRASP 17.
    IndexAlong,
    /// Anneau du pouce et de l'index (goulot, tube). GRASP 31.
    Ring,
    /// Balle entre le pouce et deux doigts. GRASP 28.
    ThreeFingerSphere,
    /// Balle entre le pouce et trois doigts. GRASP 26.
    FourFingerSphere,
    /// Assiette tenue par le bord, doigts tendus dessous. GRASP 18.
    PlateEdge,
    /// Doigts dans deux anneaux (ciseaux). GRASP 19.
    Scissors,
    /// Entre l'index et le majeur (cigarette). GRASP 23.
    BetweenFingers,
    /// Contre le côté de l'index, pouce dessus (clé, carte). GRASP 16.
    Key,
    /// Baguettes. GRASP 21.
    Chopsticks,
    /// Pouce et trois doigts, objet appuyé sur le majeur (anse de tasse fine). GRASP 25.
    LateralTripod,
    /// Entre le pouce et l'index (graine, épingle). GRASP 9.
    Pinch,
    /// Pouce, index et majeur (petit bouchon). GRASP 14.
    Tripod,
    /// Pouce et trois doigts, du bout. GRASP 27.
    Quadpod,
    /// Du bout de tous les doigts, en ligne (boîte étroite). GRASP 6.
    Fingertips,
    /// Du bout de tous les doigts, en rond (couvercle, bol). GRASP 12.
    PrecisionDisk,
    /// Stylo. GRASP 20.
    Pen,
    /// Objet plat entre le pouce et les doigts tendus (livre, feuille). GRASP 22.
    Flat,
}

impl Grip {
    /// Toutes les prises.
    pub const ALL: [Self; 25] = [
        Self::LargeWrap,
        Self::MediumWrap,
        Self::SmallWrap,
        Self::PowerSphere,
        Self::PowerDisk,
        Self::Hammer,
        Self::Hook,
        Self::Tray,
        Self::IndexAlong,
        Self::Ring,
        Self::ThreeFingerSphere,
        Self::FourFingerSphere,
        Self::PlateEdge,
        Self::Scissors,
        Self::BetweenFingers,
        Self::Key,
        Self::Chopsticks,
        Self::LateralTripod,
        Self::Pinch,
        Self::Tripod,
        Self::Quadpod,
        Self::Fingertips,
        Self::PrecisionDisk,
        Self::Pen,
        Self::Flat,
    ];

    /// Numéro dans la taxonomie GRASP (1 à 33).
    #[must_use]
    pub const fn number(self) -> u8 {
        match self {
            Self::LargeWrap => 1,
            Self::SmallWrap => 2,
            Self::MediumWrap => 3,
            Self::Hammer => 4,
            Self::Fingertips => 6,
            Self::Pinch => 9,
            Self::PowerDisk => 10,
            Self::PowerSphere => 11,
            Self::PrecisionDisk => 12,
            Self::Tripod => 14,
            Self::Hook => 15,
            Self::Key => 16,
            Self::IndexAlong => 17,
            Self::PlateEdge => 18,
            Self::Scissors => 19,
            Self::Pen => 20,
            Self::Chopsticks => 21,
            Self::Flat => 22,
            Self::BetweenFingers => 23,
            Self::LateralTripod => 25,
            Self::FourFingerSphere => 26,
            Self::Quadpod => 27,
            Self::ThreeFingerSphere => 28,
            Self::Tray => 30,
            Self::Ring => 31,
        }
    }

    /// Case du tableau de la taxonomie (17 cases, numérotées dans l'ordre de ce code) : même
    /// force, même opposition, mêmes doigts.
    #[must_use]
    pub const fn family(self) -> u8 {
        match self {
            Self::LargeWrap
            | Self::MediumWrap
            | Self::SmallWrap
            | Self::PowerSphere
            | Self::PowerDisk => 1,
            Self::Hammer | Self::Hook | Self::Tray => 2,
            Self::IndexAlong => 3,
            Self::Ring => 4,
            Self::ThreeFingerSphere => 5,
            Self::FourFingerSphere | Self::PlateEdge => 6,
            Self::Scissors => 7,
            Self::BetweenFingers => 8,
            Self::Key => 9,
            Self::Chopsticks => 10,
            Self::LateralTripod => 11,
            Self::Pinch => 12,
            Self::Tripod => 13,
            Self::Quadpod => 14,
            Self::Fingertips | Self::PrecisionDisk => 15,
            Self::Pen => 16,
            Self::Flat => 17,
        }
    }
}

/// Mains posées sur des objets. Une main hors de portée revient à l'animation, et reprend dès
/// que l'objet est de nouveau à portée.
#[derive(Component, Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reach {
    /// Main droite.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub right: Option<HandTarget>,
    /// Main gauche.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub left: Option<HandTarget>,
    /// Posé par le moteur (porte ouverte par un PNJ) : le moteur le retire ensuite.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

/// Regard : la tête tourne vers la cible, le buste l'accompagne. Au-delà de ce qu'un cou
/// permet, le personnage renonce et regarde devant lui.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LookAt {
    /// Entité regardée : à la hauteur de sa tête si c'est un personnage, sinon à son origine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<u64>,
    /// Point regardé : dans le monde, ou décalage dans le repère de `target`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub point: Option<Vec3>,
    /// Force du regard, 0 (animation seule) à 1.
    pub weight: f32,
    /// Posé par le moteur (ce que le PNJ voit ou entend) : le moteur le retire ensuite.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub auto: bool,
}

impl Default for LookAt {
    fn default() -> Self {
        Self {
            target: None,
            point: None,
            weight: 1.0,
            auto: false,
        }
    }
}

impl LookAt {
    /// Regarde l'entité `id`.
    #[must_use]
    pub fn entity(id: u64) -> Self {
        Self {
            target: Some(id),
            ..Self::default()
        }
    }

    /// Regarde un point du monde.
    #[must_use]
    pub fn point(point: Vec3) -> Self {
        Self {
            point: Some(point),
            ..Self::default()
        }
    }
}

/// Façon de tenir à une place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeatStyle {
    /// Assis dans un siège, dos appuyé, pieds devant.
    #[default]
    Chair,
    /// À califourchon : moto, vélo, cheval.
    Saddle,
    /// Rien : l'animation du personnage reste seule (debout sur un pont de bateau).
    Free,
}

/// Volant ou guidon, dans le repère de la place.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HandWheel {
    /// Centre.
    pub center: Vec3,
    /// Rayon ; pour un guidon, la moitié de sa largeur.
    pub radius: f32,
    /// Inclinaison (rad) : 0 debout face au conducteur, π/2 à plat.
    pub tilt: f32,
}

/// Place d'un corps assis. Tout est mesuré dans le repère de la place : l'origine est aux pieds
/// du passager, −Z vers l'avant du véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SeatSpace {
    /// Façon de s'y tenir.
    pub style: SeatStyle,
    /// Dessus du coussin, sous les hanches.
    pub cushion: Vec3,
    /// Inclinaison du dossier vers l'arrière (rad) ; négative : penché en avant.
    pub recline: f32,
    /// Hauteur du plancher, ou des repose-pieds et des étriers.
    pub floor: f32,
    /// Place devant les hanches (m), pointe des pieds comprise.
    pub legroom: f32,
    /// Dessous du toit, s'il y en a un.
    pub roof: Option<f32>,
    /// Volant ou guidon, pour qui conduit.
    pub wheel: Option<HandWheel>,
    /// Où l'on se tient debout pour monter, au sol.
    pub door: Vec3,
}

/// Corps assis dans un véhicule, qui y monte ou qui en descend. Calculé par chaque machine à
/// partir de la place occupée : jamais sauvegardé ni envoyé.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Sitting {
    /// Place.
    pub space: SeatSpace,
    /// 0 : debout au sol ; 1 : assis.
    pub progress: f32,
    /// Variation de `progress` par seconde jusqu'au prochain calcul (0 s'il a lieu à chaque
    /// image).
    pub rate: f32,
    /// Part de `progress` passée à marcher jusqu'à la portière.
    pub approach: f32,
    /// D'où il vient, dans le repère de la place : pieds et lacet (rad).
    pub from: (Vec3, f32),
    /// Repère de la place dans le monde quand il ne la suit plus (il descend). Assis, sa propre
    /// position en tient lieu.
    pub frame: Option<Transform3d>,
    /// Rotation du volant (rad, positive vers la gauche) et sa vitesse.
    pub turn: (f32, f32),
}

/// Corps lancé à cette vitesse (m/s) par un choc : l'animation en fait une chute physique, puis
/// retire le composant.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Thrown(pub Vec3);

/// Remplace les identifiants d'entités cités par la valeur JSON du composant `name` (`Reach`
/// ou `LookAt`, les autres sont laissés). Une cible inconnue de `id` est retirée.
pub fn map_body_targets(name: &str, value: &mut Value, mut id: impl FnMut(u64) -> Option<u64>) {
    let mut map = |holder: &mut Value| -> bool {
        let Some(object) = holder.as_object_mut() else {
            return true;
        };
        let Some(old) = object.get("target").and_then(Value::as_u64) else {
            return true;
        };
        match id(old) {
            Some(new) => {
                object.insert("target".to_owned(), Value::from(new));
                true
            }
            None => false,
        }
    };
    match name {
        LOOK_AT => {
            if !map(value) {
                // Cible inconnue : sans elle, `point` ne voudrait plus rien dire.
                *value = serde_json::json!({ "weight": 0.0 });
            }
        }
        REACH => {
            for hand in ["right", "left"] {
                if value.get_mut(hand).is_some_and(|h| !map(h))
                    && let Some(object) = value.as_object_mut()
                {
                    object.remove(hand);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn targets_are_renumbered_or_dropped() {
        let mut v = serde_json::json!({
            "right": { "target": 4, "point": [0, 1, 0] },
            "left": { "target": 9, "point": [0, 1, 0] },
        });
        map_body_targets(REACH, &mut v, |id| (id == 4).then_some(40));
        assert_eq!(v["right"]["target"], 40);
        assert!(v.get("left").is_none(), "{v}");
        let mut v = serde_json::json!({ "target": 9, "weight": 1.0 });
        map_body_targets(LOOK_AT, &mut v, |_| None);
        let look: LookAt = serde_json::from_value(v).unwrap();
        assert_eq!((look.target, look.point, look.weight), (None, None, 0.0));
    }
}

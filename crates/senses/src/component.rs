//! Composants : réglages des sens, mémoire de ce qui a été perçu, bruits faits en bougeant.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use glam::Vec3;
use se_command::EntityId;
use serde::{Deserialize, Serialize};

/// Souvenirs gardés au plus par PNJ : le moins sûr est oublié d'abord.
pub const MAX_PERCEPTS: usize = 8;

/// Vue d'un PNJ.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sight {
    /// Portée (m). 0 : aveugle.
    pub range: f32,
    /// Angle total du champ de vision (degrés).
    pub angle: f32,
    /// Distance (m) à laquelle il sent une présence même dans son dos, sans mur entre eux.
    pub close_range: f32,
    /// Secondes pour repérer quelqu'un de bien visible à mi-portée (plus court de près).
    pub notice_seconds: f32,
    /// Hauteur des yeux au-dessus du point bas (m) ; absent : déduite du collider, sinon 1,6.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eye_height: Option<f32>,
}

impl Default for Sight {
    fn default() -> Self {
        Self {
            range: 25.0,
            angle: 120.0,
            close_range: 1.5,
            notice_seconds: 0.5,
            eye_height: None,
        }
    }
}

/// Ouïe d'un PNJ.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hearing {
    /// Finesse (dB) ajoutée à ce qu'il entend : 10 = chien de garde, −10 = dur d'oreille.
    pub acuity: f32,
    /// `false` : sourd.
    pub enabled: bool,
}

impl Default for Hearing {
    fn default() -> Self {
        Self {
            acuity: 0.0,
            enabled: true,
        }
    }
}

/// Sens d'un PNJ. Ajouté seul, il suffit : les réglages par défaut sont ceux d'un garde
/// attentif, qui guette les joueurs.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Senses {
    /// Vue.
    pub sight: Sight,
    /// Ouïe.
    pub hearing: Hearing,
    /// Secondes pendant lesquelles il cherche avant d'abandonner.
    pub memory_seconds: f32,
    /// Composants guettés, ex. `["Player"]` (défaut) ou `["Npc"]` : l'un d'eux suffit.
    pub detects: Vec<String>,
    /// Points de ronde, visités dans l'ordre quand tout est calme (lieu `@patrol`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub patrol: Vec<Vec3>,
    /// Vérifications de la vue par seconde.
    pub rate_hz: f32,
    /// Tourne la tête vers ce qu'il voit ou entend (personnages 3D).
    pub gaze: bool,
}

impl Default for Senses {
    fn default() -> Self {
        Self {
            sight: Sight::default(),
            hearing: Hearing::default(),
            memory_seconds: 15.0,
            detects: vec!["Player".to_owned()],
            patrol: Vec::new(),
            rate_hz: 5.0,
            gaze: true,
        }
    }
}

/// Sens par lequel quelque chose a été perçu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PerceivedBy {
    /// Vu.
    #[default]
    Sight,
    /// Entendu.
    Hearing,
}

/// État d'esprit, déduit de la mémoire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    /// Rien à signaler.
    #[default]
    Calm,
    /// A entendu quelque chose et va voir.
    Curious,
    /// Voit sa cible.
    Alert,
    /// L'a vue, l'a perdue et la cherche.
    Searching,
}

impl Mood {
    /// Nom utilisé en Luau et par le MCP.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Calm => "calm",
            Self::Curious => "curious",
            Self::Alert => "alert",
            Self::Searching => "searching",
        }
    }
}

/// Un souvenir : quelque chose de vu ou d'entendu.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Percept {
    /// Entité, si elle est connue (un bruit peut n'avoir pas d'auteur).
    pub entity: Option<EntityId>,
    /// Dernier sens qui l'a perçue.
    pub by: PerceivedBy,
    /// Genre de bruit (`step`, `shot`…), vide si vue.
    pub kind: String,
    /// Dernière position connue.
    pub position: Vec3,
    /// Vitesse au moment où elle a été vue (m/s) : sens de la fuite.
    pub velocity: Vec3,
    /// Secondes depuis la dernière perception.
    pub age: f32,
    /// 0 à 1 : à 1, la cible est repérée. Baisse quand elle n'est plus visible.
    pub notice: f32,
    /// Visible en ce moment, et repérée.
    pub visible: bool,
    /// A déjà été repérée du regard.
    pub seen: bool,
}

/// Ce qu'un PNJ sait : souvenirs, état d'esprit, lieux où aller. Écrit par le moteur.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Perception {
    /// État d'esprit.
    pub mood: Mood,
    /// Souvenirs, le plus important d'abord.
    pub percepts: Vec<Percept>,
    /// Certitude sur le premier souvenir (1 = sous les yeux, 0 = oublié).
    pub certainty: f32,
    /// Endroit à fouiller maintenant.
    pub search: Option<Vec3>,
    /// Endroits déjà fouillés pour cette recherche.
    pub searched: Vec<Vec3>,
    /// Secondes encore accordées pour rejoindre l'endroit en cours.
    pub travel_left: f32,
    /// Secondes passées à chercher sur place : il abandonne à `memory_seconds`.
    pub patience: f32,
    /// Poste : position au premier tick.
    pub home: Option<Vec3>,
    /// Rang du point de ronde en cours.
    pub patrol: u32,
    /// Position au dernier passage (sert à deviner où regarde un personnage 2D).
    pub last_position: Option<Vec3>,
    /// Direction du regard.
    pub facing: Vec3,
}

/// Lieux que les cerveaux peuvent viser, calculés par les sens pour chaque PNJ.
const PLACES: [(&str, &str); 4] = [
    ("@perceived", "dernière position connue de la cible"),
    ("@search", "prochain endroit à fouiller"),
    ("@home", "poste de départ"),
    (
        "@patrol",
        "point de ronde en cours (poste s'il n'y en a pas)",
    ),
];

/// Lieux d'un habitant (phase 163), rangés dans [`Landmarks`].
const LIFE_PLACES: [(&str, &str); 6] = [
    ("@house", "logement de l'habitant"),
    ("@work", "lieu de travail de l'habitant"),
    ("@friend", "proche ou ami à voir"),
    ("@leisure", "place, taverne ou marché du moment"),
    ("@safe", "endroit sûr, pendant un danger"),
    ("@shelter", "refuge de ceux qui n'ont plus de toit"),
];

/// Lieux propres à un personnage (`@house`, `@work`…), que son cerveau peut viser comme ceux
/// des sens. Recalculés par le système qui les pose : rien à sauvegarder.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct Landmarks(pub BTreeMap<String, Vec3>);

/// Noms des lieux que tout cerveau peut viser : ceux des sens, puis ceux des habitants.
pub fn all_place_names() -> impl Iterator<Item = &'static (&'static str, &'static str)> {
    PLACES.iter().chain(&LIFE_PLACES)
}

/// Noms des lieux donnés par les sens et leur sens.
#[must_use]
pub fn place_names() -> &'static [(&'static str, &'static str)] {
    &PLACES
}

impl Perception {
    /// Souvenir le plus important : visible, puis le plus récent.
    #[must_use]
    pub fn focus(&self) -> Option<&Percept> {
        self.percepts
            .first()
            .filter(|p| p.seen || p.by == PerceivedBy::Hearing)
    }

    /// Lieu nommé (voir [`place_names`]), ou `None` s'il n'y en a pas en ce moment.
    #[must_use]
    pub fn place(&self, name: &str, senses: Option<&Senses>) -> Option<Vec3> {
        match name {
            "@perceived" => self.focus().map(|p| p.position),
            "@search" => self.search.or_else(|| self.focus().map(|p| p.position)),
            "@home" => self.home,
            "@patrol" => senses
                .and_then(|s| {
                    let n = s.patrol.len();
                    (n > 0).then(|| s.patrol[self.patrol as usize % n])
                })
                .or(self.home),
            _ => None,
        }
    }
}

/// Bruits qu'une entité fait en bougeant. Les joueurs (`Player`) font des pas sans ce
/// composant ; il sert à les régler, ou à rendre bruyant autre chose.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NoiseMaker {
    /// Niveau d'un pas à la marche (dB à 1 m). Courir est plus fort, marcher lentement plus
    /// discret. 0 : pas silencieux.
    pub steps: f32,
    /// Longueur d'un pas (m).
    pub stride: f32,
    /// Niveau d'un choc à 3 m/s (dB à 1 m), pour un `RigidBody3d` ou un `RigidBody`
    /// dynamique : bouteille jetée, caisse qui tombe. 0 : silencieux.
    pub impact: f32,
}

impl Default for NoiseMaker {
    fn default() -> Self {
        Self {
            steps: crate::STEP_DB,
            stride: 0.75,
            impact: 0.0,
        }
    }
}

/// Collider qui laisse passer le regard : vitre, grillage, haie clairsemée.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SeeThrough {}

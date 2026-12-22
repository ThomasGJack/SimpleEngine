//! Vies de PNJ reliées (phase 163) : un habitant a un logement, un travail, une famille, des
//! amis, des horaires et des besoins ; il se souvient de ce qu'il a vécu, vu ou entendu, le
//! raconte autour de lui, se fait une opinion des gens et réagit au monde (pluie, incendie,
//! panne, crime, mort d'un proche).
//!
//! Tout l'état est dans des composants ([`Resident`], [`LifeMemory`], [`LifePlace`],
//! [`Town`]) : il est sauvegardé avec la scène et survit à un redémarrage.
//!
//! Les pièces déjà livrées ne sont pas remplacées, elles sont reliées : le cerveau de
//! l'habitant (`habitant` par défaut, ou le tien) reçoit des variables et des lieux (`@house`,
//! `@work`, `@friend`, `@leisure`, `@safe`, `@shelter`), Instinct aussi ; les sens
//! (phase 138) remplissent la mémoire ; la mini IA de dialogue raconte les souvenirs.

mod memory;
mod services;
mod system;
mod town;

pub use memory::{
    Fact, Happening, Known, LifeMemory, Reported, Sighting, Via, conversation, recollections,
    report,
};
pub use services::services;
pub use system::{AlertDef, LivesStats, clear_alert, lives_system, raise_alert};
pub use town::{TownOptions, TownPlan, plan_town};

pub(crate) use system::LivesCursor;

use bevy_ecs::component::Component;
use se_command::EntityId;
use se_ecs::ComponentRegistry;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::life::Relationships;
use crate::tx::GameComponent;

/// Cerveau livré avec le moteur.
pub const RESIDENT_BRAIN: &str = "habitant";
/// Distance (m) sous laquelle un habitant est « à » un lieu.
pub const PLACE_RADIUS: f32 = 4.0;

/// Ce que fait un habitant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Doing {
    /// Rien de particulier.
    #[default]
    Idle,
    /// Dort.
    Sleep,
    /// Est chez lui.
    Home,
    /// Travaille.
    Work,
    /// Prend l'air, voit du monde.
    Leisure,
    /// Va voir quelqu'un.
    Visit,
    /// S'abrite (pluie, logement perdu).
    Shelter,
    /// Fuit un danger.
    Flee,
}

impl Doing {
    /// En français, après « il ».
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Idle => "ne fait rien de particulier",
            Self::Sleep => "dort",
            Self::Home => "est chez lui",
            Self::Work => "travaille",
            Self::Leisure => "se promène",
            Self::Visit => "va voir quelqu'un",
            Self::Shelter => "se met à l'abri",
            Self::Flee => "fuit un danger",
        }
    }
}

/// Lien de famille.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kin {
    /// Parent.
    pub who: EntityId,
    /// Ce qu'il est pour lui : `conjoint`, `enfant`, `parent`, `fratrie`…
    pub tie: String,
}

/// Besoins d'un habitant (0 : au plus mal, 100 : comblé).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LifeNeeds {
    /// Faim.
    pub hunger: f32,
    /// Sommeil.
    pub energy: f32,
    /// Compagnie.
    pub social: f32,
    /// Distraction.
    pub fun: f32,
}

impl Default for LifeNeeds {
    fn default() -> Self {
        Self {
            hunger: 80.0,
            energy: 80.0,
            social: 60.0,
            fun: 60.0,
        }
    }
}

/// Habitant : sa vie, telle qu'on la règle (logement, travail, proches) et telle qu'elle se
/// déroule (besoins, activité, deuil).
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Resident {
    /// Logement ([`LifePlace`] de genre `home`).
    pub home: Option<EntityId>,
    /// Lieu de travail ([`LifePlace`] de genre `work`).
    pub work: Option<EntityId>,
    /// Métier affiché.
    pub job: String,
    /// Famille.
    pub family: Vec<Kin>,
    /// Amis.
    pub friends: Vec<EntityId>,
    /// Besoins.
    pub needs: LifeNeeds,
    /// Activité en cours (écrite par le moteur).
    pub doing: Doing,
    /// Logement perdu dans un incendie.
    pub lost_home: Option<EntityId>,
    /// Quelqu'un qu'il veut prévenir.
    pub errand: Option<EntityId>,
    /// Fin du deuil (heures de jeu depuis le jour 0).
    pub grief_until: f64,
    /// Mort : il ne bouge plus, ses proches le pleurent.
    pub dead: bool,
    /// Heure de jeu de la dernière mise à jour (écrite par le moteur).
    pub updated: f64,
}

impl GameComponent for Resident {
    const NAME: &'static str = "Resident";
}

impl Resident {
    /// De sa famille ?
    #[must_use]
    pub fn is_kin(&self, who: EntityId) -> bool {
        self.family.iter().any(|k| k.who == who)
    }
}

/// Genre de lieu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceKind {
    /// Logement.
    #[default]
    Home,
    /// Travail (commerce, atelier, école).
    Work,
    /// Loisir (place, taverne, marché).
    Leisure,
    /// Refuge (mairie, gymnase) : accueille ceux qui n'ont plus de toit.
    Shelter,
}

/// État d'un lieu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaceState {
    /// Utilisable.
    #[default]
    Open,
    /// En feu.
    Burning,
    /// Détruit par le feu, à réparer.
    Burnt,
}

/// Lieu de vie. Sa position est celle de son entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LifePlace {
    /// Genre.
    pub kind: PlaceKind,
    /// Nom avec son article (« la bijouterie », « chez les Moreau »).
    pub name: String,
    /// Places : lits ou postes de travail.
    pub capacity: u32,
    /// Métier exercé ici.
    pub job: String,
    /// Heures d'ouverture (début, fin).
    pub open: [f32; 2],
    /// Couvert : on n'y est pas mouillé.
    pub covered: bool,
    /// État.
    pub state: PlaceState,
    /// Courant coupé (écrit par le moteur pendant une panne).
    pub dark: bool,
}

impl Default for LifePlace {
    fn default() -> Self {
        Self {
            kind: PlaceKind::Home,
            name: String::new(),
            capacity: 4,
            job: String::new(),
            open: [8.0, 18.0],
            covered: true,
            state: PlaceState::Open,
            dark: false,
        }
    }
}

impl GameComponent for LifePlace {
    const NAME: &'static str = "LifePlace";
}

/// Nom d'un lieu après « à » : « à la bijouterie », « au marché », « chez les Moreau ».
#[must_use]
pub fn at_place(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() {
        String::new()
    } else if name.starts_with("chez ") || name.starts_with("près ") || name.starts_with("sur ") {
        name.to_owned()
    } else if let Some(rest) = name.strip_prefix("les ") {
        format!("aux {rest}")
    } else if let Some(rest) = name.strip_prefix("le ") {
        format!("au {rest}")
    } else {
        format!("à {name}")
    }
}

/// Genre d'alerte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AlertKind {
    /// Incendie : on fuit, les lieux touchés brûlent.
    #[default]
    Fire,
    /// Panne de courant : les lieux touchés ferment.
    Outage,
}

/// Alerte en cours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alert {
    /// Numéro.
    pub id: u64,
    /// Genre.
    pub kind: AlertKind,
    /// Centre.
    pub position: glam::Vec3,
    /// Rayon (m).
    pub radius: f32,
    /// Fin (heures de jeu depuis le jour 0) ; `None` : jusqu'à ce que le jeu l'arrête.
    #[serde(default)]
    pub until: Option<f64>,
    /// Fait correspondant dans la chronique.
    pub fact: u64,
    /// Feu simulé (phase 154) : objets en flammes en ce moment.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub burning: Vec<EntityId>,
    /// Feu simulé : nombre d'objets qui ont pris feu ; 0 pour une alerte donnée par le jeu.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub caught: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // Signature voulue par serde.
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Chronique de la ville (entité unique) : ce qui s'est vraiment passé, et les alertes.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Town {
    /// Nom de la ville.
    pub name: String,
    /// Faits, du plus ancien au plus récent.
    pub facts: Vec<Fact>,
    /// Alertes en cours.
    pub alerts: Vec<Alert>,
    /// Dernier numéro attribué.
    pub last_id: u64,
}

impl GameComponent for Town {
    const NAME: &'static str = "Town";
}

impl Town {
    /// Fait par numéro.
    #[must_use]
    pub fn fact(&self, id: u64) -> Option<&Fact> {
        self.facts
            .binary_search_by_key(&id, |f| f.id)
            .ok()
            .map(|i| &self.facts[i])
    }
}

type Map<'a> = &'a mut dyn FnMut(u64) -> Option<u64>;

fn link_one(v: Option<&mut Value>, map: Map<'_>) {
    if let Some(v) = v
        && let Some(id) = v.as_u64()
    {
        *v = map(id).map_or(Value::Null, Value::from);
    }
}

fn link_list(v: Option<&mut Value>, map: Map<'_>) {
    if let Some(list) = v.and_then(Value::as_array_mut) {
        list.retain_mut(|v| match v.as_u64().and_then(&mut *map) {
            Some(id) => {
                *v = Value::from(id);
                true
            }
            None => false,
        });
    }
}

/// Une ville enregistrée puis rechargée garde ses liens, même si les identifiants changent.
/// Un fait sur quelqu'un qui n'est plus là (un joueur) garde son nom.
pub(crate) fn link(registry: &mut ComponentRegistry) {
    registry.link_entities(Resident::NAME, |v, map| {
        for key in ["home", "work", "lost_home", "errand"] {
            link_one(v.get_mut(key), map);
        }
        link_list(v.get_mut("friends"), map);
        if let Some(family) = v.get_mut("family").and_then(Value::as_array_mut) {
            for k in family.iter_mut() {
                link_one(k.get_mut("who"), map);
            }
            family.retain(|k| !k["who"].is_null());
        }
    });
    registry.link_entities(LifeMemory::NAME, |v, map| {
        for s in v
            .get_mut("sightings")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            link_one(s.get_mut("who"), map);
        }
    });
    registry.link_entities(Town::NAME, |v, map| {
        for f in v
            .get_mut("facts")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            for key in ["who", "victim", "place"] {
                link_one(f.get_mut(key), map);
            }
        }
    });
    registry.link_entities(Relationships::NAME, |v, map| {
        if let Some(with) = v.get_mut("with").and_then(Value::as_object_mut) {
            *with = std::mem::take(with)
                .into_iter()
                .filter_map(|(k, r)| Some((map(k.parse().ok()?)?.to_string(), r)))
                .collect();
        }
    });
}

impl GameComponent for se_senses::Senses {
    const NAME: &'static str = "Senses";
}

impl GameComponent for se_brain::talk::ecs::TalkNpc {
    const NAME: &'static str = "TalkNpc";
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_read_well_after_a_preposition() {
        for (name, said) in [
            ("la bijouterie", "à la bijouterie"),
            ("le marché", "au marché"),
            ("les halles", "aux halles"),
            ("l'épicerie", "à l'épicerie"),
            ("chez les Moreau", "chez les Moreau"),
            ("", ""),
        ] {
            assert_eq!(at_place(name), said);
        }
    }
}

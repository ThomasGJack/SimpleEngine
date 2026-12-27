//! Registre des composants répliqués (règle CLAUDE.md §9 : marqués explicitement).
//!
//! Une entité est répliquée si elle porte [`crate::Replicated`] ; seuls les composants dont
//! le nom figure ici sont envoyés. `Transform` voyage dans les instantanés binaires (chaque
//! tick), les autres en JSON fiable à l'apparition puis à chaque modification.

#[cfg(feature = "native")]
use std::{borrow::Cow, collections::HashSet};

#[cfg(feature = "native")]
use se_ecs::ComponentWatch;
#[cfg(feature = "native")]
use se_ecs::change_detection::Tick;
use se_ecs::entity::Entity;
#[cfg(feature = "native")]
use se_ecs::world::EntityRef;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, PARENT, SerializedComponents};

use crate::{NetError, NetId};

/// Nom du composant transmis par instantanés.
pub const TRANSFORM: &str = "Transform";
/// Nom du composant 3D transmis par instantanés (phase 18).
pub const TRANSFORM3D: &str = "Transform3d";

/// Composant qui remplace la prédiction du joueur local par la position du serveur.
pub(crate) const MOVE_LOCK: &str = "MoveLock";

/// Composant d'une entité assise dans un véhicule (`se_vehicle`) : un passager ne marche pas.
pub(crate) const SEATED: &str = "Seated";

/// Champs calculés par chaque client et jamais envoyés (composant, champ) : le temps d'une
/// animation avance à chaque tick ; l'envoyer ferait renvoyer le composant sans cesse.
/// Le client garde sa propre valeur (voir [`ReplicationRegistry::strip_local`]).
///
/// Phase 31 : temps des interactions (recalculé d'après le tick serveur), des émotes, phase et
/// fondu des graphes d'animation, points du ragdoll (simulés par chaque machine).
pub const LOCAL_FIELDS: &[(&str, &str)] = &[
    ("Animator", "time"),
    ("AnimGraph", "phase"),
    ("AnimGraph", "blending"),
    ("AnimGraph", "state"),
    ("Emote", "time"),
    // Phase 200 : chaque machine date la phrase à son arrivée.
    ("LipSync", "time"),
    ("SpriteAnimation", "time"),
    // Pieds posés sur le sol : chaque machine les calcule pour l'image qu'elle montre.
    ("FootIk", "feet"),
    ("FootIk", "pelvis_offset"),
    ("Interaction", "time"),
    ("Ragdoll", "points"),
    ("Ragdoll", "previous"),
    ("Ragdoll", "origin"),
    // Phase 79 : Allure (voir `se_anim::ALLURE_LOCAL_FIELDS`).
    ("Allure", "display_tick"),
    ("Allure", "cost"),
    ("Allure", "predicted"),
    ("Allure", "predicted_tick"),
    ("Allure", "predicted_from"),
    // Phase 141 : le battant voyage dans les instantanés, son avancement ne sert qu'au serveur.
    ("NavDoor", "request"),
    ("NavDoor", "open"),
    ("NavDoor", "hold"),
    ("NavDoor", "grip"),
    ("Weapon", "last_fire_tick"),
    // Compte à rebours du séchage : seul le serveur décide quand le film disparaît.
    ("WetFilm", "seconds"),
];

/// `true` si `name` voyage dans les instantanés binaires plutôt qu'en JSON.
#[must_use]
pub fn is_snapshot_component(name: &str) -> bool {
    name == TRANSFORM || name == TRANSFORM3D
}

/// Composants qui citent une autre entité : leur JSON peut changer sans qu'ils soient écrits,
/// quand l'entité citée reçoit ou perd son identifiant réseau.
const LINKED: [&str; 7] = [
    se_ecs::REACH,
    se_ecs::LOOK_AT,
    "LiquidTank",
    "Cable",
    "MachinePart",
    "MachineTurn",
    SEATED,
];

/// Surveillance des composants répliqués pendant un tick ([`ReplicationRegistry::watch`]).
#[cfg(feature = "native")]
#[derive(Debug)]
pub(crate) struct Watched<'a> {
    names: &'a [String],
    /// Surveillance de chaque nom, dans le même ordre ; `None` : nom inconnu du registre.
    all: Vec<Option<ComponentWatch>>,
    poses: Vec<ComponentWatch>,
    /// Places dans `names` des composants pressés ([`ReplicationRegistry::add_prompt`]).
    prompt: Vec<usize>,
    /// Places dans `names` des composants que portent les entités d'un même archétype. Une
    /// centaine de noms sont répliqués, une entité en porte cinq : chercher les autres pour ne
    /// rien trouver prenait l'essentiel du tick d'une ville.
    present: Vec<Option<Box<[usize]>>>,
    now: Tick,
}

#[cfg(feature = "native")]
impl Watched<'_> {
    /// Places dans `names` des composants que porte `found`.
    fn present(&self, found: &EntityRef<'_>) -> Cow<'_, [usize]> {
        match self.present.get(found.archetype().id().index()) {
            Some(Some(places)) => Cow::Borrowed(places),
            _ => Cow::Owned(places_in(&self.all, found)),
        }
    }

    /// `true` si relire les composants de `entity` redonnerait `sent` : les mêmes composants,
    /// aucun de changé depuis `since`, aucun qui cite une autre entité. Les poses sont à part
    /// ([`Self::pose_untouched`]).
    pub(crate) fn untouched(
        &self,
        world: &World,
        registry: &ComponentRegistry,
        entity: Entity,
        sent: &SerializedComponents,
        since: Tick,
    ) -> bool {
        let Ok(found) = world.get_entity(entity) else {
            return false;
        };
        let player = found.contains::<crate::Player>();
        let mut same = sent.keys().filter(|k| is_snapshot_component(k)).count();
        for place in self.present(&found).iter() {
            let (Some(name), Some(Some(watch))) = (self.names.get(*place), self.all.get(*place))
            else {
                continue;
            };
            if is_snapshot_component(name) || (player && name == "Collider3d") {
                continue;
            }
            if name == PARENT || LINKED.contains(&name.as_str()) {
                return false;
            }
            let Some(old) = sent.get(name) else {
                return false;
            };
            // Écrit ne veut pas dire différent : l'avance d'une animation change à chaque tick
            // et ne voyage pas. Relire ce seul composant évite de remettre tout l'objet en JSON.
            if watch.changed(&found, since, self.now) {
                let Ok(Some(mut value)) = registry.get(world, entity, name) else {
                    return false;
                };
                ReplicationRegistry::strip_local(name, &mut value);
                if value != *old {
                    return false;
                }
            }
            same += 1;
        }
        // Un composant envoyé que l'entité n'a plus.
        same == sent.len()
    }

    /// Identifiants réseau des entités dont un composant pressé a été écrit depuis le tick que
    /// donne `since`. Seuls les archétypes qui portent un tel composant sont parcourus.
    pub(crate) fn hurried(
        &self,
        world: &World,
        since: impl Fn(u32) -> Option<Tick>,
    ) -> HashSet<u32> {
        let mut found = HashSet::new();
        if self.prompt.is_empty() {
            return found;
        }
        for (archetype, places) in world.archetypes().iter().zip(&self.present) {
            let watches: Vec<_> = (places.iter().flat_map(|p| p.iter()))
                .filter(|place| self.prompt.contains(place))
                .filter_map(|place| self.all.get(*place)?.as_ref())
                .collect();
            if watches.is_empty() {
                continue;
            }
            for entity in archetype.entities() {
                let Ok(entity) = world.get_entity(entity.id()) else {
                    continue;
                };
                if let Some(NetId(id)) = entity.get::<NetId>()
                    && let Some(since) = since(*id)
                    && watches.iter().any(|w| w.changed(&entity, since, self.now))
                {
                    found.insert(*id);
                }
            }
        }
        found
    }

    /// `true` si ni `Transform` ni `Transform3d` n'ont été écrits depuis `since`.
    pub(crate) fn pose_untouched(&self, world: &World, entity: Entity, since: Tick) -> bool {
        world.get_entity(entity).is_ok_and(|found| {
            !self
                .poses
                .iter()
                .any(|watch| watch.changed(&found, since, self.now))
        })
    }
}

/// Places dans `all` des composants que porte `found`.
#[cfg(feature = "native")]
fn places_in(all: &[Option<ComponentWatch>], found: &EntityRef<'_>) -> Vec<usize> {
    all.iter()
        .enumerate()
        .filter(|(_, watch)| watch.is_some_and(|w| w.has(found)))
        .map(|(place, _)| place)
        .collect()
}

/// Liste des composants répliqués, validée contre le [`ComponentRegistry`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplicationRegistry {
    names: Vec<String>,
    /// Ceux qui partent au tick même où ils changent ([`Self::add_prompt`]).
    prompt: Vec<String>,
}

impl ReplicationRegistry {
    /// Composants de base : `Name`, `Sprite`, `Transform` et, en 3D, `Transform3d`,
    /// `Model3d`, `Animator`, `Parent`, `BoneSocket`, `Reach`, `LookAt`, `Grasp`, `DirectionalLight` (le
    /// soleil de la carte), `UiLabel` (scores, consignes ; phase 108), `MapMarker` et
    /// `WorldPanel` (repères de carte, écrans posés dans la scène ; phase 144). La caméra 3D reste
    /// locale : chaque client suit son joueur.
    #[must_use]
    pub fn base() -> Self {
        let mut names: Vec<String> = [
            "Animator",
            "BoneSocket",
            "DirectionalLight",
            se_ecs::GESTURE,
            se_ecs::GRASP,
            se_ecs::LOOK_AT,
            "MapMarker",
            "Model3d",
            MOVE_LOCK,
            "Name",
            PARENT,
            se_ecs::REACH,
            "Sprite",
            TRANSFORM,
            TRANSFORM3D,
            "UiLabel",
            "WorldPanel",
        ]
        .map(String::from)
        .to_vec();
        names.sort();
        Self {
            names,
            prompt: Vec::new(),
        }
    }

    /// Retire de `value` (JSON du composant `name`) les champs locaux ([`LOCAL_FIELDS`]).
    pub fn strip_local(name: &str, value: &mut serde_json::Value) {
        for (component, field) in LOCAL_FIELDS {
            if *component == name
                && let Some(object) = value.as_object_mut()
            {
                object.remove(*field);
            }
        }
    }

    /// `true` si le composant `name` cite des objets : chez un client, ce sont leurs [`NetId`].
    #[must_use]
    pub fn cites_net_ids(name: &str) -> bool {
        LINKED.contains(&name)
    }

    /// Ajoute un composant à répliquer.
    ///
    /// # Errors
    /// [`NetError::UnknownReplicated`] si `name` n'est pas dans `registry`.
    pub fn add(&mut self, name: &str, registry: &ComponentRegistry) -> Result<(), NetError> {
        if !registry.contains(name) {
            return Err(NetError::UnknownReplicated {
                name: name.to_owned(),
                known: registry.names().join(", "),
            });
        }
        if !self.names.iter().any(|n| n == name) {
            self.names.push(name.to_owned());
            self.names.sort();
        }
        Ok(())
    }

    /// Comme [`Self::add`], pour un composant qui part au tick même où il change au lieu
    /// d'attendre jusqu'à 200 ms : celui dont les clients tirent une position.
    ///
    /// # Errors
    /// [`NetError::UnknownReplicated`] si `name` n'est pas dans `registry`.
    pub fn add_prompt(&mut self, name: &str, registry: &ComponentRegistry) -> Result<(), NetError> {
        self.add(name, registry)?;
        if !self.prompt.iter().any(|n| n == name) {
            self.prompt.push(name.to_owned());
        }
        Ok(())
    }

    /// `true` si l'un de ces composants est pressé ([`Self::add_prompt`]).
    #[cfg(feature = "native")]
    pub(crate) fn any_prompt<'a>(&self, mut names: impl Iterator<Item = &'a String>) -> bool {
        !self.prompt.is_empty() && names.any(|n| self.prompt.contains(n))
    }

    /// Noms répliqués.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.names
    }

    /// `true` si `name` est répliqué.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// Prépare la surveillance des composants répliqués, à l'état actuel du monde.
    #[cfg(feature = "native")]
    pub(crate) fn watch(&self, registry: &ComponentRegistry, world: &World) -> Watched<'_> {
        let all: Vec<_> = self.names.iter().map(|name| registry.watch(name)).collect();
        let net_id = world.component_id::<NetId>();
        let present = world.archetypes().iter().map(|archetype| {
            net_id.filter(|id| archetype.contains(*id))?;
            let sample = archetype.entities().first()?.id();
            let found = world.get_entity(sample).ok()?;
            Some(places_in(&all, &found).into_boxed_slice())
        });
        Watched {
            names: &self.names,
            prompt: (self.prompt.iter())
                .filter_map(|name| self.names.iter().position(|n| n == name))
                .collect(),
            poses: [TRANSFORM, TRANSFORM3D]
                .iter()
                .filter(|name| self.contains(name))
                .filter_map(|name| registry.watch(name))
                .collect(),
            present: present.collect(),
            all,
            now: world.read_change_tick(),
        }
    }

    /// [`Self::serialize`], sans chercher les composants absents.
    #[cfg(feature = "native")]
    pub(crate) fn serialize_watched(
        &self,
        world: &World,
        registry: &ComponentRegistry,
        watched: &Watched<'_>,
        entity: Entity,
        with_transform: bool,
    ) -> SerializedComponents {
        let Ok(found) = world.get_entity(entity) else {
            return SerializedComponents::new();
        };
        let places = watched.present(&found);
        self.serialize_places(
            world,
            registry,
            entity,
            with_transform,
            places.iter().copied(),
        )
    }

    /// Composants répliqués de `entity` en JSON (`with_transform` : inclure `Transform` et
    /// `Transform3d`), sans les champs locaux.
    ///
    /// Un composant non sérialisable est ignoré (il sera signalé par les scènes / le MCP).
    #[must_use]
    pub fn serialize(
        &self,
        world: &World,
        registry: &ComponentRegistry,
        entity: Entity,
        with_transform: bool,
    ) -> SerializedComponents {
        self.serialize_places(world, registry, entity, with_transform, 0..self.names.len())
    }

    /// Comme [`Self::serialize`], pour les seuls composants `names()[place]`.
    fn serialize_places(
        &self,
        world: &World,
        registry: &ComponentRegistry,
        entity: Entity,
        with_transform: bool,
        places: impl Iterator<Item = usize>,
    ) -> SerializedComponents {
        let mut out = SerializedComponents::new();
        // La capsule d'un joueur ne sert qu'au serveur (deux joueurs ne se bloquent pas).
        let player = world.get::<crate::Player>(entity).is_some();
        for name in places.filter_map(|place| self.names.get(place)) {
            if player && name == "Collider3d" {
                continue;
            }
            if !with_transform && is_snapshot_component(name) {
                continue;
            }
            if let Ok(Some(mut value)) = registry.get(world, entity, name) {
                Self::strip_local(name, &mut value);
                if name == "Collider3d" && is_loose_piece(&value) {
                    continue;
                }
                // Phase 127 : entité touchée ou regardée, citée par son identifiant réseau.
                if LINKED.contains(&name.as_str())
                    && let Some(links) = registry.entity_links(name)
                {
                    links(&mut value, &mut |id| {
                        let target = se_ecs::peek_entity(world, se_ecs::EntityId(id))?;
                        world.get::<NetId>(target).map(|id| u64::from(id.0))
                    });
                }
                out.insert(name.clone(), value);
            }
        }
        // Phase 110 : sur le réseau, le parent est cité par son identifiant réseau. Un parent
        // non répliqué est inconnu des clients : l'enfant voyage alors comme une entité libre.
        if out.contains_key(PARENT) {
            let net_id = se_ecs::parent_of(world, entity).and_then(|p| world.get::<NetId>(p));
            se_core::set_parent_id(&mut out, net_id.map(|id| u64::from(id.0)));
        }
        out
    }
}

/// Forme d'une pièce tombée que ni joueur ni véhicule ne touche : le client n'en calcule aucun
/// choc, elle ne part pas.
fn is_loose_piece(collider: &serde_json::Value) -> bool {
    collider["layer"] == "debris"
        && (collider["collides_with"].as_array())
            .is_some_and(|with| !with.iter().any(|l| l == "character" || l == "vehicle"))
}

impl Default for ReplicationRegistry {
    fn default() -> Self {
        Self::base()
    }
}

#[cfg(test)]
mod tests {
    use se_ecs::{Animator, Name, Transform, Transform3d};

    use super::*;

    /// Lire les seuls composants présents doit redonner la lecture complète, et `untouched` voir
    /// chaque écriture, ajout ou retrait.
    #[cfg(feature = "native")]
    #[test]
    fn reading_only_present_components_changes_nothing() {
        /// La capsule d'un joueur ne part jamais sur le réseau.
        #[derive(se_ecs::component::Component, serde::Serialize, serde::Deserialize)]
        struct Capsule {}

        let mut registry = ComponentRegistry::with_base_components();
        registry.register::<Capsule>("Collider3d").unwrap();
        let mut replication = ReplicationRegistry::base();
        replication.add("Collider3d", &registry).unwrap();
        let mut world = World::new();
        let named = |i: u32| (NetId(i), Name::new(format!("objet {i}")));
        let list = [
            world.spawn((named(1), Transform::default())).id(),
            world
                .spawn((named(2), Transform3d::default(), Animator::new("marche")))
                .id(),
            world
                .spawn((
                    named(3),
                    Transform3d::default(),
                    crate::Player {
                        client_id: 1,
                        name: "Ana".into(),
                    },
                ))
                .id(),
            // Sans numéro réseau : son archétype n'est pas préparé.
            world.spawn(Name::new("seul")).id(),
        ];
        world.entity_mut(list[2]).insert(Capsule {});
        let read = |world: &World, entity| {
            let watched = replication.watch(&registry, world);
            for poses in [false, true] {
                assert_eq!(
                    replication.serialize_watched(world, &registry, &watched, entity, poses),
                    replication.serialize(world, &registry, entity, poses)
                );
            }
            replication.serialize(world, &registry, entity, false)
        };
        let still = |world: &World, entity, sent: &SerializedComponents, since| {
            replication
                .watch(&registry, world)
                .untouched(world, &registry, entity, sent, since)
        };
        for entity in list {
            let sent = read(&world, entity);
            let since = world.increment_change_tick();
            assert!(still(&world, entity, &sent, since));

            world.get_mut::<Name>(entity).unwrap().0.push('!');
            assert!(!still(&world, entity, &sent, since), "écriture");
            let sent = read(&world, entity);
            let since = world.increment_change_tick();

            world.entity_mut(entity).remove::<Name>();
            assert!(!still(&world, entity, &sent, since), "retrait");
            let sent = read(&world, entity);
            let since = world.increment_change_tick();

            world.entity_mut(entity).insert(Name::new("nouveau"));
            assert!(!still(&world, entity, &sent, since), "ajout");
            read(&world, entity);
        }

        // Une animation qui avance est écrite à chaque tick, mais son temps ne voyage pas : rien
        // à relire. Un autre clip, si.
        let walker = list[1];
        let sent = read(&world, walker);
        let since = world.increment_change_tick();
        world.get_mut::<Animator>(walker).unwrap().time += 0.05;
        assert!(still(&world, walker, &sent, since), "temps local");
        "course".clone_into(&mut world.get_mut::<Animator>(walker).unwrap().clip);
        assert!(!still(&world, walker, &sent, since), "autre clip");
    }

    #[test]
    fn only_listed_components_are_serialized() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let e = world
            .spawn((Name::new("a"), Transform::from_xy(1.0, 2.0)))
            .id();
        let mut replication = ReplicationRegistry::base();
        let without = replication.serialize(&world, &registry, e, false);
        assert_eq!(without.keys().collect::<Vec<_>>(), vec!["Name"]);
        let with = replication.serialize(&world, &registry, e, true);
        assert!(with.contains_key(TRANSFORM));
        let err = replication.add("Vie", &registry).unwrap_err().to_string();
        assert!(err.contains("Vie") && err.contains("Sprite"), "{err}");

        // 3D : Transform3d voyage par instantanés, le temps d'animation reste local.
        let mut animator = Animator::new("marche");
        animator.time = 3.5;
        let e3 = world
            .spawn((Transform3d::from_xyz(1.0, 0.0, 2.0), animator))
            .id();
        let without = replication.serialize(&world, &registry, e3, false);
        assert_eq!(without.keys().collect::<Vec<_>>(), vec!["Animator"]);
        assert!(without["Animator"].get("time").is_none(), "{without:?}");
        assert_eq!(without["Animator"]["clip"], "marche");
        assert!(
            replication
                .serialize(&world, &registry, e3, true)
                .contains_key(TRANSFORM3D)
        );
    }
}

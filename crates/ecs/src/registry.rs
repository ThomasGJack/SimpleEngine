//! Registre des composants sérialisables : nom ↔ type Rust.
//!
//! Le nom enregistré est celui écrit dans les fichiers `.sescene` (et plus tard utilisé par
//! les outils MCP `set_component` / `get_component`).

use std::any::TypeId;
use std::collections::{BTreeMap, HashMap, HashSet};

use crate::change_detection::Tick;
use crate::component::Component;
use crate::entity::Entity;
use crate::world::{EntityRef, EntityWorldMut, World};
use se_compat::{Kind, Replacements, Version, engine_version};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::color_text::readings;
use crate::{
    Animator, Billboard, Camera3d, DirectionalLight, EcsError, Light2d, Lighting2d, Model3d,
    MoveLock, Name, Occluder2d, ParallaxLayer, PixelStyle, PointLight, ReflectionProbe,
    RenderSettings, Sprite, SpriteNormal, Tilemap, Transform, Transform3d, Weather2d,
};

/// Composants d'une entité sous forme JSON, triés par nom (sortie déterministe).
pub type SerializedComponents = BTreeMap<String, Value>;

type SerializeFn = fn(&EntityRef<'_>) -> Option<Result<Value, serde_json::Error>>;
type InsertFn = fn(&mut EntityWorldMut<'_>, Value) -> Result<(), serde_json::Error>;
type RemoveFn = fn(&mut EntityWorldMut<'_>) -> bool;
type DecodeFn = fn(&str) -> Result<DecodedComponent, serde_json::Error>;

/// Composant déjà lu depuis son JSON, prêt à être posé sur une entité.
///
/// Le décodage ne touche pas au monde : il peut se faire sur plusieurs fils (chargement de
/// scène en parallèle, phase 101), puis [`DecodedComponent::insert_into`] pose le composant.
pub struct DecodedComponent(Box<dyn DynInsert>);

impl DecodedComponent {
    /// Pose le composant sur `entity` (le remplace s'il existe déjà).
    pub fn insert_into(self, entity: &mut EntityWorldMut<'_>) {
        self.0.insert_boxed(entity);
    }
}

impl std::fmt::Debug for DecodedComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DecodedComponent")
    }
}

trait DynInsert: Send {
    fn insert_boxed(self: Box<Self>, entity: &mut EntityWorldMut<'_>);
}

impl<T: Component> DynInsert for T {
    fn insert_boxed(self: Box<Self>, entity: &mut EntityWorldMut<'_>) {
        entity.insert(*self);
    }
}

fn decode_component<T: Component + DeserializeOwned>(
    raw: &str,
) -> Result<DecodedComponent, serde_json::Error> {
    let component: T = serde_json::from_str(raw)?;
    Ok(DecodedComponent(Box::new(component)))
}

#[derive(Clone, Copy)]
struct Registration {
    name: &'static str,
    contains: fn(&EntityRef<'_>) -> bool,
    changed: fn(&EntityRef<'_>, Tick, Tick) -> bool,
    serialize: SerializeFn,
    insert: InsertFn,
    remove: RemoveFn,
    decode: DecodeFn,
}

/// Présence et changements d'un composant du registre, voir [`ComponentRegistry::watch`].
#[derive(Clone, Copy)]
pub struct ComponentWatch {
    contains: fn(&EntityRef<'_>) -> bool,
    changed: fn(&EntityRef<'_>, Tick, Tick) -> bool,
}

impl ComponentWatch {
    /// `true` si l'entité porte le composant.
    #[must_use]
    pub fn has(&self, entity: &EntityRef<'_>) -> bool {
        (self.contains)(entity)
    }

    /// `true` si le composant a été écrit après le tick de changement `last`, jusqu'à `now`.
    #[must_use]
    pub fn changed(&self, entity: &EntityRef<'_>, last: Tick, now: Tick) -> bool {
        (self.changed)(entity, last, now)
    }
}

impl std::fmt::Debug for ComponentWatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ComponentWatch")
    }
}

fn remove_component<T: Component>(entity: &mut EntityWorldMut<'_>) -> bool {
    entity.take::<T>().is_some()
}

fn contains_component<T: Component>(entity: &EntityRef<'_>) -> bool {
    entity.contains::<T>()
}

fn component_changed<T: Component>(entity: &EntityRef<'_>, last: Tick, now: Tick) -> bool {
    entity
        .get_change_ticks::<T>()
        .is_some_and(|t| t.is_changed(last, now))
}

fn serialize_component<T: Component + Serialize + DeserializeOwned>(
    entity: &EntityRef<'_>,
) -> Option<Result<Value, serde_json::Error>> {
    entity.get::<T>().map(|component| {
        let value = serde_json::to_value(component)?;
        Ok(if has_null(&value) {
            without_broken_numbers::<T>(value)
        } else {
            value
        })
    })
}

fn has_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Array(items) => items.iter().any(has_null),
        Value::Object(map) => map.values().any(has_null),
        _ => false,
    }
}

/// JSON n'a ni NaN ni infini : `serde_json` les écrit `null`, et un composant ainsi enregistré
/// ne se relit plus. Une seule position cassée rendait toute la scène (ou la sauvegarde du
/// serveur) impossible à rouvrir. Ces nombres deviennent 0 ; un `null` voulu (`Option` vide)
/// reste `null`.
///
/// La relecture désigne elle-même les nombres cassés : l'erreur donne la colonne du premier
/// `null` refusé, qui est remplacé, et ainsi de suite.
fn without_broken_numbers<T: DeserializeOwned>(value: Value) -> Value {
    let mut text = value.to_string();
    // Au plus un tour par `null` : chaque tour en remplace un.
    for _ in 0..=text.matches("null").count() {
        let Err(error) = serde_json::from_str::<T>(&text) else {
            return serde_json::from_str(&text).unwrap_or(value);
        };
        let column = error.column();
        let start = column.saturating_sub("null".len() + 1);
        let found = (start..=column).find(|i| text.get(*i..*i + 4) == Some("null"));
        let Some(at) = found else {
            break;
        };
        text.replace_range(at..at + 4, "0.0");
    }
    // Illisible pour une autre raison : on ne touche à rien.
    value
}

fn insert_component<T: Component + DeserializeOwned>(
    entity: &mut EntityWorldMut<'_>,
    value: Value,
) -> Result<(), serde_json::Error> {
    let component: T = serde_json::from_value(value)?;
    entity.insert(component);
    Ok(())
}

/// Parcourt les identifiants d'entités ([`EntityId`](crate::EntityId)) cités dans le JSON d'un
/// composant et les remplace par ce que rend la fonction ; `None` : l'entité n'existe plus, la
/// citation est retirée.
pub type EntityLinks = fn(&mut Value, &mut dyn FnMut(u64) -> Option<u64>);

/// Les deux bouts d'un câble citent leurs appareils.
fn cable_links(value: &mut Value, map: &mut dyn FnMut(u64) -> Option<u64>) {
    for end in ["from", "to"] {
        if let Some(id) = value.get_mut(end).and_then(|p| p.get_mut("id"))
            && let Some(new) = id.as_u64().map(|old| map(old).unwrap_or(0))
        {
            *id = Value::from(new);
        }
    }
}

/// Un objet attaché qui n'est pas copié avec la corde laisse ce bout libre.
fn rope_links(value: &mut Value, map: &mut dyn FnMut(u64) -> Option<u64>) {
    for (end, free) in [("from", "from_free"), ("to", "to_free")] {
        if let Some(old) = value.get(end).and_then(Value::as_u64) {
            match map(old) {
                Some(new) => value[end] = Value::from(new),
                None => {
                    value[end] = Value::Null;
                    value[free] = Value::Bool(true);
                }
            }
        }
    }
    if let Some(via) = value.get_mut("via").and_then(Value::as_array_mut) {
        via.retain_mut(|id| {
            id.as_u64().and_then(&mut *map).is_some_and(|new| {
                *id = Value::from(new);
                true
            })
        });
    }
}

/// Une pièce copiée sans ses voisines perd ses liens vers elles.
fn machine_links(value: &mut Value, map: &mut dyn FnMut(u64) -> Option<u64>) {
    if let Some(links) = value.get_mut("links").and_then(Value::as_array_mut) {
        links.retain_mut(|link| {
            (link.get("to").and_then(Value::as_u64))
                .and_then(&mut *map)
                .is_some_and(|new| {
                    link["to"] = Value::from(new);
                    true
                })
        });
    }
    let mut one = |id: &mut Value| {
        if let Some(old) = id.as_u64() {
            *id = map(old).map_or(Value::Null, Value::from);
        }
    };
    if let Some(id) = value.get_mut("moves") {
        one(id);
    }
    if let Some(id) = value.pointer_mut("/part/drum/rope") {
        one(id);
    }
}

/// Registre des composants que le moteur sait lire et écrire en JSON.
///
/// Seuls les composants enregistrés sont sauvegardés dans les scènes ; les autres
/// (état interne du moteur, caches) sont ignorés.
#[derive(Default, Clone)]
pub struct ComponentRegistry {
    entries: Vec<Registration>,
    /// Place de chaque nom dans `entries` : le réseau, les scripts et les scènes cherchent un
    /// composant par son nom des centaines de milliers de fois par seconde.
    places: HashMap<&'static str, usize>,
    /// Types enregistrés.
    types: HashSet<TypeId>,
    /// Phase 157 : table des composants renommés d'une version à venir (tests) ; par défaut,
    /// celle livrée avec le moteur.
    replaced: Option<(std::sync::Arc<Replacements>, Version)>,
    /// Phase 163 : composants qui citent d'autres entités.
    links: Vec<(&'static str, EntityLinks)>,
}

impl ComponentRegistry {
    /// Registre vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registre contenant les composants de base : `Name`, `Sprite`, `Transform`.
    #[must_use]
    pub fn with_base_components() -> Self {
        let mut registry = Self::new();
        // Les noms sont distincts : l'enregistrement ne peut pas échouer.
        let _ = registry.register::<Name>("Name");
        let _ = registry.register::<Sprite>("Sprite");
        let _ = registry.register::<Transform>("Transform");
        let _ = registry.register::<Transform3d>("Transform3d");
        let _ = registry.register::<Model3d>("Model3d");
        let _ = registry.register::<Camera3d>("Camera3d");
        let _ = registry.register::<crate::PlayerCamera>("PlayerCamera");
        let _ = registry.register::<crate::CameraLook>("CameraLook");
        let _ = registry.register::<crate::PhotoCamera>("PhotoCamera");
        let _ = registry.register::<DirectionalLight>("DirectionalLight");
        let _ = registry.register::<Animator>("Animator");
        let _ = registry.register::<MoveLock>("MoveLock");
        let _ = registry.register::<RenderSettings>("RenderSettings");
        let _ = registry.register::<crate::CrowdPriority>("CrowdPriority");
        let _ = registry.register::<crate::CrowdOutfit>("CrowdOutfit");
        let _ = registry.register::<crate::CrowdLook>("CrowdLook");
        let _ = registry.register::<crate::ScatterField>("ScatterField");
        // Phase 72 : géométrie virtualisée.
        let _ = registry.register::<crate::Maille>("Maille");
        // Phase 25 : 2D avancée.
        let _ = registry.register::<Lighting2d>("Lighting2d");
        let _ = registry.register::<Light2d>("Light2d");
        let _ = registry.register::<Occluder2d>("Occluder2d");
        let _ = registry.register::<SpriteNormal>("SpriteNormal");
        let _ = registry.register::<ParallaxLayer>("ParallaxLayer");
        let _ = registry.register::<Weather2d>("Weather2d");
        let _ = registry.register::<PixelStyle>("PixelStyle");
        let _ = registry.register::<Tilemap>("Tilemap");
        let _ = registry.register::<Billboard>("Billboard");
        let _ = registry.register::<crate::UiLabel>("UiLabel");
        // Phase 144 : repères de carte, écrans posés dans la scène.
        let _ = registry.register::<crate::MapMarker>("MapMarker");
        let _ = registry.register::<crate::WorldPanel>("WorldPanel");
        let _ = registry.register::<crate::PlayerView>("PlayerView");
        let _ = registry.register::<crate::AimTarget>("AimTarget");
        let _ = registry.register::<crate::Environment>("Environment");
        let _ = registry.register::<crate::LivingSky>("LivingSky");
        let _ = registry.register::<crate::Climate>("Climate");
        let _ = registry.register::<crate::Planting>("Planting");
        let _ = registry.register::<crate::PlantLife>("PlantLife");
        let _ = registry.register::<crate::PlantView>("PlantView");
        let _ = registry.register::<crate::Wildfire>("Wildfire");
        let _ = registry.register::<crate::WildfireView>("WildfireView");
        let _ = registry.register::<crate::Herd>("Herd");
        let _ = registry.register::<crate::HerdMember>("HerdMember");
        let _ = registry.register::<crate::Flock>("Flock");
        let _ = registry.register::<crate::IceCover>("IceCover");
        let _ = registry.register::<crate::Water>("Water");
        let _ = registry.register::<crate::Sea>("Sea");
        let _ = registry.register::<crate::SeaState>("SeaState");
        // Phase 158 : vent.
        let _ = registry.register::<crate::WindSource>("WindSource");
        let _ = registry.register::<crate::WindCloth>("WindCloth");
        let _ = registry.register::<crate::Clothes>("Clothes");
        let _ = registry.register::<crate::WindBlocker>("WindBlocker");
        // Phase 156 : gaz et pression.
        let _ = registry.register::<crate::GasVolume>("GasVolume");
        let _ = registry.register::<crate::PhysicsTrial>("PhysicsTrial");
        let _ = registry.register::<crate::GasBlast>("GasBlast");
        let _ = registry.register::<crate::GasLink>("GasLink");
        let _ = registry.register::<crate::GasPiston>("GasPiston");
        let _ = registry.register::<crate::LiquidTank>("LiquidTank");
        let _ = registry.register::<crate::LiquidFlow>("LiquidFlow");
        let _ = registry.register::<crate::LiquidSource>("LiquidSource");
        let _ = registry.register::<crate::LiquidGate>("LiquidGate");
        let _ = registry.register::<crate::LiquidSurge>("LiquidSurge");
        let _ = registry.register::<crate::WetFilm>("WetFilm");
        // Phase 176 : sable, neige et boue.
        let _ = registry.register::<crate::LooseGround>("LooseGround");
        let _ = registry.register::<crate::LooseDebris>("LooseDebris");
        let _ = registry.register::<crate::SoilBench>("SoilBench");
        // Phase 154 : chaleur et feu.
        let _ = registry.register::<crate::Heat>("Heat");
        let _ = registry.register::<crate::HeatState>("HeatState");
        let _ = registry.register::<crate::HeatSource>("HeatSource");
        let _ = registry.register::<crate::RoomAir>("RoomAir");
        let _ = registry.register::<crate::Spray>("Spray");
        // Phase 155 : électricité.
        let _ = registry.register::<crate::Electric>("Electric");
        let _ = registry.register::<crate::ElectricState>("ElectricState");
        let _ = registry.register::<crate::Cable>("Cable");
        registry.link_entities("Cable", cable_links);
        let _ = registry.register::<crate::Magnet>("Magnet");
        let _ = registry.register::<crate::Power>("Power");
        let _ = registry.register::<crate::Shock>("Shock");
        let _ = registry.register::<crate::Bolt>("Bolt");
        // Phase 206 : usure.
        let _ = registry.register::<crate::Wear>("Wear");
        let _ = registry.register::<crate::WearSettings>("WearSettings");
        // Phase 177 : pose des créatures qui marchent.
        let _ = registry.register::<crate::CreaturePose>("CreaturePose");
        // Phase 209 : engrenages, treuils, vérins et moteurs.
        let _ = registry.register::<crate::MachinePart>("MachinePart");
        registry.link_entities("MachinePart", machine_links);
        let _ = registry.register::<crate::MachineTurn>("MachineTurn");
        registry.link_entities("MachineTurn", |v, map| {
            if let Some(old) = v.get("lead").and_then(Value::as_u64) {
                v["lead"] = Value::from(map(old).unwrap_or(0));
            }
        });
        let _ = registry.register::<crate::MachineMotion>("MachineMotion");
        let _ = registry.register::<crate::MachineState>("MachineState");
        // Phase 205 : cordes, câbles et ponts suspendus.
        let _ = registry.register::<crate::Rope>("Rope");
        registry.link_entities("Rope", rope_links);
        let _ = registry.register::<crate::RopeState>("RopeState");
        let _ = registry.register::<crate::RopeLine>("RopeLine");
        let _ = registry.register::<crate::Pulley>("Pulley");
        let _ = registry.register::<crate::SuspensionBridge>("SuspensionBridge");
        registry.link_entities("SuspensionBridge", |v, map| {
            // Un panneau perdu garde sa place : les autres ne se décalent pas.
            for id in (v.get_mut("panels").and_then(Value::as_array_mut))
                .into_iter()
                .flatten()
            {
                if let Some(old) = id.as_u64() {
                    *id = Value::from(map(old).unwrap_or(0));
                }
            }
        });
        let _ = registry.register::<crate::GrassField>("GrassField");
        let _ = registry.register::<crate::Material3d>("Material3d");
        let _ = registry.register::<crate::RealMaterial>("RealMaterial");
        let _ = registry.register::<crate::Decal3d>("Decal3d");
        let _ = registry.register::<crate::ParticleEmitter>("ParticleEmitter");
        let _ = registry.register::<crate::SmokeFire>("SmokeFire");
        let _ = registry.register::<crate::RenderStyle>("RenderStyle");
        let _ = registry.register::<crate::AdvancedRendering>("AdvancedRendering");
        let _ = registry.register::<PointLight>("PointLight");
        let _ = registry.register::<crate::BakedLighting>("BakedLighting");
        let _ = registry.register::<ReflectionProbe>("ReflectionProbe");
        // Phase 110 : objets attachés.
        let _ = registry.register::<crate::Parent>(crate::PARENT);
        let _ = registry.register::<crate::PrefabLink>(crate::PREFAB_LINK);
        // Phase 127 : objets tenus, mains posées, regard.
        let _ = registry.register::<crate::BoneSocket>("BoneSocket");
        let _ = registry.register::<crate::Gesture>(crate::GESTURE);
        let _ = registry.register::<crate::Grasp>(crate::GRASP);
        let _ = registry.register::<crate::Reach>(crate::REACH);
        let _ = registry.register::<crate::LookAt>(crate::LOOK_AT);
        registry.link_entities(crate::REACH, |v, map| {
            crate::map_body_targets(crate::REACH, v, map);
        });
        registry.link_entities(crate::LOOK_AT, |v, map| {
            crate::map_body_targets(crate::LOOK_AT, v, map);
        });
        registry.link_entities("LiquidTank", |v, map| {
            crate::link_id(v.pointer_mut("/outlet/into"), map);
        });
        // Un tuyau dont le volume n'existe plus reste bouché : sans volume, il donnerait sur
        // l'air libre.
        registry.link_entities("GasLink", |v, map| {
            crate::link_id_or_zero(v.get_mut("from"), map);
            crate::link_id_or_zero(v.get_mut("to"), map);
        });
        registry.link_entities("GasPiston", |v, map| {
            crate::link_id_or_zero(v.get_mut("chamber"), map);
        });
        registry.link_entities("LiquidSource", |v, map| {
            crate::link_id(v.get_mut("into"), map);
            crate::link_id(v.get_mut("from"), map);
        });
        registry
    }

    /// Enregistre le composant `T` sous `name`.
    ///
    /// # Errors
    /// [`EcsError::DuplicateName`] si le nom est déjà pris.
    pub fn register<T>(&mut self, name: &'static str) -> Result<(), EcsError>
    where
        T: Component + Serialize + DeserializeOwned,
    {
        if self.places.contains_key(name) {
            return Err(EcsError::DuplicateName(name.to_owned()));
        }
        self.places.insert(name, self.entries.len());
        self.types.insert(TypeId::of::<T>());
        self.entries.push(Registration {
            name,
            contains: contains_component::<T>,
            changed: component_changed::<T>,
            serialize: serialize_component::<T>,
            insert: insert_component::<T>,
            remove: remove_component::<T>,
            decode: decode_component::<T>,
        });
        Ok(())
    }

    /// Déclare que le composant `name` cite d'autres entités par leur identifiant : une scène
    /// enregistrée puis rechargée garde ces liens, même si les identifiants changent.
    pub fn link_entities(&mut self, name: &'static str, links: EntityLinks) {
        self.links.retain(|(n, _)| *n != name);
        self.links.push((name, links));
    }

    /// Parcours des entités citées par le composant `name`, s'il en cite.
    #[must_use]
    pub fn entity_links(&self, name: &str) -> Option<EntityLinks> {
        self.links.iter().find(|(n, _)| *n == name).map(|l| l.1)
    }

    /// Nombre de composants enregistrés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` si aucun composant n'est enregistré.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Noms enregistrés, dans l'ordre alphabétique.
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<_> = self.entries.iter().map(|e| e.name).collect();
        names.sort_unstable();
        names
    }

    fn known(&self) -> String {
        self.names().join(", ")
    }

    /// Phase 157 : utilise une autre table de composants renommés.
    pub fn set_replacements(&mut self, table: Replacements, engine: Version) {
        self.replaced = Some((std::sync::Arc::new(table), engine));
    }

    /// Entrée de `name`, ou du composant qui remplace cet ancien nom pendant la période
    /// d'annonce (phase 157). La table n'est lue que pour un nom inconnu.
    fn find(&self, name: &str) -> Option<&Registration> {
        let by_name = |name: &str| self.entries.get(*self.places.get(name)?);
        by_name(name).or_else(|| {
            let (table, engine) = self.replacements();
            let entry = table.find(Kind::Component, name)?;
            entry
                .served_by(engine)
                .then(|| by_name(&entry.new))
                .flatten()
        })
    }

    fn replacements(&self) -> (&Replacements, Version) {
        match &self.replaced {
            Some((table, engine)) => (table, *engine),
            None => (Replacements::shipped(), engine_version()),
        }
    }

    fn entry(&self, name: &str) -> Result<&Registration, EcsError> {
        self.find(name).ok_or_else(|| {
            let (table, engine) = self.replacements();
            let hint = table
                .find(Kind::Component, name)
                .map_or_else(String::new, |e| format!(" ; {}", e.message(engine)));
            EcsError::UnknownComponent {
                name: name.to_owned(),
                known: self.what_exists(name) + &hint,
            }
        })
    }

    /// Erreur d'un composant absent : ce qu'on cherchait sans doute, puis ce qui existe.
    #[must_use]
    pub fn unknown(&self, name: &str) -> EcsError {
        EcsError::UnknownComponent {
            name: name.to_owned(),
            known: self.what_exists(name),
        }
    }

    fn what_exists(&self, name: &str) -> String {
        let names = self.names();
        let mut text = String::new();
        if let Some(near) = crate::unknown::meant(name, &names) {
            text = format!("{near} ; ");
        }
        // Le registre complet d'un jeu dépasse 150 noms : l'erreur deviendrait illisible.
        if names.len() > 100 {
            text.push_str(&format!(
                "{} composants existent, describe_component les décrit",
                names.len()
            ));
        } else {
            text.push_str(&format!("composants enregistrés : {}", self.known()));
        }
        text
    }

    /// `true` si `name` est enregistré.
    #[must_use]
    pub fn contains(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    /// Valeur JSON du composant `name` sur `entity`, ou `None` s'il est absent.
    ///
    /// # Errors
    /// [`EcsError::UnknownComponent`], [`EcsError::EntityNotFound`] ou
    /// [`EcsError::InvalidComponent`] (valeur non sérialisable).
    pub fn get(
        &self,
        world: &World,
        entity: Entity,
        name: &str,
    ) -> Result<Option<Value>, EcsError> {
        let entry = self.entry(name)?;
        let entity_ref = world
            .get_entity(entity)
            .map_err(|_| EcsError::EntityNotFound(entity.to_string()))?;
        (entry.serialize)(&entity_ref)
            .transpose()
            .map_err(|e| EcsError::InvalidComponent {
                name: name.to_owned(),
                message: e.to_string(),
            })
    }

    /// Lit le composant `name` depuis son texte JSON `raw`, sans toucher au monde (utilisable
    /// depuis plusieurs fils à la fois).
    ///
    /// # Errors
    /// [`EcsError::UnknownComponent`] si `name` n'est pas enregistré,
    /// [`EcsError::InvalidComponent`] si le JSON ne correspond pas au type.
    pub fn decode(&self, name: &str, raw: &str) -> Result<DecodedComponent, EcsError> {
        let entry = self.entry(name)?;
        (entry.decode)(raw).or_else(|e| {
            // Fichier écrit à la main, couleurs en toutes lettres.
            serde_json::from_str(raw)
                .map(|value| readings(name, &value))
                .unwrap_or_default()
                .into_iter()
                .find_map(|value| (entry.decode)(&value.to_string()).ok())
                .ok_or_else(|| EcsError::InvalidComponent {
                    name: name.to_owned(),
                    message: e.to_string(),
                })
        })
    }

    /// Retire le composant `name` de `entity`. Renvoie `true` s'il était présent.
    ///
    /// # Errors
    /// [`EcsError::UnknownComponent`] si `name` n'est pas enregistré.
    pub fn remove(&self, entity: &mut EntityWorldMut<'_>, name: &str) -> Result<bool, EcsError> {
        Ok((self.entry(name)?.remove)(entity))
    }

    /// Composants enregistrés présents sur `entity`, en JSON.
    ///
    /// # Errors
    /// [`EcsError::EntityNotFound`] ou [`EcsError::InvalidComponent`] (valeur non
    /// sérialisable). Un nombre NaN ou infini est écrit 0 : la scène doit pouvoir se rouvrir.
    pub fn serialize_entity(
        &self,
        world: &World,
        entity: Entity,
    ) -> Result<SerializedComponents, EcsError> {
        let entity_ref = world
            .get_entity(entity)
            .map_err(|_| EcsError::EntityNotFound(entity.to_string()))?;
        let mut out = SerializedComponents::new();
        for entry in &self.entries {
            if let Some(result) = (entry.serialize)(&entity_ref) {
                let value = result.map_err(|e| EcsError::InvalidComponent {
                    name: entry.name.to_owned(),
                    message: e.to_string(),
                })?;
                out.insert(entry.name.to_owned(), value);
            }
        }
        Ok(out)
    }

    /// `true` si `entity` porte le composant `name` (faux aussi si `name` est inconnu).
    /// Simple test de présence, sans sérialisation.
    #[must_use]
    pub fn has(&self, world: &World, entity: Entity, name: &str) -> bool {
        self.find(name)
            .is_some_and(|entry| world.get_entity(entity).is_ok_and(|e| (entry.contains)(&e)))
    }

    /// Surveillance du composant `name`, à garder pour l'interroger souvent sans rechercher
    /// son nom. `None` s'il est inconnu.
    #[must_use]
    pub fn watch(&self, name: &str) -> Option<ComponentWatch> {
        self.find(name).map(|entry| ComponentWatch {
            contains: entry.contains,
            changed: entry.changed,
        })
    }

    /// `true` si `entity` porte au moins un composant enregistré.
    #[must_use]
    pub fn has_any(&self, world: &World, entity: Entity) -> bool {
        // On part des composants de l'entité, une poignée, et non du registre, qui en connaît
        // des centaines : la numérotation des objets pose la question à chaque tick (phase 218).
        world.get_entity(entity).is_ok_and(|e| {
            e.archetype().components().iter().any(|id| {
                let info = world.components().get_info(*id);
                info.and_then(crate::component::ComponentInfo::type_id)
                    .is_some_and(|id| self.types.contains(&id))
            })
        })
    }

    /// Ajoute (ou remplace) le composant `name` sur `entity` à partir de son JSON.
    ///
    /// # Errors
    /// [`EcsError::UnknownComponent`] si `name` n'est pas enregistré,
    /// [`EcsError::InvalidComponent`] si le JSON ne correspond pas au type.
    pub fn insert(
        &self,
        entity: &mut EntityWorldMut<'_>,
        name: &str,
        value: Value,
    ) -> Result<(), EcsError> {
        let entry = self.entry(name)?;
        let readings = readings(name, &value);
        (entry.insert)(entity, value).or_else(|e| {
            readings
                .into_iter()
                .find_map(|value| (entry.insert)(entity, value).ok())
                .ok_or_else(|| EcsError::InvalidComponent {
                    name: name.to_owned(),
                    message: e.to_string(),
                })
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_renamed_component_keeps_its_old_name_during_the_announced_period() {
        let table = Replacements::from_toml(
            "[[replaced]]\nkind = \"component\"\nold = \"Label\"\nnew = \"Name\"\nsince = \"0.3.0\"\nremoved_in = \"0.5.0\"\n",
            "t",
        )
        .unwrap();
        let mut registry = ComponentRegistry::with_base_components();
        registry.set_replacements(table.clone(), Version::new(0, 4, 0));
        let mut world = World::new();
        let entity = world.spawn_empty().id();
        registry
            .insert(&mut world.entity_mut(entity), "Label", json!("arbre"))
            .unwrap();
        assert!(registry.contains("Label"));
        assert_eq!(
            registry.get(&world, entity, "Label").unwrap(),
            Some(json!("arbre"))
        );
        // La sauvegarde écrit le nouveau nom.
        let saved = registry.serialize_entity(&world, entity).unwrap();
        assert_eq!(saved.keys().collect::<Vec<_>>(), ["Name"]);

        registry.set_replacements(table, Version::new(0, 5, 0));
        let err = registry
            .get(&world, entity, "Label")
            .unwrap_err()
            .to_string();
        assert!(err.contains("écrire : Name"), "{err}");
    }

    #[test]
    fn roundtrip_base_components() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let entity = world
            .spawn((Name::new("joueur"), Transform::from_xy(1.5, -2.0)))
            .id();
        let json = registry.serialize_entity(&world, entity).unwrap();
        assert_eq!(json.keys().collect::<Vec<_>>(), ["Name", "Transform"]);

        let mut copy = world.spawn_empty();
        for (name, value) in json.clone() {
            registry.insert(&mut copy, &name, value).unwrap();
        }
        let copy = copy.id();
        assert_eq!(registry.serialize_entity(&world, copy).unwrap(), json);
        assert!(registry.has_any(&world, copy));
        assert!(registry.has(&world, copy, "Name"));
        assert!(!registry.has(&world, copy, "Sprite") && !registry.has(&world, copy, "Rien"));
    }

    #[test]
    fn unknown_component_lists_known_names() {
        let mut registry = ComponentRegistry::new();
        registry.register::<Name>("Name").unwrap();
        registry.register::<Transform>("Transform").unwrap();
        assert_eq!(
            registry.unknown("Nam").to_string(),
            "composant « Nam » inconnu ; noms proches : Name ; composants enregistrés : Name, Transform"
        );
    }

    #[test]
    fn a_long_list_of_components_stays_out_of_the_error() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let mut entity = world.spawn_empty();
        let err = registry
            .insert(&mut entity, "Health", json!(10))
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with("composant « Health » inconnu ; noms proches : Heat ; ")
                && err.ends_with(" composants existent, describe_component les décrit"),
            "{err}"
        );
    }

    #[test]
    fn invalid_component_names_the_component() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let mut entity = world.spawn_empty();
        let err = registry
            .insert(&mut entity, "Sprite", json!({"size": "grand"}))
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with("composant « Sprite » invalide") && err.contains("grand"),
            "{err}"
        );
    }

    #[test]
    fn get_and_remove_single_component() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        let id = world.spawn(Name::new("a")).id();
        assert_eq!(registry.get(&world, id, "Name").unwrap(), Some(json!("a")));
        assert_eq!(registry.get(&world, id, "Sprite").unwrap(), None);
        let mut e = world.entity_mut(id);
        assert!(registry.remove(&mut e, "Name").unwrap());
        assert!(!registry.remove(&mut e, "Name").unwrap());
        assert!(registry.remove(&mut e, "Vie").is_err());
    }

    #[test]
    fn broken_numbers_are_saved_as_zero_and_empty_options_kept() {
        #[derive(Component, Debug, PartialEq, Serialize, serde::Deserialize)]
        struct Mixed {
            target: Option<u64>,
            speed: f32,
            path: Vec<[f32; 2]>,
            label: Option<String>,
        }
        let mut registry = ComponentRegistry::with_base_components();
        registry.register::<Mixed>("Mixed").unwrap();
        let mut world = World::new();
        let id = world
            .spawn((
                Transform::from_xy(f32::NAN, 2.0),
                Mixed {
                    target: None,
                    speed: f32::INFINITY,
                    path: vec![[1.0, f32::NAN], [3.0, 4.0]],
                    label: None,
                },
            ))
            .id();
        let saved = registry.serialize_entity(&world, id).unwrap();
        assert_eq!(
            saved["Mixed"],
            json!({"target": null, "speed": 0.0, "path": [[1.0, 0.0], [3.0, 4.0]], "label": null})
        );
        let mut copy = world.spawn_empty();
        for (name, value) in saved {
            registry.insert(&mut copy, &name, value).unwrap();
        }
        let t = *copy.get::<Transform>().unwrap();
        assert_eq!((t.translation.x, t.translation.y), (0.0, 2.0));
    }

    #[test]
    fn duplicate_name_is_refused() {
        let mut registry = ComponentRegistry::with_base_components();
        assert!(registry.register::<Name>("Name").is_err());
    }
}
